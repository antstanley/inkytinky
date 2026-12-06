//! SQS FIFO partial-failure, manual rebuild dispatch, and config tests for `indexer-lambda`.

#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::Arc;

use indexer_lambda::config::IndexerConfig;
use indexer_lambda::handler::IndexerHandler;
use portal_core::fakes::{
    FixedClock, InMemoryCorpusStore, InMemoryIndexStorage, RecordingInvalidator,
};
use portal_core::indexer::{IndexerSettings, RebuildOrchestrator};
use portal_types::{
    BundleKey, CorpusIndexScope, CorpusPath, IncludePrefix, RebuildMode, RebuildReport, Timestamp,
};
use serde_json::json;

fn build_handler() -> (
    IndexerHandler<InMemoryCorpusStore, InMemoryIndexStorage, RecordingInvalidator, FixedClock>,
    Arc<InMemoryIndexStorage>,
) {
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let corpus = Arc::new(InMemoryCorpusStore::new());
    corpus.insert(
        CorpusPath::parse("notes/article/inkling-ikv.md").unwrap(),
        b"---\ntitle: Inkling\n---\nSparse paging.\n".to_vec(),
        now.clone(),
    );
    let storage = Arc::new(InMemoryIndexStorage::new());
    let scope = CorpusIndexScope {
        schema_version: 1,
        bundle_key: BundleKey::parse("inkling").unwrap(),
        include_prefixes: vec![IncludePrefix::parse("notes/article/").unwrap()],
        include_paths: vec![],
        exclude_paths: vec![CorpusPath::parse("index.md").unwrap()],
        generated_at: now.clone(),
        selection_method: "test".to_owned(),
    };
    storage.set_scope(serde_json::to_vec(&scope).unwrap());

    let orchestrator = RebuildOrchestrator::new(
        corpus,
        Arc::clone(&storage),
        Arc::new(RecordingInvalidator::new(false)),
        Arc::new(FixedClock::new(now)),
        IndexerSettings {
            corpus_bucket_name: "corpus-bucket".to_owned(),
            full_rebuild_batch_threshold: 200,
            s3_fetch_concurrency: 16,
            s3_upload_concurrency: 8,
        },
    )
    .expect("orchestrator");
    (IndexerHandler::new(orchestrator), storage)
}

#[tokio::test]
async fn handler_dispatches_manual_rebuild_and_sqs_fifo_partial_failures() {
    let (handler, storage) = build_handler();

    let manual_resp = handler
        .handle_payload(
            json!({
                "mode": "full",
                "reason": "operator bootstrap",
                "prune_retired_shards": true
            }),
            "req-manual-1",
        )
        .await
        .expect("manual rebuild");
    let report: RebuildReport = serde_json::from_value(manual_resp).unwrap();
    assert_eq!(report.mode, RebuildMode::Full);
    assert_eq!(report.document_count, 1);

    let event_body = json!({
        "id": "eb-1",
        "source": "aws.s3",
        "detail-type": "Object Created",
        "time": "2026-12-05T12:01:00Z",
        "detail": {
            "bucket": { "name": "corpus-bucket" },
            "object": { "key": "corpus/notes/article/inkling-ikv.md", "etag": "\"e1\"" }
        }
    })
    .to_string();

    // Success SQS batch returns empty batchItemFailures.
    let sqs_ok = handler
        .handle_payload(
            json!({
                "Records": [
                    { "messageId": "msg-1", "body": event_body }
                ]
            }),
            "req-sqs-1",
        )
        .await
        .expect("sqs ok");
    assert_eq!(sqs_ok["batchItemFailures"], json!([]));

    // Conflict during SQS FIFO commit returns FIRST messageId to preserve FIFO ordering.
    storage.fail_next_manifest_commit_with_conflict();
    let sqs_fail = handler
        .handle_payload(
            json!({
                "Records": [
                    { "messageId": "msg-first", "body": event_body },
                    { "messageId": "msg-second", "body": event_body }
                ]
            }),
            "req-sqs-2",
        )
        .await
        .expect("sqs partial failure envelope");
    assert_eq!(
        sqs_fail["batchItemFailures"],
        json!([{ "itemIdentifier": "msg-first" }])
    );
}

#[test]
fn indexer_config_enforces_required_and_bounded_settings() {
    let mut env = BTreeMap::new();
    env.insert("CORPUS_BUCKET_NAME".to_owned(), "corpus-bucket".to_owned());
    env.insert(
        "CLOUDFRONT_DISTRIBUTION_ID".to_owned(),
        "E123456".to_owned(),
    );

    let cfg = IndexerConfig::from_map(&env).expect("valid config");
    assert_eq!(cfg.bundle_key.as_str(), "inkling");
    assert_eq!(cfg.settings.s3_fetch_concurrency, 32);

    env.insert("S3_FETCH_CONCURRENCY".to_owned(), "65".to_owned());
    assert!(IndexerConfig::from_map(&env).is_err());

    env.insert("S3_FETCH_CONCURRENCY".to_owned(), "32".to_owned());
    env.insert("FULL_REBUILD_BATCH_THRESHOLD".to_owned(), "0".to_owned());
    assert!(IndexerConfig::from_map(&env).is_err());
}
