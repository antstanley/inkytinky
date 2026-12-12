//! Declared named limit constants with explicit units and compile-time invariant checks.
//!
//! All concrete bounds follow `.specs/portal/specs/06-development.md`.

/// Canonical bundle namespace key for the Inkling OKF v0.2 corpus.
pub const DEFAULT_BUNDLE_KEY: &str = "inkling";

/// Canonical same-origin public manifest URL path.
pub const PUBLIC_MANIFEST_URL: &str = "/index/manifest.osnm";

/// Canonical API service identifier returned by `GET /api/v1/health`.
pub const API_SERVICE_NAME: &str = "inkling-portal-api";

/// Canonical `CorpusIndexScope` schema version.
pub const INDEX_SCOPE_SCHEMA_VERSION: u32 = 1;

/// Maximum UTF-8 byte length of a `BundleKey`.
pub const BUNDLE_KEY_BYTES_MAX: usize = 128;

/// Maximum UTF-8 byte length of a `CorpusPath`.
pub const CORPUS_PATH_BYTES_MAX: usize = 1_024;

/// Maximum UTF-8 byte length of an `S3ObjectKey` (`index-state/` + `CorpusPath`).
pub const S3_OBJECT_KEY_BYTES_MAX: usize = 1_040;

/// Minimum UTF-8 byte length of an `S3ObjectKey` (e.g. `index/a`).
pub const S3_OBJECT_KEY_BYTES_MIN: usize = 7;

/// Exact ASCII character length of a lowercase hex `VersionHint`.
pub const VERSION_HINT_HEX_LEN: usize = 16;

/// Exact ASCII character length of a BLAKE3 `ContentHash` (`blake3:` + 64 lowercase hex).
pub const CONTENT_HASH_BYTES_LEN: usize = 71;

/// Hard cap on `POST /api/v1/documents/presign` HTTP request body size (16 KiB).
pub const API_REQUEST_BODY_BYTES_MAX: usize = 16_384;

/// Minimum items in `BatchPresignRequest.items`.
pub const PRESIGN_BATCH_ITEMS_MIN: usize = 1;

/// Maximum items in `BatchPresignRequest.items`.
pub const PRESIGN_BATCH_ITEMS_MAX: usize = 20;

/// Maximum concurrent S3 `HeadObject` calls per batch presign request.
pub const PRESIGN_HEAD_CONCURRENCY_MAX: usize = 8;

/// Minimum configurable CloudFront signed URL lifetime in seconds.
pub const SIGNED_URL_TTL_SECONDS_MIN: u64 = 30;

/// Default CloudFront signed URL lifetime in seconds (5 minutes).
pub const SIGNED_URL_TTL_SECONDS_DEFAULT: u64 = 300;

/// Hard ceiling for CloudFront signed URL lifetime in seconds (15 minutes).
pub const SIGNED_URL_TTL_SECONDS_MAX: u64 = 900;

/// Maximum in-memory cache lifetime in seconds for Secrets Manager values in `api-lambda`.
pub const SECRETS_CACHE_TTL_SECONDS: u64 = 300;

/// Maximum in-memory cache lifetime in seconds for parsed `index/manifest.osnm` in `api-lambda`.
pub const INDEX_STATUS_CACHE_TTL_SECONDS: u64 = 10;

/// Maximum admitted `.md` document size in bytes (4 MiB; matches `okf-search` default).
pub const CORPUS_DOCUMENT_BYTES_MAX: u64 = 4_194_304;

/// Hard cap on `index-state/scope.json` (`CorpusIndexScope`) payload size in bytes (1 MiB).
pub const INDEX_SCOPE_BYTES_MAX: usize = 1_048_576;

/// Hard cap on admitted documents in one browser index generation.
pub const INDEX_SCOPE_DOCS_MAX: usize = 2_500;

/// Hard cap on explicit `exclude_paths` entries in `CorpusIndexScope`.
pub const INDEX_SCOPE_EXCLUDES_MAX: usize = 256;

/// Minimum byte length of an `include_prefixes` directory prefix entry (e.g. `a/`).
pub const INDEX_SCOPE_PREFIX_BYTES_MIN: usize = 2;

/// Maximum byte length of an `include_prefixes` directory prefix entry.
pub const INDEX_SCOPE_PREFIX_BYTES_MAX: usize = 256;

/// Minimum and maximum power-of-two shard bucket counts supported by `okf-search`.
pub const SHARD_COUNT_MIN: u32 = 1;

/// Maximum power-of-two shard bucket count supported by `okf-search`.
pub const SHARD_COUNT_MAX: u32 = 256;

/// Maximum messages per SQS FIFO Lambda Event Source Mapping invocation (AWS FIFO hard cap).
pub const SQS_FIFO_BATCH_SIZE_MAX: usize = 10;

/// SQS FIFO delivery attempts before redriving to the DLQ.
pub const SQS_MAX_RECEIVE_COUNT: u32 = 5;

/// SQS FIFO visibility timeout in seconds (`>= 5 * INDEXER_LAMBDA_TIMEOUT_SECONDS`).
pub const SQS_VISIBILITY_TIMEOUT_SECONDS: u64 = 300;

/// Hard Lambda execution timeout for `indexer-lambda` in seconds.
pub const INDEXER_LAMBDA_TIMEOUT_SECONDS: u64 = 60;

/// Provisioned ARM64 Lambda memory for `indexer-lambda` in MiB.
pub const INDEXER_LAMBDA_MEMORY_MIB: u32 = 1_024;

/// Minimum configurable incremental rebuild batch threshold in keys.
pub const FULL_REBUILD_BATCH_THRESHOLD_MIN: usize = 1;

/// Default coalesced in-scope key threshold above which `indexer-lambda` switches to full rebuild.
pub const FULL_REBUILD_BATCH_THRESHOLD_DEFAULT: usize = 200;

/// Hard upper bound on configurable incremental rebuild threshold in keys.
pub const FULL_REBUILD_BATCH_THRESHOLD_MAX: usize = 1_000;

/// Minimum configurable S3 fetch concurrency.
pub const S3_FETCH_CONCURRENCY_MIN: usize = 1;

/// Default parallel S3 `GetObject` fan-out during rebuild and hydration.
pub const S3_FETCH_CONCURRENCY_DEFAULT: usize = 32;

/// Hard ceiling on parallel S3 `GetObject` fan-out.
pub const S3_FETCH_CONCURRENCY_MAX: usize = 64;

/// Minimum configurable S3 upload concurrency.
pub const S3_UPLOAD_CONCURRENCY_MIN: usize = 1;

/// Default parallel S3 `PutObject` fan-out for changed `.osns` shards.
pub const S3_UPLOAD_CONCURRENCY_DEFAULT: usize = 16;

/// Hard ceiling on parallel S3 `PutObject` fan-out.
pub const S3_UPLOAD_CONCURRENCY_MAX: usize = 32;

/// Target uncompressed shard size passed to `okf-search` (2 MiB).
pub const SHARD_TARGET_RAW_BYTES: u64 = 2_097_152;

/// S3 Lifecycle expiration window in days for `retired=true` `.osns` shards.
pub const SHARD_RETIRED_EXPIRY_DAYS: u32 = 1;

/// Canonical `ProjectTaxonomy` schema version.
pub const PROJECT_TAXONOMY_SCHEMA_VERSION: u32 = 1;

/// Minimum ASCII byte length of a `ProjectSlug`.
pub const PROJECT_SLUG_BYTES_MIN: usize = 3;

/// Maximum ASCII byte length of a `ProjectSlug`.
pub const PROJECT_SLUG_BYTES_MAX: usize = 128;

/// Exact ASCII character length of a full lowercase hex git commit SHA-1.
pub const GIT_COMMIT_SHA_HEX_LEN: usize = 40;

/// Maximum UTF-8 byte length of a submitted repository URL.
pub const PROJECT_URL_BYTES_MAX: usize = 512;

/// Hard cap on `POST /api/v1/projects` JSON body size (4 KiB).
pub const PROJECT_SUBMIT_BODY_BYTES_MAX: usize = 4_096;

/// Default global hourly project submission rate bound.
pub const PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT: u32 = 60;

/// Hard ceiling on configurable global hourly project submissions.
pub const PROJECT_SUBMIT_GLOBAL_HOURLY_MAX: u32 = 300;

/// Default per-client hashed daily project submission rate bound.
pub const PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT: u32 = 10;

/// Hard ceiling on configurable per-client daily project submissions.
pub const PROJECT_SUBMIT_CLIENT_DAILY_MAX: u32 = 50;

/// Maximum projects returned in one `/api/v1/projects` or `/api/v1/projects/matrix` response.
pub const PROJECTS_LIST_MAX: usize = 500;

/// In-memory cache TTL in seconds in `api-lambda` for project listings and matrix projections.
pub const PROJECTS_CACHE_TTL_SECONDS: u64 = 15;

/// Maximum recent assessment runs returned by `GET /api/v1/projects/{slug}`.
pub const PROJECT_RECENT_RUNS_MAX: usize = 10;

/// Maximum techniques, features, or methods stored per `ProjectRecord`.
pub const PROJECT_DIMENSION_ITEMS_MAX: usize = 32;

/// Maximum verified corpus `CorpusPath` references stored per `ProjectRecord`.
pub const PROJECT_RESEARCH_REFS_MAX: usize = 64;

/// Maximum curated taxonomy terms admitted in `config/project-taxonomy.json`.
pub const PROJECT_TAXONOMY_TERMS_MAX: usize = 256;

/// Maximum repository size in bytes admitted by Stage-1 verifier (512 MiB).
pub const PROJECT_REPO_BYTES_MAX: u64 = 536_870_912;

/// Lambda timeout in seconds for Stage-1 non-LLM `project-verifier-lambda`.
pub const PROJECT_VERIFY_TIMEOUT_SECONDS: u64 = 30;

/// Provisioned arm64 RAM in MiB for `project-verifier-lambda`.
pub const PROJECT_VERIFY_MEMORY_MIB: u32 = 512;

/// Lambda timeout in seconds for Stage-2 `project-assessor-lambda` container microVM (15 min AWS on-demand cap).
pub const PROJECT_ASSESS_TIMEOUT_SECONDS: u64 = 900;

/// `DynamoDB` in-flight assessment deduplication lease duration in seconds (`> 1_080 s` SQS visibility and `> 900 s` Lambda timeout).
pub const PROJECT_ASSESS_LEASE_SECONDS: u64 = 1_800;

/// Provisioned arm64 RAM in MiB for `project-assessor-lambda` (account ceiling `3_008 MiB`).
pub const PROJECT_ASSESS_MEMORY_MIB: u32 = 3_008;

/// Ephemeral `/tmp` storage in MiB for shallow git clone and `nanus` workspace.
pub const PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB: u32 = 4_096;

/// SQS FIFO ESM `maxConcurrency` cap bounding concurrent Stage-2 LLM microVMs.
pub const PROJECT_ASSESS_MAX_CONCURRENCY: u32 = 3;

/// Effective maximum concurrent Stage-2 microVMs under GPU inference (1:1 with the single GPU env),
/// enforced via one constant SQS FIFO `MessageGroupId = "project-assess"` + `batchSize = 1`.
pub const PROJECT_ASSESS_MAX_CONCURRENCY_GPU: u32 = 1;

/// Maximum routed cartridge chunk identifiers stored in `AssessmentInferenceTelemetry.routed_chunks`.
pub const INFERENCE_ROUTED_CHUNKS_MAX: usize = 8;

/// Maximum UTF-8 byte length for `AssessmentInferenceTelemetry.inference_platform`.
pub const INFERENCE_PLATFORM_BYTES_MAX: usize = 256;

/// Maximum tracked projects enqueued per daily watcher sweep.
pub const PROJECT_WATCHER_SWEEP_MAX: usize = 500;

/// Maximum SQS message delay in seconds for staggering daily refresh sweeps (AWS SQS cap).
pub const PROJECT_WATCHER_DELAY_SECONDS_MAX: u32 = 900;

// Compile-time invariants guaranteeing every paired default stays within its declared bounds.
const _: () = {
    assert!(PRESIGN_BATCH_ITEMS_MIN >= 1);
    assert!(PRESIGN_BATCH_ITEMS_MIN <= PRESIGN_BATCH_ITEMS_MAX);
    assert!(PRESIGN_HEAD_CONCURRENCY_MAX >= 1);
    assert!(SIGNED_URL_TTL_SECONDS_MIN <= SIGNED_URL_TTL_SECONDS_DEFAULT);
    assert!(SIGNED_URL_TTL_SECONDS_DEFAULT <= SIGNED_URL_TTL_SECONDS_MAX);
    assert!(FULL_REBUILD_BATCH_THRESHOLD_MIN <= FULL_REBUILD_BATCH_THRESHOLD_DEFAULT);
    assert!(FULL_REBUILD_BATCH_THRESHOLD_DEFAULT <= FULL_REBUILD_BATCH_THRESHOLD_MAX);
    assert!(S3_FETCH_CONCURRENCY_MIN <= S3_FETCH_CONCURRENCY_DEFAULT);
    assert!(S3_FETCH_CONCURRENCY_DEFAULT <= S3_FETCH_CONCURRENCY_MAX);
    assert!(S3_UPLOAD_CONCURRENCY_MIN <= S3_UPLOAD_CONCURRENCY_DEFAULT);
    assert!(S3_UPLOAD_CONCURRENCY_DEFAULT <= S3_UPLOAD_CONCURRENCY_MAX);
    assert!(SQS_VISIBILITY_TIMEOUT_SECONDS >= INDEXER_LAMBDA_TIMEOUT_SECONDS * 5);
    assert!(CORPUS_PATH_BYTES_MAX < S3_OBJECT_KEY_BYTES_MAX);
    assert!(SHARD_COUNT_MIN <= SHARD_COUNT_MAX);
    assert!(SHARD_COUNT_MAX.is_power_of_two());
    assert!(INDEX_SCOPE_PREFIX_BYTES_MIN <= INDEX_SCOPE_PREFIX_BYTES_MAX);
    assert!(INDEX_SCOPE_DOCS_MAX >= 1);
    assert!(PROJECT_SLUG_BYTES_MIN <= PROJECT_SLUG_BYTES_MAX);
    assert!(PROJECT_SUBMIT_BODY_BYTES_MAX <= API_REQUEST_BODY_BYTES_MAX);
    assert!(PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT <= PROJECT_SUBMIT_GLOBAL_HOURLY_MAX);
    assert!(PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT <= PROJECT_SUBMIT_CLIENT_DAILY_MAX);
    assert!(PROJECT_ASSESS_LEASE_SECONDS > PROJECT_ASSESS_TIMEOUT_SECONDS);
    assert!(PROJECT_ASSESS_MAX_CONCURRENCY_GPU == 1);
    assert!(PROJECT_ASSESS_MAX_CONCURRENCY >= PROJECT_ASSESS_MAX_CONCURRENCY_GPU);
    assert!(PROJECT_WATCHER_DELAY_SECONDS_MAX <= 900);
};
