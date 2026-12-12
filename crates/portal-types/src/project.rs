//! Canonical leaf value types and wire DTOs for the Inkling Projects Explorer,
//! curated technique taxonomy, Home ecosystem matrix, and two-stage assessment pipeline.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{ErrorCode, TypeError};
use crate::limits::{
    GIT_COMMIT_SHA_HEX_LEN, INFERENCE_PLATFORM_BYTES_MAX, INFERENCE_ROUTED_CHUNKS_MAX,
    PROJECT_SLUG_BYTES_MAX, PROJECT_SLUG_BYTES_MIN,
};
use crate::path::{AbsoluteUrl, ContentHash, CorpusPath};
use crate::timestamp::Timestamp;

/// Allowlisted Git hosting forge supported for project submission and assessment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectForge {
    /// `GitHub` (`github.com`).
    Github,
    /// `GitLab` (`gitlab.com`).
    Gitlab,
    /// Bitbucket (`bitbucket.org`).
    Bitbucket,
    /// Tangled (`tangled.org` / `tangled.sh`).
    Tangled,
}

impl ProjectForge {
    /// Returns the canonical lowercase wire identifier for this forge.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Gitlab => "gitlab",
            Self::Bitbucket => "bitbucket",
            Self::Tangled => "tangled",
        }
    }

    /// Parses a canonical forge string.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::Github),
            "gitlab" => Some(Self::Gitlab),
            "bitbucket" => Some(Self::Bitbucket),
            "tangled" => Some(Self::Tangled),
            _ => None,
        }
    }
}

/// Deterministic URL-safe project slug (`^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct ProjectSlug(String);

impl ProjectSlug {
    /// Validates and constructs a [`ProjectSlug`].
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let value = raw.into();
        let bytes = value.as_bytes();
        if bytes.len() < PROJECT_SLUG_BYTES_MIN || bytes.len() > PROJECT_SLUG_BYTES_MAX {
            return Err(TypeError::InvalidProjectSlug {
                reason: "slug length must be between 3 and 128 ASCII characters",
            });
        }
        let first = bytes[0];
        let last = bytes[bytes.len().saturating_sub(1)];
        if !is_slug_alnum(first) || !is_slug_alnum(last) {
            return Err(TypeError::InvalidProjectSlug {
                reason: "slug must start and end with lowercase ASCII alphanumeric",
            });
        }
        if !bytes.iter().all(|&b| is_slug_alnum(b) || b == b'-') {
            return Err(TypeError::InvalidProjectSlug {
                reason: "slug may contain only lowercase ASCII letters, digits, and hyphens",
            });
        }
        assert!(value.len() >= PROJECT_SLUG_BYTES_MIN);
        assert!(value.len() <= PROJECT_SLUG_BYTES_MAX);
        Ok(Self(value))
    }

    /// Returns the validated slug string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the canonical corpus path `notes/projects/<slug>.md` for this project.
    pub fn default_corpus_path(&self) -> Result<CorpusPath, TypeError> {
        let path = CorpusPath::parse(format!("notes/projects/{}.md", self.0))?;
        assert!(path.as_str().starts_with("notes/projects/"));
        assert!(path.as_str().as_bytes().ends_with(b".md"));
        Ok(path)
    }
}

impl fmt::Display for ProjectSlug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ProjectSlug {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

const fn is_slug_alnum(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}

/// Validated 40-character lowercase hexadecimal Git commit SHA-1.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct GitCommitSha(String);

impl GitCommitSha {
    /// Validates and constructs a [`GitCommitSha`].
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let value = raw.into();
        let bytes = value.as_bytes();
        if bytes.len() != GIT_COMMIT_SHA_HEX_LEN {
            return Err(TypeError::InvalidCommitSha {
                reason: "commit sha must be exactly 40 lowercase hex characters",
            });
        }
        if !bytes
            .iter()
            .all(|&b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(TypeError::InvalidCommitSha {
                reason: "commit sha must contain only lowercase hex digits",
            });
        }
        assert_eq!(value.len(), GIT_COMMIT_SHA_HEX_LEN);
        assert!(value.is_ascii());
        Ok(Self(value))
    }

    /// Returns the 40-character lowercase hex slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GitCommitSha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for GitCommitSha {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Lifecycle state of a tracked project across submission, verification, and assessment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    /// Accepted by API and queued for Stage-1 verification.
    Queued,
    /// Stage-1 non-LLM verifier is probing URL reachability and repo hygiene.
    Verifying,
    /// Stage-2 `nanus` Lambda microVM is cloning and assessing the repository.
    Assessing,
    /// Assessed and published to S3 `corpus/notes/projects/<slug>.md`.
    Ready,
    /// Rejected by Stage-1 verifier (private, unreachable, empty, oversized, or SSRF).
    Rejected,
    /// Stage-2 assessment failed transiently or produced invalid OKF output.
    Failed,
}

impl ProjectStatus {
    /// Returns the canonical lowercase wire status string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Verifying => "verifying",
            Self::Assessing => "assessing",
            Self::Ready => "ready",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
        }
    }

    /// Parses a canonical status string.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "queued" => Some(Self::Queued),
            "verifying" => Some(Self::Verifying),
            "assessing" => Some(Self::Assessing),
            "ready" => Some(Self::Ready),
            "rejected" => Some(Self::Rejected),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Canonical compute platform or hardware architecture label for a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectArchitecture {
    /// NVIDIA CUDA GPU kernels or runtime.
    Cuda,
    /// Apple Metal shaders / Apple Silicon GPU.
    Metal,
    /// Host CPU execution (`x86_64` / arm64).
    Cpu,
    /// Cross-vendor Vulkan compute shaders.
    Vulkan,
    /// Browser / portable `WebGPU` compute.
    Webgpu,
    /// AMD `ROCm` GPU kernels.
    Rocm,
    /// Google TPU / XLA runtime.
    Tpu,
    /// Apple MLX array framework.
    Mlx,
    /// Other or accelerator-agnostic backend.
    Other,
}

impl ProjectArchitecture {
    /// Complete ordered list of canonical architecture variants.
    pub const ALL: [Self; 9] = [
        Self::Cuda,
        Self::Metal,
        Self::Cpu,
        Self::Vulkan,
        Self::Webgpu,
        Self::Rocm,
        Self::Tpu,
        Self::Mlx,
        Self::Other,
    ];

    /// Returns the canonical lowercase wire string for this architecture.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cuda => "cuda",
            Self::Metal => "metal",
            Self::Cpu => "cpu",
            Self::Vulkan => "vulkan",
            Self::Webgpu => "webgpu",
            Self::Rocm => "rocm",
            Self::Tpu => "tpu",
            Self::Mlx => "mlx",
            Self::Other => "other",
        }
    }

    /// Parses a case-insensitive architecture label or common synonym.
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cuda" | "nvidia" => Some(Self::Cuda),
            "metal" | "apple-silicon" | "apple_silicon" => Some(Self::Metal),
            "cpu" => Some(Self::Cpu),
            "vulkan" => Some(Self::Vulkan),
            "webgpu" | "wgpu" => Some(Self::Webgpu),
            "rocm" | "hip" => Some(Self::Rocm),
            "tpu" => Some(Self::Tpu),
            "mlx" => Some(Self::Mlx),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Axis category for rows in the Home-page Inkling Ecosystem Matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatrixDimensionKind {
    /// Algorithmic or kernel optimization technique.
    Technique,
    /// System or deployment feature.
    Feature,
    /// Architectural or engineering method.
    Method,
    /// Referenced OKF document in the Inkling research corpus.
    Research,
}

impl MatrixDimensionKind {
    /// Returns the canonical lowercase prefix used in `MatrixDimension.id`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Technique => "technique",
            Self::Feature => "feature",
            Self::Method => "method",
            Self::Research => "research",
        }
    }
}

/// Subset of dimension kinds owned by the curated taxonomy manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaxonomyKind {
    /// Algorithmic or kernel technique.
    Technique,
    /// System or deployment feature.
    Feature,
    /// Engineering or architecture method.
    Method,
}

impl TaxonomyKind {
    /// Converts this taxonomy kind into the corresponding [`MatrixDimensionKind`].
    #[must_use]
    pub const fn into_matrix_kind(self) -> MatrixDimensionKind {
        match self {
            Self::Technique => MatrixDimensionKind::Technique,
            Self::Feature => MatrixDimensionKind::Feature,
            Self::Method => MatrixDimensionKind::Method,
        }
    }
}

/// Event source that initiated a project verification or assessment run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentTrigger {
    /// Public submission via `POST /api/v1/projects`.
    Submission,
    /// Scheduled daily change sweep via `project-watcher-lambda`.
    DailyRefresh,
    /// Operator-initiated manual refresh or seed run.
    Manual,
}

/// Relevance rating emitted by `nanus` during Stage-2 assessment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InklingRelevance {
    /// Directly implements or optimizes Inkling 2 Mini inference/kernels.
    High,
    /// Integrates or supports Inkling 2 Mini alongside other models.
    Medium,
    /// Tangential or minimal Inkling 2 Mini relation.
    Low,
}

/// One curated vocabulary entry normalizing a technique, feature, or method and optionally
/// linking back to its canonical OKF note in the research corpus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxonomyTerm {
    /// Canonical lowercase kebab-case identifier (e.g. `"sparse-kv-paging"`).
    pub id: String,
    /// Dimension kind (`technique`, `feature`, or `method`).
    pub kind: TaxonomyKind,
    /// Human-readable display label shown in matrix rows and project tags.
    pub label: String,
    /// Lowercase aliases normalized into this canonical `id`.
    pub aliases: Vec<String>,
    /// Optional canonical corpus note describing this technique/feature/method.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_path: Option<CorpusPath>,
    /// Optional short technical description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Versioned curated taxonomy manifest (`config/project-taxonomy.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTaxonomy {
    /// Schema version (must equal `1`).
    pub schema_version: u32,
    /// Curated vocabulary terms.
    pub terms: Vec<TaxonomyTerm>,
    /// Last updated RFC 3339 UTC timestamp.
    pub updated_at: Timestamp,
}

/// Canonical `DynamoDB` index record representing one tracked Inkling 2 Mini project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRecord {
    /// Deterministic URL-safe slug (`PROJECT#<slug>`).
    pub slug: ProjectSlug,
    /// Display name (initialized from `<owner>/<repo>`, refined by `nanus`).
    pub display_name: String,
    /// Optional concise technical summary generated by `nanus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Source Git forge.
    pub forge: ProjectForge,
    /// Canonical HTTPS repository URL without `.git` or trailing slash.
    pub canonical_repo_url: AbsoluteUrl,
    /// Canonical HTTPS Git Smart HTTP clone URL.
    pub clone_url: AbsoluteUrl,
    /// Default branch discovered by Stage-1 verifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// Last commit SHA assessed into S3 `corpus/notes/projects/<slug>.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assessed_commit: Option<GitCommitSha>,
    /// Latest commit SHA observed by Stage-1 verifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_seen_commit: Option<GitCommitSha>,
    /// Corpus path of the generated OKF v0.2 project page (`notes/projects/<slug>.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_path: Option<CorpusPath>,
    /// BLAKE3 digest of the generated OKF v0.2 project Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_hash: Option<ContentHash>,
    /// Current pipeline lifecycle status.
    pub status: ProjectStatus,
    /// Optional diagnostic reason for rejection or failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    /// Active Stage-1/Stage-2 deduplication lease run ID (prevents duplicate microVMs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assessment_lease_run_id: Option<String>,
    /// Expiration timestamp of the active deduplication lease.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assessment_lease_expires_at: Option<Timestamp>,
    /// Hardware platforms / compute architectures supported by this project.
    pub architectures: Vec<ProjectArchitecture>,
    /// Normalized curated technique IDs.
    pub techniques: Vec<String>,
    /// Normalized curated feature IDs.
    pub features: Vec<String>,
    /// Normalized curated method IDs.
    pub methods: Vec<String>,
    /// Verified `CorpusPath` references to research notes in the Inkling corpus.
    pub research_refs: Vec<CorpusPath>,
    /// Optional primary implementation language(s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_language: Option<String>,
    /// Optional SPDX license identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Timestamp when the project was first submitted or seeded.
    pub submitted_at: Timestamp,
    /// Last timestamp Stage-1 checked upstream refs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<Timestamp>,
    /// Last timestamp Stage-2 completed an OKF assessment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assessed_at: Option<Timestamp>,
    /// Last timestamp any metadata field was modified.
    pub updated_at: Timestamp,
    /// Total completed Stage-2 assessments.
    pub assessment_count: u32,
}

/// Compact project projection returned in directory listings and dashboard matrix payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSummary {
    /// Deterministic project slug.
    pub slug: ProjectSlug,
    /// Display name.
    pub display_name: String,
    /// Optional short summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Source forge.
    pub forge: ProjectForge,
    /// Canonical HTTPS repository URL.
    pub canonical_repo_url: AbsoluteUrl,
    /// Optional OKF v0.2 corpus path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_path: Option<CorpusPath>,
    /// Lifecycle status.
    pub status: ProjectStatus,
    /// Supported architectures.
    pub architectures: Vec<ProjectArchitecture>,
    /// Normalized technique IDs.
    pub techniques: Vec<String>,
    /// Normalized feature IDs.
    pub features: Vec<String>,
    /// Normalized method IDs.
    pub methods: Vec<String>,
    /// Referenced corpus notes.
    pub research_refs: Vec<CorpusPath>,
    /// Optional primary language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_language: Option<String>,
    /// Optional last assessed commit SHA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assessed_commit: Option<GitCommitSha>,
    /// Optional last assessed timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assessed_at: Option<Timestamp>,
    /// Last updated timestamp.
    pub updated_at: Timestamp,
}

impl From<&ProjectRecord> for ProjectSummary {
    fn from(record: &ProjectRecord) -> Self {
        Self {
            slug: record.slug.clone(),
            display_name: record.display_name.clone(),
            summary: record.summary.clone(),
            forge: record.forge,
            canonical_repo_url: record.canonical_repo_url.clone(),
            corpus_path: record.corpus_path.clone(),
            status: record.status,
            architectures: record.architectures.clone(),
            techniques: record.techniques.clone(),
            features: record.features.clone(),
            methods: record.methods.clone(),
            research_refs: record.research_refs.clone(),
            primary_language: record.primary_language.clone(),
            last_assessed_commit: record.last_assessed_commit.clone(),
            last_assessed_at: record.last_assessed_at.clone(),
            updated_at: record.updated_at.clone(),
        }
    }
}

/// Cartridge loading strategy inside `inky-lambda-gpu-prod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceCartridgeMode {
    /// Tiered Router v2 (`IRX1`) Macro-RAG chunk pool.
    Pool,
    /// Single monolithic `.ikv` cartridge loaded in VRAM.
    Monolithic,
    /// Base model weights only with no mounted `.ikv` cartridge.
    None,
}

/// Optional aggregate Inkling 2 Mini GPU telemetry persisted on `AssessmentRunSummary`.
///
/// Uses exact integer units so `AssessmentRunSummary` and `ProjectDetailResponse` preserve `Eq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentInferenceTelemetry {
    /// Cartridge loading mode active during the run.
    pub cartridge_mode: InferenceCartridgeMode,
    /// Routed `.ikv` chunk identifiers pinned during the run (bounded at 8).
    pub routed_chunks: Vec<String>,
    /// Total inference turns executed during the assessment run (`>= 1`).
    pub total_turns: u32,
    /// Mean time-to-first-token across turns in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_ttft_ms: Option<u64>,
    /// Mean decode throughput in hundredths of tokens per second (`8440` == `84.40 tok/s`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_decode_tok_s_x100: Option<u32>,
    /// Peak active KV + index VRAM footprint in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_active_vram_mib: Option<u32>,
    /// Cumulative active GPU inference wall-clock time across turns in milliseconds
    /// (excludes cold-wake `429` backoff and repository cloning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_duration_ms: Option<u64>,
    /// Mounted corpus cartridge prefix context length in tokens (`usage.prefix_tokens`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_prefix_tokens: Option<u64>,
    /// Peak per-turn conversation suffix prompt length in tokens (`usage.prompt_tokens`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_prompt_tokens: Option<u64>,
    /// Total completion tokens generated across all turns (`usage.completion_tokens`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_completion_tokens: Option<u64>,
    /// Approximate end-to-end assessment cost in micro-USD (`1 USD = 1_000_000`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_cost_micro_usd: Option<u64>,
    /// Human-readable inference platform and AWS LMI instance descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_platform: Option<String>,
}

impl AssessmentInferenceTelemetry {
    /// Validates `AssessmentInferenceTelemetry` invariants matching `canonical-types.schema.json`
    /// and Valibot `AssessmentInferenceTelemetrySchema`.
    ///
    /// # Errors
    /// Returns [`TypeError::InvalidBounds`] when `total_turns == 0`, `routed_chunks` exceeds
    /// [`INFERENCE_ROUTED_CHUNKS_MAX`], or any chunk identifier is empty/whitespace.
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.total_turns < 1 {
            return Err(TypeError::InvalidBounds {
                reason: "inference_telemetry.total_turns must be >= 1",
            });
        }
        if self.routed_chunks.len() > INFERENCE_ROUTED_CHUNKS_MAX {
            return Err(TypeError::InvalidBounds {
                reason: "inference_telemetry.routed_chunks exceeds INFERENCE_ROUTED_CHUNKS_MAX",
            });
        }
        if self
            .routed_chunks
            .iter()
            .any(|chunk| chunk.trim().is_empty())
        {
            return Err(TypeError::InvalidBounds {
                reason: "inference_telemetry.routed_chunks must contain only non-empty strings",
            });
        }
        if let Some(ref platform) = self.inference_platform
            && (platform.trim().is_empty() || platform.len() > INFERENCE_PLATFORM_BYTES_MAX)
        {
            return Err(TypeError::InvalidBounds {
                reason: "inference_telemetry.inference_platform must be non-empty and <= 256 bytes",
            });
        }
        assert!(self.total_turns >= 1);
        assert!(self.routed_chunks.len() <= INFERENCE_ROUTED_CHUNKS_MAX);
        Ok(())
    }
}

/// Audit summary of one Stage-1 verification or Stage-2 `nanus` assessment execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentRunSummary {
    /// Unique run identifier.
    pub run_id: String,
    /// Target project slug.
    pub slug: ProjectSlug,
    /// Trigger source.
    pub trigger: AssessmentTrigger,
    /// Terminal or current status of this run.
    pub status: ProjectStatus,
    /// Optional commit SHA verified/assessed during this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_sha: Option<GitCommitSha>,
    /// Optional execution duration in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Optional canonical error code if failed or rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    /// Optional safe diagnostic message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Run start timestamp.
    pub started_at: Timestamp,
    /// Optional run completion timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Timestamp>,
    /// Optional aggregate GPU inference telemetry recorded when Stage 2 ran on `inky-lambda-gpu-prod`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_telemetry: Option<AssessmentInferenceTelemetry>,
}

/// Public request payload for `POST /api/v1/projects`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitProjectRequest {
    /// User-supplied repository URL (GitHub, GitLab, Bitbucket, or Tangled).
    pub repo_url: String,
}

/// Accepted response payload for `POST /api/v1/projects`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitProjectResponse {
    /// Registered project record.
    pub project: ProjectRecord,
    /// Whether this repository was already registered prior to this call.
    pub already_existed: bool,
}

/// Count of projects tagged with one compute platform or hardware architecture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureCount {
    /// Architecture label.
    pub architecture: ProjectArchitecture,
    /// Number of projects supporting this architecture.
    pub count: u32,
}

/// Response payload for `GET /api/v1/projects`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectListResponse {
    /// Filtered list of projects ordered by `updated_at` descending.
    pub projects: Vec<ProjectSummary>,
    /// Total matching projects.
    pub total_count: u32,
    /// Per-architecture project counts across all tracked projects.
    pub architectures: Vec<ArchitectureCount>,
    /// Timestamp when this response was generated.
    pub generated_at: Timestamp,
}

/// Response payload for `GET /api/v1/projects/{slug}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDetailResponse {
    /// Full `DynamoDB` project record.
    pub project: ProjectRecord,
    /// Up to `PROJECT_RECENT_RUNS_MAX` recent assessment run audit records.
    pub recent_runs: Vec<AssessmentRunSummary>,
}

/// One technique, feature, method, or corpus research axis entry in the Home ecosystem matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatrixDimension {
    /// Stable dimension identifier (`<kind>:<normalized_key>`).
    pub id: String,
    /// Axis category (`technique`, `feature`, `method`, or `research`).
    pub kind: MatrixDimensionKind,
    /// Display label.
    pub label: String,
    /// Optional corpus path linking directly back to the technique or research note in `/doc/...`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_path: Option<CorpusPath>,
    /// Number of visible projects matching this dimension.
    pub project_count: u32,
}

/// Sparse matrix coordinate recording that a project uses or cites a given dimension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatrixCell {
    /// Project slug column/row key.
    pub project_slug: ProjectSlug,
    /// Dimension identifier.
    pub dimension_id: String,
}

/// Response payload for `GET /api/v1/projects/matrix` powering the Home-page dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMatrixResponse {
    /// Ready projects matching any selected architecture filter.
    pub projects: Vec<ProjectSummary>,
    /// Per-architecture counts across all `ready` projects (for filter chips).
    pub architectures: Vec<ArchitectureCount>,
    /// Sorted techniques, features, methods, and corpus research dimensions.
    pub dimensions: Vec<MatrixDimension>,
    /// Sparse `(project_slug, dimension_id)` cells.
    pub cells: Vec<MatrixCell>,
    /// Active architecture filters applied to `projects`, `dimensions`, and `cells`.
    pub selected_architectures: Vec<ProjectArchitecture>,
    /// Timestamp when this matrix projection was generated.
    pub generated_at: Timestamp,
}

/// SQS message consumed by Stage-1 non-LLM `project-verifier-lambda`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectVerifyMessage {
    /// Correlation run ID.
    pub run_id: String,
    /// Target project slug.
    pub slug: ProjectSlug,
    /// Canonical HTTPS repository URL.
    pub canonical_repo_url: AbsoluteUrl,
    /// Canonical Git Smart HTTP clone URL.
    pub clone_url: AbsoluteUrl,
    /// Source Git forge.
    pub forge: ProjectForge,
    /// Event trigger source.
    pub trigger: AssessmentTrigger,
    /// Timestamp when the verification job was enqueued.
    pub enqueued_at: Timestamp,
}

/// SQS FIFO message emitted by Stage-1 verifier and consumed by Stage-2 `nanus` microVM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssessMessage {
    /// Lease-bound correlation run ID verified by Stage 2 on startup.
    pub run_id: String,
    /// Target project slug (also the SQS FIFO `MessageGroupId` outside GPU inference mode).
    pub slug: ProjectSlug,
    /// Canonical HTTPS repository URL.
    pub canonical_repo_url: AbsoluteUrl,
    /// Canonical Git Smart HTTP clone URL.
    pub clone_url: AbsoluteUrl,
    /// Source Git forge.
    pub forge: ProjectForge,
    /// Verified default branch name.
    pub default_branch: String,
    /// Verified 40-hex remote `HEAD` commit SHA (also part of SQS FIFO dedup ID).
    pub commit_sha: GitCommitSha,
    /// Event trigger source.
    pub trigger: AssessmentTrigger,
    /// Timestamp when Stage-1 enqueued this assessment job.
    pub enqueued_at: Timestamp,
}

/// Structured metadata sidecar emitted by `nanus` alongside the OKF v0.2 project Markdown page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentOutput {
    /// Concise project display name.
    pub display_name: String,
    /// One-to-two sentence technical summary.
    pub summary: String,
    /// Detected hardware platforms / architectures.
    pub architectures: Vec<ProjectArchitecture>,
    /// Extracted technique names (normalized against `ProjectTaxonomy`).
    pub techniques: Vec<String>,
    /// Extracted feature names (normalized against `ProjectTaxonomy`).
    pub features: Vec<String>,
    /// Extracted method names (normalized against `ProjectTaxonomy`).
    pub methods: Vec<String>,
    /// Verified `CorpusPath` references cited in the generated OKF v0.2 page.
    pub research_refs: Vec<CorpusPath>,
    /// Optional primary language(s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_language: Option<String>,
    /// Optional license identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Assessed relevance to the Inkling 2 Mini ecosystem.
    pub inkling_relevance: InklingRelevance,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_slug_accepts_valid_and_rejects_invalid() {
        let slug = ProjectSlug::parse("github-antstanley-inky-lambda").unwrap();
        assert_eq!(slug.as_str(), "github-antstanley-inky-lambda");
        assert_eq!(
            slug.default_corpus_path().unwrap().as_str(),
            "notes/projects/github-antstanley-inky-lambda.md"
        );

        assert!(ProjectSlug::parse("ab").is_err());
        assert!(ProjectSlug::parse("-leading").is_err());
        assert!(ProjectSlug::parse("trailing-").is_err());
        assert!(ProjectSlug::parse("UpperCase").is_err());
        assert!(ProjectSlug::parse("has.dot").is_err());
        assert!(ProjectSlug::parse("has/slash").is_err());
    }

    #[test]
    fn commit_sha_validates_exact_40_lowercase_hex() {
        let valid = "a".repeat(40);
        assert!(GitCommitSha::parse(valid).is_ok());
        assert!(GitCommitSha::parse("a".repeat(39)).is_err());
        assert!(GitCommitSha::parse("A".repeat(40)).is_err());
        assert!(GitCommitSha::parse("g".repeat(40)).is_err());
    }

    #[test]
    fn assessment_run_summary_round_trips_with_and_without_inference_telemetry() {
        let slug = ProjectSlug::parse("github-antstanley-inky-lambda").unwrap();
        let started_at = Timestamp::parse("2026-12-12T09:00:00Z").unwrap();
        let completed_at = Timestamp::parse("2026-12-12T09:04:12Z").unwrap();

        let with_telemetry = AssessmentRunSummary {
            run_id: "run-gpu-1".to_owned(),
            slug: slug.clone(),
            trigger: AssessmentTrigger::Submission,
            status: ProjectStatus::Ready,
            commit_sha: Some(GitCommitSha::parse("a".repeat(40)).unwrap()),
            duration_ms: Some(252_000),
            error_code: None,
            message: None,
            started_at: started_at.clone(),
            completed_at: Some(completed_at),
            inference_telemetry: Some(AssessmentInferenceTelemetry {
                cartridge_mode: InferenceCartridgeMode::Pool,
                routed_chunks: vec!["core_curated".to_owned(), "chunk_042".to_owned()],
                total_turns: 9,
                avg_ttft_ms: Some(192),
                avg_decode_tok_s_x100: Some(8_440),
                peak_active_vram_mib: Some(455),
                inference_duration_ms: Some(192_400),
                context_prefix_tokens: Some(457_754),
                peak_prompt_tokens: Some(24_927),
                total_completion_tokens: Some(5_038),
                estimated_cost_micro_usd: Some(145_500),
                inference_platform: Some(
                    "AWS Lambda Managed Instances · g6e.2xlarge (NVIDIA L40S 48 GiB, us-east-1)"
                        .to_owned(),
                ),
            }),
        };

        let json = serde_json::to_string(&with_telemetry).unwrap();
        assert!(json.contains("\"cartridge_mode\":\"pool\""));
        assert!(json.contains("\"avg_decode_tok_s_x100\":8440"));
        let decoded: AssessmentRunSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, with_telemetry);
        assert!(
            decoded
                .inference_telemetry
                .as_ref()
                .unwrap()
                .validate()
                .is_ok()
        );

        // Telemetry boundary checks: total_turns == 0, routed_chunks > 8, and blank chunk IDs fail.
        let mut bad_telemetry = with_telemetry.inference_telemetry.clone().unwrap();
        bad_telemetry.total_turns = 0;
        assert!(bad_telemetry.validate().is_err());

        bad_telemetry.total_turns = 1;
        bad_telemetry.routed_chunks = (0..INFERENCE_ROUTED_CHUNKS_MAX)
            .map(|i| format!("chunk_{i:03}"))
            .collect();
        assert!(bad_telemetry.validate().is_ok());
        bad_telemetry
            .routed_chunks
            .push("chunk_overflow".to_owned());
        assert!(bad_telemetry.validate().is_err());

        bad_telemetry.routed_chunks = vec!["   ".to_owned()];
        assert!(bad_telemetry.validate().is_err());

        // Platform length boundary: 256 bytes valid, 257 bytes or blank rejected.
        bad_telemetry.routed_chunks = vec!["core_curated".to_owned()];
        bad_telemetry.inference_platform = Some("a".repeat(INFERENCE_PLATFORM_BYTES_MAX));
        assert!(bad_telemetry.validate().is_ok());
        bad_telemetry.inference_platform = Some("a".repeat(INFERENCE_PLATFORM_BYTES_MAX + 1));
        assert!(bad_telemetry.validate().is_err());
        bad_telemetry.inference_platform = Some("   ".to_owned());
        assert!(bad_telemetry.validate().is_err());

        // Legacy DynamoDB items without inference_telemetry still deserialize cleanly.
        let legacy_json = serde_json::json!({
            "run_id": "run-legacy-1",
            "slug": slug.as_str(),
            "trigger": "daily_refresh",
            "status": "ready",
            "started_at": started_at.as_str(),
        });
        let legacy: AssessmentRunSummary = serde_json::from_value(legacy_json).unwrap();
        assert!(legacy.inference_telemetry.is_none());

        // Unknown fields on telemetry are rejected by deny_unknown_fields.
        let bad_json = serde_json::json!({
            "run_id": "run-bad-1",
            "slug": slug.as_str(),
            "trigger": "submission",
            "status": "ready",
            "started_at": started_at.as_str(),
            "inference_telemetry": {
                "cartridge_mode": "pool",
                "routed_chunks": [],
                "total_turns": 1,
                "unexpected": true
            }
        });
        assert!(serde_json::from_value::<AssessmentRunSummary>(bad_json).is_err());
    }
}
