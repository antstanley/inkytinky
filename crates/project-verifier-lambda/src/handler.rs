//! SQS batch handler driving `ProjectVerifierService` with partial batch failure reporting.

use aws_lambda_events::sqs::{BatchItemFailure, SqsBatchResponse, SqsEvent};
use portal_core::ports::{Clock, ProjectQueue, ProjectStore, RepoInspector};
use portal_core::project_verifier::{ProjectVerifierService, VerifyOutcome};
use portal_types::ProjectVerifyMessage;
use tracing::{error, info, warn};

/// Processes one SQS batch of [`ProjectVerifyMessage`] payloads without LLM access.
pub async fn handle_sqs_batch<P, Q, R, T>(
    service: &ProjectVerifierService<P, Q, R, T>,
    event: SqsEvent,
) -> SqsBatchResponse
where
    P: ProjectStore,
    Q: ProjectQueue,
    R: RepoInspector,
    T: Clock,
{
    let mut failures: Vec<BatchItemFailure> = Vec::new();
    for record in event.records {
        let msg_id = record.message_id.unwrap_or_default();
        let Some(body) = record.body else {
            warn!(message_id = %msg_id, "skipping empty SQS verify message");
            continue;
        };
        let parsed: ProjectVerifyMessage = match serde_json::from_str(&body) {
            Ok(msg) => msg,
            Err(err) => {
                warn!(message_id = %msg_id, error = %err, "dropping malformed ProjectVerifyMessage");
                continue;
            }
        };
        match service.verify_project(&parsed).await {
            Ok(VerifyOutcome::EnqueuedAssessment { slug, commit_sha }) => {
                info!(slug = %slug, commit_sha = %commit_sha, "verified repo and enqueued Stage-2 microVM");
            }
            Ok(VerifyOutcome::Unchanged { slug, commit_sha }) => {
                info!(slug = %slug, commit_sha = %commit_sha, "upstream commit unchanged; skipped Stage-2 microVM");
            }
            Ok(VerifyOutcome::SkippedDuplicateInFlight { slug }) => {
                info!(slug = %slug, "deduplicated in-flight assessment request in Stage 1");
            }
            Ok(VerifyOutcome::Rejected { slug, reason }) => {
                warn!(slug = %slug, reason = %reason, "rejected repository during Stage-1 hygiene check");
            }
            Ok(VerifyOutcome::NotFound { slug }) => {
                warn!(slug = %slug, "project absent from DynamoDB during Stage-1 verify");
            }
            Err(err) => {
                error!(
                    message_id = %msg_id,
                    slug = %parsed.slug,
                    error = %err,
                    "transient Stage-1 verification error; returning SQS batch item failure"
                );
                if !msg_id.is_empty() {
                    failures.push(BatchItemFailure {
                        item_identifier: msg_id,
                    });
                }
            }
        }
    }
    SqsBatchResponse {
        batch_item_failures: failures,
    }
}
