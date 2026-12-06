//! HTTP API request/response DTOs and S3 corpus object metadata matching `canonical-types.schema.json`.

use serde::{Deserialize, Serialize};

use crate::error::{ErrorEnvelope, TypeError};
use crate::limits::{
    API_SERVICE_NAME, PRESIGN_BATCH_ITEMS_MAX, PRESIGN_BATCH_ITEMS_MIN, PUBLIC_MANIFEST_URL,
    SHARD_COUNT_MAX, SHARD_COUNT_MIN, SIGNED_URL_TTL_SECONDS_MAX, SIGNED_URL_TTL_SECONDS_MIN,
};
use crate::path::{AbsoluteUrl, BundleKey, ContentHash, CorpusPath, S3ObjectKey, VersionHint};
use crate::timestamp::Timestamp;

/// Metadata observed by the backend from S3 `HeadObject` or `ListObjectsV2` for one corpus object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpusDocumentMeta {
    /// Owning bundle namespace key.
    pub bundle_key: BundleKey,
    /// Validated POSIX corpus-relative `.md` path.
    pub relative_path: CorpusPath,
    /// Canonical S3 key under `corpus/`.
    pub s3_key: S3ObjectKey,
    /// Normalized non-empty S3 ETag string (surrounding quotes stripped).
    pub etag: String,
    /// Object size in bytes.
    pub byte_len: u64,
    /// Object last-modified UTC timestamp.
    pub last_modified: Timestamp,
    /// Optional algorithm-qualified BLAKE3 digest when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_hash: Option<ContentHash>,
}

/// Compact mirror of `okf-search`'s `VersionVector` exposed by `GET /api/v1/index/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexVersionSummary {
    /// OKF profile version string (e.g. `"0.2"`).
    pub okf_profile: String,
    /// Parser/extractor schema version.
    pub parser_extraction: u32,
    /// Metadata policy version.
    pub metadata_policy: u32,
    /// Analyzer/chunker version.
    pub analyzer_chunker: u32,
    /// Portable snapshot format version.
    pub snapshot_format: u32,
    /// Wire contract schema version.
    pub wire_schema: u32,
}

/// Public summary of the active online `okf-search` sharded index returned by `GET /api/v1/index/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexStatusResponse {
    /// Same-origin relative path to the published manifest (`"/index/manifest.osnm"`).
    pub manifest_url: String,
    /// S3 ETag of the active `index/manifest.osnm`.
    pub manifest_etag: String,
    /// Active index generation identifier.
    pub generation_id: String,
    /// UTC timestamp when the active manifest was published.
    pub published_at: Timestamp,
    /// Power-of-two hash bucket count (`1..=256`).
    pub shard_count: u32,
    /// Count of `meta` shards in the public manifest.
    pub meta_shards: u32,
    /// Count of `regions` shards in the public manifest.
    pub regions_shards: u32,
    /// Total indexed OKF documents reported by `ShardManifest.counts`.
    pub document_count: u64,
    /// Total indexed concepts reported by `ShardManifest.counts`.
    pub concept_count: u64,
    /// `okf-search` component version summary.
    pub versions: IndexVersionSummary,
}

impl IndexStatusResponse {
    /// Validates structural invariants on a constructed `IndexStatusResponse`.
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.manifest_url != PUBLIC_MANIFEST_URL {
            return Err(TypeError::InvalidBounds {
                reason: "manifest_url must equal '/index/manifest.osnm'",
            });
        }
        if self.manifest_etag.trim().is_empty() || self.generation_id.trim().is_empty() {
            return Err(TypeError::InvalidNonEmptyString {
                reason: "manifest_etag and generation_id must be non-empty",
            });
        }
        if !(SHARD_COUNT_MIN..=SHARD_COUNT_MAX).contains(&self.shard_count)
            || !self.shard_count.is_power_of_two()
        {
            return Err(TypeError::InvalidBounds {
                reason: "shard_count must be a power of two within 1..=256",
            });
        }
        if !(SHARD_COUNT_MIN..=SHARD_COUNT_MAX).contains(&self.meta_shards)
            || !(SHARD_COUNT_MIN..=SHARD_COUNT_MAX).contains(&self.regions_shards)
        {
            return Err(TypeError::InvalidBounds {
                reason: "meta_shards and regions_shards must be within 1..=256",
            });
        }
        if self.versions.okf_profile.trim().is_empty()
            || self.versions.parser_extraction == 0
            || self.versions.metadata_policy == 0
            || self.versions.analyzer_chunker == 0
            || self.versions.snapshot_format == 0
            || self.versions.wire_schema == 0
        {
            return Err(TypeError::InvalidBounds {
                reason: "versions must specify a non-empty okf_profile and versions >= 1",
            });
        }
        assert_eq!(self.manifest_url, PUBLIC_MANIFEST_URL);
        assert!(self.shard_count.is_power_of_two());
        Ok(())
    }
}

/// API liveness response returned by `GET /api/v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealthResponse {
    /// Health literal (`"ok"`).
    pub status: String,
    /// Service name (`"inkling-portal-api"`).
    pub service: String,
    /// Build version string.
    pub version: String,
    /// UTC timestamp when liveness was evaluated.
    pub checked_at: Timestamp,
}

impl HealthResponse {
    /// Constructs a canonical `"ok"` liveness response.
    #[must_use]
    pub fn ok(version: impl Into<String>, checked_at: Timestamp) -> Self {
        let ver = version.into();
        assert_ne!(ver.trim(), "");
        assert_ne!(checked_at.as_str(), "");
        Self {
            status: "ok".to_owned(),
            service: API_SERVICE_NAME.to_owned(),
            version: ver,
            checked_at,
        }
    }
}

/// Validated request to mint one short-lived CloudFront signed URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresignRequest {
    /// Validated corpus-relative `.md` document path.
    pub path: CorpusPath,
    /// Optional 16-hex BLAKE3 prefix appended as `?v=<version_hint>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_hint: Option<VersionHint>,
}

/// Minted CloudFront signed URL and authoritative S3 object metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresignResponse {
    /// Validated corpus-relative `.md` document path.
    pub path: CorpusPath,
    /// Signed HTTPS CloudFront URL targeting `/corpus/<encoded-path>`.
    pub url: AbsoluteUrl,
    /// UTC expiration timestamp embedded in the custom policy.
    pub expires_at: Timestamp,
    /// Granted lifetime in whole seconds (`30..=900`).
    pub ttl_seconds: u64,
    /// Authoritative S3 object byte length from `HeadObject`.
    pub content_length: u64,
    /// Authoritative S3 object ETag from `HeadObject`.
    pub etag: String,
    /// Optional 16-hex version hint echoed when supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_hint: Option<VersionHint>,
}

impl PresignResponse {
    /// Validates bounds invariants on a constructed `PresignResponse`.
    pub fn validate(&self) -> Result<(), TypeError> {
        if !(SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX).contains(&self.ttl_seconds) {
            return Err(TypeError::InvalidBounds {
                reason: "ttl_seconds must be within 30..=900",
            });
        }
        if self.etag.trim().is_empty() {
            return Err(TypeError::InvalidNonEmptyString {
                reason: "etag must be non-empty",
            });
        }
        assert!(self.ttl_seconds >= SIGNED_URL_TTL_SECONDS_MIN);
        assert!(self.ttl_seconds <= SIGNED_URL_TTL_SECONDS_MAX);
        Ok(())
    }
}

/// Strongly typed batch presign request carrying `1..=20` validated items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchPresignRequest {
    /// Non-empty ordered slice of single presign requests (`1..=20`).
    pub items: Vec<PresignRequest>,
}

impl BatchPresignRequest {
    /// Validates item cardinality against `PRESIGN_BATCH_ITEMS_MIN..=PRESIGN_BATCH_ITEMS_MAX`.
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.items.len() < PRESIGN_BATCH_ITEMS_MIN || self.items.len() > PRESIGN_BATCH_ITEMS_MAX
        {
            return Err(TypeError::InvalidBounds {
                reason: "batch presign items count must be within 1..=20",
            });
        }
        assert_ne!(self.items.len(), 0);
        assert!(self.items.len() <= PRESIGN_BATCH_ITEMS_MAX);
        Ok(())
    }
}

/// Raw HTTP wire item for `POST /api/v1/documents/presign` allowing per-item `invalid_path` status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawBatchPresignItem {
    /// Unvalidated candidate corpus path (must be non-empty at envelope level).
    pub path: String,
    /// Optional 16-hex version hint validated strictly at envelope level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_hint: Option<VersionHint>,
}

/// Raw HTTP wire envelope for `POST /api/v1/documents/presign` separating envelope errors from per-item path errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawBatchPresignRequest {
    /// Ordered candidate items (`1..=20`).
    pub items: Vec<RawBatchPresignItem>,
}

impl RawBatchPresignRequest {
    /// Validates structural envelope bounds (`1..=20` items, each `path` non-empty).
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.items.len() < PRESIGN_BATCH_ITEMS_MIN || self.items.len() > PRESIGN_BATCH_ITEMS_MAX
        {
            return Err(TypeError::InvalidBounds {
                reason: "batch presign items count must be within 1..=20",
            });
        }
        for item in &self.items {
            if item.path.trim().is_empty() {
                return Err(TypeError::InvalidNonEmptyString {
                    reason: "batch presign item path must be non-empty",
                });
            }
        }
        assert_ne!(self.items.len(), 0);
        assert!(self.items.len() <= PRESIGN_BATCH_ITEMS_MAX);
        Ok(())
    }
}

/// Per-item status inside `BatchPresignResponse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchPresignStatus {
    /// Document verified in S3 and CloudFront signed URL minted.
    Ok,
    /// Corpus path was valid, but S3 `HeadObject` reported object absent.
    NotFound,
    /// Candidate path failed `CorpusPath` normalization or traversal checks.
    InvalidPath,
}

/// Per-document outcome inside `BatchPresignResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchPresignItem {
    /// Requested path echoed back to the caller.
    pub path: String,
    /// Outcome discriminator.
    pub status: BatchPresignStatus,
    /// Minted signed URL payload (present iff `status == BatchPresignStatus::Ok`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<PresignResponse>,
    /// Error details (present iff `status != BatchPresignStatus::Ok`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorEnvelope>,
}

impl BatchPresignItem {
    /// Constructs a successful `BatchPresignItem`.
    #[must_use]
    pub fn ok(signed: PresignResponse) -> Self {
        let path = signed.path.as_str().to_owned();
        assert_ne!(path, "");
        let item = Self {
            path,
            status: BatchPresignStatus::Ok,
            signed: Some(signed),
            error: None,
        };
        assert!(item.signed.is_some());
        assert!(item.error.is_none());
        item
    }

    /// Constructs a per-item failure (`NotFound` or `InvalidPath`).
    #[must_use]
    pub fn err(path: impl Into<String>, status: BatchPresignStatus, error: ErrorEnvelope) -> Self {
        let p = path.into();
        assert_ne!(status, BatchPresignStatus::Ok);
        assert_ne!(p.trim(), "");
        Self {
            path: p,
            status,
            signed: None,
            error: Some(error),
        }
    }
}

/// Response payload for `POST /api/v1/documents/presign`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchPresignResponse {
    /// Ordered outcomes matching the request's `items` array.
    pub items: Vec<BatchPresignItem>,
    /// UTC timestamp when the batch was signed.
    pub issued_at: Timestamp,
}
