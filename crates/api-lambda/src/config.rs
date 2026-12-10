//! Typed startup configuration for `api-lambda`, failing fast on missing or out-of-range env vars.

use std::collections::BTreeMap;

use portal_core::CoreError;
use portal_core::project_service::ProjectRateLimits;
use portal_core::signer::validate_distribution_host;
use portal_types::limits::{
    PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT, PROJECT_SUBMIT_CLIENT_DAILY_MAX,
    PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT, PROJECT_SUBMIT_GLOBAL_HOURLY_MAX,
    SIGNED_URL_TTL_SECONDS_DEFAULT, SIGNED_URL_TTL_SECONDS_MAX, SIGNED_URL_TTL_SECONDS_MIN,
};

/// Validated runtime configuration for `api-lambda`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    /// Private `CorpusDataBucket` name.
    pub corpus_bucket_name: String,
    /// Public CloudFront distribution hostname (no scheme or path).
    pub cloudfront_domain: String,
    /// CloudFront Trusted Key Group public key ID.
    pub cloudfront_key_pair_id: String,
    /// Secrets Manager ARN storing the PKCS#8 RSA-2048 private key.
    pub signing_key_secret_arn: String,
    /// Secrets Manager ARN storing the `X-Origin-Verify` shared secret.
    pub origin_verify_secret_arn: String,
    /// Signed URL lifetime in seconds (`30..=900`, default `300`).
    pub signed_url_ttl_seconds: u64,
    /// `DynamoDB` `ProjectsTable` name.
    pub projects_table_name: String,
    /// SQS queue URL for Stage-1 non-LLM verification (`inkling-project-verify`).
    pub project_verify_queue_url: String,
    /// Bounded submission rate limits.
    pub project_rate_limits: ProjectRateLimits,
}

impl ApiConfig {
    /// Loads and validates [`ApiConfig`] from process environment variables.
    pub fn from_env() -> Result<Self, CoreError> {
        let map: BTreeMap<String, String> = std::env::vars().collect();
        Self::from_map(&map)
    }

    /// Loads and validates [`ApiConfig`] from an explicit key-value map (deterministic in tests).
    pub fn from_map(env: &BTreeMap<String, String>) -> Result<Self, CoreError> {
        let corpus_bucket_name = require_env(env, "CORPUS_BUCKET_NAME")?;
        let cloudfront_domain = require_env(env, "CLOUDFRONT_DOMAIN")?;
        let cloudfront_key_pair_id = require_env(env, "CLOUDFRONT_KEY_PAIR_ID")?;
        let signing_key_secret_arn = require_env(env, "SIGNING_KEY_SECRET_ARN")?;
        let origin_verify_secret_arn = require_env(env, "ORIGIN_VERIFY_SECRET_ARN")?;
        let signed_url_ttl_seconds = parse_ttl(env.get("SIGNED_URL_TTL_SECONDS"))?;
        let projects_table_name = require_env(env, "PROJECTS_TABLE_NAME")?;
        let project_verify_queue_url = require_env(env, "PROJECT_VERIFY_QUEUE_URL")?;
        let global_hourly_max = parse_bounded_u32(
            env.get("PROJECT_SUBMIT_GLOBAL_HOURLY_MAX"),
            "PROJECT_SUBMIT_GLOBAL_HOURLY_MAX",
            PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT,
            PROJECT_SUBMIT_GLOBAL_HOURLY_MAX,
        )?;
        let client_daily_max = parse_bounded_u32(
            env.get("PROJECT_SUBMIT_CLIENT_DAILY_MAX"),
            "PROJECT_SUBMIT_CLIENT_DAILY_MAX",
            PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT,
            PROJECT_SUBMIT_CLIENT_DAILY_MAX,
        )?;

        validate_distribution_host(&cloudfront_domain)?;

        assert!(
            (SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX)
                .contains(&signed_url_ttl_seconds)
        );
        assert_ne!(projects_table_name.trim(), "");
        Ok(Self {
            corpus_bucket_name,
            cloudfront_domain,
            cloudfront_key_pair_id,
            signing_key_secret_arn,
            origin_verify_secret_arn,
            signed_url_ttl_seconds,
            projects_table_name,
            project_verify_queue_url,
            project_rate_limits: ProjectRateLimits {
                global_hourly_max,
                client_daily_max,
            },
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

fn parse_ttl(raw: Option<&String>) -> Result<u64, CoreError> {
    let Some(text) = raw.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return Ok(SIGNED_URL_TTL_SECONDS_DEFAULT);
    };
    let parsed: u64 = text.parse().map_err(|_| CoreError::InvalidRequest {
        message: "SIGNED_URL_TTL_SECONDS must be an unsigned integer".to_owned(),
    })?;
    if !(SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX).contains(&parsed) {
        return Err(CoreError::InvalidRequest {
            message: format!(
                "SIGNED_URL_TTL_SECONDS {parsed} outside {SIGNED_URL_TTL_SECONDS_MIN}..={SIGNED_URL_TTL_SECONDS_MAX}"
            ),
        });
    }
    assert!(parsed >= SIGNED_URL_TTL_SECONDS_MIN);
    assert!(parsed <= SIGNED_URL_TTL_SECONDS_MAX);
    Ok(parsed)
}

fn parse_bounded_u32(
    raw: Option<&String>,
    key: &str,
    default: u32,
    max: u32,
) -> Result<u32, CoreError> {
    let Some(text) = raw.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    let parsed: u32 = text.parse().map_err(|_| CoreError::InvalidRequest {
        message: format!("{key} must be an unsigned integer"),
    })?;
    if parsed == 0 || parsed > max {
        return Err(CoreError::InvalidRequest {
            message: format!("{key} {parsed} outside 1..={max}"),
        });
    }
    assert!(parsed >= 1);
    assert!(parsed <= max);
    Ok(parsed)
}
