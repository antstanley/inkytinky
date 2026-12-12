//! Canonical leaf value types, validated path/key newtypes, wire DTOs, error envelopes,
//! and declared named limits for the Inkling Research Portal.
//!
//! This crate sits at the leaf of the hexagonal dependency graph: it has zero internal
//! workspace, AWS SDK, or HTTP runtime dependencies.

pub mod api;
pub mod error;
pub mod indexer;
pub mod limits;
pub mod path;
pub mod project;
pub mod timestamp;

pub use api::{
    BatchPresignItem, BatchPresignRequest, BatchPresignResponse, BatchPresignStatus,
    CorpusDocumentMeta, HealthResponse, IndexStatusResponse, IndexVersionSummary, PresignRequest,
    PresignResponse, RawBatchPresignItem, RawBatchPresignRequest,
};
pub use error::{ErrorCode, ErrorEnvelope, TypeError};
pub use indexer::{
    CorpusChangeEvent, CorpusChangeKind, CorpusIndexScope, ManualRebuildRequest, RebuildMode,
    RebuildReport,
};
pub use path::{
    AbsoluteUrl, BundleKey, ContentHash, CorpusPath, IncludePrefix, S3ObjectKey, S3Prefix,
    VersionHint,
};
pub use project::{
    ArchitectureCount, AssessmentInferenceTelemetry, AssessmentOutput, AssessmentRunSummary,
    AssessmentTrigger, GitCommitSha, InferenceCartridgeMode, InklingRelevance, MatrixCell,
    MatrixDimension, MatrixDimensionKind, ProjectArchitecture, ProjectAssessMessage,
    ProjectDetailResponse, ProjectForge, ProjectListResponse, ProjectMatrixResponse, ProjectRecord,
    ProjectSlug, ProjectStatus, ProjectSummary, ProjectTaxonomy, ProjectVerifyMessage,
    SubmitProjectRequest, SubmitProjectResponse, TaxonomyKind, TaxonomyTerm,
};
pub use timestamp::Timestamp;
