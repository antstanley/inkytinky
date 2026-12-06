//! Deterministic in-memory port fakes for offline unit, integration, and Lambda handler testing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

use async_trait::async_trait;
use portal_types::limits::DEFAULT_BUNDLE_KEY;
use portal_types::{
    BundleKey, ContentHash, CorpusDocumentMeta, CorpusPath, IncludePrefix, S3ObjectKey, Timestamp,
};

use crate::CoreError;
use crate::ports::{
    CacheInvalidator, Clock, CorpusStore, IndexStorage, ManifestObject, SigningKeyMaterial,
    SigningKeyProvider,
};

/// Deterministic mutable clock for unit and integration tests.
pub struct FixedClock {
    current: RwLock<Timestamp>,
}

impl FixedClock {
    /// Creates a clock pinned to `initial`.
    #[must_use]
    pub fn new(initial: Timestamp) -> Self {
        assert_ne!(initial.as_str(), "");
        Self {
            current: RwLock::new(initial),
        }
    }

    /// Advances the clock forward by `delta_seconds`.
    pub fn advance_seconds(&self, delta_seconds: u64) {
        if let Ok(mut guard) = self.current.write()
            && let Ok(next) = guard.checked_add_seconds(delta_seconds)
        {
            *guard = next;
        }
    }
}

impl Clock for FixedClock {
    fn now_utc(&self) -> Timestamp {
        match self.current.read() {
            Ok(guard) => guard.clone(),
            Err(_) => Timestamp::from_unix_secs(0),
        }
    }
}

/// In-memory `CorpusStore` simulating private S3 `corpus/`.
pub struct InMemoryCorpusStore {
    files: RwLock<BTreeMap<CorpusPath, (Vec<u8>, Timestamp)>>,
}

impl Default for InMemoryCorpusStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryCorpusStore {
    /// Creates an empty in-memory corpus store.
    #[must_use]
    pub fn new() -> Self {
        Self {
            files: RwLock::new(BTreeMap::new()),
        }
    }

    /// Inserts or overwrites one document inside the fake corpus store.
    pub fn insert(&self, path: CorpusPath, bytes: Vec<u8>, modified: Timestamp) {
        assert_ne!(path.as_str(), "");
        if let Ok(mut guard) = self.files.write() {
            guard.insert(path, (bytes, modified));
        }
    }

    /// Deletes one document from the fake corpus store.
    pub fn remove(&self, path: &CorpusPath) {
        if let Ok(mut guard) = self.files.write() {
            guard.remove(path);
        }
    }
}

#[async_trait]
impl CorpusStore for InMemoryCorpusStore {
    async fn head_document(
        &self,
        path: &CorpusPath,
    ) -> Result<Option<CorpusDocumentMeta>, CoreError> {
        let guard = self.files.read().map_err(|_| CoreError::Internal {
            message: "corpus store lock poisoned".to_owned(),
        })?;
        let Some((bytes, modified)) = guard.get(path) else {
            return Ok(None);
        };
        let hash_hex = blake3::hash(bytes).to_hex().to_string();
        let etag = hash_hex[..32].to_owned();
        let source_hash = ContentHash::parse(format!("blake3:{hash_hex}"))?;
        let bundle_key = BundleKey::parse(DEFAULT_BUNDLE_KEY)?;
        Ok(Some(CorpusDocumentMeta {
            bundle_key,
            relative_path: path.clone(),
            s3_key: path.to_s3_corpus_key(),
            etag,
            byte_len: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            last_modified: modified.clone(),
            source_hash: Some(source_hash),
        }))
    }

    async fn get_document(&self, path: &CorpusPath) -> Result<Option<Vec<u8>>, CoreError> {
        let guard = self.files.read().map_err(|_| CoreError::Internal {
            message: "corpus store lock poisoned".to_owned(),
        })?;
        Ok(guard.get(path).map(|(b, _)| b.clone()))
    }

    async fn list_prefix(&self, prefix: &IncludePrefix) -> Result<Vec<CorpusPath>, CoreError> {
        let guard = self.files.read().map_err(|_| CoreError::Internal {
            message: "corpus store lock poisoned".to_owned(),
        })?;
        let matching: Vec<CorpusPath> = guard
            .keys()
            .filter(|p| p.as_str().starts_with(prefix.as_str()))
            .cloned()
            .collect();
        Ok(matching)
    }
}

struct StoredIndexState {
    scope_bytes: Option<Vec<u8>>,
    manifests: BTreeMap<S3ObjectKey, ManifestObject>,
    shards: BTreeMap<S3ObjectKey, (Vec<u8>, bool)>,
    retired: BTreeSet<S3ObjectKey>,
    etag_counter: u64,
    next_write_conflict: bool,
}

/// In-memory `IndexStorage` enforcing S3 `If-Match` / `If-None-Match` preconditions and retired tags.
pub struct InMemoryIndexStorage {
    state: RwLock<StoredIndexState>,
}

impl Default for InMemoryIndexStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryIndexStorage {
    /// Creates an empty in-memory index storage fake.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RwLock::new(StoredIndexState {
                scope_bytes: None,
                manifests: BTreeMap::new(),
                shards: BTreeMap::new(),
                retired: BTreeSet::new(),
                etag_counter: 0,
                next_write_conflict: false,
            }),
        }
    }

    /// Sets `index-state/scope.json` payload bytes.
    pub fn set_scope(&self, bytes: Vec<u8>) {
        if let Ok(mut guard) = self.state.write() {
            guard.scope_bytes = Some(bytes);
        }
    }

    /// Injects a one-shot HTTP 412 `Conflict` on the next manifest commit to test fail-closed behavior.
    pub fn fail_next_manifest_commit_with_conflict(&self) {
        if let Ok(mut guard) = self.state.write() {
            guard.next_write_conflict = true;
        }
    }

    /// Returns a snapshot of all currently retired `.osns` shard keys.
    #[must_use]
    pub fn retired_keys(&self) -> Vec<S3ObjectKey> {
        match self.state.read() {
            Ok(guard) => guard.retired.iter().cloned().collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Returns a snapshot of all stored `.osns` shard keys.
    #[must_use]
    pub fn shard_keys(&self) -> Vec<S3ObjectKey> {
        match self.state.read() {
            Ok(guard) => guard.shards.keys().cloned().collect(),
            Err(_) => Vec::new(),
        }
    }
}

#[async_trait]
impl IndexStorage for InMemoryIndexStorage {
    async fn get_scope(&self) -> Result<Vec<u8>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        guard
            .scope_bytes
            .clone()
            .ok_or_else(|| CoreError::IndexNotReady {
                message: "index-state/scope.json not found".to_owned(),
            })
    }

    async fn get_manifest(&self, key: &S3ObjectKey) -> Result<Option<ManifestObject>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        Ok(guard.manifests.get(key).cloned())
    }

    async fn get_shard(&self, key: &S3ObjectKey) -> Result<Vec<u8>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        guard
            .shards
            .get(key)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| CoreError::NotFound {
                path: key.as_str().to_owned(),
            })
    }

    async fn put_shard(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        immutable: bool,
    ) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        guard.shards.insert(key.clone(), (bytes, immutable));
        Ok(())
    }

    async fn put_manifest_conditional(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        prior_etag: Option<&str>,
        _cache_control: &str,
        generation_id: &str,
    ) -> Result<String, CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        if guard.next_write_conflict {
            guard.next_write_conflict = false;
            return Err(CoreError::Conflict {
                message: format!("injected 412 precondition failed on {key}"),
            });
        }
        match (prior_etag, guard.manifests.get(key)) {
            (None, Some(_)) => {
                return Err(CoreError::Conflict {
                    message: format!("If-None-Match failed: {key} already exists"),
                });
            }
            (Some(expected), Some(current)) if current.etag != expected => {
                return Err(CoreError::Conflict {
                    message: format!(
                        "If-Match failed on {key}: expected {expected}, found {}",
                        current.etag
                    ),
                });
            }
            (Some(_), None) => {
                return Err(CoreError::Conflict {
                    message: format!("If-Match failed: {key} does not exist"),
                });
            }
            _ => {}
        }
        guard.etag_counter = guard.etag_counter.saturating_add(1);
        let new_etag = format!("etag-{}", guard.etag_counter);
        guard.manifests.insert(
            key.clone(),
            ManifestObject {
                bytes,
                etag: new_etag.clone(),
                last_modified: Timestamp::from_unix_secs(1_764_936_000),
                generation_id: Some(generation_id.to_owned()),
            },
        );
        Ok(new_etag)
    }

    async fn tag_shard_retired(&self, key: &S3ObjectKey) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        guard.retired.insert(key.clone());
        Ok(())
    }

    async fn clear_shard_retired_tag(&self, key: &S3ObjectKey) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "index storage lock poisoned".to_owned(),
        })?;
        guard.retired.remove(key);
        Ok(())
    }
}

/// Static key provider for offline tests and local dev.
pub struct StaticKeyProvider {
    material: SigningKeyMaterial,
    origin_secret: String,
}

impl StaticKeyProvider {
    /// Creates a `StaticKeyProvider` holding fixed test RSA key material and origin token.
    #[must_use]
    pub fn new(
        key_pair_id: impl Into<String>,
        private_key_pem: impl Into<String>,
        origin_secret: impl Into<String>,
    ) -> Self {
        let id = key_pair_id.into();
        let secret = origin_secret.into();
        assert_ne!(id, "");
        assert_ne!(secret, "");
        Self {
            material: SigningKeyMaterial {
                key_pair_id: id,
                private_key_pem: private_key_pem.into(),
            },
            origin_secret: secret,
        }
    }
}

#[async_trait]
impl SigningKeyProvider for StaticKeyProvider {
    async fn signing_key(&self) -> Result<SigningKeyMaterial, CoreError> {
        Ok(self.material.clone())
    }

    async fn origin_verify_secret(&self) -> Result<String, CoreError> {
        Ok(self.origin_secret.clone())
    }
}

/// Recording CloudFront invalidator fake for tests.
pub struct RecordingInvalidator {
    paths: RwLock<Vec<String>>,
    fail: bool,
}

impl Default for RecordingInvalidator {
    fn default() -> Self {
        Self::new(false)
    }
}

impl RecordingInvalidator {
    /// Creates a recording invalidator; set `fail = true` to simulate CloudFront throttling.
    #[must_use]
    pub fn new(fail: bool) -> Self {
        Self {
            paths: RwLock::new(Vec::new()),
            fail,
        }
    }

    /// Returns all invalidated path strings recorded so far.
    #[must_use]
    pub fn recorded_paths(&self) -> Vec<String> {
        match self.paths.read() {
            Ok(guard) => guard.clone(),
            Err(_) => Vec::new(),
        }
    }
}

#[async_trait]
impl CacheInvalidator for RecordingInvalidator {
    async fn invalidate_path(&self, path: &str) -> Result<(), CoreError> {
        if self.fail {
            return Err(CoreError::RateLimited {
                message: "simulated CloudFront invalidation throttle".to_owned(),
            });
        }
        if let Ok(mut guard) = self.paths.write() {
            guard.push(path.to_owned());
        }
        Ok(())
    }
}
