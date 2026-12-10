//! Machine-readable boundary error codes, canonical `ErrorEnvelope`, and value validation errors.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Validation error returned when constructing canonical portal value types.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TypeError {
    /// Input failed `NonEmptyString` validation.
    #[error("invalid non-empty string: {reason}")]
    InvalidNonEmptyString {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `BundleKey` validation.
    #[error("invalid bundle key: {reason}")]
    InvalidBundleKey {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `CorpusPath` validation.
    #[error("invalid corpus path: {reason}")]
    InvalidCorpusPath {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `S3ObjectKey` validation.
    #[error("invalid S3 object key: {reason}")]
    InvalidS3ObjectKey {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `VersionHint` validation.
    #[error("invalid version hint: {reason}")]
    InvalidVersionHint {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `ContentHash` validation.
    #[error("invalid content hash: {reason}")]
    InvalidContentHash {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `Timestamp` RFC 3339 validation.
    #[error("invalid timestamp: {reason}")]
    InvalidTimestamp {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `AbsoluteUrl` validation.
    #[error("invalid URL: {reason}")]
    InvalidUrl {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `IncludePrefix` validation.
    #[error("invalid include prefix: {reason}")]
    InvalidIncludePrefix {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `ProjectSlug` validation.
    #[error("invalid project slug: {reason}")]
    InvalidProjectSlug {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed `GitCommitSha` validation.
    #[error("invalid git commit sha: {reason}")]
    InvalidCommitSha {
        /// Explanation of which invariant failed.
        reason: &'static str,
    },
    /// Input failed aggregate DTO bounds validation.
    #[error("invalid request bounds: {reason}")]
    InvalidBounds {
        /// Explanation of which bound failed.
        reason: &'static str,
    },
}

/// Stable machine-readable boundary error code shared across API, indexer, and browser clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed request payload, unsupported query parameter, or bound violation.
    InvalidRequest,
    /// Corpus path failed normalization or security traversal checks.
    InvalidPath,
    /// Requested corpus object or HTTP route was not found.
    NotFound,
    /// Missing or invalid CloudFront `X-Origin-Verify` secret header.
    Forbidden,
    /// HTTP method is not supported for a defined API route.
    MethodNotAllowed,
    /// HTTP request body exceeded `API_REQUEST_BODY_BYTES_MAX`.
    PayloadTooLarge,
    /// Upstream or API rate bound was exceeded.
    RateLimited,
    /// Published `index/manifest.osnm` does not exist yet in S3.
    IndexNotReady,
    /// Optimistic concurrency precondition (`If-Match` / `If-None-Match`) failed.
    Conflict,
    /// Upstream AWS service returned a transient or unexpected failure.
    UpstreamError,
    /// Unrecoverable internal runtime failure.
    InternalError,
}

impl ErrorCode {
    /// Returns the canonical HTTP status code mapped to this error code per Spec 03.
    #[must_use]
    pub const fn http_status(self) -> u16 {
        match self {
            Self::InvalidRequest | Self::InvalidPath => 400,
            Self::Forbidden => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::PayloadTooLarge => 413,
            Self::RateLimited => 429,
            Self::IndexNotReady => 503,
            Self::Conflict => 409,
            Self::UpstreamError => 502,
            Self::InternalError => 500,
        }
    }

    /// Returns the canonical `snake_case` wire string for this error code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidPath => "invalid_path",
            Self::NotFound => "not_found",
            Self::Forbidden => "forbidden",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::PayloadTooLarge => "payload_too_large",
            Self::RateLimited => "rate_limited",
            Self::IndexNotReady => "index_not_ready",
            Self::Conflict => "conflict",
            Self::UpstreamError => "upstream_error",
            Self::InternalError => "internal_error",
        }
    }
}

/// Canonical error payload returned by all API endpoints on 4xx and 5xx responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorEnvelope {
    /// Stable machine-readable error code.
    pub code: ErrorCode,
    /// Human-readable error summary free of secrets or stack traces.
    pub message: String,
    /// Optional AWS Lambda or HTTP correlation request identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Optional structured diagnostic details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Map<String, Value>>,
}

impl ErrorEnvelope {
    /// Creates a canonical `ErrorEnvelope` asserting the message is non-empty.
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let raw = message.into();
        let clean = if raw.trim().is_empty() {
            code.as_str().to_owned()
        } else {
            raw
        };
        assert_ne!(clean.trim(), "");
        assert_ne!(code.as_str(), "");
        Self {
            code,
            message: clean,
            request_id: None,
            details: None,
        }
    }

    /// Attaches a non-empty correlation `request_id` to this envelope.
    #[must_use]
    pub fn with_request_id(mut self, request_id: impl Into<String>) -> Self {
        let id = request_id.into();
        if !id.trim().is_empty() {
            self.request_id = Some(id);
        }
        assert_ne!(self.message.trim(), "");
        self
    }

    /// Attaches structured diagnostic metadata to this envelope.
    #[must_use]
    pub fn with_details(mut self, details: Map<String, Value>) -> Self {
        assert_ne!(self.message.trim(), "");
        self.details = Some(details);
        assert!(self.details.is_some());
        self
    }
}
