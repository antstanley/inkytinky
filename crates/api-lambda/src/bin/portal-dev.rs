//! Zero-AWS local development CLI and single-origin HTTP server for the Inkling Research Portal.
//!
//! Subcommands:
//! - `build-scope [repo_root] [out_path]`: generates canonical Tier 3/4 `config/index-scope.json`.
//! - `build-index [repo_root] [scope_path] [state_root]`: builds `.dev-local/index/` via `RebuildOrchestrator`.
//! - `serve [repo_root] [state_root] [port] [public_host]`: serves `/api/v1/*`, `/index/*`, and RSA-verified `/corpus/*`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use api_lambda::local_fs::{FsCorpusStore, FsIndexStorage};
use api_lambda::router::ApiRouter;
use http::Method;
use lambda_http::Body;
use percent_encoding::percent_decode_str;
use portal_aws::SystemClock;
use portal_core::CoreError;
use portal_core::fakes::{
    InMemoryProjectQueue, InMemoryProjectStore, RecordingInvalidator, StaticKeyProvider,
};
use portal_core::indexer::{IndexerSettings, RebuildOrchestrator};
use portal_core::ports::Clock;
use portal_core::presign_service::PresignService;
use portal_core::project_service::{ProjectRateLimits, ProjectService};
use portal_core::signer::verify_signed_url;
use portal_core::status_service::StatusService;
use portal_core::taxonomy::TaxonomyCatalog;
use portal_types::limits::{
    DEFAULT_BUNDLE_KEY, FULL_REBUILD_BATCH_THRESHOLD_DEFAULT, S3_FETCH_CONCURRENCY_DEFAULT,
    S3_UPLOAD_CONCURRENCY_DEFAULT, SIGNED_URL_TTL_SECONDS_DEFAULT,
};
use portal_types::{
    BundleKey, CorpusIndexScope, CorpusPath, IncludePrefix, ManualRebuildRequest, RebuildMode,
};
use rand::rngs::OsRng;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::{RsaPrivateKey, RsaPublicKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::{info, warn};

const DEV_ORIGIN_SECRET: &str = "inkling-local-dev-origin-verify";
const DEV_KEY_PAIR_ID: &str = "KLOCALDEV";
const MAX_HTTP_REQ_BYTES: usize = 65_536;
const TARGET_EXPANDED_MAX: usize = 320;
const TARGET_SOL_MAX: usize = 420;

/// Twelve KV-cache research facets scoring Tier 3/4 critical-path relevance.
const FACET_TERMS: &[(&str, u32)] = &[
    ("kv cache", 6),
    ("kv-cache", 6),
    ("kvcache", 6),
    ("sparse attention", 5),
    ("sparse paging", 6),
    ("cartridge", 6),
    ("erisinky", 7),
    ("inkling", 5),
    ("pagedattention", 5),
    ("quantization", 4),
    ("prefill", 4),
    ("disaggregated", 4),
    ("offloading", 4),
    ("prefix caching", 5),
    ("radixattention", 5),
    ("cacheblend", 5),
    ("kvcomm", 5),
    ("tokendance", 5),
    ("metal", 3),
    ("gguf", 4),
    ("rope", 3),
    ("hadamard", 4),
    ("vllm", 3),
    ("mooncake", 5),
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir()?;

    match args.first().map(String::as_str) {
        Some("build-scope") => {
            let (repo_root, out) = match (args.get(1), args.get(2)) {
                (Some(root), Some(out_path)) => (PathBuf::from(root), PathBuf::from(out_path)),
                (Some(out_path), None) => (cwd, PathBuf::from(out_path)),
                _ => (cwd.clone(), cwd.join("config/index-scope.json")),
            };
            run_build_scope(&repo_root, &out)?;
        }
        Some("build-index") => {
            let (repo_root, scope, state_root) = match (args.get(1), args.get(2), args.get(3)) {
                (Some(root), Some(scope_path), Some(dir)) => (
                    PathBuf::from(root),
                    PathBuf::from(scope_path),
                    PathBuf::from(dir),
                ),
                (Some(scope_path), Some(dir), None) => {
                    (cwd, PathBuf::from(scope_path), PathBuf::from(dir))
                }
                _ => (
                    cwd.clone(),
                    cwd.join("config/index-scope.json"),
                    cwd.join(".dev-local"),
                ),
            };
            run_build_index(&repo_root, &scope, &state_root).await?;
        }
        Some("serve") => {
            let repo_root = args.get(1).map_or_else(|| cwd.clone(), PathBuf::from);
            let state_root = args
                .get(2)
                .map_or_else(|| repo_root.join(".dev-local"), PathBuf::from);
            let port: u16 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8787);
            let public_host = args
                .get(4)
                .cloned()
                .unwrap_or_else(|| format!("127.0.0.1:{port}"));
            run_serve(&repo_root, &state_root, port, &public_host).await?;
        }
        _ => {
            warn!("usage: portal-dev <build-scope | build-index | serve>");
        }
    }
    Ok(())
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn run_build_scope(repo_root: &Path, out_path: &Path) -> Result<(), CoreError> {
    let include_prefixes = vec![
        IncludePrefix::parse("notes/article/")?,
        IncludePrefix::parse("notes/github/")?,
        IncludePrefix::parse("notes/papers/")?,
        IncludePrefix::parse("notes/projects/")?,
        IncludePrefix::parse("notes/quantization/")?,
    ];
    let selected = collect_scope_candidates(repo_root, &include_prefixes)?;

    // Strip any path already covered by `include_prefixes` or excluded (`index.md`).
    let include_paths: Vec<CorpusPath> = selected
        .into_iter()
        .filter(|p| {
            p.as_str() != "index.md"
                && !include_prefixes
                    .iter()
                    .any(|pref| p.as_str().starts_with(pref.as_str()))
        })
        .collect();

    let scope = CorpusIndexScope {
        schema_version: 1,
        bundle_key: BundleKey::parse(DEFAULT_BUNDLE_KEY)?,
        include_prefixes,
        include_paths,
        exclude_paths: vec![CorpusPath::parse("index.md")?],
        generated_at: SystemClock::new().now_utc(),
        selection_method:
            "Curated prefixes + seed links + 12-facet KV-cache relevance (deduplicated Tier 3/4)"
                .to_owned(),
    };
    scope.validate()?;
    write_scope_json(out_path, &scope)?;
    info!(
        out = %out_path.display(),
        include_prefixes = scope.include_prefixes.len(),
        include_paths = scope.include_paths.len(),
        exclude_paths = scope.exclude_paths.len(),
        "generated canonical Tier 3/4 CorpusIndexScope"
    );
    Ok(())
}

fn collect_scope_candidates(
    repo_root: &Path,
    include_prefixes: &[IncludePrefix],
) -> Result<BTreeSet<CorpusPath>, CoreError> {
    let mut selected = BTreeSet::new();
    if repo_root.join("README.md").is_file() {
        selected.insert(CorpusPath::parse("README.md")?);
    }

    // 1. Direct curated web notes (`notes/web/*.md`, excluding `notes/web/sol/*`).
    collect_direct_md(repo_root, &repo_root.join("notes/web"), &mut selected)?;

    // 2. Direct local `.md` link targets inside the synced corpus (`README.md` or `notes/`).
    let mut curated_files = BTreeSet::new();
    for prefix in include_prefixes {
        collect_direct_md(
            repo_root,
            &repo_root.join(prefix.as_str()),
            &mut curated_files,
        )?;
    }
    for path in &selected {
        curated_files.insert(path.clone());
    }
    for linked in extract_linked_corpus_paths(repo_root, &curated_files) {
        let raw = linked.as_str();
        let in_synced_corpus = raw == "README.md" || raw.starts_with("notes/");
        if in_synced_corpus && repo_root.join(raw).is_file() {
            selected.insert(linked);
        }
    }

    // 3. Top KV-cache-relevant expanded paper reviews and deduplicated web/sol pages.
    let expanded_ranked = rank_directory(repo_root, &repo_root.join("notes/expanded"), false)?;
    for path in expanded_ranked.into_iter().take(TARGET_EXPANDED_MAX) {
        selected.insert(path);
    }
    let sol_ranked = rank_directory(repo_root, &repo_root.join("notes/web/sol"), true)?;
    for path in sol_ranked.into_iter().take(TARGET_SOL_MAX) {
        selected.insert(path);
    }
    Ok(selected)
}

fn write_scope_json(out_path: &Path, scope: &CorpusIndexScope) -> Result<(), CoreError> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|err| CoreError::Internal {
            message: format!("failed creating config directory: {err}"),
        })?;
    }
    let pretty = serde_json::to_string_pretty(scope).map_err(|err| CoreError::Internal {
        message: format!("failed serializing scope JSON: {err}"),
    })?;
    fs::write(out_path, format!("{pretty}\n")).map_err(|err| CoreError::Internal {
        message: format!("failed writing {}: {err}", out_path.display()),
    })
}

fn collect_direct_md(
    repo_root: &Path,
    dir: &Path,
    out: &mut BTreeSet<CorpusPath>,
) -> Result<(), CoreError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|err| CoreError::Internal {
        message: format!("failed reading {}: {err}", dir.display()),
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| CoreError::Internal {
            message: format!("failed reading dir entry: {err}"),
        })?;
        let path = entry.path();
        if path.is_file()
            && let Ok(rel) = path.strip_prefix(repo_root)
            && let Some(s) = rel.to_str()
            && let Ok(cp) = CorpusPath::parse(s.replace('\\', "/"))
        {
            out.insert(cp);
        }
    }
    Ok(())
}

fn extract_linked_corpus_paths(
    repo_root: &Path,
    sources: &BTreeSet<CorpusPath>,
) -> Vec<CorpusPath> {
    let mut found = BTreeSet::new();
    for src in sources {
        let Ok(text) = fs::read_to_string(repo_root.join(src.as_str())) else {
            continue;
        };
        let parent_dir = Path::new(src.as_str())
            .parent()
            .unwrap_or_else(|| Path::new(""));
        for chunk in text.split("](").skip(1) {
            let Some((raw_target, _)) = chunk.split_once(')') else {
                continue;
            };
            let target = raw_target.split('#').next().unwrap_or("").trim();
            if target.is_empty() || target.contains("://") || !target.as_bytes().ends_with(b".md") {
                continue;
            }
            if let Some(resolved) = resolve_posix_relative(parent_dir, target)
                && let Ok(cp) = CorpusPath::parse(resolved)
            {
                found.insert(cp);
            }
        }
    }
    found.into_iter().collect()
}

fn resolve_posix_relative(base_dir: &Path, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = base_dir
        .to_str()?
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn rank_directory(
    repo_root: &Path,
    dir: &Path,
    dedup_titles: bool,
) -> Result<Vec<CorpusPath>, CoreError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(dir).map_err(|err| CoreError::Internal {
        message: format!("failed reading {}: {err}", dir.display()),
    })?;
    let mut scored: Vec<(u32, String, CorpusPath)> = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| CoreError::Internal {
            message: format!("dir entry error: {err}"),
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(repo_root) else {
            continue;
        };
        let Some(rel_str) = rel.to_str() else {
            continue;
        };
        let Ok(cp) = CorpusPath::parse(rel_str.replace('\\', "/")) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let lower = text.to_ascii_lowercase();
        let score = score_facets(&lower);
        if score == 0 {
            continue;
        }
        let title_key = extract_title_key(&lower);
        scored.push((score, title_key, cp));
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let mut seen_titles = BTreeSet::new();
    let mut result = Vec::new();
    for (_, title_key, cp) in scored {
        if dedup_titles && !title_key.is_empty() && !seen_titles.insert(title_key) {
            continue;
        }
        result.push(cp);
    }
    Ok(result)
}

fn score_facets(lower: &str) -> u32 {
    let mut score: u32 = 0;
    let mut matched_facets: u32 = 0;
    for &(term, weight) in FACET_TERMS {
        if lower.contains(term) {
            score = score.saturating_add(weight);
            matched_facets = matched_facets.saturating_add(1);
        }
    }
    // Reward cross-facet research density (multiple KV-cache facets appearing together).
    score.saturating_add(matched_facets.saturating_mul(2))
}

fn extract_title_key(lower: &str) -> String {
    for line in lower.lines().take(15) {
        if let Some(rest) = line.strip_prefix("title:") {
            return rest
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    String::new()
}

async fn run_build_index(
    repo_root: &Path,
    scope_path: &Path,
    out_dir: &Path,
) -> Result<(), CoreError> {
    let corpus = Arc::new(FsCorpusStore::new(repo_root.to_path_buf())?);
    let storage = Arc::new(FsIndexStorage::new(
        out_dir.to_path_buf(),
        scope_path.to_path_buf(),
    )?);
    let invalidator = Arc::new(RecordingInvalidator::new(false));
    let clock = Arc::new(SystemClock::new());
    let orchestrator = RebuildOrchestrator::new(
        corpus,
        storage,
        invalidator,
        clock,
        IndexerSettings {
            corpus_bucket_name: "local-dev".to_owned(),
            full_rebuild_batch_threshold: FULL_REBUILD_BATCH_THRESHOLD_DEFAULT,
            s3_fetch_concurrency: S3_FETCH_CONCURRENCY_DEFAULT,
            s3_upload_concurrency: S3_UPLOAD_CONCURRENCY_DEFAULT,
        },
    )?;

    let report = orchestrator
        .run_manual_rebuild(&ManualRebuildRequest {
            mode: RebuildMode::Full,
            reason: "local dev index build".to_owned(),
            prune_retired_shards: true,
        })
        .await?;

    let mut public_bytes: u64 = 0;
    if let Ok(entries) = fs::read_dir(out_dir.join("index")) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|e| e == "osnm" || e == "osns")
            {
                public_bytes = public_bytes.saturating_add(meta.len());
            }
        }
    }
    info!(
        documents = report.document_count,
        shards_written = report.shards_written,
        public_index_bytes = public_bytes,
        out = %out_dir.join("index").display(),
        "built local okf-search sharded index"
    );
    Ok(())
}

struct DevServerState {
    router: ApiRouter<
        FsCorpusStore,
        FsIndexStorage,
        StaticKeyProvider,
        SystemClock,
        InMemoryProjectStore,
        InMemoryProjectQueue,
    >,
    public_key_pem: String,
    public_host: String,
    repo_root: PathBuf,
    index_dir: PathBuf,
    clock: Arc<SystemClock>,
}

fn generate_ephemeral_dev_rsa_pems() -> Result<(String, String), CoreError> {
    let mut rng = OsRng;
    let private_key = RsaPrivateKey::new(&mut rng, 2048).map_err(|err| CoreError::Internal {
        message: format!("failed generating ephemeral dev RSA key: {err}"),
    })?;
    let public_key = RsaPublicKey::from(&private_key);
    let priv_pem = private_key
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|err| CoreError::Internal {
            message: format!("encode dev pkcs8 failed: {err}"),
        })?
        .to_string();
    let pub_pem = public_key
        .to_public_key_pem(LineEnding::LF)
        .map_err(|err| CoreError::Internal {
            message: format!("encode dev spki failed: {err}"),
        })?;
    assert!(priv_pem.contains("BEGIN PRIVATE KEY"));
    assert!(pub_pem.contains("BEGIN PUBLIC KEY"));
    Ok((priv_pem, pub_pem))
}

async fn run_serve(
    repo_root: &Path,
    index_dir: &Path,
    port: u16,
    public_host: &str,
) -> Result<(), CoreError> {
    let (priv_pem, pub_pem) = generate_ephemeral_dev_rsa_pems()?;
    let clock = Arc::new(SystemClock::new());
    let corpus = Arc::new(FsCorpusStore::new(repo_root.to_path_buf())?);
    let storage = Arc::new(FsIndexStorage::new(
        index_dir.to_path_buf(),
        repo_root.join("config/index-scope.json"),
    )?);
    let keys = Arc::new(StaticKeyProvider::new(
        DEV_KEY_PAIR_ID,
        priv_pem,
        DEV_ORIGIN_SECRET,
    ));
    let presign = PresignService::new(
        corpus,
        Arc::clone(&keys),
        Arc::clone(&clock),
        public_host,
        SIGNED_URL_TTL_SECONDS_DEFAULT,
    )?;
    let status = StatusService::new(storage, Arc::clone(&clock));
    let project_store = Arc::new(InMemoryProjectStore::new());
    let seeded_count = project_store.seed_from_builtin_manifest(&clock.now_utc())?;
    info!(
        seeded_projects = seeded_count,
        "seeded local in-memory project directory"
    );
    let project_queue = Arc::new(InMemoryProjectQueue::new());
    let taxonomy = Arc::new(TaxonomyCatalog::builtin()?);
    let projects = ProjectService::new(
        project_store,
        project_queue,
        Arc::clone(&clock),
        taxonomy,
        ProjectRateLimits::default(),
    )?;
    let router = ApiRouter::new(
        presign,
        status,
        projects,
        keys,
        Arc::clone(&clock),
        env!("CARGO_PKG_VERSION"),
    );

    let state = Arc::new(DevServerState {
        router,
        public_key_pem: pub_pem,
        public_host: public_host.to_owned(),
        repo_root: repo_root.to_path_buf(),
        index_dir: index_dir.to_path_buf(),
        clock,
    });

    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|err| CoreError::Internal {
            message: format!("failed binding dev server on {addr}: {err}"),
        })?;
    info!(listen = %addr, public_host = %public_host, "portal-dev server listening");

    loop {
        let (stream, _) = listener.accept().await.map_err(|err| CoreError::Internal {
            message: format!("accept failed: {err}"),
        })?;
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            let _ = handle_connection(stream, &state).await;
        });
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Result<Vec<u8>, CoreError> {
    let mut raw = Vec::with_capacity(4_096);
    let mut chunk = [0u8; 4_096];
    let mut expected_total: Option<usize> = None;

    while raw.len() < MAX_HTTP_REQ_BYTES {
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|err| CoreError::Internal {
                message: format!("socket read failed: {err}"),
            })?;
        if n == 0 {
            break;
        }
        let take = n.min(MAX_HTTP_REQ_BYTES.saturating_sub(raw.len()));
        raw.extend_from_slice(&chunk[..take]);

        if expected_total.is_none()
            && let Some(header_end) = find_header_end(&raw)
        {
            let head = std::str::from_utf8(&raw[..header_end]).unwrap_or("");
            let content_len = parse_content_length(head);
            expected_total = Some(
                header_end
                    .saturating_add(4)
                    .saturating_add(content_len)
                    .min(MAX_HTTP_REQ_BYTES),
            );
        }
        if let Some(total) = expected_total
            && raw.len() >= total
        {
            break;
        }
    }
    assert!(raw.len() <= MAX_HTTP_REQ_BYTES);
    Ok(raw)
}

fn parse_content_length(head: &str) -> usize {
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            return v.trim().parse().unwrap_or(0);
        }
    }
    0
}

async fn handle_connection(mut stream: TcpStream, state: &DevServerState) -> Result<(), CoreError> {
    let raw = read_http_request(&mut stream).await?;
    if raw.is_empty() {
        return Ok(());
    }
    let Some(header_end) = find_header_end(&raw) else {
        write_http(&mut stream, 400, "text/plain", b"malformed HTTP request").await?;
        return Ok(());
    };
    let head = std::str::from_utf8(&raw[..header_end]).unwrap_or("");
    let body_bytes = &raw[header_end.saturating_add(4)..];
    let mut lines = head.lines();
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method_str = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    if target.starts_with("/api/") {
        serve_api(&mut stream, state, method_str, target, &headers, body_bytes).await
    } else if target.starts_with("/index/") {
        serve_index(&mut stream, state, target).await
    } else if target.starts_with("/corpus/") {
        serve_signed_corpus(&mut stream, state, target).await
    } else {
        write_http(&mut stream, 404, "text/plain", b"not found").await
    }
}

async fn serve_api(
    stream: &mut TcpStream,
    state: &DevServerState,
    method_str: &str,
    target: &str,
    headers: &BTreeMap<String, String>,
    body_bytes: &[u8],
) -> Result<(), CoreError> {
    let method = Method::from_bytes(method_str.as_bytes()).unwrap_or(Method::GET);
    let mut builder = http::Request::builder()
        .method(method)
        .uri(target)
        .header("X-Origin-Verify", DEV_ORIGIN_SECRET);
    for (k, v) in headers {
        if k != "x-origin-verify" {
            builder = builder.header(k.as_str(), v.as_str());
        }
    }
    let body = if body_bytes.is_empty() {
        Body::Empty
    } else {
        Body::Binary(body_bytes.to_vec())
    };
    let req = builder.body(body).map_err(|err| CoreError::Internal {
        message: format!("build lambda request failed: {err}"),
    })?;
    let resp = state.router.handle(&req, "dev-local").await;
    let status = resp.status().as_u16();
    let out_bytes = match resp.body() {
        Body::Empty => &[][..],
        Body::Text(s) => s.as_bytes(),
        Body::Binary(b) => b.as_slice(),
    };
    write_http(stream, status, "application/json; charset=utf-8", out_bytes).await
}

async fn serve_index(
    stream: &mut TcpStream,
    state: &DevServerState,
    target: &str,
) -> Result<(), CoreError> {
    let file = target
        .split('?')
        .next()
        .unwrap_or("")
        .trim_start_matches("/index/");
    if file.is_empty() || file.contains('/') || file.contains("..") {
        return write_http(stream, 404, "text/plain", b"not found").await;
    }
    let path = state.index_dir.join("index").join(file);
    match fs::read(&path) {
        Ok(bytes) => {
            let ct = if file.as_bytes().ends_with(b".osnm") {
                "application/json"
            } else {
                "application/octet-stream"
            };
            write_http(stream, 200, ct, &bytes).await
        }
        Err(_) => write_http(stream, 404, "text/plain", b"not found").await,
    }
}

async fn serve_signed_corpus(
    stream: &mut TcpStream,
    state: &DevServerState,
    target: &str,
) -> Result<(), CoreError> {
    let full_https_url = format!("https://{}{target}", state.public_host);
    let now = state.clock.now_utc();
    if let Err(err) = verify_signed_url(
        &full_https_url,
        &state.public_key_pem,
        DEV_KEY_PAIR_ID,
        &now,
    ) {
        warn!(error = %err, "rejected /corpus/* request failing local CloudFront RSA signature check");
        return write_http(
            stream,
            403,
            "text/plain",
            b"Forbidden: invalid CloudFront signature",
        )
        .await;
    }

    let raw_path = target
        .split('?')
        .next()
        .unwrap_or("")
        .trim_start_matches("/corpus/");
    let decoded = percent_decode_str(raw_path)
        .decode_utf8_lossy()
        .into_owned();
    let Ok(corpus_path) = CorpusPath::parse(decoded) else {
        return write_http(stream, 400, "text/plain", b"invalid corpus path").await;
    };
    match fs::read(state.repo_root.join(corpus_path.as_str())) {
        Ok(bytes) => write_http(stream, 200, "text/markdown; charset=utf-8", &bytes).await,
        Err(_) => write_http(stream, 404, "text/plain", b"not found").await,
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), CoreError> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|err| CoreError::Internal {
            message: format!("write header failed: {err}"),
        })?;
    stream
        .write_all(body)
        .await
        .map_err(|err| CoreError::Internal {
            message: format!("write body failed: {err}"),
        })?;
    Ok(())
}
