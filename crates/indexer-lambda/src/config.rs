//! Typed startup configuration for `indexer-lambda`, validating all bounds at cold start.

use std::collections::BTreeMap;

use portal_core::CoreError;
use portal_core::indexer::IndexerSettings;
use portal_types::BundleKey;
use portal_types::limits::{
    DEFAULT_BUNDLE_KEY, FULL_REBUILD_BATCH_THRESHOLD_DEFAULT, FULL_REBUILD_BATCH_THRESHOLD_MAX,
    FULL_REBUILD_BATCH_THRESHOLD_MIN, S3_FETCH_CONCURRENCY_DEFAULT, S3_FETCH_CONCURRENCY_MAX,
    S3_FETCH_CONCURRENCY_MIN, S3_UPLOAD_CONCURRENCY_DEFAULT, S3_UPLOAD_CONCURRENCY_MAX,
    S3_UPLOAD_CONCURRENCY_MIN,
};

/// Validated runtime configuration for `indexer-lambda`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerConfig {
    /// Private `CorpusDataBucket` name.
    pub corpus_bucket_name: String,
    /// CloudFront distribution ID for `/index/manifest.osnm` invalidations.
    pub cloudfront_distribution_id: String,
    /// Canonical OKF bundle key (default `"inkling"`).
    pub bundle_key: BundleKey,
    /// Domain orchestrator tuning limits.
    pub settings: IndexerSettings,
}

impl IndexerConfig {
    /// Loads and validates [`IndexerConfig`] from process environment variables.
    pub fn from_env() -> Result<Self, CoreError> {
        let map: BTreeMap<String, String> = std::env::vars().collect();
        Self::from_map(&map)
    }

    /// Loads and validates [`IndexerConfig`] from an explicit map (deterministic in tests).
    pub fn from_map(env: &BTreeMap<String, String>) -> Result<Self, CoreError> {
        let corpus_bucket_name = require_env(env, "CORPUS_BUCKET_NAME")?;
        let cloudfront_distribution_id = require_env(env, "CLOUDFRONT_DISTRIBUTION_ID")?;
        let bundle_raw = env
            .get("BUNDLE_KEY")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_BUNDLE_KEY);
        let bundle_key = BundleKey::parse(bundle_raw)?;

        let full_rebuild_batch_threshold = parse_bounded_usize(
            env.get("FULL_REBUILD_BATCH_THRESHOLD"),
            FULL_REBUILD_BATCH_THRESHOLD_DEFAULT,
            FULL_REBUILD_BATCH_THRESHOLD_MIN,
            FULL_REBUILD_BATCH_THRESHOLD_MAX,
            "FULL_REBUILD_BATCH_THRESHOLD",
        )?;
        let s3_fetch_concurrency = parse_bounded_usize(
            env.get("S3_FETCH_CONCURRENCY"),
            S3_FETCH_CONCURRENCY_DEFAULT,
            S3_FETCH_CONCURRENCY_MIN,
            S3_FETCH_CONCURRENCY_MAX,
            "S3_FETCH_CONCURRENCY",
        )?;
        let s3_upload_concurrency = parse_bounded_usize(
            env.get("S3_UPLOAD_CONCURRENCY"),
            S3_UPLOAD_CONCURRENCY_DEFAULT,
            S3_UPLOAD_CONCURRENCY_MIN,
            S3_UPLOAD_CONCURRENCY_MAX,
            "S3_UPLOAD_CONCURRENCY",
        )?;

        let settings = IndexerSettings {
            corpus_bucket_name: corpus_bucket_name.clone(),
            full_rebuild_batch_threshold,
            s3_fetch_concurrency,
            s3_upload_concurrency,
        };
        settings.validate()?;
        assert_ne!(cloudfront_distribution_id.trim(), "");
        Ok(Self {
            corpus_bucket_name,
            cloudfront_distribution_id,
            bundle_key,
            settings,
        })
    }
}

fn require_env(env: &BTreeMap<String, String>, key: &str) -> Result<String, CoreError> {
    assert_ne!(key, "");
    let value = env
        .get(key)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| CoreError::InvalidRequest {
            message: format!("missing required environment variable '{key}'"),
        })?;
    assert_ne!(value, "");
    Ok(value)
}

fn parse_bounded_usize(
    raw: Option<&String>,
    default: usize,
    min: usize,
    max: usize,
    name: &str,
) -> Result<usize, CoreError> {
    assert!(min <= default);
    assert!(default <= max);
    let Some(text) = raw.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    let val: usize = text.parse().map_err(|_| CoreError::InvalidRequest {
        message: format!("{name} must be an unsigned integer"),
    })?;
    if !(min..=max).contains(&val) {
        return Err(CoreError::InvalidRequest {
            message: format!("{name} value {val} outside {min}..={max}"),
        });
    }
    Ok(val)
}
