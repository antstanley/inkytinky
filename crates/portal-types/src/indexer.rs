//! Indexer scope manifest, S3 corpus change events, manual rebuild requests, and audit reports.

use serde::{Deserialize, Serialize};

use crate::error::TypeError;
use crate::limits::{INDEX_SCOPE_DOCS_MAX, INDEX_SCOPE_EXCLUDES_MAX, INDEX_SCOPE_SCHEMA_VERSION};
use crate::path::{BundleKey, CorpusPath, IncludePrefix, S3ObjectKey};
use crate::timestamp::Timestamp;

/// Versioned admission manifest (`index-state/scope.json`) governing Tier 3/4 browser indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpusIndexScope {
    /// Schema version literal (`1`).
    pub schema_version: u32,
    /// Canonical OKF bundle namespace key (`"inkling"`).
    pub bundle_key: BundleKey,
    /// Normalized directory prefixes whose `.md` children are automatically admitted.
    pub include_prefixes: Vec<IncludePrefix>,
    /// Explicit corpus paths admitted outside `include_prefixes`.
    pub include_paths: Vec<CorpusPath>,
    /// Explicit corpus paths excluded even if matched by `include_prefixes` or `include_paths`.
    pub exclude_paths: Vec<CorpusPath>,
    /// UTC timestamp when this scope manifest was generated.
    pub generated_at: Timestamp,
    /// Description of the selection strategy that produced this allowlist.
    pub selection_method: String,
}

impl CorpusIndexScope {
    /// Validates schema version, cardinality ceilings, and non-empty metadata fields.
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.schema_version != INDEX_SCOPE_SCHEMA_VERSION {
            return Err(TypeError::InvalidBounds {
                reason: "CorpusIndexScope.schema_version must equal 1",
            });
        }
        if self.include_paths.len() > INDEX_SCOPE_DOCS_MAX {
            return Err(TypeError::InvalidBounds {
                reason: "CorpusIndexScope.include_paths exceeds INDEX_SCOPE_DOCS_MAX (2500)",
            });
        }
        if self.exclude_paths.len() > INDEX_SCOPE_EXCLUDES_MAX {
            return Err(TypeError::InvalidBounds {
                reason: "CorpusIndexScope.exclude_paths exceeds INDEX_SCOPE_EXCLUDES_MAX (256)",
            });
        }
        if self.selection_method.trim().is_empty() {
            return Err(TypeError::InvalidNonEmptyString {
                reason: "CorpusIndexScope.selection_method must be non-empty",
            });
        }
        assert_eq!(self.schema_version, INDEX_SCOPE_SCHEMA_VERSION);
        assert!(self.include_paths.len() <= INDEX_SCOPE_DOCS_MAX);
        Ok(())
    }
}

/// Mutation kind observed on an S3 corpus Markdown object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorpusChangeKind {
    /// S3 `Object Created` event requiring re-parse and upsert.
    Upsert,
    /// S3 `Object Deleted` event requiring document removal.
    Remove,
}

/// Normalized S3 corpus mutation extracted from EventBridge → SQS FIFO by `indexer-lambda`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpusChangeEvent {
    /// Mutation kind (`upsert` or `remove`).
    pub kind: CorpusChangeKind,
    /// Canonical S3 key under `corpus/`.
    pub s3_key: S3ObjectKey,
    /// Normalized corpus-relative `.md` path.
    pub relative_path: CorpusPath,
    /// Optional S3 ETag string (present on `upsert`, absent on `remove`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// EventBridge event timestamp.
    pub event_time: Timestamp,
    /// EventBridge event ID or SQS message ID for deterministic tie-breaking and tracing.
    pub sequence_id: String,
}

/// Execution strategy selected by `indexer-lambda`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RebuildMode {
    /// Hydrate prior generation from `index-state/` and apply incremental `MutationOp` batch.
    Incremental,
    /// Enumerate all admitted corpus documents from S3 and build a fresh generation.
    Full,
}

/// Direct operator invocation payload for `indexer-lambda`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualRebuildRequest {
    /// Requested rebuild strategy (typically `RebuildMode::Full`).
    pub mode: RebuildMode,
    /// Human-readable audit reason explaining why the rebuild was invoked.
    pub reason: String,
    /// Whether eligible retired shards should be tagged/swept after commit.
    pub prune_retired_shards: bool,
}

impl ManualRebuildRequest {
    /// Validates that the operator supplied a non-empty audit reason.
    pub fn validate(&self) -> Result<(), TypeError> {
        if self.reason.trim().is_empty() {
            return Err(TypeError::InvalidNonEmptyString {
                reason: "ManualRebuildRequest.reason must be non-empty",
            });
        }
        assert_ne!(self.reason.trim(), "");
        Ok(())
    }
}

/// Structured audit summary emitted by `indexer-lambda` after processing a batch or manual rebuild.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebuildReport {
    /// Strategy executed (`incremental` or `full`).
    pub mode: RebuildMode,
    /// Generation identifier of the newly committed (or unchanged active) index.
    pub generation_id: String,
    /// Optional ETag of the replaced `index-state/manifest.osnm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_manifest_etag: Option<String>,
    /// ETag of the active `index/manifest.osnm` after completion.
    pub new_manifest_etag: String,
    /// Number of raw SQS records received in this invocation.
    pub events_received: u64,
    /// Number of corpus events skipped because their path fell outside `CorpusIndexScope`.
    pub events_skipped_out_of_scope: u64,
    /// Number of `.md` files parsed and upserted.
    pub documents_upserted: u64,
    /// Number of `.md` files removed.
    pub documents_removed: u64,
    /// Number of new `.osns` shards uploaded to S3.
    pub shards_written: u64,
    /// Number of unchanged `.osns` shards reused without upload.
    pub shards_reused: u64,
    /// Number of replaced `.osns` shards tagged `retired=true`.
    pub shards_retired: u64,
    /// Total admitted documents in the published generation.
    pub document_count: u64,
    /// Wall execution duration in milliseconds.
    pub duration_ms: u64,
    /// UTC timestamp when the invocation completed.
    pub completed_at: Timestamp,
}
