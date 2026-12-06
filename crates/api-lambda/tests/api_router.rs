//! Security-boundary, routing, and configuration tests for `api-lambda`.

#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use api_lambda::config::ApiConfig;
use api_lambda::router::ApiRouter;
use http::Method;
use lambda_http::{Body, Request};
use portal_core::fakes::{
    FixedClock, InMemoryCorpusStore, InMemoryIndexStorage, StaticKeyProvider,
};
use portal_core::presign_service::PresignService;
use portal_core::signer::verify_signed_url;
use portal_core::status_service::StatusService;
use portal_types::limits::{API_REQUEST_BODY_BYTES_MAX, SIGNED_URL_TTL_SECONDS_DEFAULT};
use portal_types::{
    BatchPresignResponse, BatchPresignStatus, CorpusPath, ErrorCode, ErrorEnvelope, HealthResponse,
    PresignResponse, Timestamp,
};
use rand::SeedableRng;
use rand::rngs::StdRng;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::json;

const TEST_ORIGIN_SECRET: &str = "super-secret-origin-verify-token-999";

fn test_rsa_pems() -> &'static (String, String) {
    static KEYS: OnceLock<(String, String)> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut rng = StdRng::seed_from_u64(0xAA_BB_CC_DD_11_22_33_44);
        let private = RsaPrivateKey::new(&mut rng, 2048).expect("generate test RSA key");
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

fn build_test_router()
-> ApiRouter<InMemoryCorpusStore, InMemoryIndexStorage, StaticKeyProvider, FixedClock> {
    let (priv_pem, _) = test_rsa_pems();
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let corpus = Arc::new(InMemoryCorpusStore::new());
    corpus.insert(
        CorpusPath::parse("notes/article/inkling-ikv.md").unwrap(),
        b"---\ntitle: Inkling KV\n---\nBody prose.\n".to_vec(),
        now.clone(),
    );
    let storage = Arc::new(InMemoryIndexStorage::new());
    let keys = Arc::new(StaticKeyProvider::new(
        "KAPIKEY",
        priv_pem,
        TEST_ORIGIN_SECRET,
    ));
    let clock = Arc::new(FixedClock::new(now));
    let presign = PresignService::new(
        corpus,
        Arc::clone(&keys),
        Arc::clone(&clock),
        "portal.cloudfront.net",
        SIGNED_URL_TTL_SECONDS_DEFAULT,
    )
    .expect("presign service");
    let status = StatusService::new(storage, Arc::clone(&clock));
    ApiRouter::new(presign, status, keys, clock, "0.1.0")
}

fn make_request(method: Method, uri: &str, origin_header: Option<&str>, body: Body) -> Request {
    let mut builder = http::Request::builder().method(method).uri(uri);
    if let Some(secret) = origin_header {
        builder = builder.header("X-Origin-Verify", secret);
    }
    builder.body(body).expect("build request")
}

fn body_text(body: &Body) -> &str {
    match body {
        Body::Text(s) => s.as_str(),
        _ => panic!("expected text JSON body"),
    }
}

#[tokio::test]
async fn origin_verify_rejects_missing_empty_truncated_and_wrong_headers() {
    let router = build_test_router();
    let cases = [
        None,
        Some(""),
        Some(&TEST_ORIGIN_SECRET[..10]),
        Some("completely-wrong-token"),
    ];
    for header in cases {
        let req = make_request(Method::GET, "/api/v1/health", header, Body::Empty);
        let resp = router.handle(&req, "req-sec-1").await;
        assert_eq!(resp.status().as_u16(), 403);
        let raw = body_text(resp.body());
        assert!(!raw.contains(TEST_ORIGIN_SECRET));
        let env: ErrorEnvelope = serde_json::from_str(raw).unwrap();
        assert_eq!(env.code, ErrorCode::Forbidden);
        assert_eq!(env.request_id.as_deref(), Some("req-sec-1"));
    }

    // Multiple X-Origin-Verify headers must be rejected even if the first matches.
    let dup_req = http::Request::builder()
        .method(Method::GET)
        .uri("/api/v1/health")
        .header("X-Origin-Verify", TEST_ORIGIN_SECRET)
        .header("X-Origin-Verify", "second-value")
        .body(Body::Empty)
        .expect("build duplicate header request");
    let dup_resp = router.handle(&dup_req, "req-sec-dup").await;
    assert_eq!(dup_resp.status().as_u16(), 403);
}

#[tokio::test]
async fn health_status_and_method_routing_boundaries() {
    let router = build_test_router();

    let health_req = make_request(
        Method::GET,
        "/api/v1/health",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    let health_resp = router.handle(&health_req, "req-h1").await;
    assert_eq!(health_resp.status().as_u16(), 200);
    assert_eq!(
        health_resp.headers().get("cache-control").unwrap(),
        "no-store"
    );
    let health: HealthResponse = serde_json::from_str(body_text(health_resp.body())).unwrap();
    assert_eq!(health.status, "ok");

    let wrong_method = make_request(
        Method::POST,
        "/api/v1/health",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    assert_eq!(
        router
            .handle(&wrong_method, "req-m1")
            .await
            .status()
            .as_u16(),
        405
    );

    let unknown = make_request(
        Method::GET,
        "/api/v1/does-not-exist",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    assert_eq!(
        router.handle(&unknown, "req-u1").await.status().as_u16(),
        404
    );

    let status_req = make_request(
        Method::GET,
        "/api/v1/index/status",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    let status_resp = router.handle(&status_req, "req-s1").await;
    assert_eq!(status_resp.status().as_u16(), 503);
    let env: ErrorEnvelope = serde_json::from_str(body_text(status_resp.body())).unwrap();
    assert_eq!(env.code, ErrorCode::IndexNotReady);
}

#[tokio::test]
async fn presign_get_and_post_enforce_bounds_and_verify_rsa_signatures() {
    let (_, pub_pem) = test_rsa_pems();
    let now = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let router = build_test_router();

    // Valid GET presign with version hint.
    let get_ok = make_request(
        Method::GET,
        "/api/v1/documents/presign?path=notes/article/inkling-ikv.md&v=0123456789abcdef",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    let resp = router.handle(&get_ok, "req-p1").await;
    assert_eq!(resp.status().as_u16(), 200);
    let signed: PresignResponse = serde_json::from_str(body_text(resp.body())).unwrap();
    verify_signed_url(signed.url.as_str(), pub_pem, "KAPIKEY", &now).expect("RSA signature valid");

    // Traversal path returns 400 invalid_path.
    let get_bad = make_request(
        Method::GET,
        "/api/v1/documents/presign?path=../secret.md",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    let bad_resp = router.handle(&get_bad, "req-p2").await;
    assert_eq!(bad_resp.status().as_u16(), 400);
    let bad_env: ErrorEnvelope = serde_json::from_str(body_text(bad_resp.body())).unwrap();
    assert_eq!(bad_env.code, ErrorCode::InvalidPath);

    // Duplicate query parameters must return 400 invalid_request.
    let dup_path = make_request(
        Method::GET,
        "/api/v1/documents/presign?path=notes/article/inkling-ikv.md&path=README.md",
        Some(TEST_ORIGIN_SECRET),
        Body::Empty,
    );
    assert_eq!(
        router.handle(&dup_path, "req-p2b").await.status().as_u16(),
        400
    );

    // Oversized POST body returns 413 payload_too_large.
    let big_body = "x".repeat(API_REQUEST_BODY_BYTES_MAX + 1);
    let post_big = make_request(
        Method::POST,
        "/api/v1/documents/presign",
        Some(TEST_ORIGIN_SECRET),
        Body::Text(big_body),
    );
    let big_resp = router.handle(&post_big, "req-p3").await;
    assert_eq!(big_resp.status().as_u16(), 413);

    // Valid partial-success batch POST returns 200.
    let batch_json = json!({
        "items": [
            { "path": "notes/article/inkling-ikv.md" },
            { "path": "notes/missing.md" },
            { "path": "../evil.md" }
        ]
    })
    .to_string();
    let post_ok = make_request(
        Method::POST,
        "/api/v1/documents/presign",
        Some(TEST_ORIGIN_SECRET),
        Body::Text(batch_json),
    );
    let batch_resp = router.handle(&post_ok, "req-p4").await;
    assert_eq!(batch_resp.status().as_u16(), 200);
    let parsed: BatchPresignResponse = serde_json::from_str(body_text(batch_resp.body())).unwrap();
    assert_eq!(parsed.items[0].status, BatchPresignStatus::Ok);
    assert_eq!(parsed.items[1].status, BatchPresignStatus::NotFound);
    assert_eq!(parsed.items[2].status, BatchPresignStatus::InvalidPath);

    // Structural error (empty items) returns 400.
    let post_empty = make_request(
        Method::POST,
        "/api/v1/documents/presign",
        Some(TEST_ORIGIN_SECRET),
        Body::Text(r#"{"items":[]}"#.to_owned()),
    );
    assert_eq!(
        router.handle(&post_empty, "req-p5").await.status().as_u16(),
        400
    );
}

#[test]
fn api_config_validates_required_vars_and_ttl_bounds() {
    let mut env = BTreeMap::new();
    env.insert("CORPUS_BUCKET_NAME".to_owned(), "corpus-bucket".to_owned());
    env.insert(
        "CLOUDFRONT_DOMAIN".to_owned(),
        "d123.cloudfront.net".to_owned(),
    );
    env.insert("CLOUDFRONT_KEY_PAIR_ID".to_owned(), "K123".to_owned());
    env.insert(
        "SIGNING_KEY_SECRET_ARN".to_owned(),
        "arn:aws:secretsmanager:us-east-1:1:secret:k".to_owned(),
    );
    env.insert(
        "ORIGIN_VERIFY_SECRET_ARN".to_owned(),
        "arn:aws:secretsmanager:us-east-1:1:secret:o".to_owned(),
    );

    let cfg = ApiConfig::from_map(&env).expect("valid config");
    assert_eq!(cfg.signed_url_ttl_seconds, SIGNED_URL_TTL_SECONDS_DEFAULT);

    env.insert("SIGNED_URL_TTL_SECONDS".to_owned(), "29".to_owned());
    assert!(ApiConfig::from_map(&env).is_err());

    env.insert("SIGNED_URL_TTL_SECONDS".to_owned(), "901".to_owned());
    assert!(ApiConfig::from_map(&env).is_err());

    env.insert("SIGNED_URL_TTL_SECONDS".to_owned(), "300".to_owned());
    env.insert(
        "CLOUDFRONT_DOMAIN".to_owned(),
        "https://d123.cloudfront.net".to_owned(),
    );
    assert!(ApiConfig::from_map(&env).is_err());
}
