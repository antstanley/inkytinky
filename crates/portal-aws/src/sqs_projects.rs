//! Amazon SQS adapter implementing [`portal_core::ports::ProjectQueue`].
//!
//! Dispatches Stage-1 verification jobs to `inkling-project-verify` (standard queue with optional
//! stagger delay) and Stage-2 assessment jobs to `inkling-project-assess.fifo` keyed by
//! [`AssessFifoGrouping`] and `MessageDeduplicationId = "<slug>-<commit_sha>"`.

use async_trait::async_trait;
use aws_sdk_sqs::Client as SqsClient;
use portal_core::CoreError;
use portal_core::ports::ProjectQueue;
use portal_types::limits::PROJECT_WATCHER_DELAY_SECONDS_MAX;
use portal_types::{ProjectAssessMessage, ProjectVerifyMessage};

/// Constant FIFO message group used by [`AssessFifoGrouping::SingleGroup`].
const PROJECT_ASSESS_MESSAGE_GROUP_ID: &str = "project-assess";

/// How Stage-2 assessment jobs are partitioned into SQS FIFO message groups.
///
/// A failed message blocks its whole group until it becomes visible again, so the group is kept as
/// narrow as the inference backend allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AssessFifoGrouping {
    /// One group per project slug: projects are assessed in parallel and fail independently.
    #[default]
    PerProject,
    /// One constant group: strictly 1 in-flight assessment, pairing 1:1 with the single GPU
    /// inference environment (the SQS ESM `maxConcurrency` floor is 2, so it cannot enforce 1).
    SingleGroup,
}

/// Computes the FIFO `MessageGroupId` and bounded `MessageDeduplicationId` for a Stage-2 job.
fn build_assess_fifo_keys(
    msg: &ProjectAssessMessage,
    grouping: AssessFifoGrouping,
) -> (&str, String) {
    let group_id = match grouping {
        AssessFifoGrouping::PerProject => msg.slug.as_str(),
        AssessFifoGrouping::SingleGroup => PROJECT_ASSESS_MESSAGE_GROUP_ID,
    };
    let dedup_id = format!("{}-{}", msg.slug.as_str(), msg.commit_sha.as_str());
    assert!(dedup_id.is_ascii());
    let dedup_clamped = if dedup_id.len() <= 128 {
        dedup_id
    } else {
        dedup_id[..128].to_owned()
    };
    assert_ne!(group_id, "");
    assert!(group_id.len() <= 128);
    assert!(dedup_clamped.len() <= 128);
    (group_id, dedup_clamped)
}

/// Driven SQS adapter for the two-stage project verification and assessment pipeline.
pub struct SqsProjectQueue {
    client: SqsClient,
    verify_queue_url: Option<String>,
    assess_queue_url: Option<String>,
    assess_grouping: AssessFifoGrouping,
}

impl SqsProjectQueue {
    /// Creates an [`SqsProjectQueue`] with optional verify and assess queue URLs matching the
    /// caller's least-privilege IAM role (`api-lambda` & watcher only get `verify_queue_url`;
    /// `project-verifier-lambda` only gets `assess_queue_url`).
    pub fn new(
        client: SqsClient,
        verify_queue_url: Option<String>,
        assess_queue_url: Option<String>,
    ) -> Result<Self, CoreError> {
        if verify_queue_url.is_none() && assess_queue_url.is_none() {
            return Err(CoreError::InvalidRequest {
                message: "at least one SQS queue URL must be configured".to_owned(),
            });
        }
        Ok(Self {
            client,
            verify_queue_url,
            assess_queue_url,
            assess_grouping: AssessFifoGrouping::default(),
        })
    }

    /// Selects how Stage-2 assessment jobs are partitioned into FIFO message groups.
    #[must_use]
    pub fn with_assess_grouping(mut self, grouping: AssessFifoGrouping) -> Self {
        self.assess_grouping = grouping;
        self
    }
}

#[async_trait]
impl ProjectQueue for SqsProjectQueue {
    async fn enqueue_verify(
        &self,
        msg: &ProjectVerifyMessage,
        delay_seconds: u32,
    ) -> Result<(), CoreError> {
        let Some(url) = self.verify_queue_url.as_deref() else {
            return Err(CoreError::Internal {
                message: "verify_queue_url is not configured on this service".to_owned(),
            });
        };
        let clamped_delay = delay_seconds.min(PROJECT_WATCHER_DELAY_SECONDS_MAX);
        let delay_i32 = i32::try_from(clamped_delay).unwrap_or(0);
        let body = serde_json::to_string(msg).map_err(|err| CoreError::Internal {
            message: format!("failed serializing ProjectVerifyMessage: {err}"),
        })?;
        self.client
            .send_message()
            .queue_url(url)
            .message_body(body)
            .delay_seconds(delay_i32)
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("SQS SendMessage verify failed: {err}"),
            })?;
        assert!(clamped_delay <= PROJECT_WATCHER_DELAY_SECONDS_MAX);
        Ok(())
    }

    async fn enqueue_assess(&self, msg: &ProjectAssessMessage) -> Result<(), CoreError> {
        let Some(url) = self.assess_queue_url.as_deref() else {
            return Err(CoreError::Internal {
                message: "assess_queue_url is not configured on this service".to_owned(),
            });
        };
        let body = serde_json::to_string(msg).map_err(|err| CoreError::Internal {
            message: format!("failed serializing ProjectAssessMessage: {err}"),
        })?;
        // Paired serialization and deduplication: MessageGroupId serializes assessments per project
        // (or globally in GPU mode), while MessageDeduplicationId coalesces duplicate
        // (slug, commit_sha) dispatches alongside the DynamoDB lease.
        let (group_id, dedup_clamped) = build_assess_fifo_keys(msg, self.assess_grouping);

        self.client
            .send_message()
            .queue_url(url)
            .message_body(body)
            .message_group_id(group_id)
            .message_deduplication_id(dedup_clamped)
            .send()
            .await
            .map_err(|err| CoreError::Upstream {
                message: format!("SQS FIFO SendMessage assess failed: {err}"),
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use portal_types::{
        AbsoluteUrl, AssessmentTrigger, GitCommitSha, ProjectForge, ProjectSlug, Timestamp,
    };

    use super::*;

    fn assess_message(slug: &str) -> ProjectAssessMessage {
        ProjectAssessMessage {
            run_id: "run-fifo-1".to_owned(),
            slug: ProjectSlug::parse(slug).unwrap(),
            canonical_repo_url: AbsoluteUrl::parse("https://github.com/org/repo").unwrap(),
            clone_url: AbsoluteUrl::parse("https://github.com/org/repo.git").unwrap(),
            forge: ProjectForge::Github,
            default_branch: "main".to_owned(),
            commit_sha: GitCommitSha::parse("f".repeat(40)).unwrap(),
            trigger: AssessmentTrigger::Submission,
            enqueued_at: Timestamp::parse("2026-12-12T09:00:00Z").unwrap(),
        }
    }

    #[test]
    fn assess_fifo_keys_isolate_projects_by_default() {
        let (msg_a, msg_b) = (assess_message("org-a"), assess_message("org-b"));
        let grouping = AssessFifoGrouping::default();
        assert_eq!(build_assess_fifo_keys(&msg_a, grouping).0, "org-a");
        assert_eq!(build_assess_fifo_keys(&msg_b, grouping).0, "org-b");
    }

    #[test]
    fn assess_fifo_keys_share_one_group_in_gpu_mode_and_clamp_dedup_id_at_128_bytes() {
        let msg = assess_message(&"a".repeat(120));
        let (group_id, dedup_id) = build_assess_fifo_keys(&msg, AssessFifoGrouping::SingleGroup);
        assert_eq!(group_id, "project-assess");
        assert_eq!(dedup_id.len(), 128);
    }
}
