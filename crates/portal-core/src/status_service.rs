//! Public `index/manifest.osnm` parser and bounded in-memory status cache for `GET /api/v1/index/status`.

use std::sync::{Arc, RwLock};

use okf_search::{ShardManifest, ShardRole};
use portal_types::limits::{INDEX_STATUS_CACHE_TTL_SECONDS, PUBLIC_MANIFEST_URL};
use portal_types::{IndexStatusResponse, IndexVersionSummary, S3ObjectKey, Timestamp};

use crate::CoreError;
use crate::ports::{Clock, IndexStorage, ManifestObject};

#[derive(Clone)]
struct CachedStatus {
    response: IndexStatusResponse,
    expires_unix_secs: i64,
}

/// Service exposing public published index metadata with a bounded 10-second memory cache.
pub struct StatusService<I, T> {
    storage: Arc<I>,
    clock: Arc<T>,
    cache_ttl_seconds: u64,
    cache: RwLock<Option<CachedStatus>>,
}

impl<I, T> StatusService<I, T>
where
    I: IndexStorage,
    T: Clock,
{
    /// Constructs a `StatusService` using the canonical `INDEX_STATUS_CACHE_TTL_SECONDS` (10s).
    #[must_use]
    pub fn new(storage: Arc<I>, clock: Arc<T>) -> Self {
        const { assert!(INDEX_STATUS_CACHE_TTL_SECONDS >= 1) };
        const { assert!(PUBLIC_MANIFEST_URL.as_bytes()[0] == b'/') };
        Self {
            storage,
            clock,
            cache_ttl_seconds: INDEX_STATUS_CACHE_TTL_SECONDS,
            cache: RwLock::new(None),
        }
    }

    /// Returns the active `IndexStatusResponse`, serving from memory cache while fresh.
    pub async fn get_status(&self) -> Result<IndexStatusResponse, CoreError> {
        let now = self.clock.now_utc();
        if let Some(cached) = self.read_fresh_cache(&now) {
            assert_eq!(cached.manifest_url, PUBLIC_MANIFEST_URL);
            return Ok(cached);
        }

        let manifest_key = S3ObjectKey::for_index_file("manifest.osnm")?;
        let obj = self
            .storage
            .get_manifest(&manifest_key)
            .await?
            .ok_or_else(|| CoreError::IndexNotReady {
                message: "published index/manifest.osnm does not exist yet".to_owned(),
            })?;

        let response = parse_manifest_status(&obj)?;
        self.write_cache(response.clone(), &now);
        assert_eq!(response.manifest_url, PUBLIC_MANIFEST_URL);
        Ok(response)
    }

    fn read_fresh_cache(&self, now: &Timestamp) -> Option<IndexStatusResponse> {
        let guard = self.cache.read().ok()?;
        let entry = guard.as_ref()?;
        if now.unix_secs() < entry.expires_unix_secs {
            Some(entry.response.clone())
        } else {
            None
        }
    }

    fn write_cache(&self, response: IndexStatusResponse, now: &Timestamp) {
        let ttl_i64 = i64::try_from(self.cache_ttl_seconds).unwrap_or(10);
        let expires_unix_secs = now.unix_secs().saturating_add(ttl_i64);
        assert!(expires_unix_secs >= now.unix_secs());
        if let Ok(mut guard) = self.cache.write() {
            *guard = Some(CachedStatus {
                response,
                expires_unix_secs,
            });
        }
    }
}

/// Parses raw `index/manifest.osnm` object bytes and metadata into a validated `IndexStatusResponse`.
pub fn parse_manifest_status(obj: &ManifestObject) -> Result<IndexStatusResponse, CoreError> {
    assert_ne!(obj.etag.trim(), "");
    let manifest: ShardManifest =
        serde_json::from_slice(&obj.bytes).map_err(|err| CoreError::Internal {
            message: format!("failed parsing published index/manifest.osnm: {err}"),
        })?;

    let mut meta_shards: u32 = 0;
    let mut regions_shards: u32 = 0;
    for shard in &manifest.shards {
        match shard.role {
            ShardRole::Meta => meta_shards = meta_shards.saturating_add(1),
            ShardRole::Regions => regions_shards = regions_shards.saturating_add(1),
            ShardRole::Deps | ShardRole::Source => {}
        }
    }

    let generation_id = obj
        .generation_id
        .clone()
        .filter(|g| !g.trim().is_empty())
        .unwrap_or_else(|| {
            let digest = blake3::hash(&obj.bytes).to_hex();
            format!("g-{}", &digest[..16])
        });

    let response = IndexStatusResponse {
        manifest_url: PUBLIC_MANIFEST_URL.to_owned(),
        manifest_etag: obj.etag.clone(),
        generation_id,
        published_at: obj.last_modified.clone(),
        shard_count: manifest.shard_count,
        meta_shards,
        regions_shards,
        document_count: manifest.counts.documents,
        concept_count: manifest.counts.concepts,
        versions: IndexVersionSummary {
            okf_profile: manifest.versions.okf_profile,
            parser_extraction: manifest.versions.parser_extraction,
            metadata_policy: manifest.versions.metadata_policy,
            analyzer_chunker: manifest.versions.analyzer_chunker,
            snapshot_format: manifest.versions.snapshot_format,
            wire_schema: manifest.versions.wire_schema,
        },
    };
    response.validate()?;
    assert!(response.meta_shards >= 1);
    assert!(response.regions_shards >= 1);
    Ok(response)
}
