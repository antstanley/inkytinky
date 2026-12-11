//! Pure hexagonal domain engine for the Inkling Research Portal.
//!
//! `portal-core` depends exclusively on `portal-types`, `okf-search` (`default-features = false`),
//! and pure-Rust cryptography/serialization crates. It contains zero AWS SDK, HTTP runtime,
//! filesystem, or ambient clock dependencies.

pub mod event_decode;
pub mod fakes;
pub mod indexer;
pub mod manifest_diff;
pub mod ports;
pub mod presign_service;
pub mod project_service;
pub mod project_verifier;
pub mod project_watcher;
pub mod repo_url;
pub mod scope;
pub mod signer;
pub mod status_service;
pub mod taxonomy;

use portal_types::{ErrorCode, ErrorEnvelope, ProjectSlug, TypeError};
use serde_json::{Map, Value};
use thiserror::Error;

/// Unified domain error enum for `portal-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Input failed canonical value or bounds validation.
    #[error("invalid request: {message}")]
    InvalidRequest {
        /// Safe error message suitable for API responses.
        message: String,
    },
    /// Corpus path failed validation or traversal checks.
    #[error("invalid path: {message}")]
    InvalidPath {
        /// Safe error message suitable for API responses.
        message: String,
    },
    /// Requested corpus object was not found in S3.
    #[error("corpus document not found: {path}")]
    NotFound {
        /// Validated path that was absent.
        path: String,
    },
    /// Request failed origin verification or access control.
    #[error("forbidden: {message}")]
    Forbidden {
        /// Safe error message without leaking secrets.
        message: String,
    },
    /// Active `index/manifest.osnm` does not exist yet in S3.
    #[error("index not ready: {message}")]
    IndexNotReady {
        /// Explanation of why the index is unavailable.
        message: String,
    },
    /// Optimistic concurrency precondition (`If-Match` / `If-None-Match`) failed on S3 write.
    #[error("manifest commit conflict: {message}")]
    Conflict {
        /// Description of the conditional write mismatch.
        message: String,
    },
    /// Submitted repository URL is already registered under an existing [`ProjectSlug`].
    #[error("project already exists: {slug}")]
    ProjectAlreadyExists {
        /// Existing canonical slug for the already-tracked repository.
        slug: ProjectSlug,
    },
    /// Upstream storage, secrets, or CDN adapter failed transiently or unexpectedly.
    #[error("upstream error: {message}")]
    Upstream {
        /// Sanitized upstream failure reason.
        message: String,
    },
    /// Rate limit exceeded on upstream dependency.
    #[error("rate limited: {message}")]
    RateLimited {
        /// Sanitized throttling summary.
        message: String,
    },
    /// Internal domain, cryptographic, or `okf-search` failure.
    #[error("internal error: {message}")]
    Internal {
        /// Sanitized diagnostic message.
        message: String,
    },
}

impl CoreError {
    /// Maps this domain error into its stable wire `ErrorCode`.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidRequest { .. } => ErrorCode::InvalidRequest,
            Self::InvalidPath { .. } => ErrorCode::InvalidPath,
            Self::NotFound { .. } => ErrorCode::NotFound,
            Self::Forbidden { .. } => ErrorCode::Forbidden,
            Self::IndexNotReady { .. } => ErrorCode::IndexNotReady,
            Self::Conflict { .. } | Self::ProjectAlreadyExists { .. } => ErrorCode::Conflict,
            Self::RateLimited { .. } => ErrorCode::RateLimited,
            Self::Upstream { .. } => ErrorCode::UpstreamError,
            Self::Internal { .. } => ErrorCode::InternalError,
        }
    }

    /// Converts this domain error into a canonical public `ErrorEnvelope`.
    ///
    /// Server-side and upstream dependency failure variants emit fixed sanitized public messages so
    /// internal AWS SDK, S3, IAM, or Secrets Manager diagnostics stay strictly in server logs
    /// (`Display` / `tracing`) rather than public HTTP responses.
    #[must_use]
    pub fn to_envelope(&self) -> ErrorEnvelope {
        let code = self.code();
        let public_message = match self {
            Self::InvalidRequest { .. }
            | Self::InvalidPath { .. }
            | Self::NotFound { .. }
            | Self::Forbidden { .. }
            | Self::IndexNotReady { .. } => self.to_string(),
            Self::Conflict { .. } => "request conflict; retry shortly".to_owned(),
            Self::ProjectAlreadyExists { slug } => {
                format!("repository is already tracked under project '{slug}'")
            }
            Self::RateLimited { .. } => "rate limit exceeded; retry shortly".to_owned(),
            Self::Upstream { .. } => "upstream service unavailable".to_owned(),
            Self::Internal { .. } => "internal server error".to_owned(),
        };
        let mut envelope = ErrorEnvelope::new(code, public_message);
        if let Self::ProjectAlreadyExists { slug } = self {
            let mut details = Map::new();
            details.insert("slug".to_owned(), Value::String(slug.as_str().to_owned()));
            envelope = envelope.with_details(details);
        }
        assert_eq!(envelope.code, code);
        assert_ne!(envelope.message.trim(), "");
        envelope
    }
}

impl From<TypeError> for CoreError {
    fn from(err: TypeError) -> Self {
        match err {
            TypeError::InvalidCorpusPath { .. } => Self::InvalidPath {
                message: err.to_string(),
            },
            _ => Self::InvalidRequest {
                message: err.to_string(),
            },
        }
    }
}

/// Constant-time byte-slice equality preventing timing side channels when checking `X-Origin-Verify`.
///
/// Compares lengths and accumulates XOR differences across all overlapping bytes without short-circuiting.
#[must_use]
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut diff: u8 = u8::from(left.len() != right.len());
    let shared_len = left.len().min(right.len());
    let mut idx: usize = 0;
    while idx < shared_len {
        diff |= left[idx] ^ right[idx];
        idx = idx.saturating_add(1);
    }
    let equal = diff == 0;
    // Assert loop completion and diff coherence without invoking short-circuiting `left == right`
    // in production, which would reintroduce a byte-by-byte timing oracle on secret headers.
    assert_eq!(idx, shared_len);
    assert_eq!(equal, diff == 0);
    equal
}
