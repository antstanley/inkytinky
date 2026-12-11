//! Typed startup configuration for `project-verifier-lambda`.

use std::collections::BTreeMap;

use portal_core::CoreError;

/// Validated runtime configuration for Stage-1 non-LLM `project-verifier-lambda`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifierConfig {
    /// `DynamoDB` `ProjectsTable` name.
    pub projects_table_name: String,
    /// Stage-2 SQS FIFO queue URL (`inkling-project-assess.fifo`).
    pub project_assess_queue_url: String,
}

impl VerifierConfig {
    /// Loads and validates [`VerifierConfig`] from process environment variables.
    pub fn from_env() -> Result<Self, CoreError> {
        let map: BTreeMap<String, String> = std::env::vars().collect();
        Self::from_map(&map)
    }

    /// Loads and validates [`VerifierConfig`] from an explicit map.
    pub fn from_map(env: &BTreeMap<String, String>) -> Result<Self, CoreError> {
        let projects_table_name = require_env(env, "PROJECTS_TABLE_NAME")?;
        let project_assess_queue_url = require_env(env, "PROJECT_ASSESS_QUEUE_URL")?;
        assert_ne!(projects_table_name, "");
        assert_ne!(project_assess_queue_url, "");
        Ok(Self {
            projects_table_name,
            project_assess_queue_url,
        })
    }
}

fn require_env(env: &BTreeMap<String, String>, key: &str) -> Result<String, CoreError> {
    env.get(key)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| CoreError::InvalidRequest {
            message: format!("missing required environment variable '{key}'"),
        })
}
