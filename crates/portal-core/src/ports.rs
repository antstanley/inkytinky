//! Hexagonal driven port traits abstracting S3, Secrets Manager, CloudFront invalidation, and time.

use std::fmt;

use async_trait::async_trait;
use portal_types::{CorpusDocumentMeta, CorpusPath, IncludePrefix, S3ObjectKey, Timestamp};

use crate::CoreError;

/// Deterministic UTC clock port injected into `portal-core` services.
pub trait Clock: Send + Sync {
    /// Returns the current UTC timestamp.
    fn now_utc(&self) -> Timestamp;
}

/// Read-only port over the private S3 `corpus/` prefix.
#[async_trait]
pub trait CorpusStore: Send + Sync {
    /// Checks object existence and metadata for `corpus/<path>` without downloading body bytes.
    async fn head_document(
        &self,
        path: &CorpusPath,
    ) -> Result<Option<CorpusDocumentMeta>, CoreError>;

    /// Downloads raw bytes for `corpus/<path>`, returning `Ok(None)` when the key does not exist.
    async fn get_document(&self, path: &CorpusPath) -> Result<Option<Vec<u8>>, CoreError>;

    /// Lists all `.md` `CorpusPath` entries under `corpus/<prefix>` deterministically.
    async fn list_prefix(&self, prefix: &IncludePrefix) -> Result<Vec<CorpusPath>, CoreError>;
}

/// Manifest bytes paired with S3 `ETag` and metadata used for conditional writes and caching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestObject {
    /// Raw UTF-8 JSON bytes of `manifest.osnm`.
    pub bytes: Vec<u8>,
    /// Normalized S3 `ETag` (quotes stripped).
    pub etag: String,
    /// S3 `LastModified` UTC timestamp.
    pub last_modified: Timestamp,
    /// Optional generation identifier persisted in S3 user metadata.
    pub generation_id: Option<String>,
}

/// Read/write port over the `index/` and `index-state/` prefixes inside the corpus-data bucket.
#[async_trait]
pub trait IndexStorage: Send + Sync {
    /// Reads raw UTF-8 JSON bytes of `index-state/scope.json`.
    async fn get_scope(&self) -> Result<Vec<u8>, CoreError>;

    /// Reads an `OSNM` manifest object (`index/manifest.osnm` or `index-state/manifest.osnm`).
    async fn get_manifest(&self, key: &S3ObjectKey) -> Result<Option<ManifestObject>, CoreError>;

    /// Reads raw binary bytes of one `.osns` shard frame.
    async fn get_shard(&self, key: &S3ObjectKey) -> Result<Vec<u8>, CoreError>;

    /// Uploads one `.osns` shard frame with explicit cache policy (`immutable` on `index/*.osns`).
    async fn put_shard(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        immutable: bool,
    ) -> Result<(), CoreError>;

    /// Atomically commits a manifest using S3 `If-Match: <prior_etag>` or `If-None-Match: *`.
    ///
    /// Returns the new normalized S3 `ETag`, or [`CoreError::Conflict`] on HTTP 412 precondition failure.
    async fn put_manifest_conditional(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        prior_etag: Option<&str>,
        cache_control: &str,
        generation_id: &str,
    ) -> Result<String, CoreError>;

    /// Marks a replaced `.osns` shard with S3 object tag `retired=true` for 24h lifecycle expiry.
    async fn tag_shard_retired(&self, key: &S3ObjectKey) -> Result<(), CoreError>;

    /// Clears any `retired=true` object tag when a previously retired content-addressed shard reappears.
    async fn clear_shard_retired_tag(&self, key: &S3ObjectKey) -> Result<(), CoreError>;
}

/// RSA-2048 signing key material loaded from Secrets Manager (private PEM redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct SigningKeyMaterial {
    /// CloudFront Trusted Key Group public key ID.
    pub key_pair_id: String,
    /// PKCS#8 PEM-encoded RSA-2048 private key.
    pub private_key_pem: String,
}

impl fmt::Debug for SigningKeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningKeyMaterial")
            .field("key_pair_id", &self.key_pair_id)
            .field("private_key_pem", &"<redacted>")
            .finish()
    }
}

/// Driven port retrieving CloudFront RSA signing keys and the `X-Origin-Verify` secret.
#[async_trait]
pub trait SigningKeyProvider: Send + Sync {
    /// Returns the active CloudFront RSA signing key material.
    async fn signing_key(&self) -> Result<SigningKeyMaterial, CoreError>;

    /// Returns the shared `X-Origin-Verify` secret injected by CloudFront.
    async fn origin_verify_secret(&self) -> Result<String, CoreError>;
}

/// Driven port issuing CloudFront invalidations after `index/manifest.osnm` commits.
#[async_trait]
pub trait CacheInvalidator: Send + Sync {
    /// Invalidates a single distribution path (typically `"/index/manifest.osnm"`).
    async fn invalidate_path(&self, path: &str) -> Result<(), CoreError>;
}
