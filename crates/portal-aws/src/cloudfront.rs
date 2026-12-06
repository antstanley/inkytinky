//! CloudFront invalidation adapter implementing `portal_core::ports::CacheInvalidator`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use aws_sdk_cloudfront::Client;
use aws_sdk_cloudfront::types::{InvalidationBatch, Paths};
use portal_core::CoreError;
use portal_core::ports::{CacheInvalidator, Clock};

use crate::AwsError;

/// CloudFront `CreateInvalidation` adapter for `/index/manifest.osnm`.
pub struct CloudFrontInvalidator<T> {
    client: Client,
    distribution_id: String,
    clock: Arc<T>,
    seq: AtomicU64,
}

impl<T: Clock> CloudFrontInvalidator<T> {
    /// Constructs a validated `CloudFrontInvalidator`.
    pub fn new(
        client: Client,
        distribution_id: impl Into<String>,
        clock: Arc<T>,
    ) -> Result<Self, CoreError> {
        let id = distribution_id.into();
        if id.trim().is_empty() {
            return Err(CoreError::InvalidRequest {
                message: "CLOUDFRONT_DISTRIBUTION_ID must be non-empty".to_owned(),
            });
        }
        assert_ne!(id.trim(), "");
        Ok(Self {
            client,
            distribution_id: id,
            clock,
            seq: AtomicU64::new(0),
        })
    }
}

#[async_trait]
impl<T: Clock + 'static> CacheInvalidator for CloudFrontInvalidator<T> {
    async fn invalidate_path(&self, path: &str) -> Result<(), CoreError> {
        assert!(path.starts_with('/'));
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let caller_reference = format!("inkling-manifest-{}-{n}", self.clock.now_utc().unix_secs());
        let paths = Paths::builder()
            .quantity(1)
            .items(path)
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed building CloudFront invalidation paths: {err}"),
            })?;
        let batch = InvalidationBatch::builder()
            .paths(paths)
            .caller_reference(caller_reference)
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed building CloudFront invalidation batch: {err}"),
            })?;
        self.client
            .create_invalidation()
            .distribution_id(&self.distribution_id)
            .invalidation_batch(batch)
            .send()
            .await
            .map_err(|err| {
                let status = err.raw_response().map(|raw| raw.status().as_u16());
                if matches!(status, Some(429 | 503)) {
                    AwsError::Throttled {
                        message: "CloudFront CreateInvalidation throttled".to_owned(),
                    }
                } else {
                    AwsError::Upstream {
                        message: format!("CloudFront CreateInvalidation failed: {err}"),
                    }
                }
            })?;
        Ok(())
    }
}
