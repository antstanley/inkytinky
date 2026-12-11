//! Hexagonal driven port traits abstracting S3, Secrets Manager, CloudFront invalidation, and time.

use std::fmt;

use async_trait::async_trait;
use portal_types::{
    AbsoluteUrl, AssessmentOutput, AssessmentRunSummary, ContentHash, CorpusDocumentMeta,
    CorpusPath, GitCommitSha, IncludePrefix, ProjectAssessMessage, ProjectForge, ProjectRecord,
    ProjectSlug, ProjectStatus, ProjectVerifyMessage, S3ObjectKey, Timestamp,
};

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

/// Outcome of atomically creating a project record with canonical URL uniqueness protection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateProjectOutcome {
    /// New project and repo uniqueness lock created atomically.
    Created(Box<ProjectRecord>),
    /// Repository URL was already registered under an existing [`ProjectSlug`].
    AlreadyExists(ProjectSlug),
}

/// Outcome of attempting to acquire the Stage-1/Stage-2 in-flight assessment deduplication lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseOutcome {
    /// Lease acquired exclusively by this `run_id`; caller may dispatch to Stage 2.
    Acquired,
    /// Another active run holds an unexpired lease for this project.
    AlreadyLeased,
}

/// Payload persisted when Stage 2 finishes an OKF v0.2 assessment for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedAssessmentUpdate {
    /// Lease-bound run ID that completed the assessment.
    pub run_id: String,
    /// Assessed commit SHA.
    pub commit_sha: GitCommitSha,
    /// Published OKF v0.2 corpus path (`notes/projects/<slug>.md`).
    pub corpus_path: CorpusPath,
    /// BLAKE3 digest of the published Markdown bytes.
    pub source_hash: ContentHash,
    /// Normalized structured output from `nanus`.
    pub output: AssessmentOutput,
    /// Completion UTC timestamp.
    pub completed_at: Timestamp,
}

/// Driven persistence port abstracting the `DynamoDB` `ProjectsTable` single-table index.
#[async_trait]
pub trait ProjectStore: Send + Sync {
    /// Fetches a single [`ProjectRecord`] by slug (`PROJECT#<slug>` / `METADATA`).
    async fn get_project(&self, slug: &ProjectSlug) -> Result<Option<ProjectRecord>, CoreError>;

    /// Lists up to `limit` tracked projects ordered by `updated_at` descending (`GSI1`).
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRecord>, CoreError>;

    /// Lists up to `limit` tracked projects with a given status (`GSI2`), ordered by
    /// `last_checked_at` ascending (oldest checked first for daily refresh sweeps).
    async fn list_projects_by_status(
        &self,
        status: ProjectStatus,
        limit: usize,
    ) -> Result<Vec<ProjectRecord>, CoreError>;

    /// Atomically inserts `PROJECT#<slug>` and `REPO#<canonical_repo_url>` uniqueness lock.
    async fn create_project_if_absent(
        &self,
        record: &ProjectRecord,
    ) -> Result<CreateProjectOutcome, CoreError>;

    /// Conditionally acquires the in-flight assessment deduplication lease on `PROJECT#<slug>`
    /// and transitions `status` to `Assessing`.
    #[allow(clippy::too_many_arguments)]
    async fn try_acquire_assessment_lease(
        &self,
        slug: &ProjectSlug,
        run_id: &str,
        lease_expires_at: &Timestamp,
        commit_sha: &GitCommitSha,
        default_branch: &str,
        now: &Timestamp,
    ) -> Result<LeaseOutcome, CoreError>;

    /// Updates a project's status, optional reason, `last_checked_at`, and clears any active lease
    /// when moving to a terminal state (`Ready`, `Rejected`, or `Failed`).
    async fn update_project_status(
        &self,
        slug: &ProjectSlug,
        status: ProjectStatus,
        reason: Option<&str>,
        last_checked_at: &Timestamp,
        clear_lease: bool,
    ) -> Result<(), CoreError>;

    /// Commits a completed Stage-2 assessment into `PROJECT#<slug>` and releases the lease.
    async fn complete_project_assessment(
        &self,
        slug: &ProjectSlug,
        update: &CompletedAssessmentUpdate,
    ) -> Result<(), CoreError>;

    /// Persists an `ASSESSMENT#<slug>` / `RUN#<started_at>#<run_id>` audit record.
    async fn record_assessment_run(&self, run: &AssessmentRunSummary) -> Result<(), CoreError>;

    /// Queries up to `limit` most recent assessment run summaries for a project.
    async fn list_recent_runs(
        &self,
        slug: &ProjectSlug,
        limit: usize,
    ) -> Result<Vec<AssessmentRunSummary>, CoreError>;

    /// Atomically increments a TTL-backed submission rate-limit bucket and returns the new count.
    async fn increment_rate_limit(
        &self,
        bucket_key: &str,
        ttl_epoch_seconds: u64,
    ) -> Result<u32, CoreError>;
}

/// Driven queue port dispatching Stage-1 verification and Stage-2 FIFO assessment jobs.
#[async_trait]
pub trait ProjectQueue: Send + Sync {
    /// Enqueues a Stage-1 verification job onto `inkling-project-verify` with optional delay.
    async fn enqueue_verify(
        &self,
        msg: &ProjectVerifyMessage,
        delay_seconds: u32,
    ) -> Result<(), CoreError>;

    /// Enqueues a Stage-2 assessment job onto `inkling-project-assess.fifo` keyed by
    /// `MessageGroupId = msg.slug` and `MessageDeduplicationId = "<slug>-<commit_sha>"`.
    async fn enqueue_assess(&self, msg: &ProjectAssessMessage) -> Result<(), CoreError>;
}

/// Outcome of Stage-1 non-LLM Git Smart HTTP reachability and hygiene inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoInspectResult {
    /// Repository is publicly reachable via Git Smart HTTP and has a valid `HEAD` commit.
    Reachable {
        /// Discovered default branch (e.g. `"main"`).
        default_branch: String,
        /// Remote `HEAD` 40-hex commit SHA.
        head_commit: GitCommitSha,
        /// Optional reported repository byte size for hygiene capping.
        repo_bytes: Option<u64>,
    },
    /// Repository failed reachability, SSRF, empty-repo, or hygiene checks.
    Rejected {
        /// Safe human-readable rejection reason stored in `ProjectRecord.status_reason`.
        reason: String,
    },
}

/// Driven port inspecting remote Git repositories over Git Smart HTTP (no LLM).
#[async_trait]
pub trait RepoInspector: Send + Sync {
    /// Probes `<clone_url>/info/refs?service=git-upload-pack` with SSRF and redirect guards.
    async fn inspect_remote(
        &self,
        clone_url: &AbsoluteUrl,
        forge: ProjectForge,
    ) -> Result<RepoInspectResult, CoreError>;
}
