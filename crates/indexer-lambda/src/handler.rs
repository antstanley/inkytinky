//! Lambda event discriminator handling SQS FIFO batches and direct `ManualRebuildRequest` invokes.

use aws_lambda_events::event::sqs::{BatchItemFailure, SqsBatchResponse, SqsEvent};
use portal_core::CoreError;
use portal_core::event_decode::RawSqsRecord;
use portal_core::indexer::RebuildOrchestrator;
use portal_core::ports::{CacheInvalidator, Clock, CorpusStore, IndexStorage};
use portal_types::ManualRebuildRequest;
use portal_types::limits::SQS_FIFO_BATCH_SIZE_MAX;
use serde_json::Value;
use tracing::{error, info};

/// Thin driving adapter dispatching Lambda JSON payloads into [`RebuildOrchestrator`].
pub struct IndexerHandler<C, I, V, T> {
    orchestrator: RebuildOrchestrator<C, I, V, T>,
}

impl<C, I, V, T> IndexerHandler<C, I, V, T>
where
    C: CorpusStore + 'static,
    I: IndexStorage + 'static,
    V: CacheInvalidator + 'static,
    T: Clock + 'static,
{
    /// Wraps a configured [`RebuildOrchestrator`].
    #[must_use]
    pub fn new(orchestrator: RebuildOrchestrator<C, I, V, T>) -> Self {
        Self { orchestrator }
    }

    /// Discriminates `SqsEvent` vs `ManualRebuildRequest` and returns the corresponding JSON response.
    pub async fn handle_payload(
        &self,
        payload: Value,
        request_id: &str,
    ) -> Result<Value, CoreError> {
        assert_ne!(request_id.trim(), "");
        if payload.get("Records").is_some() {
            return self.handle_sqs_payload(payload, request_id).await;
        }
        let manual: ManualRebuildRequest =
            serde_json::from_value(payload).map_err(|err| CoreError::InvalidRequest {
                message: format!("invalid ManualRebuildRequest payload: {err}"),
            })?;
        let report = self.orchestrator.run_manual_rebuild(&manual).await?;
        info!(
            request_id = %request_id,
            generation_id = %report.generation_id,
            mode = ?report.mode,
            documents = report.document_count,
            shards_written = report.shards_written,
            "completed manual index rebuild"
        );
        serde_json::to_value(report).map_err(|err| CoreError::Internal {
            message: format!("failed serializing RebuildReport: {err}"),
        })
    }

    async fn handle_sqs_payload(
        &self,
        payload: Value,
        request_id: &str,
    ) -> Result<Value, CoreError> {
        let sqs: SqsEvent =
            serde_json::from_value(payload).map_err(|err| CoreError::InvalidRequest {
                message: format!("invalid SqsEvent payload: {err}"),
            })?;
        if sqs.records.len() > SQS_FIFO_BATCH_SIZE_MAX {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "SQS FIFO batch size {} exceeds SQS_FIFO_BATCH_SIZE_MAX ({SQS_FIFO_BATCH_SIZE_MAX})",
                    sqs.records.len()
                ),
            });
        }

        let mut records = Vec::with_capacity(sqs.records.len());
        let mut first_message_id: Option<String> = None;
        for (idx, msg) in sqs.records.into_iter().enumerate() {
            let id = msg
                .message_id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("sqs-msg-{idx}"));
            if first_message_id.is_none() {
                first_message_id = Some(id.clone());
            }
            records.push(RawSqsRecord {
                message_id: id,
                body: msg.body.unwrap_or_default(),
            });
        }

        match self.orchestrator.run_sqs_batch(&records).await {
            Ok(report) => {
                info!(
                    request_id = %request_id,
                    generation_id = %report.generation_id,
                    mode = ?report.mode,
                    events_received = report.events_received,
                    skipped_out_of_scope = report.events_skipped_out_of_scope,
                    upserted = report.documents_upserted,
                    removed = report.documents_removed,
                    shards_written = report.shards_written,
                    shards_reused = report.shards_reused,
                    shards_retired = report.shards_retired,
                    "completed SQS batch index synchronization"
                );
                let ok_resp = SqsBatchResponse {
                    batch_item_failures: Vec::new(),
                };
                serde_json::to_value(ok_resp).map_err(|err| CoreError::Internal {
                    message: format!("failed serializing SqsBatchResponse: {err}"),
                })
            }
            Err(err) => {
                error!(
                    request_id = %request_id,
                    error = %err,
                    "SQS FIFO batch failed; reporting first message ID to preserve strict FIFO ordering"
                );
                // Spec 04: returning the first failed message ID preserves strict FIFO ordering.
                let failures = first_message_id
                    .into_iter()
                    .map(|item_identifier| BatchItemFailure { item_identifier })
                    .collect();
                let resp = SqsBatchResponse {
                    batch_item_failures: failures,
                };
                serde_json::to_value(resp).map_err(|ser_err| CoreError::Internal {
                    message: format!("failed serializing SqsBatchResponse: {ser_err}"),
                })
            }
        }
    }
}
