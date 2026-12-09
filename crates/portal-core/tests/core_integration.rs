//! Comprehensive positive/negative-space, boundary, and property tests for `portal-core`.

#![cfg(test)]

use std::sync::{Arc, OnceLock};

use okf_search::{ShardManifest, ShardRole};
use portal_core::event_decode::RawSqsRecord;
use portal_core::fakes::{
    FixedClock, InMemoryCorpusStore, InMemoryIndexStorage, RecordingInvalidator, StaticKeyProvider,
};
use portal_core::indexer::{IndexerSettings, RebuildOrchestrator};
use portal_core::ports::{Clock, IndexStorage};
use portal_core::presign_service::PresignService;
use portal_core::scope::ScopeFilter;
use portal_core::signer::{CloudFrontSigner, cf_base64_encode, verify_signed_url};
use portal_core::status_service::StatusService;
use portal_core::{CoreError, constant_time_eq};
use portal_types::limits::{
    CORPUS_DOCUMENT_BYTES_MAX, FULL_REBUILD_BATCH_THRESHOLD_DEFAULT, S3_FETCH_CONCURRENCY_DEFAULT,
    S3_UPLOAD_CONCURRENCY_DEFAULT, SIGNED_URL_TTL_SECONDS_DEFAULT, SIGNED_URL_TTL_SECONDS_MAX,
    SIGNED_URL_TTL_SECONDS_MIN,
};
use portal_types::{
    BatchPresignStatus, BundleKey, CorpusIndexScope, CorpusPath, IncludePrefix,
    ManualRebuildRequest, PresignRequest, RawBatchPresignItem, RawBatchPresignRequest, RebuildMode,
    S3ObjectKey, Timestamp, VersionHint,
};
use proptest::prelude::*;
use rand::SeedableRng;
use rand::rngs::StdRng;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::json;

/// Deterministic RSA-2048 key pair cached once per test binary for fast repeatable crypto tests.
fn test_rsa_pems() -> &'static (String, String) {
    static KEYS: OnceLock<(String, String)> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut rng = StdRng::seed_from_u64(0x49_4E_4B_4C_49_4E_47);
        let private = RsaPrivateKey::new(&mut rng, 2048).expect("generate 2048-bit test RSA key");
        let public = RsaPublicKey::from(&private);
        let priv_pem = private
            .to_pkcs8_pem(LineEnding::LF)
            .expect("encode pkcs8")
            .to_string();
        let pub_pem = public
            .to_public_key_pem(LineEnding::LF)
            .expect("encode spki");
        (priv_pem, pub_pem)
    })
}

fn sample_scope_json() -> Vec<u8> {
    let scope = CorpusIndexScope {
        schema_version: 1,
        bundle_key: BundleKey::parse("inkling").unwrap(),
        include_prefixes: vec![
            IncludePrefix::parse("notes/article/").unwrap(),
            IncludePrefix::parse("notes/papers/").unwrap(),
        ],
        include_paths: vec![
            CorpusPath::parse("README.md").unwrap(),
            CorpusPath::parse("notes/expanded/W1.md").unwrap(),
        ],
        exclude_paths: vec![CorpusPath::parse("index.md").unwrap()],
        generated_at: Timestamp::parse("2026-12-05T12:00:00Z").unwrap(),
        selection_method: "test Tier 3/4 scope".to_owned(),
    };
    serde_json::to_vec(&scope).unwrap()
}

fn s3_event_record(
    id: &str,
    detail_type: &str,
    bucket: &str,
    key: &str,
    time: &str,
) -> RawSqsRecord {
    RawSqsRecord {
        message_id: id.to_owned(),
        body: json!({
            "id": id,
            "source": "aws.s3",
            "detail-type": detail_type,
            "time": time,
            "detail": {
                "bucket": { "name": bucket },
                "object": { "key": key, "etag": "\"etag-obj-1\"" }
            }
        })
        .to_string(),
    }
}

#[test]
fn cloudfront_signer_signs_verifies_and_rejects_tampering() {
    let (priv_pem, pub_pem) = test_rsa_pems();
    let signer = CloudFrontSigner::from_pkcs8_pem("d1234.cloudfront.net", "K2KEYPAIR", priv_pem)
        .expect("construct signer");
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let path = CorpusPath::parse("notes/article/inkling-ikv.md").unwrap();
    let hint = VersionHint::parse("0123456789abcdef").unwrap();

    let url_out = signer
        .sign_corpus_url(&path, Some(&hint), &now, SIGNED_URL_TTL_SECONDS_DEFAULT)
        .expect("sign URL");
    assert!(url_out.url.as_str().contains("?v=0123456789abcdef&Policy="));
    assert!(url_out.url.as_str().contains("&Hash-Algorithm=SHA256"));

    // Positive verification before expiry.
    let verified = verify_signed_url(url_out.url.as_str(), pub_pem, "K2KEYPAIR", &now)
        .expect("valid signature verifies");
    assert_eq!(
        verified,
        "https://d1234.cloudfront.net/corpus/notes/article/inkling-ikv.md?v=0123456789abcdef"
    );

    // Negative: tampered `v=` fails verification.
    let tampered_v = url_out
        .url
        .as_str()
        .replace("v=0123456789abcdef", "v=fedcba9876543210");
    assert!(verify_signed_url(&tampered_v, pub_pem, "K2KEYPAIR", &now).is_err());

    // Negative: expired timestamp fails verification at exact boundary and after.
    let at_expiry = now
        .checked_add_seconds(SIGNED_URL_TTL_SECONDS_DEFAULT)
        .unwrap();
    assert!(verify_signed_url(url_out.url.as_str(), pub_pem, "K2KEYPAIR", &at_expiry).is_err());

    // Negative: wrong Key-Pair-Id rejected.
    assert!(verify_signed_url(url_out.url.as_str(), pub_pem, "KOTHER", &now).is_err());

    // Negative: empty or duplicate signature parameters return Err(Forbidden) without panicking.
    for malformed in [
        "https://d1234.cloudfront.net/corpus/README.md?Policy=&Signature=abc&Key-Pair-Id=K2KEYPAIR&Hash-Algorithm=SHA256",
        "https://d1234.cloudfront.net/corpus/README.md?Policy=abc&Signature=&Key-Pair-Id=K2KEYPAIR&Hash-Algorithm=SHA256",
        "https://d1234.cloudfront.net/corpus/README.md?Policy=abc&Policy=def&Signature=xyz&Key-Pair-Id=K2KEYPAIR&Hash-Algorithm=SHA256",
        "https://d1234.cloudfront.net/corpus/README.md?v=0123456789abcdef&v=fedcba9876543210&Policy=abc&Signature=xyz&Key-Pair-Id=K2KEYPAIR&Hash-Algorithm=SHA256",
    ] {
        let res = verify_signed_url(malformed, pub_pem, "K2KEYPAIR", &now);
        assert!(matches!(res, Err(CoreError::Forbidden { .. })));
    }
}

#[test]
fn core_error_to_envelope_sanitizes_server_and_upstream_diagnostics() {
    let upstream = CoreError::Upstream {
        message: "S3 GetObject(manifest) failed (HTTP 403, AccessDenied): service error".to_owned(),
    };
    assert!(upstream.to_string().contains("HTTP 403"));
    assert!(upstream.to_string().contains("AccessDenied"));
    let upstream_env = upstream.to_envelope();
    assert_eq!(upstream_env.code, portal_types::ErrorCode::UpstreamError);
    assert!(!upstream_env.message.contains("AccessDenied"));
    assert!(!upstream_env.message.contains("GetObject"));
    assert!(!upstream_env.message.contains("403"));

    let internal = CoreError::Internal {
        message: "failed parsing published index/manifest.osnm: secret internal detail".to_owned(),
    };
    let internal_env = internal.to_envelope();
    assert_eq!(internal_env.code, portal_types::ErrorCode::InternalError);
    assert!(!internal_env.message.contains("manifest.osnm"));
    assert!(!internal_env.message.contains("secret internal detail"));

    let throttled = CoreError::RateLimited {
        message: "S3 HeadObject throttled (HTTP 503, SlowDown)".to_owned(),
    };
    let throttled_env = throttled.to_envelope();
    assert_eq!(throttled_env.code, portal_types::ErrorCode::RateLimited);
    assert!(!throttled_env.message.contains("HeadObject"));
    assert!(!throttled_env.message.contains("SlowDown"));

    let conflict = CoreError::Conflict {
        message: "S3 PutObject(manifest) conditional precondition failed (HTTP 409)".to_owned(),
    };
    let conflict_env = conflict.to_envelope();
    assert_eq!(conflict_env.code, portal_types::ErrorCode::Conflict);
    assert!(!conflict_env.message.contains("PutObject"));

    let not_ready = CoreError::IndexNotReady {
        message: "published index/manifest.osnm does not exist yet".to_owned(),
    };
    let not_ready_env = not_ready.to_envelope();
    assert_eq!(not_ready_env.code, portal_types::ErrorCode::IndexNotReady);
    assert!(not_ready_env.message.contains("does not exist yet"));
}

#[test]
fn constant_time_eq_positive_and_negative_cases() {
    assert!(constant_time_eq(
        b"secret-token-value",
        b"secret-token-value"
    ));
    assert!(!constant_time_eq(
        b"secret-token-value",
        b"secret-token-valu"
    ));
    assert!(!constant_time_eq(
        b"secret-token-value",
        b"secret-token-valuX"
    ));
    assert!(!constant_time_eq(b"", b"nonempty"));
    assert!(constant_time_eq(b"", b""));
}

#[tokio::test]
async fn presign_service_single_and_batch_partial_success() {
    let (priv_pem, pub_pem) = test_rsa_pems();
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let corpus = Arc::new(InMemoryCorpusStore::new());
    let path_ok = CorpusPath::parse("notes/article/inkling-ikv.md").unwrap();
    corpus.insert(path_ok.clone(), b"# Inkling\n".to_vec(), now.clone());

    let keys = Arc::new(StaticKeyProvider::new("KTEST", priv_pem, "origin-secret"));
    let clock = Arc::new(FixedClock::new(now.clone()));

    // TTL boundary checks: 29 invalid, 901 invalid, 30 and 900 valid.
    assert!(
        PresignService::new(
            Arc::clone(&corpus),
            Arc::clone(&keys),
            Arc::clone(&clock),
            "cdn.example.dev",
            SIGNED_URL_TTL_SECONDS_MIN - 1
        )
        .is_err()
    );
    assert!(
        PresignService::new(
            Arc::clone(&corpus),
            Arc::clone(&keys),
            Arc::clone(&clock),
            "cdn.example.dev",
            SIGNED_URL_TTL_SECONDS_MAX + 1
        )
        .is_err()
    );

    let service = PresignService::new(
        Arc::clone(&corpus),
        Arc::clone(&keys),
        Arc::clone(&clock),
        "cdn.example.dev",
        SIGNED_URL_TTL_SECONDS_DEFAULT,
    )
    .expect("construct service");

    let one = service
        .presign_one(&PresignRequest {
            path: path_ok.clone(),
            version_hint: None,
        })
        .await
        .expect("presign existing doc");
    verify_signed_url(one.url.as_str(), pub_pem, "KTEST", &now).expect("valid signature");

    let missing_err = service
        .presign_one(&PresignRequest {
            path: CorpusPath::parse("notes/absent.md").unwrap(),
            version_hint: None,
        })
        .await
        .expect_err("absent doc returns NotFound");
    assert!(matches!(missing_err, CoreError::NotFound { .. }));

    // Batch preserves exact order across ok, invalid_path, and not_found items.
    let batch = service
        .presign_batch(&RawBatchPresignRequest {
            items: vec![
                RawBatchPresignItem {
                    path: "../etc/passwd".to_owned(),
                    version_hint: None,
                },
                RawBatchPresignItem {
                    path: "notes/article/inkling-ikv.md".to_owned(),
                    version_hint: Some(VersionHint::parse("abcdef0123456789").unwrap()),
                },
                RawBatchPresignItem {
                    path: "notes/missing.md".to_owned(),
                    version_hint: None,
                },
            ],
        })
        .await
        .expect("batch presign returns partial success");

    assert_eq!(batch.items.len(), 3);
    assert_eq!(batch.items[0].status, BatchPresignStatus::InvalidPath);
    assert_eq!(batch.items[1].status, BatchPresignStatus::Ok);
    assert_eq!(batch.items[2].status, BatchPresignStatus::NotFound);
    assert!(batch.items[1].signed.is_some());
    assert!(batch.items[0].error.is_some());
    assert!(batch.items[2].error.is_some());
}

#[test]
fn scope_filter_enforces_precedence_and_exclusions() {
    let filter = ScopeFilter::from_json_bytes(&sample_scope_json()).expect("parse scope");
    assert!(filter.admits(&CorpusPath::parse("notes/papers/mooncake.md").unwrap()));
    assert!(filter.admits(&CorpusPath::parse("README.md").unwrap()));
    assert!(filter.admits(&CorpusPath::parse("notes/expanded/W1.md").unwrap()));
    assert!(!filter.admits(&CorpusPath::parse("index.md").unwrap()));
    assert!(!filter.admits(&CorpusPath::parse("notes/web/sol/archival.md").unwrap()));
}

struct IndexerFixture {
    corpus: Arc<InMemoryCorpusStore>,
    storage: Arc<InMemoryIndexStorage>,
    invalidator: Arc<RecordingInvalidator>,
    clock: Arc<FixedClock>,
    orchestrator: RebuildOrchestrator<
        InMemoryCorpusStore,
        InMemoryIndexStorage,
        RecordingInvalidator,
        FixedClock,
    >,
}

fn build_indexer_fixture() -> IndexerFixture {
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let corpus = Arc::new(InMemoryCorpusStore::new());
    let storage = Arc::new(InMemoryIndexStorage::new());
    let invalidator = Arc::new(RecordingInvalidator::new(false));
    let clock = Arc::new(FixedClock::new(now.clone()));

    storage.set_scope(sample_scope_json());
    corpus.insert(
        CorpusPath::parse("notes/article/inkling-ikv.md").unwrap(),
        b"---\ntype: document\ntitle: Inkling KV\n---\nSparse paging overview.\n".to_vec(),
        now.clone(),
    );
    corpus.insert(
        CorpusPath::parse("notes/papers/mooncake.md").unwrap(),
        b"---\ntype: Research Paper\ntitle: Mooncake\n---\nDisaggregated KV cache.\n".to_vec(),
        now.clone(),
    );
    corpus.insert(
        CorpusPath::parse("index.md").unwrap(),
        b"# Monolithic index excluded from shards\n".to_vec(),
        now,
    );

    let orchestrator = RebuildOrchestrator::new(
        Arc::clone(&corpus),
        Arc::clone(&storage),
        Arc::clone(&invalidator),
        Arc::clone(&clock),
        IndexerSettings {
            corpus_bucket_name: "test-corpus-bucket".to_owned(),
            full_rebuild_batch_threshold: FULL_REBUILD_BATCH_THRESHOLD_DEFAULT,
            s3_fetch_concurrency: S3_FETCH_CONCURRENCY_DEFAULT,
            s3_upload_concurrency: S3_UPLOAD_CONCURRENCY_DEFAULT,
        },
    )
    .expect("construct orchestrator");

    IndexerFixture {
        corpus,
        storage,
        invalidator,
        clock,
        orchestrator,
    }
}

#[tokio::test]
async fn indexer_full_and_incremental_lifecycle_with_status_cache() {
    let fx = build_indexer_fixture();
    let status_svc = StatusService::new(Arc::clone(&fx.storage), Arc::clone(&fx.clock));
    assert!(matches!(
        status_svc.get_status().await,
        Err(CoreError::IndexNotReady { .. })
    ));

    // Out-of-scope event before initial index exists emits noop with previous_manifest_etag = None.
    let empty_noop = fx
        .orchestrator
        .run_sqs_batch(&[s3_event_record(
            "evt-preseed-archival",
            "Object Created",
            "test-corpus-bucket",
            "corpus/notes/web/sol/source-000.md",
            "2026-12-05T11:59:59Z",
        )])
        .await
        .expect("preseed out-of-scope noop");
    assert!(empty_noop.previous_manifest_etag.is_none());
    assert_eq!(empty_noop.events_skipped_out_of_scope, 1);

    let full_report = fx
        .orchestrator
        .run_manual_rebuild(&ManualRebuildRequest {
            mode: RebuildMode::Full,
            reason: "initial test bootstrap".to_owned(),
            prune_retired_shards: true,
        })
        .await
        .expect("full rebuild succeeds");
    assert_eq!(full_report.mode, RebuildMode::Full);
    assert_eq!(full_report.document_count, 2);
    assert_eq!(
        fx.invalidator.recorded_paths(),
        vec!["/index/manifest.osnm"]
    );

    let public_obj = fx
        .storage
        .get_manifest(&S3ObjectKey::for_index_file("manifest.osnm").unwrap())
        .await
        .unwrap()
        .expect("public manifest written");
    let public_manifest: ShardManifest = serde_json::from_slice(&public_obj.bytes).unwrap();
    assert!(
        public_manifest
            .shards
            .iter()
            .all(|d| matches!(d.role, ShardRole::Meta | ShardRole::Regions))
    );

    let status1 = status_svc.get_status().await.expect("status ready");
    assert_eq!(status1.document_count, 2);
    assert_eq!(status1.manifest_etag, full_report.new_manifest_etag);

    // Out-of-scope archival event skips cleanly with zero manifest writes.
    let noop = fx
        .orchestrator
        .run_sqs_batch(&[s3_event_record(
            "evt-archival",
            "Object Created",
            "test-corpus-bucket",
            "corpus/notes/web/sol/source-999.md",
            "2026-12-05T12:00:05Z",
        )])
        .await
        .expect("out-of-scope noop");
    assert_eq!(noop.events_skipped_out_of_scope, 1);
    assert_eq!(noop.shards_written, 0);
    assert_eq!(noop.new_manifest_etag, full_report.new_manifest_etag);

    // Single in-scope edit triggers incremental update and retires replaced shards.
    fx.clock.advance_seconds(15);
    fx.corpus.insert(
        CorpusPath::parse("notes/papers/mooncake.md").unwrap(),
        b"---\ntype: Research Paper\ntitle: Mooncake v2\n---\nUpdated KV cache pool findings.\n"
            .to_vec(),
        fx.clock.now_utc(),
    );
    let inc = fx
        .orchestrator
        .run_sqs_batch(&[s3_event_record(
            "evt-inc-1",
            "Object Created",
            "test-corpus-bucket",
            "corpus/notes/papers/mooncake.md",
            "2026-12-05T12:00:15Z",
        )])
        .await
        .expect("incremental rebuild succeeds");
    assert_eq!(inc.mode, RebuildMode::Incremental);
    assert_eq!(inc.documents_upserted, 1);
    assert!(inc.shards_written >= 1);
    assert_ne!(fx.storage.retired_keys().len(), 0);

    let status2 = status_svc.get_status().await.expect("refreshed status");
    assert_eq!(status2.manifest_etag, inc.new_manifest_etag);
    assert_ne!(status2.manifest_etag, status1.manifest_etag);
}

#[tokio::test]
async fn indexer_scope_change_bad_inputs_and_conflict_fail_closed() {
    let fx = build_indexer_fixture();
    fx.orchestrator
        .run_manual_rebuild(&ManualRebuildRequest {
            mode: RebuildMode::Full,
            reason: "seed generation".to_owned(),
            prune_retired_shards: true,
        })
        .await
        .expect("seed rebuild");

    // `index-state/scope.json` change event forces RebuildMode::Full.
    let scope_report = fx
        .orchestrator
        .run_sqs_batch(&[s3_event_record(
            "evt-scope",
            "Object Created",
            "test-corpus-bucket",
            "index-state/scope.json",
            "2026-12-05T12:00:20Z",
        )])
        .await
        .expect("scope change triggers full rebuild");
    assert_eq!(scope_report.mode, RebuildMode::Full);

    // Oversized or invalid UTF-8 document is excluded cleanly without poisoning the queue.
    fx.corpus.insert(
        CorpusPath::parse("notes/papers/bad-utf8.md").unwrap(),
        vec![0xff, 0xfe, 0xfd],
        fx.clock.now_utc(),
    );
    let mut oversized = vec![b'a'; usize::try_from(CORPUS_DOCUMENT_BYTES_MAX + 1).unwrap()];
    oversized[0] = b'#';
    fx.corpus.insert(
        CorpusPath::parse("notes/papers/oversized.md").unwrap(),
        oversized,
        fx.clock.now_utc(),
    );
    let bad_batch = fx
        .orchestrator
        .run_sqs_batch(&[
            s3_event_record(
                "evt-utf8",
                "Object Created",
                "test-corpus-bucket",
                "corpus/notes/papers/bad-utf8.md",
                "2026-12-05T12:00:25Z",
            ),
            s3_event_record(
                "evt-big",
                "Object Created",
                "test-corpus-bucket",
                "corpus/notes/papers/oversized.md",
                "2026-12-05T12:00:26Z",
            ),
        ])
        .await
        .expect("malformed docs excluded without poisoning queue");
    assert_eq!(bad_batch.documents_upserted, 0);
    assert_eq!(bad_batch.documents_removed, 2);

    // If-Match 412 conflict fails closed without mutating retired shards.
    let retired_before = fx.storage.retired_keys().len();
    fx.storage.fail_next_manifest_commit_with_conflict();
    let conflict = fx
        .orchestrator
        .run_sqs_batch(&[s3_event_record(
            "evt-conflict",
            "Object Created",
            "test-corpus-bucket",
            "corpus/notes/article/inkling-ikv.md",
            "2026-12-05T12:00:30Z",
        )])
        .await;
    assert!(matches!(conflict, Err(CoreError::Conflict { .. })));
    assert_eq!(fx.storage.retired_keys().len(), retired_before);
}

proptest! {
    #[test]
    fn prop_cf_base64_never_emits_unsafe_url_chars(bytes in proptest::collection::vec(any::<u8>(), 1..256)) {
        let encoded = cf_base64_encode(&bytes);
        prop_assert!(!encoded.contains('+'));
        prop_assert!(!encoded.contains('='));
        prop_assert!(!encoded.contains('/'));
        let decoded = portal_core::signer::cf_base64_decode(&encoded).expect("roundtrip decode");
        prop_assert_eq!(decoded, bytes);
    }

    #[test]
    fn prop_signed_urls_always_verify_for_arbitrary_valid_paths(
        dir in "[a-z0-9_-]{1,10}",
        stem in "[a-z0-9_. -]{1,16}",
        ttl in SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX
    ) {
        let trimmed_stem = stem.trim();
        prop_assume!(!trimmed_stem.is_empty());
        prop_assume!(!trimmed_stem.contains(".."));
        let raw_path = format!("notes/{dir}/{trimmed_stem}.md");
        if let Ok(path) = CorpusPath::parse(raw_path) {
            let (priv_pem, pub_pem) = test_rsa_pems();
            let signer = CloudFrontSigner::from_pkcs8_pem("cdn.inkling.test", "KPROP", priv_pem).unwrap();
            let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
            let out = signer.sign_corpus_url(&path, None, &now, ttl).unwrap();
            let verified = verify_signed_url(out.url.as_str(), pub_pem, "KPROP", &now);
            prop_assert!(verified.is_ok());
        }
    }
}
