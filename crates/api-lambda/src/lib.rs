//! Library exports for `api-lambda` enabling offline router, configuration, and local dev tooling.

pub mod config;
#[cfg(feature = "local-dev")]
pub mod local_fs;
pub mod router;
