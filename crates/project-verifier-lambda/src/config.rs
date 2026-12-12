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
    /// Whether all Stage-2 jobs share one FIFO message group (set only in GPU inference mode).
    pub project_assess_single_group: bool,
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
        let project_assess_single_group = optional_bool(env, "PROJECT_ASSESS_SINGLE_GROUP")?;
        assert_ne!(projects_table_name, "");
        assert_ne!(project_assess_queue_url, "");
        Ok(Self {
            projects_table_name,
            project_assess_queue_url,
            project_assess_single_group,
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

/// Parses an optional `true`/`false` variable; absent or blank means `false`.
fn optional_bool(env: &BTreeMap<String, String>, key: &str) -> Result<bool, CoreError> {
    match env.get(key).map_or("", |v| v.trim()) {
        "" | "false" => Ok(false),
        "true" => Ok(true),
        other => Err(CoreError::InvalidRequest {
            message: format!("environment variable '{key}' must be true or false, got '{other}'"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_with_single_group(value: Option<&str>) -> BTreeMap<String, String> {
        let mut env = BTreeMap::from([
            ("PROJECTS_TABLE_NAME".to_owned(), "tbl".to_owned()),
            (
                "PROJECT_ASSESS_QUEUE_URL".to_owned(),
                "https://sqs.test/q.fifo".to_owned(),
            ),
        ]);
        if let Some(v) = value {
            env.insert("PROJECT_ASSESS_SINGLE_GROUP".to_owned(), v.to_owned());
        }
        env
    }

    #[test]
    fn single_group_defaults_off_and_rejects_unknown_values() {
        let parse = |v| VerifierConfig::from_map(&env_with_single_group(v));
        assert!(!parse(None).unwrap().project_assess_single_group);
        assert!(!parse(Some("false")).unwrap().project_assess_single_group);
        assert!(parse(Some("true")).unwrap().project_assess_single_group);
        assert!(parse(Some("yes")).is_err());
    }
}
