//! JSON Schema contract compliance, boundary, and property tests for `portal-types`.

#![cfg(test)]

use std::fs;
use std::path::PathBuf;

use jsonschema::{Registry, Resource, Validator};
use portal_types::limits::{
    CORPUS_PATH_BYTES_MAX, INDEX_SCOPE_DOCS_MAX, INDEX_SCOPE_EXCLUDES_MAX, PRESIGN_BATCH_ITEMS_MAX,
    SIGNED_URL_TTL_SECONDS_MAX, SIGNED_URL_TTL_SECONDS_MIN,
};
use portal_types::{
    AbsoluteUrl, BatchPresignItem, BatchPresignRequest, BatchPresignResponse, BatchPresignStatus,
    BundleKey, ContentHash, CorpusChangeEvent, CorpusChangeKind, CorpusDocumentMeta,
    CorpusIndexScope, CorpusPath, ErrorCode, ErrorEnvelope, HealthResponse, IncludePrefix,
    IndexStatusResponse, IndexVersionSummary, ManualRebuildRequest, PresignRequest,
    PresignResponse, RawBatchPresignItem, RawBatchPresignRequest, RebuildMode, RebuildReport,
    S3ObjectKey, S3Prefix, Timestamp, VersionHint,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn validator_for_def(def_name: &str) -> Validator {
    let root = workspace_root();
    let global_raw = fs::read_to_string(root.join(".specs/canonical-types.schema.json"))
        .expect("read global schema");
    let portal_raw =
        fs::read_to_string(root.join(".specs/portal/specs/canonical-types.schema.json"))
            .expect("read portal schema");

    let global_json: Value = serde_json::from_str(&global_raw).expect("parse global schema");
    let portal_json: Value = serde_json::from_str(&portal_raw).expect("parse portal schema");

    let wrapper = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$ref": format!("https://inkling-research-graph.dev/schemas/portal-canonical-types.schema.json#/$defs/{def_name}")
    });

    let registry = Registry::new()
        .add(
            "https://inkling-research-graph.dev/schemas/canonical-types.schema.json",
            Resource::from_contents(global_json),
        )
        .expect("register global schema")
        .add(
            "https://inkling-research-graph.dev/schemas/portal-canonical-types.schema.json",
            Resource::from_contents(portal_json),
        )
        .expect("register portal schema")
        .prepare()
        .expect("prepare registry");

    jsonschema::draft202012::options()
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&wrapper)
        .expect("build jsonschema validator")
}

fn validator_for_global_def(def_name: &str) -> Validator {
    let root = workspace_root();
    let global_raw = fs::read_to_string(root.join(".specs/canonical-types.schema.json"))
        .expect("read global schema");
    let global_json: Value = serde_json::from_str(&global_raw).expect("parse global schema");
    let wrapper = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$ref": format!("https://inkling-research-graph.dev/schemas/canonical-types.schema.json#/$defs/{def_name}")
    });

    let registry = Registry::new()
        .add(
            "https://inkling-research-graph.dev/schemas/canonical-types.schema.json",
            Resource::from_contents(global_json),
        )
        .expect("register global schema")
        .prepare()
        .expect("prepare global registry");

    jsonschema::draft202012::options()
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&wrapper)
        .expect("build global jsonschema validator")
}

fn assert_valid(validator: &Validator, value: &impl serde::Serialize) {
    let json = serde_json::to_value(value).expect("serialize");
    if let Err(err) = validator.validate(&json) {
        panic!("schema validation failed: {err}\npayload: {json}");
    }
}

#[test]
fn corpus_path_positive_and_negative_space_matrix() {
    let validator = validator_for_def("CorpusPath");

    for valid in [
        "index.md",
        "README.md",
        "notes/article/inkling-ikv.md",
        "notes/web/sol/source-9098cc786d392c51.md",
    ] {
        let parsed = CorpusPath::parse(valid).expect("valid corpus path");
        assert_eq!(parsed.as_str(), valid);
        assert_valid(&validator, &parsed);
    }

    // Exact boundary: 1,024 bytes valid, 1,025 bytes rejected.
    let prefix = "notes/";
    let suffix = ".md";
    let at_limit = format!(
        "{prefix}{}{suffix}",
        "a".repeat(CORPUS_PATH_BYTES_MAX - prefix.len() - suffix.len())
    );
    assert_eq!(at_limit.len(), CORPUS_PATH_BYTES_MAX);
    assert!(CorpusPath::parse(&at_limit).is_ok());

    let over_limit = format!(
        "{prefix}{}{suffix}",
        "a".repeat(CORPUS_PATH_BYTES_MAX - prefix.len() - suffix.len() + 1)
    );
    assert_eq!(over_limit.len(), CORPUS_PATH_BYTES_MAX + 1);
    assert!(CorpusPath::parse(&over_limit).is_err());

    // Mandatory negative-space cases from Spec 06.
    for invalid in [
        "",
        ".md",
        "notes/.md",
        "/notes/article/inkling-ikv.md",
        "../etc/passwd",
        "../secret.md",
        "notes/../secret.md",
        "notes/./secret.md",
        "./index.md",
        "%2e%2e/secret.md",
        "notes/%2E%2E/secret.md",
        "notes/%2fsecret.md",
        "notes/%5csecret.md",
        "notes\\article\\a.md",
        "notes//article/a.md",
        "notes/null\0byte.md",
        "notes/ctrl\x1f.md",
        "notes/file.txt",
        "notes/file.MD",
        "index/meta-00.osns",
        "notes/trailing/",
    ] {
        assert!(
            CorpusPath::parse(invalid).is_err(),
            "expected invalid CorpusPath to be rejected: {invalid:?}"
        );
    }
}

#[test]
fn s3_object_key_prefix_boundaries() {
    let validator = validator_for_def("S3ObjectKey");

    let corpus_key = CorpusPath::parse("notes/papers/kvcomm.md")
        .unwrap()
        .to_s3_corpus_key();
    assert_eq!(corpus_key.prefix(), S3Prefix::Corpus);
    assert_eq!(
        corpus_key.strip_corpus_path().unwrap().as_str(),
        "notes/papers/kvcomm.md"
    );
    assert_valid(&validator, &corpus_key);

    let index_key = S3ObjectKey::for_index_file("manifest.osnm").unwrap();
    assert_eq!(index_key.prefix(), S3Prefix::Index);
    assert!(index_key.strip_corpus_path().is_err());
    assert_valid(&validator, &index_key);

    let state_key = S3ObjectKey::for_index_state_file("scope.json").unwrap();
    assert_eq!(state_key.prefix(), S3Prefix::IndexState);
    assert_valid(&validator, &state_key);

    for bad in [
        "web/index.html",
        "corpus/../index-state/scope.json",
        "index/",
        "corpus/a//b.md",
        "index-state/a\\b",
    ] {
        assert!(
            S3ObjectKey::parse(bad).is_err(),
            "expected rejection: {bad}"
        );
    }
}

#[test]
fn api_wire_dtos_conform_to_json_schema() {
    let ts = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let hash = ContentHash::parse(format!("blake3:{}", "a".repeat(64))).unwrap();
    let hint = hash.to_version_hint();
    assert_eq!(hint.as_str(), "aaaaaaaaaaaaaaaa");
    let path = CorpusPath::parse("notes/article/inkling-ikv.md").unwrap();

    let health = HealthResponse::ok("0.1.0", ts.clone());
    assert_valid(&validator_for_def("HealthResponse"), &health);

    let status = IndexStatusResponse {
        manifest_url: "/index/manifest.osnm".to_owned(),
        manifest_etag: "etag-123".to_owned(),
        generation_id: "g-1764936000-1".to_owned(),
        published_at: ts.clone(),
        shard_count: 2,
        meta_shards: 2,
        regions_shards: 2,
        document_count: 818,
        concept_count: 817,
        versions: IndexVersionSummary {
            okf_profile: "0.2".to_owned(),
            parser_extraction: 1,
            metadata_policy: 1,
            analyzer_chunker: 1,
            snapshot_format: 1,
            wire_schema: 1,
        },
    };
    status.validate().unwrap();
    assert_valid(&validator_for_def("IndexStatusResponse"), &status);

    let meta = CorpusDocumentMeta {
        bundle_key: BundleKey::parse("inkling").unwrap(),
        relative_path: path.clone(),
        s3_key: path.to_s3_corpus_key(),
        etag: "abc123".to_owned(),
        byte_len: 4096,
        last_modified: ts.clone(),
        source_hash: Some(hash),
    };
    assert_valid(&validator_for_def("CorpusDocumentMeta"), &meta);

    let presign_request = PresignRequest {
        path: path.clone(),
        version_hint: Some(hint.clone()),
    };
    assert_valid(&validator_for_def("PresignRequest"), &presign_request);

    let presign_response = PresignResponse {
        path,
        url: AbsoluteUrl::parse(
            "https://d111111abcdef8.cloudfront.net/corpus/notes/article/inkling-ikv.md?v=aaaaaaaaaaaaaaaa&Policy=abc&Signature=def&Key-Pair-Id=K123&Hash-Algorithm=SHA256",
        )
        .unwrap(),
        expires_at: ts.checked_add_seconds(300).unwrap(),
        ttl_seconds: 300,
        content_length: 4096,
        etag: "abc123".to_owned(),
        version_hint: Some(hint),
    };
    presign_response.validate().unwrap();
    assert_valid(&validator_for_def("PresignResponse"), &presign_response);

    let batch_request = BatchPresignRequest {
        items: vec![presign_request],
    };
    batch_request.validate().unwrap();
    assert_valid(&validator_for_def("BatchPresignRequest"), &batch_request);

    let batch_response = BatchPresignResponse {
        items: vec![
            BatchPresignItem::ok(presign_response),
            BatchPresignItem::err(
                "notes/missing.md",
                BatchPresignStatus::NotFound,
                ErrorEnvelope::new(ErrorCode::NotFound, "object not found"),
            ),
            BatchPresignItem::err(
                "../evil.md",
                BatchPresignStatus::InvalidPath,
                ErrorEnvelope::new(ErrorCode::InvalidPath, "traversal rejected"),
            ),
        ],
        issued_at: ts,
    };
    assert_valid(&validator_for_def("BatchPresignResponse"), &batch_response);
}

#[test]
fn indexer_and_error_dtos_conform_to_json_schema() {
    let ts = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let path = CorpusPath::parse("notes/article/inkling-ikv.md").unwrap();

    let scope = CorpusIndexScope {
        schema_version: 1,
        bundle_key: BundleKey::parse("inkling").unwrap(),
        include_prefixes: vec![IncludePrefix::parse("notes/papers/").unwrap()],
        include_paths: vec![CorpusPath::parse("README.md").unwrap()],
        exclude_paths: vec![CorpusPath::parse("index.md").unwrap()],
        generated_at: ts.clone(),
        selection_method: "okf-search 12-facet RRF + seed relation traversal (Tier 3/4)".to_owned(),
    };
    scope.validate().unwrap();
    assert_valid(&validator_for_def("CorpusIndexScope"), &scope);

    let change = CorpusChangeEvent {
        kind: CorpusChangeKind::Upsert,
        s3_key: path.to_s3_corpus_key(),
        relative_path: path,
        etag: Some("etag-1".to_owned()),
        event_time: ts.clone(),
        sequence_id: "evt-001".to_owned(),
    };
    assert_valid(&validator_for_def("CorpusChangeEvent"), &change);

    let manual = ManualRebuildRequest {
        mode: RebuildMode::Full,
        reason: "initial corpus bootstrap".to_owned(),
        prune_retired_shards: true,
    };
    manual.validate().unwrap();
    assert_valid(&validator_for_def("ManualRebuildRequest"), &manual);

    let report = RebuildReport {
        mode: RebuildMode::Incremental,
        generation_id: "g-1764936000-2".to_owned(),
        previous_manifest_etag: Some("etag-prev".to_owned()),
        new_manifest_etag: "etag-new".to_owned(),
        events_received: 3,
        events_skipped_out_of_scope: 1,
        documents_upserted: 2,
        documents_removed: 0,
        shards_written: 3,
        shards_reused: 3,
        shards_retired: 3,
        document_count: 818,
        duration_ms: 190,
        completed_at: ts,
    };
    assert_valid(&validator_for_def("RebuildReport"), &report);

    let err_env = ErrorEnvelope::new(ErrorCode::Forbidden, "origin verification failed")
        .with_request_id("req-42");
    assert_valid(&validator_for_global_def("ErrorEnvelope"), &err_env);
}

#[test]
fn boundary_values_for_batch_ttl_and_scope_limits() {
    let ts = Timestamp::parse("2026-12-05T12:00:00Z").unwrap();
    let path = CorpusPath::parse("README.md").unwrap();
    let url = AbsoluteUrl::parse("https://example.cloudfront.net/corpus/README.md").unwrap();

    // TTL boundaries: 29 invalid, 30 valid, 900 valid, 901 invalid.
    for (ttl, expected_ok) in [
        (SIGNED_URL_TTL_SECONDS_MIN - 1, false),
        (SIGNED_URL_TTL_SECONDS_MIN, true),
        (SIGNED_URL_TTL_SECONDS_MAX, true),
        (SIGNED_URL_TTL_SECONDS_MAX + 1, false),
    ] {
        let resp = PresignResponse {
            path: path.clone(),
            url: url.clone(),
            expires_at: ts.clone(),
            ttl_seconds: ttl,
            content_length: 10,
            etag: "e1".to_owned(),
            version_hint: None,
        };
        assert_eq!(resp.validate().is_ok(), expected_ok, "ttl={ttl}");
    }

    // Batch boundaries: 0 invalid, 1 valid, 20 valid, 21 invalid.
    for (count, expected_ok) in [
        (0, false),
        (1, true),
        (PRESIGN_BATCH_ITEMS_MAX, true),
        (PRESIGN_BATCH_ITEMS_MAX + 1, false),
    ] {
        let raw = RawBatchPresignRequest {
            items: (0..count)
                .map(|_| RawBatchPresignItem {
                    path: "README.md".to_owned(),
                    version_hint: None,
                })
                .collect(),
        };
        assert_eq!(raw.validate().is_ok(), expected_ok, "count={count}");
    }

    // Scope exclude_paths ceiling: 256 valid, 257 invalid.
    let mut scope = CorpusIndexScope {
        schema_version: 1,
        bundle_key: BundleKey::parse("inkling").unwrap(),
        include_prefixes: vec![],
        include_paths: (0..INDEX_SCOPE_DOCS_MAX)
            .map(|i| CorpusPath::parse(format!("notes/doc-{i}.md")).unwrap())
            .collect(),
        exclude_paths: (0..INDEX_SCOPE_EXCLUDES_MAX)
            .map(|i| CorpusPath::parse(format!("notes/ex-{i}.md")).unwrap())
            .collect(),
        generated_at: ts,
        selection_method: "test".to_owned(),
    };
    assert!(scope.validate().is_ok());
    scope
        .exclude_paths
        .push(CorpusPath::parse("notes/ex-overflow.md").unwrap());
    assert!(scope.validate().is_err());

    // VersionHint boundaries.
    assert!(VersionHint::parse("0123456789abcdef").is_ok());
    assert!(VersionHint::parse("0123456789abcde").is_err());
    assert!(VersionHint::parse("0123456789abcdef0").is_err());
    assert!(VersionHint::parse("0123456789ABCDEF").is_err());
}

#[test]
fn checked_in_index_scope_json_conforms_to_schema() {
    let raw = fs::read_to_string(workspace_root().join("config/index-scope.json"))
        .expect("read checked-in config/index-scope.json");
    let scope: CorpusIndexScope = serde_json::from_str(&raw).expect("parse CorpusIndexScope");
    scope.validate().expect("scope bounds valid");
    assert!(
        scope.exclude_paths.iter().any(|p| p.as_str() == "index.md"),
        "monolithic index.md must always be excluded from browser shards"
    );
    assert!(
        scope
            .include_paths
            .iter()
            .all(|p| p.as_str() == "README.md" || p.as_str().starts_with("notes/")),
        "scope include_paths must remain strictly within synced corpus (README.md or notes/)"
    );
    assert_valid(&validator_for_def("CorpusIndexScope"), &scope);
}

proptest! {
    #[test]
    fn prop_valid_corpus_paths_roundtrip_and_convert_to_s3_keys(
        segs in proptest::collection::vec("[a-z0-9_-]{1,16}", 1..6),
        stem in "[a-z0-9_-]{1,24}"
    ) {
        let joined = format!("{}/{stem}.md", segs.join("/"));
        let parsed = CorpusPath::parse(&joined).expect("valid generated path");
        prop_assert_eq!(parsed.as_str(), joined.as_str());
        let s3 = parsed.to_s3_corpus_key();
        prop_assert_eq!(s3.strip_corpus_path().unwrap(), parsed);
    }

    #[test]
    fn prop_corpus_path_rejects_any_parent_traversal_or_backslash(
        prefix in "[a-z0-9_]{0,12}",
        suffix in "[a-z0-9_]{1,12}"
    ) {
        let with_dotdot = if prefix.is_empty() {
            format!("../{suffix}.md")
        } else {
            format!("{prefix}/../{suffix}.md")
        };
        prop_assert!(CorpusPath::parse(&with_dotdot).is_err());

        let with_backslash = format!("{prefix}\\{suffix}.md");
        prop_assert!(CorpusPath::parse(&with_backslash).is_err());

        let with_encoded = format!("{prefix}/%2e%2e/{suffix}.md");
        prop_assert!(CorpusPath::parse(&with_encoded).is_err());
    }

    #[test]
    fn prop_timestamp_unix_roundtrip(unix_secs in 0_i64..4_102_444_800_i64) {
        let ts = Timestamp::from_unix_secs(unix_secs);
        let parsed = Timestamp::parse(ts.as_str()).expect("formatted timestamp must parse");
        prop_assert_eq!(parsed.unix_secs(), unix_secs);
    }
}
