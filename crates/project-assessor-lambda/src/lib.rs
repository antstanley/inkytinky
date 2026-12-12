//! Stage-2 arm64 AWS Lambda container microVM for Inkling 2 Mini project assessment.
//!
//! Clones verified repositories into `/tmp/work/<run_id>/repo`, optionally hosts an ephemeral
//! `127.0.0.1` OpenAI-compatible SSE proxy backed by `aws-sdk-lambda` (`InvokeWithResponseStream`),
//! runs `nanus v0.1.0`, deterministically validates and normalizes OKF v0.2 output against the
//! curated taxonomy, publishes `corpus/notes/projects/<slug>.md` to S3, and commits lease-verified
//! metadata and telemetry to `DynamoDB`.

pub mod handler;
pub mod lambda_proxy;
pub mod validate;
