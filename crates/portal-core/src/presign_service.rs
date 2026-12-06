//! Single and batch CloudFront signed URL minting service verifying S3 existence before signing.

use std::sync::Arc;

use futures::stream::{self, StreamExt};
use portal_types::limits::{
    PRESIGN_BATCH_ITEMS_MAX, PRESIGN_HEAD_CONCURRENCY_MAX, SIGNED_URL_TTL_SECONDS_MAX,
    SIGNED_URL_TTL_SECONDS_MIN,
};
use portal_types::{
    BatchPresignItem, BatchPresignResponse, BatchPresignStatus, CorpusPath, ErrorCode,
    ErrorEnvelope, PresignRequest, PresignResponse, RawBatchPresignItem, RawBatchPresignRequest,
};

use crate::CoreError;
use crate::ports::{Clock, CorpusStore, SigningKeyProvider};
use crate::signer::CloudFrontSigner;

/// Domain service verifying corpus document existence in S3 and minting CloudFront signed URLs.
pub struct PresignService<C, K, T> {
    corpus: Arc<C>,
    keys: Arc<K>,
    clock: Arc<T>,
    distribution_host: String,
    ttl_seconds: u64,
}

impl<C, K, T> PresignService<C, K, T>
where
    C: CorpusStore + 'static,
    K: SigningKeyProvider + 'static,
    T: Clock + 'static,
{
    /// Constructs a validated `PresignService` enforcing TTL bounds and hostname invariants.
    pub fn new(
        corpus: Arc<C>,
        keys: Arc<K>,
        clock: Arc<T>,
        distribution_host: impl Into<String>,
        ttl_seconds: u64,
    ) -> Result<Self, CoreError> {
        let host = distribution_host.into();
        if !(SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX).contains(&ttl_seconds) {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "SIGNED_URL_TTL_SECONDS {ttl_seconds} outside {SIGNED_URL_TTL_SECONDS_MIN}..={SIGNED_URL_TTL_SECONDS_MAX}"
                ),
            });
        }
        if host.is_empty() || host.contains("://") || host.contains('/') {
            return Err(CoreError::InvalidRequest {
                message: "CLOUDFRONT_DOMAIN must be a bare hostname".to_owned(),
            });
        }
        assert!(ttl_seconds >= SIGNED_URL_TTL_SECONDS_MIN);
        assert!(ttl_seconds <= SIGNED_URL_TTL_SECONDS_MAX);
        Ok(Self {
            corpus,
            keys,
            clock,
            distribution_host: host,
            ttl_seconds,
        })
    }

    /// Verifies `corpus/<path>` via `HeadObject` and mints one short-lived CloudFront signed URL.
    pub async fn presign_one(
        &self,
        request: &PresignRequest,
    ) -> Result<PresignResponse, CoreError> {
        assert_ne!(request.path.as_str(), "");
        let key_material = self.keys.signing_key().await?;
        let signer = CloudFrontSigner::from_pkcs8_pem(
            self.distribution_host.clone(),
            key_material.key_pair_id,
            &key_material.private_key_pem,
        )?;
        let now = self.clock.now_utc();
        let meta = self
            .corpus
            .head_document(&request.path)
            .await?
            .ok_or_else(|| CoreError::NotFound {
                path: request.path.as_str().to_owned(),
            })?;
        let url_output = signer.sign_corpus_url(
            &request.path,
            request.version_hint.as_ref(),
            &now,
            self.ttl_seconds,
        )?;
        let response = PresignResponse {
            path: request.path.clone(),
            url: url_output.url,
            expires_at: url_output.expires_at,
            ttl_seconds: url_output.ttl_seconds,
            content_length: meta.byte_len,
            etag: meta.etag,
            version_hint: request.version_hint.clone(),
        };
        response.validate()?;
        assert_eq!(response.path, request.path);
        Ok(response)
    }

    /// Verifies and signs `1..=20` corpus documents with bounded concurrency (`<= 8` in-flight).
    ///
    /// Per Spec 03, per-item `not_found` and `invalid_path` errors populate `BatchPresignItem`
    /// without failing valid sibling entries, preserving exact request order.
    pub async fn presign_batch(
        &self,
        request: &RawBatchPresignRequest,
    ) -> Result<BatchPresignResponse, CoreError> {
        request.validate()?;
        assert_ne!(request.items.len(), 0);
        assert!(request.items.len() <= PRESIGN_BATCH_ITEMS_MAX);

        let key_material = self.keys.signing_key().await?;
        let signer = Arc::new(CloudFrontSigner::from_pkcs8_pem(
            self.distribution_host.clone(),
            key_material.key_pair_id,
            &key_material.private_key_pem,
        )?);
        let issued_at = self.clock.now_utc();
        let indexed_inputs: Vec<(usize, RawBatchPresignItem)> =
            request.items.iter().cloned().enumerate().collect();

        let mut results: Vec<(usize, BatchPresignItem)> = stream::iter(indexed_inputs)
            .map(|(idx, item)| {
                let corpus = Arc::clone(&self.corpus);
                let signer = Arc::clone(&signer);
                let now = issued_at.clone();
                let ttl = self.ttl_seconds;
                async move {
                    let outcome = process_batch_item(&corpus, &signer, &now, ttl, &item).await?;
                    Ok::<(usize, BatchPresignItem), CoreError>((idx, outcome))
                }
            })
            .buffer_unordered(PRESIGN_HEAD_CONCURRENCY_MAX)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;

        results.sort_by_key(|(idx, _)| *idx);
        let items: Vec<BatchPresignItem> = results.into_iter().map(|(_, item)| item).collect();
        assert_eq!(items.len(), request.items.len());
        Ok(BatchPresignResponse { items, issued_at })
    }
}

async fn process_batch_item<C: CorpusStore>(
    corpus: &Arc<C>,
    signer: &CloudFrontSigner,
    now_utc: &portal_types::Timestamp,
    ttl_seconds: u64,
    raw: &RawBatchPresignItem,
) -> Result<BatchPresignItem, CoreError> {
    assert_ne!(raw.path.trim(), "");
    let corpus_path = match CorpusPath::parse(&raw.path) {
        Ok(p) => p,
        Err(err) => {
            return Ok(BatchPresignItem::err(
                raw.path.clone(),
                BatchPresignStatus::InvalidPath,
                ErrorEnvelope::new(ErrorCode::InvalidPath, err.to_string()),
            ));
        }
    };

    let Some(meta) = corpus.head_document(&corpus_path).await? else {
        return Ok(BatchPresignItem::err(
            corpus_path.as_str().to_owned(),
            BatchPresignStatus::NotFound,
            ErrorEnvelope::new(
                ErrorCode::NotFound,
                format!("corpus document not found: {corpus_path}"),
            ),
        ));
    };

    let url_output = signer.sign_corpus_url(
        &corpus_path,
        raw.version_hint.as_ref(),
        now_utc,
        ttl_seconds,
    )?;
    let response = PresignResponse {
        path: corpus_path,
        url: url_output.url,
        expires_at: url_output.expires_at,
        ttl_seconds: url_output.ttl_seconds,
        content_length: meta.byte_len,
        etag: meta.etag,
        version_hint: raw.version_hint.clone(),
    };
    response.validate()?;
    Ok(BatchPresignItem::ok(response))
}
