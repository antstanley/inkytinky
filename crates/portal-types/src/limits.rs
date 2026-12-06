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
};
