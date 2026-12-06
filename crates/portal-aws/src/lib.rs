//! Driven AWS SDK adapters implementing `portal-core` ports.
//!
//! `portal-aws` is the sole crate permitted to depend on `aws-sdk-*` and `aws-config`.
//! All AWS SDK errors are translated into typed [`portal_core::CoreError`] variants.

pub mod clock;
pub mod cloudfront;
pub mod s3_store;
pub mod secrets;

use portal_core::CoreError;
use thiserror::Error;

pub use clock::SystemClock;
pub use cloudfront::CloudFrontInvalidator;
pub use s3_store::{S3CorpusStore, S3IndexStorage};
pub use secrets::CachedSecretsProvider;

use std::sync::Arc;

/// Loads default AWS SDK configuration from Lambda execution environment credentials and region.
pub async fn load_sdk_config() -> aws_config::SdkConfig {
    aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await
}

/// Constructed driven AWS adapters for `api-lambda`.
pub struct ApiAwsAdapters {
    /// S3 corpus store over `corpus/`.
    pub corpus: Arc<S3CorpusStore>,
    /// S3 index storage over `index/`.
    pub index_storage: Arc<S3IndexStorage>,
    /// Cached Secrets Manager provider for RSA private key and `X-Origin-Verify`.
    pub keys: Arc<CachedSecretsProvider<SystemClock>>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
}

/// Builds all AWS SDK adapters required by `api-lambda` without exposing `aws-sdk-*` to callers.
pub async fn build_api_adapters(
    corpus_bucket_name: &str,
    cloudfront_key_pair_id: &str,
    signing_key_secret_arn: &str,
    origin_verify_secret_arn: &str,
) -> Result<ApiAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let s3_client = aws_sdk_s3::Client::new(&sdk);
    let secrets_client = aws_sdk_secretsmanager::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let corpus = Arc::new(S3CorpusStore::new(s3_client.clone(), corpus_bucket_name)?);
    let index_storage = Arc::new(S3IndexStorage::new(s3_client, corpus_bucket_name)?);
    let keys = Arc::new(CachedSecretsProvider::new(
        secrets_client,
        Arc::clone(&clock),
        cloudfront_key_pair_id,
        signing_key_secret_arn,
        origin_verify_secret_arn,
    )?);
    Ok(ApiAwsAdapters {
        corpus,
        index_storage,
        keys,
        clock,
    })
}

/// Constructed driven AWS adapters for `indexer-lambda`.
pub struct IndexerAwsAdapters {
    /// S3 corpus store over `corpus/`.
    pub corpus: Arc<S3CorpusStore>,
    /// S3 index storage over `index/` and `index-state/`.
    pub index_storage: Arc<S3IndexStorage>,
    /// CloudFront invalidation adapter for `/index/manifest.osnm`.
    pub invalidator: Arc<CloudFrontInvalidator<SystemClock>>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
}

/// Builds all AWS SDK adapters required by `indexer-lambda` without exposing `aws-sdk-*` to callers.
pub async fn build_indexer_adapters(
    corpus_bucket_name: &str,
    cloudfront_distribution_id: &str,
) -> Result<IndexerAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let s3_client = aws_sdk_s3::Client::new(&sdk);
    let cf_client = aws_sdk_cloudfront::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let corpus = Arc::new(S3CorpusStore::new(s3_client.clone(), corpus_bucket_name)?);
    let index_storage = Arc::new(S3IndexStorage::new(s3_client, corpus_bucket_name)?);
    let invalidator = Arc::new(CloudFrontInvalidator::new(
        cf_client,
        cloudfront_distribution_id,
        Arc::clone(&clock),
    )?);
    Ok(IndexerAwsAdapters {
        corpus,
        index_storage,
        invalidator,
        clock,
    })
}

/// Adapter-layer error enum wrapping AWS SDK operational failures.
#[derive(Debug, Error)]
pub enum AwsError {
    /// Conditional S3 write precondition (`If-Match` / `If-None-Match`) returned HTTP 412.
    #[error("S3 precondition failed: {message}")]
    PreconditionFailed {
        /// Safe diagnostic summary.
        message: String,
    },
    /// Upstream AWS API throttled the request (HTTP 429 / 503 `SlowDown`).
    #[error("AWS request throttled: {message}")]
    Throttled {
        /// Safe diagnostic summary.
        message: String,
    },
    /// Upstream S3, Secrets Manager, or CloudFront operation failed.
    #[error("AWS upstream error: {message}")]
    Upstream {
        /// Safe diagnostic summary without secret material.
        message: String,
    },
}

impl From<AwsError> for CoreError {
    fn from(err: AwsError) -> Self {
        match err {
            AwsError::PreconditionFailed { message } => Self::Conflict { message },
            AwsError::Throttled { message } => Self::RateLimited { message },
            AwsError::Upstream { message } => Self::Upstream { message },
        }
    }
}
