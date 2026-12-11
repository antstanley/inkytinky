//! Deterministic in-memory port fakes for offline unit, integration, and Lambda handler testing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

use async_trait::async_trait;
use portal_types::limits::DEFAULT_BUNDLE_KEY;
use portal_types::{
    AbsoluteUrl, AssessmentRunSummary, BundleKey, ContentHash, CorpusDocumentMeta, CorpusPath,
    GitCommitSha, IncludePrefix, ProjectArchitecture, ProjectAssessMessage, ProjectForge,
    ProjectRecord, ProjectSlug, ProjectStatus, ProjectVerifyMessage, S3ObjectKey, Timestamp,
};
use serde::Deserialize;

use crate::CoreError;
use crate::ports::{
    CacheInvalidator, Clock, CompletedAssessmentUpdate, CorpusStore, CreateProjectOutcome,
    IndexStorage, LeaseOutcome, ManifestObject, ProjectQueue, ProjectStore, RepoInspectResult,
    RepoInspector, SigningKeyMaterial, SigningKeyProvider,
};
use crate::repo_url::parse_repo_url;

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

const BUILTIN_SEED_PROJECTS_JSON: &str = include_str!("../../../config/seed-projects.json");

#[derive(Debug, Deserialize)]
struct SeedManifest {
    projects: Vec<SeedProjectItem>,
}

#[derive(Debug, Deserialize)]
struct SeedProjectItem {
    repo_url: String,
    display_name: String,
    summary: String,
    architectures: Vec<ProjectArchitecture>,
    techniques: Vec<String>,
    features: Vec<String>,
    methods: Vec<String>,
    research_refs: Vec<CorpusPath>,
    primary_language: Option<String>,
    corpus_path: Option<CorpusPath>,
}

struct InMemoryProjectState {
    projects: BTreeMap<ProjectSlug, ProjectRecord>,
    repo_locks: BTreeMap<String, ProjectSlug>,
    runs: BTreeMap<ProjectSlug, Vec<AssessmentRunSummary>>,
    rate_limits: BTreeMap<String, u32>,
}

/// Deterministic in-memory [`ProjectStore`] implementing atomic repo locks, in-flight leases,
/// rate-limit buckets, and run history for tests and local development.
pub struct InMemoryProjectStore {
    state: RwLock<InMemoryProjectState>,
}

impl Default for InMemoryProjectStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryProjectStore {
    /// Creates an empty in-memory project store.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RwLock::new(InMemoryProjectState {
                projects: BTreeMap::new(),
                repo_locks: BTreeMap::new(),
                runs: BTreeMap::new(),
                rate_limits: BTreeMap::new(),
            }),
        }
    }

    /// Populates the store with the curated seed projects from `config/seed-projects.json`.
    pub fn seed_from_builtin_manifest(&self, now: &Timestamp) -> Result<usize, CoreError> {
        let manifest: SeedManifest =
            serde_json::from_str(BUILTIN_SEED_PROJECTS_JSON).map_err(|err| {
                CoreError::Internal {
                    message: format!("invalid builtin seed-projects.json: {err}"),
                }
            })?;
        let mut inserted: usize = 0;
        for item in manifest.projects {
            let parsed = parse_repo_url(&item.repo_url)?;
            let corpus_path = item.corpus_path;
            let record = ProjectRecord {
                slug: parsed.slug.clone(),
                display_name: item.display_name,
                summary: Some(item.summary),
                forge: parsed.forge,
                canonical_repo_url: parsed.canonical_repo_url,
                clone_url: parsed.clone_url,
                default_branch: Some("main".to_owned()),
                last_assessed_commit: None,
                latest_seen_commit: None,
                corpus_path,
                source_hash: None,
                status: ProjectStatus::Ready,
                status_reason: None,
                assessment_lease_run_id: None,
                assessment_lease_expires_at: None,
                architectures: item.architectures,
                techniques: item.techniques,
                features: item.features,
                methods: item.methods,
                research_refs: item.research_refs,
                primary_language: item.primary_language,
                license: None,
                submitted_at: now.clone(),
                last_checked_at: Some(now.clone()),
                last_assessed_at: Some(now.clone()),
                updated_at: now.clone(),
                assessment_count: 1,
            };
            self.insert_direct(record);
            inserted = inserted.saturating_add(1);
        }
        assert!(inserted > 0);
        Ok(inserted)
    }

    /// Directly inserts or replaces one [`ProjectRecord`] and its canonical URL lock.
    pub fn insert_direct(&self, record: ProjectRecord) {
        if let Ok(mut guard) = self.state.write() {
            guard.repo_locks.insert(
                record.canonical_repo_url.as_str().to_ascii_lowercase(),
                record.slug.clone(),
            );
            guard.projects.insert(record.slug.clone(), record);
        }
    }
}

#[async_trait]
impl ProjectStore for InMemoryProjectStore {
    async fn get_project(&self, slug: &ProjectSlug) -> Result<Option<ProjectRecord>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        Ok(guard.projects.get(slug).cloned())
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRecord>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let mut items: Vec<ProjectRecord> = guard.projects.values().cloned().collect();
        items.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.slug.cmp(&b.slug))
        });
        items.truncate(limit);
        Ok(items)
    }

    async fn list_projects_by_status(
        &self,
        status: ProjectStatus,
        limit: usize,
    ) -> Result<Vec<ProjectRecord>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let mut items: Vec<ProjectRecord> = guard
            .projects
            .values()
            .filter(|rec| rec.status == status)
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            a.last_checked_at
                .cmp(&b.last_checked_at)
                .then_with(|| a.slug.cmp(&b.slug))
        });
        items.truncate(limit);
        Ok(items)
    }

    async fn create_project_if_absent(
        &self,
        record: &ProjectRecord,
    ) -> Result<CreateProjectOutcome, CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let url_key = record.canonical_repo_url.as_str().to_ascii_lowercase();
        if let Some(existing) = guard.repo_locks.get(&url_key) {
            return Ok(CreateProjectOutcome::AlreadyExists(existing.clone()));
        }
        if guard.projects.contains_key(&record.slug) {
            return Ok(CreateProjectOutcome::AlreadyExists(record.slug.clone()));
        }
        guard.repo_locks.insert(url_key, record.slug.clone());
        guard.projects.insert(record.slug.clone(), record.clone());
        Ok(CreateProjectOutcome::Created(Box::new(record.clone())))
    }

    async fn try_acquire_assessment_lease(
        &self,
        slug: &ProjectSlug,
        run_id: &str,
        lease_expires_at: &Timestamp,
        commit_sha: &GitCommitSha,
        default_branch: &str,
        now: &Timestamp,
    ) -> Result<LeaseOutcome, CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let Some(rec) = guard.projects.get_mut(slug) else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        if rec
            .assessment_lease_expires_at
            .as_ref()
            .is_some_and(|exp| exp > now)
            && rec.assessment_lease_run_id.as_deref() != Some(run_id)
        {
            return Ok(LeaseOutcome::AlreadyLeased);
        }
        rec.status = ProjectStatus::Assessing;
        rec.status_reason = None;
        rec.assessment_lease_run_id = Some(run_id.to_owned());
        rec.assessment_lease_expires_at = Some(lease_expires_at.clone());
        rec.latest_seen_commit = Some(commit_sha.clone());
        rec.default_branch = Some(default_branch.to_owned());
        rec.last_checked_at = Some(now.clone());
        rec.updated_at = now.clone();
        Ok(LeaseOutcome::Acquired)
    }

    async fn update_project_status(
        &self,
        slug: &ProjectSlug,
        status: ProjectStatus,
        reason: Option<&str>,
        last_checked_at: &Timestamp,
        clear_lease: bool,
    ) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let Some(rec) = guard.projects.get_mut(slug) else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        rec.status = status;
        rec.status_reason = reason.map(str::to_owned);
        rec.last_checked_at = Some(last_checked_at.clone());
        rec.updated_at = last_checked_at.clone();
        if clear_lease {
            rec.assessment_lease_run_id = None;
            rec.assessment_lease_expires_at = None;
        }
        Ok(())
    }

    async fn complete_project_assessment(
        &self,
        slug: &ProjectSlug,
        update: &CompletedAssessmentUpdate,
    ) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let Some(rec) = guard.projects.get_mut(slug) else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        rec.display_name.clone_from(&update.output.display_name);
        rec.summary = Some(update.output.summary.clone());
        rec.architectures.clone_from(&update.output.architectures);
        rec.techniques.clone_from(&update.output.techniques);
        rec.features.clone_from(&update.output.features);
        rec.methods.clone_from(&update.output.methods);
        rec.research_refs.clone_from(&update.output.research_refs);
        rec.primary_language
            .clone_from(&update.output.primary_language);
        rec.license.clone_from(&update.output.license);
        rec.last_assessed_commit = Some(update.commit_sha.clone());
        rec.latest_seen_commit = Some(update.commit_sha.clone());
        rec.corpus_path = Some(update.corpus_path.clone());
        rec.source_hash = Some(update.source_hash.clone());
        rec.status = ProjectStatus::Ready;
        rec.status_reason = None;
        rec.assessment_lease_run_id = None;
        rec.assessment_lease_expires_at = None;
        rec.last_assessed_at = Some(update.completed_at.clone());
        rec.updated_at = update.completed_at.clone();
        rec.assessment_count = rec.assessment_count.saturating_add(1);
        Ok(())
    }

    async fn record_assessment_run(&self, run: &AssessmentRunSummary) -> Result<(), CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let entries = guard.runs.entry(run.slug.clone()).or_default();
        entries.push(run.clone());
        Ok(())
    }

    async fn list_recent_runs(
        &self,
        slug: &ProjectSlug,
        limit: usize,
    ) -> Result<Vec<AssessmentRunSummary>, CoreError> {
        let guard = self.state.read().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let mut runs = guard.runs.get(slug).cloned().unwrap_or_default();
        runs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        runs.truncate(limit);
        Ok(runs)
    }

    async fn increment_rate_limit(
        &self,
        bucket_key: &str,
        _ttl_epoch_seconds: u64,
    ) -> Result<u32, CoreError> {
        let mut guard = self.state.write().map_err(|_| CoreError::Internal {
            message: "project store lock poisoned".to_owned(),
        })?;
        let entry = guard.rate_limits.entry(bucket_key.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
        Ok(*entry)
    }
}

/// Recording in-memory [`ProjectQueue`] for unit tests and local dev.
pub struct InMemoryProjectQueue {
    verify_messages: RwLock<Vec<(ProjectVerifyMessage, u32)>>,
    assess_messages: RwLock<Vec<ProjectAssessMessage>>,
}

impl Default for InMemoryProjectQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryProjectQueue {
    /// Creates an empty recording queue.
    #[must_use]
    pub fn new() -> Self {
        Self {
            verify_messages: RwLock::new(Vec::new()),
            assess_messages: RwLock::new(Vec::new()),
        }
    }

    /// Returns all recorded Stage-1 verification messages paired with their delay seconds.
    #[must_use]
    pub fn verify_messages(&self) -> Vec<(ProjectVerifyMessage, u32)> {
        match self.verify_messages.read() {
            Ok(guard) => guard.clone(),
            Err(_) => Vec::new(),
        }
    }

    /// Returns all recorded Stage-2 FIFO assessment messages.
    #[must_use]
    pub fn assess_messages(&self) -> Vec<ProjectAssessMessage> {
        match self.assess_messages.read() {
            Ok(guard) => guard.clone(),
            Err(_) => Vec::new(),
        }
    }
}

#[async_trait]
impl ProjectQueue for InMemoryProjectQueue {
    async fn enqueue_verify(
        &self,
        msg: &ProjectVerifyMessage,
        delay_seconds: u32,
    ) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.verify_messages.write() {
            guard.push((msg.clone(), delay_seconds));
        }
        Ok(())
    }

    async fn enqueue_assess(&self, msg: &ProjectAssessMessage) -> Result<(), CoreError> {
        if let Ok(mut guard) = self.assess_messages.write() {
            guard.push(msg.clone());
        }
        Ok(())
    }
}

/// Deterministic [`RepoInspector`] fake for Stage-1 verifier tests.
pub struct FakeRepoInspector {
    responses: RwLock<BTreeMap<String, RepoInspectResult>>,
}

impl Default for FakeRepoInspector {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeRepoInspector {
    /// Creates an empty fake inspector.
    #[must_use]
    pub fn new() -> Self {
        Self {
            responses: RwLock::new(BTreeMap::new()),
        }
    }

    /// Registers a canned inspection outcome for one `clone_url`.
    pub fn set_response(&self, clone_url: impl Into<String>, outcome: RepoInspectResult) {
        if let Ok(mut guard) = self.responses.write() {
            guard.insert(clone_url.into(), outcome);
        }
    }
}

#[async_trait]
impl RepoInspector for FakeRepoInspector {
    async fn inspect_remote(
        &self,
        clone_url: &AbsoluteUrl,
        _forge: ProjectForge,
    ) -> Result<RepoInspectResult, CoreError> {
        let guard = self.responses.read().map_err(|_| CoreError::Internal {
            message: "fake repo inspector lock poisoned".to_owned(),
        })?;
        Ok(guard
            .get(clone_url.as_str())
            .cloned()
            .unwrap_or_else(|| RepoInspectResult::Rejected {
                reason: "repository not found".to_owned(),
            }))
    }
}
