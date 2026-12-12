//! Amazon `DynamoDB` single-table adapter implementing [`portal_core::ports::ProjectStore`].
//!
//! Item layout on `ProjectsTable`:
//! - `PROJECT#<slug>` / `METADATA` — canonical JSON-serialized `ProjectRecord` plus indexed attributes
//! - `REPO#<canonical_repo_url>` / `UNIQUE` — transactional deduplication guard pointing to `slug`
//! - `ASSESSMENT#<slug>` / `RUN#<started_at>#<run_id>` — bounded assessment run audit entries
//! - `RATELIMIT#<bucket_key>` / `SUBMISSIONS` — atomic counter with `ttl_epoch` auto-expiry
//! - `GSI1` (`gsi1_pk = "PROJECTS"`, `gsi1_sk = "<updated_at>#<slug>"`) — directory listing
//! - `GSI2` (`gsi2_pk = "STATUS#<status>"`, `gsi2_sk = "<last_checked_at>#<slug>"`) — status/daily sweep

use std::collections::HashMap;

use async_trait::async_trait;
use aws_sdk_dynamodb::Client as DynamoClient;
use aws_sdk_dynamodb::types::{AttributeValue, Put, TransactWriteItem};
use portal_core::CoreError;
use portal_core::ports::{
    CompletedAssessmentUpdate, CreateProjectOutcome, LeaseOutcome, ProjectStore,
};
use portal_types::{
    AssessmentRunSummary, GitCommitSha, ProjectRecord, ProjectSlug, ProjectStatus, Timestamp,
};

const GSI1_NAME: &str = "GSI1";
const GSI2_NAME: &str = "GSI2";
const GSI1_PROJECTS_PK: &str = "PROJECTS";
const METADATA_SK: &str = "METADATA";
const UNIQUE_SK: &str = "UNIQUE";
const RATELIMIT_SK: &str = "SUBMISSIONS";
const MAX_QUERY_PAGES: usize = 16;

/// Driven `DynamoDB` adapter implementing [`ProjectStore`].
pub struct DynamoProjectStore {
    client: DynamoClient,
    table_name: String,
}

impl DynamoProjectStore {
    /// Constructs a [`DynamoProjectStore`] targeting `table_name`.
    pub fn new(client: DynamoClient, table_name: impl Into<String>) -> Result<Self, CoreError> {
        let name = table_name.into();
        if name.trim().is_empty() {
            return Err(CoreError::InvalidRequest {
                message: "PROJECTS_TABLE_NAME must be non-empty".to_owned(),
            });
        }
        assert_ne!(name.trim(), "");
        Ok(Self {
            client,
            table_name: name,
        })
    }

    async fn lookup_repo_lock(
        &self,
        canonical_repo_url: &str,
    ) -> Result<Option<ProjectSlug>, CoreError> {
        let resp = self
            .client
            .get_item()
            .table_name(&self.table_name)
            .key("pk", AttributeValue::S(repo_pk(canonical_repo_url)))
            .key("sk", AttributeValue::S(UNIQUE_SK.to_owned()))
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB GetItem repo lock failed: {err}"),
            })?;
        let Some(item) = resp.item() else {
            return Ok(None);
        };
        let Some(AttributeValue::S(raw_slug)) = item.get("slug") else {
            return Ok(None);
        };
        Ok(Some(ProjectSlug::parse(raw_slug.clone())?))
    }

    async fn query_projects_paginated(
        &self,
        index_name: &str,
        pk_attr: &str,
        pk_value: &str,
        scan_forward: bool,
        limit: usize,
    ) -> Result<Vec<ProjectRecord>, CoreError> {
        assert_ne!(index_name, "");
        assert_ne!(pk_attr, "");
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut results: Vec<ProjectRecord> = Vec::new();
        let mut exclusive_start_key: Option<HashMap<String, AttributeValue>> = None;
        let mut pages: usize = 0;

        while results.len() < limit && pages < MAX_QUERY_PAGES {
            let remaining = limit.saturating_sub(results.len());
            let page_limit = i32::try_from(remaining).unwrap_or(500);
            let mut req = self
                .client
                .query()
                .table_name(&self.table_name)
                .index_name(index_name)
                .key_condition_expression(format!("{pk_attr} = :pk"))
                .expression_attribute_values(":pk", AttributeValue::S(pk_value.to_owned()))
                .scan_index_forward(scan_forward)
                .limit(page_limit);
            if let Some(start_key) = exclusive_start_key.take() {
                req = req.set_exclusive_start_key(Some(start_key));
            }
            let resp = req.send().await.map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB Query {index_name} failed: {err}"),
            })?;
            results.extend(decode_project_list(resp.items())?);
            pages = pages.saturating_add(1);
            match resp.last_evaluated_key() {
                Some(next_key) if !next_key.is_empty() => {
                    exclusive_start_key = Some(next_key.clone());
                }
                _ => break,
            }
        }
        results.truncate(limit);
        assert!(results.len() <= limit);
        Ok(results)
    }
}

#[async_trait]
impl ProjectStore for DynamoProjectStore {
    async fn get_project(&self, slug: &ProjectSlug) -> Result<Option<ProjectRecord>, CoreError> {
        let resp = self
            .client
            .get_item()
            .table_name(&self.table_name)
            .key("pk", AttributeValue::S(project_pk(slug)))
            .key("sk", AttributeValue::S(METADATA_SK.to_owned()))
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB GetItem project failed: {err}"),
            })?;
        match resp.item() {
            Some(item) => Ok(Some(decode_project_item(item)?)),
            None => Ok(None),
        }
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRecord>, CoreError> {
        self.query_projects_paginated(GSI1_NAME, "gsi1_pk", GSI1_PROJECTS_PK, false, limit)
            .await
    }

    async fn list_projects_by_status(
        &self,
        status: ProjectStatus,
        limit: usize,
    ) -> Result<Vec<ProjectRecord>, CoreError> {
        let pk = status_gsi2_pk(status);
        self.query_projects_paginated(GSI2_NAME, "gsi2_pk", &pk, true, limit)
            .await
    }

    async fn create_project_if_absent(
        &self,
        record: &ProjectRecord,
    ) -> Result<CreateProjectOutcome, CoreError> {
        let project_item = encode_project_item(record)?;
        let mut lock_item: HashMap<String, AttributeValue> = HashMap::new();
        lock_item.insert(
            "pk".to_owned(),
            AttributeValue::S(repo_pk(record.canonical_repo_url.as_str())),
        );
        lock_item.insert("sk".to_owned(), AttributeValue::S(UNIQUE_SK.to_owned()));
        lock_item.insert(
            "slug".to_owned(),
            AttributeValue::S(record.slug.as_str().to_owned()),
        );
        lock_item.insert(
            "created_at".to_owned(),
            AttributeValue::S(record.submitted_at.as_str().to_owned()),
        );

        let put_project = Put::builder()
            .table_name(&self.table_name)
            .set_item(Some(project_item))
            .condition_expression("attribute_not_exists(pk)")
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed building DynamoDB Put project: {err}"),
            })?;
        let put_lock = Put::builder()
            .table_name(&self.table_name)
            .set_item(Some(lock_item))
            .condition_expression("attribute_not_exists(pk)")
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed building DynamoDB Put repo lock: {err}"),
            })?;

        let result = self
            .client
            .transact_write_items()
            .transact_items(TransactWriteItem::builder().put(put_project).build())
            .transact_items(TransactWriteItem::builder().put(put_lock).build())
            .send()
            .await;

        match result {
            Ok(_) => Ok(CreateProjectOutcome::Created(Box::new(record.clone()))),
            Err(sdk_err) => {
                if let Some(
                    aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError::TransactionCanceledException(
                        canceled,
                    ),
                ) = sdk_err.as_service_error()
                {
                    let has_cond_fail = canceled
                        .cancellation_reasons()
                        .iter()
                        .any(|r| r.code() == Some("ConditionalCheckFailed"));
                    if has_cond_fail {
                        let existing = self
                            .lookup_repo_lock(record.canonical_repo_url.as_str())
                            .await?
                            .unwrap_or_else(|| record.slug.clone());
                        return Ok(CreateProjectOutcome::AlreadyExists(existing));
                    }
                    return Err(CoreError::Conflict {
                        message: format!(
                            "DynamoDB TransactWriteItems canceled without ConditionalCheckFailed: {sdk_err}"
                        ),
                    });
                }
                Err(CoreError::Upstream {
                    message: format!(
                        "DynamoDB TransactWriteItems create project failed: {sdk_err}"
                    ),
                })
            }
        }
    }

    async fn try_acquire_assessment_lease(
        &self,
        slug: &ProjectSlug,
        run_id: &str,
        lease_expires_at: &Timestamp,
        commit_sha: &GitCommitSha,
        default_branch: &str,
        now: &Timestamp,
    ) -> Result<LeaseOutcome, CoreError> {
        let Some(mut record) = self.get_project(slug).await? else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        record.status = ProjectStatus::Assessing;
        record.status_reason = None;
        record.assessment_lease_run_id = Some(run_id.to_owned());
        record.assessment_lease_expires_at = Some(lease_expires_at.clone());
        record.latest_seen_commit = Some(commit_sha.clone());
        record.default_branch = Some(default_branch.to_owned());
        record.last_checked_at = Some(now.clone());
        record.updated_at = now.clone();
        let encoded_json = serialize_project_json(&record)?;

        let result = self
            .client
            .update_item()
            .table_name(&self.table_name)
            .key("pk", AttributeValue::S(project_pk(slug)))
            .key("sk", AttributeValue::S(METADATA_SK.to_owned()))
            .update_expression(
                "SET payload_json = :json, #st = :st, lease_run_id = :run, \
                 lease_expires_epoch = :exp, gsi1_sk = :g1sk, gsi2_pk = :g2pk, gsi2_sk = :g2sk",
            )
            .condition_expression(
                "attribute_exists(pk) AND (attribute_not_exists(lease_expires_epoch) \
                 OR lease_expires_epoch <= :now_epoch OR lease_run_id = :run)",
            )
            .expression_attribute_names("#st", "status")
            .expression_attribute_values(":json", AttributeValue::S(encoded_json))
            .expression_attribute_values(
                ":st",
                AttributeValue::S(ProjectStatus::Assessing.as_str().to_owned()),
            )
            .expression_attribute_values(":run", AttributeValue::S(run_id.to_owned()))
            .expression_attribute_values(
                ":exp",
                AttributeValue::N(lease_expires_at.unix_secs().to_string()),
            )
            .expression_attribute_values(
                ":now_epoch",
                AttributeValue::N(now.unix_secs().to_string()),
            )
            .expression_attribute_values(":g1sk", AttributeValue::S(gsi1_sk(&record)))
            .expression_attribute_values(
                ":g2pk",
                AttributeValue::S(status_gsi2_pk(ProjectStatus::Assessing)),
            )
            .expression_attribute_values(":g2sk", AttributeValue::S(gsi2_sk(&record)))
            .send()
            .await;

        match result {
            Ok(_) => Ok(LeaseOutcome::Acquired),
            Err(sdk_err) => {
                if let Some(service_err) = sdk_err.as_service_error()
                    && service_err.is_conditional_check_failed_exception()
                {
                    return Ok(LeaseOutcome::AlreadyLeased);
                }
                Err(CoreError::Upstream {
                    message: format!("DynamoDB UpdateItem acquire lease failed: {sdk_err}"),
                })
            }
        }
    }

    async fn update_project_status(
        &self,
        slug: &ProjectSlug,
        status: ProjectStatus,
        reason: Option<&str>,
        last_checked_at: &Timestamp,
        clear_lease: bool,
    ) -> Result<(), CoreError> {
        let Some(mut record) = self.get_project(slug).await? else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        record.status = status;
        record.status_reason = reason.map(str::to_owned);
        record.last_checked_at = Some(last_checked_at.clone());
        record.updated_at = last_checked_at.clone();
        if clear_lease {
            record.assessment_lease_run_id = None;
            record.assessment_lease_expires_at = None;
        }
        let item = encode_project_item(&record)?;
        self.client
            .put_item()
            .table_name(&self.table_name)
            .set_item(Some(item))
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB PutItem update status failed: {err}"),
            })?;
        Ok(())
    }

    async fn complete_project_assessment(
        &self,
        slug: &ProjectSlug,
        update: &CompletedAssessmentUpdate,
    ) -> Result<(), CoreError> {
        let Some(mut record) = self.get_project(slug).await? else {
            return Err(CoreError::NotFound {
                path: format!("projects/{slug}"),
            });
        };
        record.display_name.clone_from(&update.output.display_name);
        record.summary = Some(update.output.summary.clone());
        record
            .architectures
            .clone_from(&update.output.architectures);
        record.techniques.clone_from(&update.output.techniques);
        record.features.clone_from(&update.output.features);
        record.methods.clone_from(&update.output.methods);
        record
            .research_refs
            .clone_from(&update.output.research_refs);
        record
            .primary_language
            .clone_from(&update.output.primary_language);
        record.license.clone_from(&update.output.license);
        record.last_assessed_commit = Some(update.commit_sha.clone());
        record.latest_seen_commit = Some(update.commit_sha.clone());
        record.corpus_path = Some(update.corpus_path.clone());
        record.source_hash = Some(update.source_hash.clone());
        record.status = ProjectStatus::Ready;
        record.status_reason = None;
        record.assessment_lease_run_id = None;
        record.assessment_lease_expires_at = None;
        record.last_assessed_at = Some(update.completed_at.clone());
        record.updated_at = update.completed_at.clone();
        record.assessment_count = record.assessment_count.saturating_add(1);

        let item = encode_project_item(&record)?;
        self.client
            .put_item()
            .table_name(&self.table_name)
            .set_item(Some(item))
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB PutItem complete assessment failed: {err}"),
            })?;
        Ok(())
    }

    async fn record_assessment_run(&self, run: &AssessmentRunSummary) -> Result<(), CoreError> {
        validate_run_telemetry(run)?;
        let payload = serde_json::to_string(run).map_err(|err| CoreError::Internal {
            message: format!("failed serializing AssessmentRunSummary: {err}"),
        })?;
        let ttl_epoch = run.started_at.unix_secs().saturating_add(90 * 86_400);
        let sk = format!("RUN#{}#{}", run.started_at.as_str(), run.run_id);
        self.client
            .put_item()
            .table_name(&self.table_name)
            .item("pk", AttributeValue::S(assessment_pk(&run.slug)))
            .item("sk", AttributeValue::S(sk))
            .item("payload_json", AttributeValue::S(payload))
            .item("ttl_epoch", AttributeValue::N(ttl_epoch.to_string()))
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB PutItem assessment run failed: {err}"),
            })?;
        Ok(())
    }

    async fn list_recent_runs(
        &self,
        slug: &ProjectSlug,
        limit: usize,
    ) -> Result<Vec<AssessmentRunSummary>, CoreError> {
        let limit_i32 = i32::try_from(limit).unwrap_or(10);
        let resp = self
            .client
            .query()
            .table_name(&self.table_name)
            .key_condition_expression("pk = :pk AND begins_with(sk, :prefix)")
            .expression_attribute_values(":pk", AttributeValue::S(assessment_pk(slug)))
            .expression_attribute_values(":prefix", AttributeValue::S("RUN#".to_owned()))
            .scan_index_forward(false)
            .limit(limit_i32)
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB Query assessment runs failed: {err}"),
            })?;
        let mut runs = Vec::new();
        for item in resp.items() {
            if let Some(AttributeValue::S(raw)) = item.get("payload_json") {
                runs.push(decode_assessment_run(raw)?);
            }
        }
        Ok(runs)
    }

    async fn increment_rate_limit(
        &self,
        bucket_key: &str,
        ttl_epoch_seconds: u64,
    ) -> Result<u32, CoreError> {
        let resp = self
            .client
            .update_item()
            .table_name(&self.table_name)
            .key("pk", AttributeValue::S(format!("RATELIMIT#{bucket_key}")))
            .key("sk", AttributeValue::S(RATELIMIT_SK.to_owned()))
            .update_expression("ADD submission_count :one SET ttl_epoch = :ttl")
            .expression_attribute_values(":one", AttributeValue::N("1".to_owned()))
            .expression_attribute_values(":ttl", AttributeValue::N(ttl_epoch_seconds.to_string()))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::UpdatedNew)
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("DynamoDB UpdateItem rate limit failed: {err}"),
            })?;
        let count = resp
            .attributes()
            .and_then(|attrs| attrs.get("submission_count"))
            .and_then(|val| val.as_n().ok())
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(1);
        assert!(count >= 1);
        Ok(count)
    }
}

fn project_pk(slug: &ProjectSlug) -> String {
    format!("PROJECT#{}", slug.as_str())
}

fn repo_pk(canonical_repo_url: &str) -> String {
    format!("REPO#{}", canonical_repo_url.to_ascii_lowercase())
}

fn assessment_pk(slug: &ProjectSlug) -> String {
    format!("ASSESSMENT#{}", slug.as_str())
}

fn status_gsi2_pk(status: ProjectStatus) -> String {
    format!("STATUS#{}", status.as_str())
}

fn gsi1_sk(record: &ProjectRecord) -> String {
    format!("{}#{}", record.updated_at.as_str(), record.slug.as_str())
}

fn gsi2_sk(record: &ProjectRecord) -> String {
    let checked = record
        .last_checked_at
        .as_ref()
        .map_or("0000-00-00T00:00:00Z", Timestamp::as_str);
    format!("{checked}#{}", record.slug.as_str())
}

fn serialize_project_json(record: &ProjectRecord) -> Result<String, CoreError> {
    serde_json::to_string(record).map_err(|err| CoreError::Internal {
        message: format!("failed serializing ProjectRecord: {err}"),
    })
}

fn encode_project_item(
    record: &ProjectRecord,
) -> Result<HashMap<String, AttributeValue>, CoreError> {
    let payload_json = serialize_project_json(record)?;
    let mut item: HashMap<String, AttributeValue> = HashMap::new();
    item.insert("pk".to_owned(), AttributeValue::S(project_pk(&record.slug)));
    item.insert("sk".to_owned(), AttributeValue::S(METADATA_SK.to_owned()));
    item.insert(
        "gsi1_pk".to_owned(),
        AttributeValue::S(GSI1_PROJECTS_PK.to_owned()),
    );
    item.insert("gsi1_sk".to_owned(), AttributeValue::S(gsi1_sk(record)));
    item.insert(
        "gsi2_pk".to_owned(),
        AttributeValue::S(status_gsi2_pk(record.status)),
    );
    item.insert("gsi2_sk".to_owned(), AttributeValue::S(gsi2_sk(record)));
    item.insert(
        "status".to_owned(),
        AttributeValue::S(record.status.as_str().to_owned()),
    );
    item.insert("payload_json".to_owned(), AttributeValue::S(payload_json));
    if let Some(run_id) = &record.assessment_lease_run_id {
        item.insert("lease_run_id".to_owned(), AttributeValue::S(run_id.clone()));
    }
    if let Some(exp) = &record.assessment_lease_expires_at {
        item.insert(
            "lease_expires_epoch".to_owned(),
            AttributeValue::N(exp.unix_secs().to_string()),
        );
    }
    Ok(item)
}

/// Enforces the telemetry bounds serde cannot express, on both the write and read paths.
fn validate_run_telemetry(run: &AssessmentRunSummary) -> Result<(), CoreError> {
    let Some(telemetry) = &run.inference_telemetry else {
        return Ok(());
    };
    telemetry.validate().map_err(|err| CoreError::Internal {
        message: format!("invalid AssessmentRunSummary inference_telemetry: {err}"),
    })
}

fn decode_assessment_run(raw: &str) -> Result<AssessmentRunSummary, CoreError> {
    let run: AssessmentRunSummary =
        serde_json::from_str(raw).map_err(|err| CoreError::Internal {
            message: format!("corrupt AssessmentRunSummary in DynamoDB: {err}"),
        })?;
    validate_run_telemetry(&run)?;
    Ok(run)
}

fn decode_project_item(item: &HashMap<String, AttributeValue>) -> Result<ProjectRecord, CoreError> {
    let Some(AttributeValue::S(raw)) = item.get("payload_json") else {
        return Err(CoreError::Internal {
            message: "DynamoDB project item missing payload_json".to_owned(),
        });
    };
    serde_json::from_str(raw).map_err(|err| CoreError::Internal {
        message: format!("corrupt ProjectRecord payload_json in DynamoDB: {err}"),
    })
}

fn decode_project_list(
    items: &[HashMap<String, AttributeValue>],
) -> Result<Vec<ProjectRecord>, CoreError> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(decode_project_item(item)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_json(total_turns: u32) -> String {
        format!(
            r#"{{"run_id":"run-1","slug":"org-repo","trigger":"submission","status":"ready",
            "started_at":"2026-12-12T09:00:00Z","inference_telemetry":{{"cartridge_mode":"pool",
            "routed_chunks":["core_curated"],"total_turns":{total_turns}}}}}"#
        )
    }

    #[test]
    fn decode_assessment_run_enforces_telemetry_bounds() {
        assert!(decode_assessment_run(&run_json(1)).is_ok());
        let err = decode_assessment_run(&run_json(0)).unwrap_err();
        assert!(err.to_string().contains("total_turns"), "{err}");

        // Round-trip all extended telemetry fields through DynamoDB JSON encoding/decoding.
        let rich_json = r#"{"run_id":"run-2","slug":"org-repo","trigger":"submission","status":"ready",
            "started_at":"2026-12-12T09:00:00Z","completed_at":"2026-12-12T09:04:00Z",
            "duration_ms":240000,"inference_telemetry":{"cartridge_mode":"pool",
            "routed_chunks":["core_curated","web_01"],"total_turns":6,"avg_ttft_ms":192,
            "avg_decode_tok_s_x100":8440,"peak_active_vram_mib":455,
            "inference_duration_ms":192400,"context_prefix_tokens":457754,
            "peak_prompt_tokens":24927,"total_completion_tokens":5038,
            "estimated_cost_micro_usd":145500,
            "inference_platform":"AWS Lambda Managed Instances · g6e.2xlarge (NVIDIA L40S 48 GiB, us-east-1)"}}"#;
        let decoded = decode_assessment_run(rich_json).unwrap();
        let tel = decoded.inference_telemetry.as_ref().unwrap();
        assert_eq!(tel.inference_duration_ms, Some(192_400));
        assert_eq!(tel.context_prefix_tokens, Some(457_754));
        assert_eq!(tel.peak_prompt_tokens, Some(24_927));
        assert_eq!(tel.total_completion_tokens, Some(5_038));
        assert_eq!(tel.estimated_cost_micro_usd, Some(145_500));
        assert!(
            tel.inference_platform
                .as_deref()
                .is_some_and(|p| p.contains("g6e.2xlarge"))
        );
        assert!(validate_run_telemetry(&decoded).is_ok());

        // Reject blank or oversized inference_platform on DynamoDB read/write boundary.
        let blank_platform = r#"{"run_id":"run-3","slug":"org-repo","trigger":"submission","status":"ready",
            "started_at":"2026-12-12T09:00:00Z","inference_telemetry":{"cartridge_mode":"pool",
            "routed_chunks":[],"total_turns":1,"inference_platform":"   "}}"#;
        let err = decode_assessment_run(blank_platform).unwrap_err();
        assert!(err.to_string().contains("inference_platform"), "{err}");

        let oversized_platform = format!(
            r#"{{"run_id":"run-4","slug":"org-repo","trigger":"submission","status":"ready",
            "started_at":"2026-12-12T09:00:00Z","inference_telemetry":{{"cartridge_mode":"pool",
            "routed_chunks":[],"total_turns":1,"inference_platform":"{}"}}}}"#,
            "x".repeat(257)
        );
        let err = decode_assessment_run(&oversized_platform).unwrap_err();
        assert!(err.to_string().contains("inference_platform"), "{err}");
    }
}
