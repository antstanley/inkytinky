//! Stage-2 arm64 Lambda container microVM SQS FIFO handler running `git` + `nanus v0.1.0`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lambda_events::sqs::{BatchItemFailure, SqsBatchResponse, SqsEvent};
use aws_sdk_dynamodb::Client as DynamoClient;
use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_s3::Client as S3Client;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_secretsmanager::Client as SecretsClient;
use aws_sdk_sqs::Client as SqsClient;
use portal_types::{
    AssessmentInferenceTelemetry, AssessmentOutput, AssessmentRunSummary, ContentHash, CorpusPath,
    ErrorCode, GitCommitSha, ProjectAssessMessage, ProjectRecord, ProjectStatus, Timestamp,
};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;
use tracing::{error, info, warn};

use crate::lambda_proxy::{LambdaInvoker, LambdaOpenAiProxy, ProxyConfig};
use crate::validate::{
    DocumentAssessmentMetadata, NANUS_TIMEOUT_SECONDS_MIN, NanusRuntimeConfig, TaxonomyNormalizer,
    build_nanus_args, compute_blake3_content_hash, estimate_assessment_cost_micro_usd,
    inject_assessment_frontmatter, load_nanus_config, nanus_credential_env_var,
    render_nanus_config_toml, resolve_inference_platform_from, validate_assess_message,
    validate_assessment_output, validate_okf_project_markdown,
};

const WORK_ROOT: &str = "/tmp/work";
const CORPUS_CATALOG_DOCS_MAX: usize = 2_500;
const CORPUS_LIST_PAGES_MAX: usize = 50;
const DEFAULT_SQS_MAX_RECEIVE_COUNT: u32 = 3;
const ROUTING_QUERY_BYTES_MAX: usize = 2_048;
const ROUTING_QUERY_README_READ_BYTES_MAX: usize = 4_096;
const ROUTING_QUERY_FILENAME_CHARS_MAX: usize = 64;
const ASSESS_COMMIT_RESERVE_SECONDS: u64 = 45;
const ASSESS_RETRY_VISIBILITY_SECONDS: i32 = 30;
const RUN_TTL_SECONDS: i64 = 90 * 86_400;
const NANUS_CAPTURE_BYTES_MAX: usize = 65_536;
const GIT_HARDENING_ARGS: [&str; 12] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "protocol.file.allow=never",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "credential.helper=",
    "-c",
    "core.symlinks=false",
    "-c",
    "submodule.recurse=false",
];

/// Structured Stage-2 assessment error separating `CloudWatch` diagnostics from public-safe reasons.
#[derive(Debug, Error)]
pub enum AssessorError {
    /// Invalid SQS message payload or fields.
    #[error("{0}")]
    InvalidInput(String),
    /// Hardened shallow clone or commit pin failed.
    #[error("{0}")]
    CloneFailed(String),
    /// Invalid runtime configuration or bundled taxonomy/template asset.
    #[error("{0}")]
    ConfigError(String),
    /// Failed resolving LLM API secret from Secrets Manager.
    #[error("{0}")]
    SecretError(String),
    /// Failed starting or configuring the loopback GPU proxy.
    #[error("{0}")]
    ProxyError(String),
    /// `nanus` subprocess exceeded its wall-clock timeout.
    #[error("{0}")]
    NanusTimeout(String),
    /// `nanus` subprocess failed to spawn or exited non-zero.
    #[error("{0}")]
    NanusFailed(String),
    /// Generated `assessment.json` or `project.md` failed deterministic OKF/taxonomy validation.
    #[error("{0}")]
    ValidationFailed(String),
    /// S3 or `DynamoDB` persistence error.
    #[error("{0}")]
    StorageError(String),
    /// Insufficient time remaining before the AWS Lambda hard deadline.
    #[error("{0}")]
    DeadlineExceeded(String),
    /// Unexpected local filesystem or internal error.
    #[error("{0}")]
    InternalError(String),
}

impl AssessorError {
    /// Returns a coarse, public-safe error category (never exposes SDK errors, paths, or stderr).
    #[must_use]
    pub const fn category(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "InvalidInput",
            Self::CloneFailed(_) => "CloneFailed",
            Self::ConfigError(_) => "ConfigError",
            Self::SecretError(_) => "SecretError",
            Self::ProxyError(_) => "ProxyError",
            Self::NanusTimeout(_) => "NanusTimeout",
            Self::NanusFailed(_) => "NanusFailed",
            Self::ValidationFailed(_) => "ValidationFailed",
            Self::StorageError(_) => "StorageError",
            Self::DeadlineExceeded(_) => "DeadlineExceeded",
            Self::InternalError(_) => "InternalError",
        }
    }

    /// Formats the public-safe failure reason persisted to `DynamoDB` `status_reason` / `message`.
    #[must_use]
    pub fn public_reason(&self) -> String {
        format!("Stage-2 assessment failed: {}", self.category())
    }
}

/// Converts AWS Lambda's epoch-millisecond deadline into a monotonic [`Instant`].
#[must_use]
pub fn lambda_deadline_to_instant(deadline_ms: u64) -> Option<Instant> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())?;
    lambda_deadline_to_instant_at(deadline_ms, now_ms, Instant::now())
}

fn lambda_deadline_to_instant_at(
    deadline_ms: u64,
    now_ms: u64,
    now_instant: Instant,
) -> Option<Instant> {
    if deadline_ms == 0 {
        return None;
    }
    let remaining_ms = deadline_ms.saturating_sub(now_ms);
    now_instant.checked_add(Duration::from_millis(remaining_ms))
}

/// Runtime dependencies wired once at Lambda cold start.
pub struct AssessorDeps {
    /// `DynamoDB` client targeting `ProjectsTable`.
    pub dynamo: DynamoClient,
    /// S3 client targeting `CorpusDataBucket`.
    pub s3: S3Client,
    /// Optional Secrets Manager client (used when `NANUS_LLM_SECRET_ARN` is set).
    pub secrets: Option<SecretsClient>,
    /// Optional SQS client (used in GPU mode to release failed FIFO messages early).
    pub sqs: Option<SqsClient>,
    /// Optional GPU Lambda invoker (used when `NANUS_INFERENCE_LAMBDA_ARN` is set).
    pub lambda_invoker: Option<Arc<dyn LambdaInvoker>>,
    /// `PROJECTS_TABLE_NAME`.
    pub table_name: String,
    /// `CORPUS_BUCKET_NAME`.
    pub corpus_bucket: String,
    /// Optional `NANUS_LLM_SECRET_ARN`.
    pub llm_secret_arn: String,
    /// Optional `PROJECT_ASSESS_RELEASE_QUEUE_URL`.
    pub release_queue_url: String,
    /// `SQS_MAX_RECEIVE_COUNT` (default `3`).
    pub max_receive_count: u32,
    /// Directory containing `project-taxonomy.json` and `project-page-template.md`.
    pub config_dir: PathBuf,
}

/// Flattens untrusted text into single-line printable characters safe for routing queries.
#[must_use]
pub fn single_line(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            let cp = ch as u32;
            if ch.is_whitespace()
                || ch.is_control()
                || matches!(cp, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF)
            {
                ' '
            } else {
                ch
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Builds a bounded UTF-8 `routing_query` (`<= 2 KiB`) from repository filenames and README.
#[must_use]
pub fn extract_routing_query(repo_dir: &Path, slug: &str, max_bytes: usize) -> String {
    if max_bytes == 0 {
        return String::new();
    }
    let mut parts = vec![format!("Project: {slug}")];
    if repo_dir.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(repo_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        let top_entries: Vec<String> = names
            .into_iter()
            .take(32)
            .map(|raw| {
                single_line(&raw)
                    .chars()
                    .take(ROUTING_QUERY_FILENAME_CHARS_MAX)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .collect();
        if !top_entries.is_empty() {
            parts.push(format!("Files: {}", top_entries.join(", ")));
        }

        for readme_name in [
            "README.md",
            "README.MD",
            "readme.md",
            "README.rst",
            "README.txt",
            "README",
        ] {
            let candidate = repo_dir.join(readme_name);
            let Ok(meta) = std::fs::symlink_metadata(&candidate) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if let Ok(fh) = std::fs::File::open(&candidate) {
                let mut buf = Vec::with_capacity(ROUTING_QUERY_README_READ_BYTES_MAX);
                let limit = u64::try_from(ROUTING_QUERY_README_READ_BYTES_MAX).unwrap_or(u64::MAX);
                if fh.take(limit).read_to_end(&mut buf).is_ok() {
                    let raw = String::from_utf8_lossy(&buf);
                    let cleaned = single_line(&raw);
                    if !cleaned.is_empty() {
                        parts.push(cleaned);
                    }
                }
            }
            break;
        }
    }

    let combined = parts.join("\n");
    if combined.len() <= max_bytes {
        return combined;
    }
    let mut end = max_bytes;
    while end > 0 && !combined.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    combined[..end].trim_end().to_owned()
}

/// Shrinks `nanus` timeout so a slow clone cannot push execution past the hard Lambda deadline.
pub fn clamp_nanus_timeout(
    mut cfg: NanusRuntimeConfig,
    deadline: Option<Instant>,
    now: Instant,
) -> Result<NanusRuntimeConfig, String> {
    let Some(dl) = deadline else {
        return Ok(cfg);
    };
    let remaining_secs = dl.saturating_duration_since(now).as_secs();
    let available = remaining_secs.saturating_sub(ASSESS_COMMIT_RESERVE_SECONDS);
    if available < NANUS_TIMEOUT_SECONDS_MIN {
        return Err(format!(
            "Only {available}s left for nanus before the Lambda deadline"
        ));
    }
    if available < cfg.timeout_seconds {
        cfg.timeout_seconds = available;
    }
    Ok(cfg)
}

/// Builds the compact assessment prompt excluding opaque `notes/expanded/` and `*/source-*` stubs.
#[must_use]
pub fn build_nanus_prompt(
    canonical_repo_url: &str,
    commit_sha: &str,
    taxonomy_json: &str,
    template_md: &str,
    corpus_catalog: &[String],
) -> String {
    let curated: Vec<&str> = corpus_catalog
        .iter()
        .map(String::as_str)
        .filter(|p| !p.starts_with("notes/expanded/") && !p.contains("/source-"))
        .take(150)
        .collect();
    let sample_corpus = curated
        .iter()
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n");
    let compact_taxonomy = serde_json::from_str::<Value>(taxonomy_json)
        .and_then(|v| serde_json::to_string(&v))
        .unwrap_or_else(|_| taxonomy_json.to_owned());

    format!(
        "You are assessing an open-source Inkling 2 Mini ecosystem repository.\n\
Repository URL: {canonical_repo_url}\n\
Verified commit SHA: {commit_sha}\n\
Workspace repository directory (read-only source): repo/\n\n\
Constraints & Fast Workflow (finish in <= 8 tool calls):\n\
- Shell execution (`bash`) is disabled in this sandbox; use ONLY `glob`, `grep`, `read`, and `write` tools with workspace-relative paths.\n\
- Do not modify any files inside repo/.\n\
- Step 1: Use `glob` on `repo/` and `read` `repo/README.md` plus build manifest (`repo/Cargo.toml`, `repo/pyproject.toml`, or `repo/package.json`).\n\
- Step 2: Read only targeted sections (<= 150 lines each) of 2-4 key docs, benchmark/eval, or kernel/KV files. Do NOT exhaustively read every file.\n\
- Step 3: Immediately call `write` (with `mode: \"overwrite\"`) for `project.md` and `assessment.json` and finish.\n\n\
Tasks:\n\
1. Write a thorough OKF v0.2 Markdown project report strictly following the canonical template below using `write` with `file_path: \"project.md\"` and `mode: \"overwrite\"`:\n\
   - Populate EVERY required section (Overview & Architecture, Techniques, Methods & Corpus Links, Performance Benchmarks, Correctness & Evaluation, Repository Structure & Key Components, Quick Start & Usage, Corpus References & Further Reading).\n\
   - Extract real benchmark numbers, hardware testbeds, eval metrics, CLI flags, and code paths from the repository. Never fabricate numbers — write 'Not reported in repository' when a metric is absent.\n\
   - Include relative Markdown links (e.g. [Inkling IKV](../article/inkling-ikv.md)) and [^label] footnote citations to referenced Inkling corpus research notes and techniques.\n\
2. Write a JSON AssessmentOutput file using `write` with `file_path: \"assessment.json\"` and `mode: \"overwrite\"`:\n\
   Fields: display_name, summary, architectures (cuda|metal|cpu|vulkan|webgpu|rocm|tpu|mlx|other), techniques, features, methods (normalized to the curated taxonomy IDs below), research_refs (exact corpus paths from the catalog below), primary_language, license, inkling_relevance (high|medium|low).\n\n\
Canonical OKF v0.2 Project Page Template:\n```markdown\n{template_md}\n```\n\n\
Curated taxonomy JSON:\n{compact_taxonomy}\n\n\
Available Inkling corpus paths:\n{sample_corpus}\n"
    )
}

/// Processes an incoming SQS FIFO batch (`batchSize = 1`) returning partial-batch failures.
pub async fn handle_sqs_batch(
    deps: &AssessorDeps,
    event: SqsEvent,
    deadline: Option<Instant>,
) -> SqsBatchResponse {
    let mut failures = Vec::new();
    for record in event.records {
        let msg_id = record.message_id.unwrap_or_default();
        let receive_count = record
            .attributes
            .get("ApproximateReceiveCount")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1)
            .max(1);
        let body = record.body.unwrap_or_default();
        let outcome = match serde_json::from_str::<ProjectAssessMessage>(&body) {
            Ok(msg) => process_record(deps, &msg, receive_count, deadline).await,
            Err(err) => Err(AssessorError::InvalidInput(format!(
                "malformed ProjectAssessMessage JSON: {err}"
            ))),
        };
        if let Err(err) = outcome {
            error!(
                message_id = %msg_id,
                category = err.category(),
                "Unhandled error processing SQS record: {err}"
            );
            if let (Some(sqs), Some(receipt_handle)) =
                (deps.sqs.as_ref(), record.receipt_handle.as_deref())
                && !deps.release_queue_url.is_empty()
                && !receipt_handle.is_empty()
            {
                release_failed_message(sqs, &deps.release_queue_url, receipt_handle).await;
            }
            if !msg_id.is_empty() {
                failures.push(BatchItemFailure {
                    item_identifier: msg_id,
                });
            }
        }
    }
    SqsBatchResponse {
        batch_item_failures: failures,
    }
}

fn apply_assessment_success(
    record: &mut ProjectRecord,
    validated: AssessmentOutput,
    actual_sha: &GitCommitSha,
    corpus_path: &CorpusPath,
    source_hash: ContentHash,
    now: &Timestamp,
) {
    record.display_name = validated.display_name;
    record.summary = Some(validated.summary);
    record.architectures = validated.architectures;
    record.techniques = validated.techniques;
    record.features = validated.features;
    record.methods = validated.methods;
    record.research_refs = validated.research_refs;
    record.primary_language = validated.primary_language;
    record.license = validated.license;
    record.last_assessed_commit = Some(actual_sha.clone());
    record.latest_seen_commit = Some(actual_sha.clone());
    record.corpus_path = Some(corpus_path.clone());
    record.source_hash = Some(source_hash);
    record.status = ProjectStatus::Ready;
    record.status_reason = None;
    record.assessment_lease_run_id = None;
    record.assessment_lease_expires_at = None;
    record.last_assessed_at = Some(now.clone());
    record.updated_at = now.clone();
    record.assessment_count = record.assessment_count.saturating_add(1);
}

fn apply_final_failure(record: &mut ProjectRecord, public_reason: &str, now: &Timestamp) {
    record.status = ProjectStatus::Failed;
    record.status_reason = Some(public_reason.to_owned());
    record.updated_at = now.clone();
    record.assessment_lease_run_id = None;
    record.assessment_lease_expires_at = None;
}

fn build_failed_run_summary(
    msg: &ProjectAssessMessage,
    receive_count: u32,
    is_final: bool,
    timing: (Timestamp, u64),
    public_reason: String,
    inference_telemetry: Option<AssessmentInferenceTelemetry>,
) -> AssessmentRunSummary {
    let (now, duration_ms) = timing;
    let failed_run_id = if is_final {
        msg.run_id.clone()
    } else {
        format!("{}-a{receive_count}", msg.run_id)
    };
    AssessmentRunSummary {
        run_id: failed_run_id,
        slug: msg.slug.clone(),
        trigger: msg.trigger,
        status: ProjectStatus::Failed,
        commit_sha: Some(msg.commit_sha.clone()),
        duration_ms: Some(duration_ms),
        error_code: Some(ErrorCode::InternalError),
        message: Some(public_reason),
        started_at: msg.enqueued_at.clone(),
        completed_at: Some(now),
        inference_telemetry,
    }
}

#[allow(clippy::too_many_lines)]
async fn process_record(
    deps: &AssessorDeps,
    msg: &ProjectAssessMessage,
    receive_count: u32,
    deadline: Option<Instant>,
) -> Result<(), AssessorError> {
    validate_assess_message(msg).map_err(|e| AssessorError::InvalidInput(e.to_string()))?;
    let slug = msg.slug.as_str();
    let run_id = &msg.run_id;
    let started = Instant::now();

    let Some(mut record) = get_project_record(&deps.dynamo, &deps.table_name, slug)
        .await
        .map_err(AssessorError::StorageError)?
    else {
        info!(slug, run_id, "Project record not found; skipping");
        return Ok(());
    };
    if record.assessment_lease_run_id.as_deref() != Some(run_id.as_str()) {
        info!(slug, run_id, "Lease superseded before start; skipping");
        return Ok(());
    }

    let work_dir = PathBuf::from(WORK_ROOT).join(run_id);
    let repo_dir = work_dir.join("repo");
    let output_md_path = work_dir.join("project.md");
    let output_json_path = work_dir.join("assessment.json");
    let mut inference_telemetry: Option<AssessmentInferenceTelemetry> = None;

    let run_result: Result<(), AssessorError> = async {
        // Clear any leftover directory from an earlier hard-killed attempt in a warm container.
        let _ = tokio::fs::remove_dir_all(&work_dir).await;
        tokio::fs::create_dir_all(&work_dir).await.map_err(|err| {
            AssessorError::InternalError(format!("failed creating work_dir: {err}"))
        })?;
        let actual_sha =
            shallow_clone(msg.clone_url.as_str(), msg.commit_sha.as_str(), &repo_dir).await?;

        let taxonomy_path = deps.config_dir.join("project-taxonomy.json");
        let template_path = deps.config_dir.join("project-page-template.md");
        let taxonomy_text = tokio::fs::read_to_string(&taxonomy_path)
            .await
            .map_err(|err| {
                AssessorError::ConfigError(format!(
                    "failed reading {}: {err}",
                    taxonomy_path.display()
                ))
            })?;
        let template_text = tokio::fs::read_to_string(&template_path)
            .await
            .map_err(|err| {
                AssessorError::ConfigError(format!(
                    "failed reading {}: {err}",
                    template_path.display()
                ))
            })?;
        let taxonomy = TaxonomyNormalizer::from_json_str(&taxonomy_text)
            .map_err(|e| AssessorError::ConfigError(e.to_string()))?;

        let corpus_catalog = load_corpus_catalog(&deps.s3, &deps.corpus_bucket).await;
        let known_paths: Option<HashSet<String>> = if corpus_catalog.is_empty() {
            None
        } else {
            Some(corpus_catalog.iter().cloned().collect())
        };

        let nanus_cfg =
            load_nanus_config().map_err(|e| AssessorError::ConfigError(e.to_string()))?;
        let prompt = build_nanus_prompt(
            msg.canonical_repo_url.as_str(),
            actual_sha.as_str(),
            &taxonomy_text,
            &template_text,
            &corpus_catalog,
        );
        let nanus_cfg = clamp_nanus_timeout(nanus_cfg, deadline, Instant::now())
            .map_err(AssessorError::DeadlineExceeded)?;

        if nanus_cfg.uses_gpu_lambda_proxy() {
            let arn = nanus_cfg.inference_lambda_arn.clone().ok_or_else(|| {
                AssessorError::ConfigError("missing NANUS_INFERENCE_LAMBDA_ARN".to_owned())
            })?;
            let invoker = deps.lambda_invoker.clone().ok_or_else(|| {
                AssessorError::ProxyError("GPU Lambda invoker not initialized".to_owned())
            })?;
            let routing_query = extract_routing_query(&repo_dir, slug, ROUTING_QUERY_BYTES_MAX);
            let proxy_cfg = ProxyConfig::new(
                arn,
                run_id.clone(),
                Some(routing_query),
                nanus_cfg.inference_streaming,
            )
            .map_err(AssessorError::ProxyError)?;
            let proxy = LambdaOpenAiProxy::start(invoker, proxy_cfg)
                .await
                .map_err(AssessorError::ProxyError)?;
            let mut effective_cfg = nanus_cfg.clone();
            effective_cfg.base_url = Some(proxy.base_url().to_owned());

            let nanus_res = run_nanus_agent(&prompt, &work_dir, None, &effective_cfg).await;
            inference_telemetry = proxy.shutdown().await;
            if let Some(ref mut tel) = inference_telemetry {
                let platform =
                    resolve_inference_platform_from(|k| std::env::var(k).ok(), &nanus_cfg.model);
                let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let inf_ms = tel.inference_duration_ms.unwrap_or(0);
                tel.estimated_cost_micro_usd = Some(estimate_assessment_cost_micro_usd(
                    elapsed_ms,
                    inf_ms,
                    platform.hourly_usd,
                ));
                tel.inference_platform = Some(platform.label);
            }
            nanus_res?;
        } else {
            let api_key = load_secret(
                deps.secrets.as_ref(),
                &deps.llm_secret_arn,
                nanus_cfg.is_custom_provider(),
            )
            .await
            .map_err(AssessorError::SecretError)?;
            run_nanus_agent(&prompt, &work_dir, api_key.as_deref(), &nanus_cfg).await?;
        }

        let raw_json_str = tokio::fs::read_to_string(&output_json_path)
            .await
            .map_err(|err| {
                AssessorError::ValidationFailed(format!("failed reading assessment.json: {err}"))
            })?;
        let raw_output: Value = serde_json::from_str(&raw_json_str).map_err(|err| {
            AssessorError::ValidationFailed(format!("failed parsing assessment.json: {err}"))
        })?;
        let validated = validate_assessment_output(&raw_output, &taxonomy, known_paths.as_ref())
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;

        let markdown_text = tokio::fs::read_to_string(&output_md_path)
            .await
            .map_err(|err| {
                AssessorError::ValidationFailed(format!("failed reading project.md: {err}"))
            })?;
        let _ = validate_okf_project_markdown(&markdown_text)
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;

        let now = now_timestamp();
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let doc_meta = DocumentAssessmentMetadata {
            completed_at: now.as_str().to_owned(),
            overall_ms: duration_ms,
            provider: nanus_cfg.provider.clone(),
            model: nanus_cfg.model.clone(),
            telemetry: inference_telemetry.clone(),
        };
        let markdown_bytes = inject_assessment_frontmatter(&markdown_text, &doc_meta)
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;
        let rendered_str = std::str::from_utf8(&markdown_bytes).map_err(|err| {
            AssessorError::ValidationFailed(format!("injected markdown is not valid UTF-8: {err}"))
        })?;
        let _ = validate_okf_project_markdown(rendered_str)
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;
        let source_hash = compute_blake3_content_hash(&markdown_bytes)
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;
        let corpus_path = msg
            .slug
            .default_corpus_path()
            .map_err(|e| AssessorError::ValidationFailed(e.to_string()))?;

        deps.s3
            .put_object()
            .bucket(&deps.corpus_bucket)
            .key(format!("corpus/{}", corpus_path.as_str()))
            .body(ByteStream::from(markdown_bytes))
            .content_type("text/markdown; charset=utf-8")
            .send()
            .await
            .map_err(|err| AssessorError::StorageError(format!("S3 PutObject failed: {err}")))?;

        apply_assessment_success(
            &mut record,
            validated,
            &actual_sha,
            &corpus_path,
            source_hash,
            &now,
        );

        let committed = put_project_record(&deps.dynamo, &deps.table_name, &record, Some(run_id))
            .await
            .map_err(AssessorError::StorageError)?;
        if !committed {
            warn!(slug, run_id, "Lease superseded before commit");
            return Ok(());
        }

        let run_summary = AssessmentRunSummary {
            run_id: run_id.clone(),
            slug: msg.slug.clone(),
            trigger: msg.trigger,
            status: ProjectStatus::Ready,
            commit_sha: Some(actual_sha),
            duration_ms: Some(duration_ms),
            error_code: None,
            message: Some(format!(
                "assessed with nanus ({}/{})",
                nanus_cfg.provider, nanus_cfg.model
            )),
            started_at: msg.enqueued_at.clone(),
            completed_at: Some(now),
            inference_telemetry: inference_telemetry.clone(),
        };
        put_run_record(&deps.dynamo, &deps.table_name, &run_summary)
            .await
            .map_err(AssessorError::StorageError)?;
        info!(
            slug,
            run_id,
            corpus_path = %corpus_path.as_str(),
            duration_ms,
            "Stage-2 project assessment completed"
        );
        Ok(())
    }
    .await;

    let _ = tokio::fs::remove_dir_all(&work_dir).await;

    if let Err(err) = run_result {
        let now = now_timestamp();
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let is_final = receive_count >= deps.max_receive_count;
        let public_reason = err.public_reason();
        error!(
            slug,
            run_id,
            category = err.category(),
            attempt = receive_count,
            max_attempts = deps.max_receive_count,
            "Stage-2 assessment failed: {err}"
        );
        if is_final {
            apply_final_failure(&mut record, &public_reason, &now);
            if let Err(put_err) =
                put_project_record(&deps.dynamo, &deps.table_name, &record, Some(run_id)).await
            {
                warn!(
                    slug,
                    run_id, "Could not persist final failed project state: {put_err}"
                );
            }
        }
        let failed_run = build_failed_run_summary(
            msg,
            receive_count,
            is_final,
            (now, duration_ms),
            public_reason,
            inference_telemetry,
        );
        if let Err(run_err) = put_run_record(&deps.dynamo, &deps.table_name, &failed_run).await {
            warn!(
                slug,
                run_id, "Could not persist failed assessment run summary: {run_err}"
            );
        }
        return Err(err);
    }

    Ok(())
}

async fn shallow_clone(
    clone_url: &str,
    expected_sha: &str,
    target_dir: &Path,
) -> Result<GitCommitSha, AssessorError> {
    let clone_out = tokio::time::timeout(
        Duration::from_secs(120),
        Command::new("git")
            .args(GIT_HARDENING_ARGS)
            .args([
                "clone",
                "--depth",
                "1",
                "--single-branch",
                "--no-tags",
                "--filter=blob:limit=1m",
                "--",
                clone_url,
            ])
            .arg(target_dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| AssessorError::CloneFailed("git clone timed out after 120s".to_owned()))?
    .map_err(|err| AssessorError::CloneFailed(format!("failed spawning git clone: {err}")))?;
    if !clone_out.status.success() {
        let stderr = String::from_utf8_lossy(&clone_out.stderr);
        return Err(AssessorError::CloneFailed(format!(
            "git clone exited {}: {}",
            clone_out.status,
            tail_str(&stderr, 1024)
        )));
    }

    let mut head = git_rev_parse_head(target_dir).await?;
    if head != expected_sha {
        match tokio::time::timeout(
            Duration::from_secs(60),
            Command::new("git")
                .args(GIT_HARDENING_ARGS)
                .arg("-C")
                .arg(target_dir)
                .args(["fetch", "--depth", "1", "origin", expected_sha])
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        {
            Ok(Ok(out)) if out.status.success() => {}
            Ok(Ok(out)) => {
                warn!(
                    expected_sha,
                    status = %out.status,
                    "fallback git fetch for expected commit SHA did not succeed"
                );
            }
            Ok(Err(err)) => {
                warn!(expected_sha, "failed spawning fallback git fetch: {err}");
            }
            Err(_) => {
                warn!(expected_sha, "fallback git fetch timed out after 60s");
            }
        }
        match tokio::time::timeout(
            Duration::from_secs(15),
            Command::new("git")
                .args(GIT_HARDENING_ARGS)
                .arg("-C")
                .arg(target_dir)
                .args(["checkout", "--detach", expected_sha])
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        {
            Ok(Ok(out)) if out.status.success() => {}
            Ok(Ok(out)) => {
                warn!(
                    expected_sha,
                    status = %out.status,
                    "fallback git checkout for expected commit SHA did not succeed"
                );
            }
            Ok(Err(err)) => {
                warn!(expected_sha, "failed spawning fallback git checkout: {err}");
            }
            Err(_) => {
                warn!(expected_sha, "fallback git checkout timed out after 15s");
            }
        }
        head = git_rev_parse_head(target_dir).await?;
    }

    GitCommitSha::parse(head)
        .map_err(|e| AssessorError::CloneFailed(format!("invalid cloned HEAD sha: {e}")))
}

async fn git_rev_parse_head(target_dir: &Path) -> Result<String, AssessorError> {
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        Command::new("git")
            .args(GIT_HARDENING_ARGS)
            .arg("-C")
            .arg(target_dir)
            .args(["rev-parse", "HEAD"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| AssessorError::CloneFailed("git rev-parse timed out".to_owned()))?
    .map_err(|err| AssessorError::CloneFailed(format!("failed spawning git rev-parse: {err}")))?;
    if !out.status.success() {
        return Err(AssessorError::CloneFailed(format!(
            "git rev-parse failed with {}",
            out.status
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

async fn read_tail_capped_into<R: AsyncRead + Unpin>(
    mut reader: R,
    buf: Arc<Mutex<Vec<u8>>>,
    max_bytes: usize,
) {
    let mut chunk = [0u8; 4_096];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut ring = buf
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if n >= max_bytes {
                    ring.clear();
                    ring.extend_from_slice(&chunk[n.saturating_sub(max_bytes)..n]);
                } else {
                    let excess = ring.len().saturating_add(n).saturating_sub(max_bytes);
                    if excess > 0 {
                        ring.drain(..excess);
                    }
                    ring.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }
}

fn snapshot_buffer(buf: &Mutex<Vec<u8>>) -> Vec<u8> {
    buf.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

async fn finish_pipe_readers(
    stdout_task: Option<tokio::task::JoinHandle<()>>,
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    grace: Duration,
) {
    let out_abort = stdout_task
        .as_ref()
        .map(tokio::task::JoinHandle::abort_handle);
    let err_abort = stderr_task
        .as_ref()
        .map(tokio::task::JoinHandle::abort_handle);
    let _ = tokio::time::timeout(grace, async {
        let out_fut = async {
            if let Some(h) = stdout_task {
                let _ = h.await;
            }
        };
        let err_fut = async {
            if let Some(h) = stderr_task {
                let _ = h.await;
            }
        };
        tokio::join!(out_fut, err_fut);
    })
    .await;
    if let Some(a) = out_abort {
        a.abort();
    }
    if let Some(a) = err_abort {
        a.abort();
    }
}

async fn run_nanus_agent(
    prompt: &str,
    work_dir: &Path,
    api_key: Option<&str>,
    cfg: &NanusRuntimeConfig,
) -> Result<(), AssessorError> {
    let nanus_home = work_dir.join("nanus-home");
    tokio::fs::create_dir_all(&nanus_home)
        .await
        .map_err(|err| {
            AssessorError::InternalError(format!("failed creating nanus-home: {err}"))
        })?;
    let config_path = work_dir.join("nanus-config.toml");
    let config_toml = render_nanus_config_toml(cfg, work_dir, &nanus_home)
        .map_err(|e| AssessorError::ConfigError(e.to_string()))?;
    tokio::fs::write(&config_path, config_toml)
        .await
        .map_err(|err| {
            AssessorError::InternalError(format!("failed writing nanus-config.toml: {err}"))
        })?;

    let args = build_nanus_args(cfg, &config_path, prompt);
    let mut cmd = Command::new(&cfg.binary);
    cmd.args(&args)
        .current_dir(work_dir)
        .env_remove("NANUS_CONFIG")
        .env("NANUS_HOME", &nanus_home)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(key) = api_key {
        cmd.env(nanus_credential_env_var(&cfg.provider), key);
    }

    let mut child = cmd.spawn().map_err(|err| {
        AssessorError::NanusFailed(format!("failed spawning nanus ({}): {err}", cfg.binary))
    })?;
    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    let stdout_task = child.stdout.take().map(|out| {
        tokio::spawn(read_tail_capped_into(
            out,
            Arc::clone(&stdout_buf),
            NANUS_CAPTURE_BYTES_MAX,
        ))
    });
    let stderr_task = child.stderr.take().map(|err| {
        tokio::spawn(read_tail_capped_into(
            err,
            Arc::clone(&stderr_buf),
            NANUS_CAPTURE_BYTES_MAX,
        ))
    });

    let wait_res =
        tokio::time::timeout(Duration::from_secs(cfg.timeout_seconds), child.wait()).await;

    let status = match wait_res {
        Ok(Ok(status)) => status,
        Ok(Err(err)) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            finish_pipe_readers(stdout_task, stderr_task, Duration::from_millis(250)).await;
            return Err(AssessorError::NanusFailed(format!(
                "nanus process error: {err}"
            )));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            finish_pipe_readers(stdout_task, stderr_task, Duration::from_millis(250)).await;
            let stdout_bytes = snapshot_buffer(&stdout_buf);
            let stderr_bytes = snapshot_buffer(&stderr_buf);
            let stderr = String::from_utf8_lossy(&stderr_bytes);
            let stdout = String::from_utf8_lossy(&stdout_bytes);
            error!(
                timeout_seconds = cfg.timeout_seconds,
                stderr = %tail_str(&stderr, 4096),
                stdout = %tail_str(&stdout, 2048),
                "nanus timed out"
            );
            return Err(AssessorError::NanusTimeout(format!(
                "TimeoutExpired ({}s)",
                cfg.timeout_seconds
            )));
        }
    };

    finish_pipe_readers(stdout_task, stderr_task, Duration::from_secs(2)).await;
    if !status.success() {
        let stdout_bytes = snapshot_buffer(&stdout_buf);
        let stderr_bytes = snapshot_buffer(&stderr_buf);
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let stdout = String::from_utf8_lossy(&stdout_bytes);
        error!(
            status = %status,
            stderr = %tail_str(&stderr, 4096),
            stdout = %tail_str(&stdout, 2048),
            "nanus exited non-zero"
        );
        return Err(AssessorError::NanusFailed(format!(
            "nanus exited with {status}"
        )));
    }
    Ok(())
}

async fn load_secret(
    secrets: Option<&SecretsClient>,
    secret_arn: &str,
    optional: bool,
) -> Result<Option<String>, String> {
    if secret_arn.trim().is_empty() {
        if optional {
            return Ok(None);
        }
        return Err("NANUS_LLM_SECRET_ARN is required for built-in nanus providers".to_owned());
    }
    let Some(client) = secrets else {
        if optional {
            return Ok(None);
        }
        return Err("Secrets Manager client not initialized".to_owned());
    };
    match client.get_secret_value().secret_id(secret_arn).send().await {
        Ok(resp) => {
            let trimmed = resp.secret_string().map_or("", str::trim);
            if trimmed.is_empty() {
                if optional {
                    Ok(None)
                } else {
                    Err("NANUS_LLM_SECRET_ARN returned empty SecretString".to_owned())
                }
            } else {
                Ok(Some(trimmed.to_owned()))
            }
        }
        Err(err) => {
            if optional {
                Ok(None)
            } else {
                Err(format!("SecretsManager GetSecretValue failed: {err}"))
            }
        }
    }
}

async fn load_corpus_catalog(s3: &S3Client, bucket: &str) -> Vec<String> {
    let scope_bytes = match s3
        .get_object()
        .bucket(bucket)
        .key("index-state/scope.json")
        .send()
        .await
    {
        Ok(obj) => match obj.body.collect().await {
            Ok(data) => data.into_bytes(),
            Err(err) => {
                warn!("Could not read index-state/scope.json body: {err}");
                return Vec::new();
            }
        },
        Err(err) => {
            warn!(bucket, "Could not load index-state/scope.json: {err}");
            return Vec::new();
        }
    };
    let Ok(scope) = serde_json::from_slice::<Value>(&scope_bytes) else {
        warn!("Malformed JSON in index-state/scope.json");
        return Vec::new();
    };

    let excluded: HashSet<String> = scope
        .get("exclude_paths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut paths: BTreeSet<String> = scope
        .get("include_paths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|p| {
            Path::new(p)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                && !excluded.contains(*p)
        })
        .map(str::to_owned)
        .collect();

    let prefixes: Vec<String> = scope
        .get("include_prefixes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();

    let mut pages_used: usize = 0;
    for raw_prefix in prefixes {
        let s3_prefix = format!("corpus/{}", raw_prefix.trim_start_matches('/'));
        let mut token: Option<String> = None;
        while pages_used < CORPUS_LIST_PAGES_MAX && paths.len() < CORPUS_CATALOG_DOCS_MAX {
            let mut req = s3
                .list_objects_v2()
                .bucket(bucket)
                .prefix(&s3_prefix)
                .max_keys(1000);
            if let Some(ref t) = token {
                req = req.continuation_token(t);
            }
            let Ok(resp) = req.send().await else {
                warn!(bucket, prefix = %s3_prefix, "ListObjectsV2 failed building corpus catalog");
                break;
            };
            pages_used = pages_used.saturating_add(1);
            for obj in resp.contents() {
                if let Some(key) = obj.key()
                    && let Some(rel) = key.strip_prefix("corpus/")
                    && Path::new(rel)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                    && !excluded.contains(rel)
                {
                    paths.insert(rel.to_owned());
                    if paths.len() >= CORPUS_CATALOG_DOCS_MAX {
                        break;
                    }
                }
            }
            if resp.is_truncated() == Some(true) {
                token = resp.next_continuation_token().map(str::to_owned);
                if token.is_none() {
                    break;
                }
            } else {
                break;
            }
        }
    }

    paths.into_iter().take(CORPUS_CATALOG_DOCS_MAX).collect()
}

async fn get_project_record(
    dynamo: &DynamoClient,
    table_name: &str,
    slug: &str,
) -> Result<Option<ProjectRecord>, String> {
    let resp = dynamo
        .get_item()
        .table_name(table_name)
        .key("pk", AttributeValue::S(format!("PROJECT#{slug}")))
        .key("sk", AttributeValue::S("METADATA".to_owned()))
        .send()
        .await
        .map_err(|err| format!("DynamoDB GetItem project failed: {err}"))?;
    let Some(item) = resp.item() else {
        return Ok(None);
    };
    let Some(AttributeValue::S(raw)) = item.get("payload_json") else {
        return Err("DynamoDB project item missing payload_json".to_owned());
    };
    let record: ProjectRecord = serde_json::from_str(raw)
        .map_err(|err| format!("failed decoding ProjectRecord JSON: {err}"))?;
    Ok(Some(record))
}

async fn put_project_record(
    dynamo: &DynamoClient,
    table_name: &str,
    record: &ProjectRecord,
    expected_lease_run_id: Option<&str>,
) -> Result<bool, String> {
    let checked = record
        .last_checked_at
        .as_ref()
        .map_or("0000-00-00T00:00:00Z", Timestamp::as_str);
    let payload_json = serde_json::to_string(record)
        .map_err(|err| format!("failed serializing ProjectRecord: {err}"))?;

    let mut item: HashMap<String, AttributeValue> = HashMap::new();
    item.insert(
        "pk".to_owned(),
        AttributeValue::S(format!("PROJECT#{}", record.slug.as_str())),
    );
    item.insert("sk".to_owned(), AttributeValue::S("METADATA".to_owned()));
    item.insert(
        "gsi1_pk".to_owned(),
        AttributeValue::S("PROJECTS".to_owned()),
    );
    item.insert(
        "gsi1_sk".to_owned(),
        AttributeValue::S(format!(
            "{}#{}",
            record.updated_at.as_str(),
            record.slug.as_str()
        )),
    );
    item.insert(
        "gsi2_pk".to_owned(),
        AttributeValue::S(format!("STATUS#{}", record.status.as_str())),
    );
    item.insert(
        "gsi2_sk".to_owned(),
        AttributeValue::S(format!("{checked}#{}", record.slug.as_str())),
    );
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

    let mut req = dynamo
        .put_item()
        .table_name(table_name)
        .set_item(Some(item));
    if let Some(run_id) = expected_lease_run_id {
        req = req
            .condition_expression("attribute_exists(pk) AND lease_run_id = :run_id")
            .expression_attribute_values(":run_id", AttributeValue::S(run_id.to_owned()));
    }

    match req.send().await {
        Ok(_) => Ok(true),
        Err(sdk_err) => {
            if expected_lease_run_id.is_some()
                && sdk_err
                    .as_service_error()
                    .is_some_and(aws_sdk_dynamodb::operation::put_item::PutItemError::is_conditional_check_failed_exception)
            {
                return Ok(false);
            }
            Err(format!("DynamoDB PutItem project failed: {sdk_err}"))
        }
    }
}

fn serialize_validated_run(run: &AssessmentRunSummary) -> Result<String, String> {
    if let Some(ref telemetry) = run.inference_telemetry {
        telemetry
            .validate()
            .map_err(|err| format!("invalid AssessmentRunSummary inference_telemetry: {err}"))?;
    }
    serde_json::to_string(run)
        .map_err(|err| format!("failed serializing AssessmentRunSummary: {err}"))
}

async fn put_run_record(
    dynamo: &DynamoClient,
    table_name: &str,
    run: &AssessmentRunSummary,
) -> Result<(), String> {
    let payload_json = serialize_validated_run(run)?;
    let ttl_epoch = now_unix_secs().saturating_add(RUN_TTL_SECONDS);
    dynamo
        .put_item()
        .table_name(table_name)
        .item(
            "pk",
            AttributeValue::S(format!("ASSESSMENT#{}", run.slug.as_str())),
        )
        .item(
            "sk",
            AttributeValue::S(format!("RUN#{}#{}", run.started_at.as_str(), run.run_id)),
        )
        .item("payload_json", AttributeValue::S(payload_json))
        .item("ttl_epoch", AttributeValue::N(ttl_epoch.to_string()))
        .send()
        .await
        .map_err(|err| format!("DynamoDB PutItem assessment run failed: {err}"))?;
    Ok(())
}

async fn release_failed_message(sqs: &SqsClient, queue_url: &str, receipt_handle: &str) {
    if let Err(err) = sqs
        .change_message_visibility()
        .queue_url(queue_url)
        .receipt_handle(receipt_handle)
        .visibility_timeout(ASSESS_RETRY_VISIBILITY_SECONDS)
        .send()
        .await
    {
        warn!("Could not release failed SQS message early: {err}");
    }
}

/// Parses `SQS_MAX_RECEIVE_COUNT` from environment with fallback to `3`.
#[must_use]
pub fn parse_max_receive_count(raw: Option<&str>) -> u32 {
    raw.and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_SQS_MAX_RECEIVE_COUNT)
        .max(1)
}

fn now_unix_secs() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    i64::try_from(secs).unwrap_or(0)
}

fn now_timestamp() -> Timestamp {
    Timestamp::from_unix_secs(now_unix_secs())
}

fn tail_str(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_owned();
    }
    trimmed
        .chars()
        .skip(count.saturating_sub(max_chars))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::load_nanus_config_from;
    use portal_types::{
        AbsoluteUrl, AssessmentTrigger, InklingRelevance, ProjectArchitecture, ProjectForge,
        ProjectSlug,
    };

    fn unique_tmp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!(
            "inkytinky-assessor-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn routing_query_flattens_truncates_utf8_and_ignores_symlinks() {
        assert_eq!(
            single_line("a\nb\x1b[31m\u{200B}\u{FEFF}\nc.txt"),
            "a b [31m c.txt"
        );

        let tmp = unique_tmp_dir("routing");
        let _ = std::fs::remove_dir_all(&tmp);
        let sample = tmp.join("sample");
        std::fs::create_dir_all(&sample).unwrap();
        std::fs::write(sample.join("Cargo.toml"), "[package]\nname='inky'\n").unwrap();
        std::fs::write(
            sample.join("README.md"),
            format!("# inky-lambda\0\n{}", "CUDA KV cartridge ".repeat(200)),
        )
        .unwrap();
        let q = extract_routing_query(&sample, "github-antstanley-inky-lambda", 2_048);
        assert!(q.contains("github-antstanley-inky-lambda"));
        assert!(q.contains("Cargo.toml"));
        assert!(!q.contains('\0'));
        assert!(q.len() <= 2_048);

        // Multi-byte UTF-8 boundary truncation must never panic or exceed max_bytes.
        std::fs::write(sample.join("README.md"), "🚀".repeat(600)).unwrap();
        let q_utf8 = extract_routing_query(&sample, "slug", 55);
        assert!(q_utf8.len() <= 55);
        assert!(std::str::from_utf8(q_utf8.as_bytes()).is_ok());

        // Symlinked README.md must be skipped so repositories cannot exfiltrate host files.
        #[cfg(unix)]
        {
            let secret = tmp.join("host-secret.txt");
            std::fs::write(&secret, "TOP_SECRET_HOST_CONTENT").unwrap();
            let sym_repo = tmp.join("sym-repo");
            std::fs::create_dir_all(&sym_repo).unwrap();
            std::os::unix::fs::symlink(&secret, sym_repo.join("README.md")).unwrap();
            std::fs::write(sym_repo.join("README.txt"), "SAFE_FALLBACK_README").unwrap();

            let q_sym = extract_routing_query(&sym_repo, "sym-slug", 2_048);
            assert!(!q_sym.contains("TOP_SECRET_HOST_CONTENT"));
            assert!(q_sym.contains("SAFE_FALLBACK_README"));
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prompt_excludes_opaque_expanded_and_source_hash_stubs() {
        let catalog = vec![
            "notes/article/inkling-ikv.md".to_owned(),
            "notes/expanded/W7161581731.md".to_owned(),
            "notes/web/sol/source-182b118ccd949932.md".to_owned(),
            "notes/web/nvidia-matmul.md".to_owned(),
        ];
        let prompt = build_nanus_prompt(
            "https://github.com/antstanley/inky-lambda",
            &"a".repeat(40),
            r#"{"schema_version": 1, "terms": []}"#,
            "---\ntype: project\n---\n",
            &catalog,
        );
        assert!(prompt.contains("notes/article/inkling-ikv.md"));
        assert!(prompt.contains("notes/web/nvidia-matmul.md"));
        assert!(!prompt.contains("notes/expanded/W7161581731.md"));
        assert!(!prompt.contains("source-182b118ccd949932.md"));
        assert!(prompt.contains("file_path: \"project.md\""));
        assert!(prompt.contains("mode: \"overwrite\""));
    }

    #[test]
    fn nanus_timeout_clamps_to_lambda_deadline_and_deadline_conversion_handles_edges() {
        let env = HashMap::from([("NANUS_TIMEOUT_SECONDS", "780")]);
        let cfg = load_nanus_config_from(|k| env.get(k).map(|v| (*v).to_owned())).unwrap();
        let now = Instant::now();
        assert_eq!(
            clamp_nanus_timeout(cfg.clone(), None, now)
                .unwrap()
                .timeout_seconds,
            780
        );
        assert_eq!(
            clamp_nanus_timeout(cfg.clone(), Some(now + Duration::from_secs(675)), now)
                .unwrap()
                .timeout_seconds,
            630
        );
        assert!(clamp_nanus_timeout(cfg, Some(now + Duration::from_secs(60)), now).is_err());

        // lambda_deadline_to_instant_at edge cases: 0 => None, past => now, future => now + delta.
        assert!(lambda_deadline_to_instant_at(0, 1_000, now).is_none());
        assert_eq!(lambda_deadline_to_instant_at(500, 1_000, now), Some(now));
        assert_eq!(
            lambda_deadline_to_instant_at(11_000, 1_000, now),
            Some(now + Duration::from_secs(10))
        );

        assert_eq!(parse_max_receive_count(None), DEFAULT_SQS_MAX_RECEIVE_COUNT);
        assert_eq!(parse_max_receive_count(Some("0")), 1);
        assert_eq!(
            parse_max_receive_count(Some("not-a-num")),
            DEFAULT_SQS_MAX_RECEIVE_COUNT
        );
        assert_eq!(parse_max_receive_count(Some("5")), 5);
    }

    #[test]
    fn public_failure_reason_sanitizes_internal_diagnostics_and_tracks_lease_transitions() {
        let err = AssessorError::SecretError(
            "SecretsManager arn:aws:secretsmanager:us-east-1:123456789012:secret:key denied"
                .to_owned(),
        );
        let public = err.public_reason();
        assert_eq!(public, "Stage-2 assessment failed: SecretError");
        assert!(!public.contains("arn:aws:"));

        let slug = ProjectSlug::parse("github-antstanley-inky-lambda").unwrap();
        let canonical = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda").unwrap();
        let clone = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda.git").unwrap();
        let sha = GitCommitSha::parse("a".repeat(40)).unwrap();
        let ts = Timestamp::parse("2026-12-12T00:00:00Z").unwrap();
        let msg = ProjectAssessMessage {
            run_id: "run-42".to_owned(),
            slug: slug.clone(),
            canonical_repo_url: canonical.clone(),
            clone_url: clone.clone(),
            forge: ProjectForge::Github,
            default_branch: "main".to_owned(),
            commit_sha: sha.clone(),
            trigger: AssessmentTrigger::Submission,
            enqueued_at: ts.clone(),
        };

        // Intermediate attempt keeps run_id suffixed `-a1`; final attempt uses canonical `run_id`.
        let mid_run =
            build_failed_run_summary(&msg, 1, false, (ts.clone(), 1234), public.clone(), None);
        assert_eq!(mid_run.run_id, "run-42-a1");
        assert_eq!(
            mid_run.message.as_deref(),
            Some("Stage-2 assessment failed: SecretError")
        );
        let final_run =
            build_failed_run_summary(&msg, 3, true, (ts.clone(), 5678), public.clone(), None);
        assert_eq!(final_run.run_id, "run-42");

        let mut rec = ProjectRecord {
            slug,
            display_name: "antstanley/inky-lambda".to_owned(),
            summary: None,
            forge: ProjectForge::Github,
            canonical_repo_url: canonical,
            clone_url: clone,
            default_branch: Some("main".to_owned()),
            last_assessed_commit: None,
            latest_seen_commit: Some(sha.clone()),
            corpus_path: None,
            source_hash: None,
            status: ProjectStatus::Assessing,
            status_reason: None,
            assessment_lease_run_id: Some("run-42".to_owned()),
            assessment_lease_expires_at: Some(ts.clone()),
            architectures: Vec::new(),
            techniques: Vec::new(),
            features: Vec::new(),
            methods: Vec::new(),
            research_refs: Vec::new(),
            primary_language: None,
            license: None,
            submitted_at: ts.clone(),
            last_checked_at: Some(ts.clone()),
            last_assessed_at: None,
            updated_at: ts.clone(),
            assessment_count: 0,
        };

        // Final failure clears the active lease and marks Failed.
        let mut failed_rec = rec.clone();
        apply_final_failure(&mut failed_rec, &public, &ts);
        assert_eq!(failed_rec.status, ProjectStatus::Failed);
        assert!(failed_rec.assessment_lease_run_id.is_none());
        assert!(failed_rec.assessment_lease_expires_at.is_none());
        assert_eq!(failed_rec.status_reason.as_deref(), Some(public.as_str()));

        // Success clears lease, increments assessment_count, and marks Ready.
        let output = AssessmentOutput {
            display_name: "inky-lambda".to_owned(),
            summary: "CUDA engine".to_owned(),
            architectures: vec![ProjectArchitecture::Cuda],
            techniques: vec!["kv-cartridges".to_owned()],
            features: Vec::new(),
            methods: Vec::new(),
            research_refs: Vec::new(),
            primary_language: Some("Rust".to_owned()),
            license: Some("MIT".to_owned()),
            inkling_relevance: InklingRelevance::High,
        };
        let cp = CorpusPath::parse("notes/projects/github-antstanley-inky-lambda.md".to_owned())
            .unwrap();
        let hash = compute_blake3_content_hash(b"hello").unwrap();
        apply_assessment_success(&mut rec, output, &sha, &cp, hash, &ts);
        assert_eq!(rec.status, ProjectStatus::Ready);
        assert_eq!(rec.assessment_count, 1);
        assert!(rec.assessment_lease_run_id.is_none());
        assert!(rec.assessment_lease_expires_at.is_none());
        assert_eq!(rec.corpus_path, Some(cp));
    }

    #[test]
    fn serialize_validated_run_enforces_telemetry_bounds() {
        let slug = ProjectSlug::parse("github-antstanley-inky-lambda").unwrap();
        let canonical = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda").unwrap();
        let clone = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda.git").unwrap();
        let sha = GitCommitSha::parse("a".repeat(40)).unwrap();
        let ts = Timestamp::parse("2026-12-12T00:00:00Z").unwrap();
        let msg = ProjectAssessMessage {
            run_id: "run-42".to_owned(),
            slug,
            canonical_repo_url: canonical,
            clone_url: clone,
            forge: ProjectForge::Github,
            default_branch: "main".to_owned(),
            commit_sha: sha,
            trigger: AssessmentTrigger::Submission,
            enqueued_at: ts.clone(),
        };
        let enriched_tel = AssessmentInferenceTelemetry {
            cartridge_mode: portal_types::InferenceCartridgeMode::Pool,
            routed_chunks: vec!["core_curated".to_owned()],
            total_turns: 2,
            avg_ttft_ms: Some(180),
            avg_decode_tok_s_x100: Some(8_100),
            peak_active_vram_mib: Some(460),
            inference_duration_ms: Some(4_500),
            context_prefix_tokens: Some(457_754),
            peak_prompt_tokens: Some(1_200),
            total_completion_tokens: Some(320),
            estimated_cost_micro_usd: Some(3_450),
            inference_platform: Some(
                "AWS Lambda Managed Instances · g6e.xlarge (NVIDIA L40S 48 GiB, us-east-1) · inkling-2-mini"
                    .to_owned(),
            ),
        };
        let ok_run = build_failed_run_summary(
            &msg,
            3,
            true,
            (ts.clone(), 5678),
            "Stage-2 assessment failed: NanusFailed".to_owned(),
            Some(enriched_tel.clone()),
        );
        assert!(serialize_validated_run(&ok_run).is_ok());

        let mut bad_tel = enriched_tel;
        bad_tel.inference_platform = Some("   ".to_owned());
        let bad_run = build_failed_run_summary(
            &msg,
            3,
            true,
            (ts, 5678),
            "Stage-2 assessment failed: NanusFailed".to_owned(),
            Some(bad_tel),
        );
        assert!(serialize_validated_run(&bad_run).is_err());
    }

    #[tokio::test]
    async fn read_tail_capped_preserves_last_bytes_without_unbounded_growth() {
        let mut payload = vec![b'a'; 10_000];
        payload.extend_from_slice(b"TAIL_SENTINEL");
        let buf = Arc::new(Mutex::new(Vec::new()));
        read_tail_capped_into(&payload[..], Arc::clone(&buf), 64).await;
        let capped = snapshot_buffer(&buf);
        assert_eq!(capped.len(), 64);
        assert!(capped.ends_with(b"TAIL_SENTINEL"));
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn run_nanus_agent_handles_timeout_and_nonzero_exit_cleanly() {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = unique_tmp_dir("nanus-proc");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Fake nanus script that prints diagnostic output then hangs past timeout.
        let slow_bin = tmp.join("fake-nanus-slow.sh");
        std::fs::write(
            &slow_bin,
            "#!/bin/sh\necho 'stdout diag'\necho 'stderr diag' >&2\nexec sleep 30\n",
        )
        .unwrap();
        std::fs::set_permissions(&slow_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let cfg = NanusRuntimeConfig {
            provider: "anthropic".to_owned(),
            model: "claude-sonnet-4-20250514".to_owned(),
            base_url: None,
            binary: slow_bin.to_string_lossy().into_owned(),
            timeout_seconds: 1,
            context_mode: "managed".to_owned(),
            stream_usage: true,
            context_budget: None,
            max_tokens: None,
            inference_lambda_arn: None,
            inference_streaming: true,
        };
        let work_timeout = tmp.join("work-timeout");
        std::fs::create_dir_all(&work_timeout).unwrap();
        let started = Instant::now();
        let err = run_nanus_agent("prompt", &work_timeout, Some("sk-test"), &cfg)
            .await
            .unwrap_err();
        assert!(matches!(err, AssessorError::NanusTimeout(_)));
        assert!(started.elapsed() < Duration::from_secs(5));

        // Non-zero exit returns NanusFailed.
        let fail_bin = tmp.join("fake-nanus-fail.sh");
        std::fs::write(&fail_bin, "#!/bin/sh\necho 'boom' >&2\nexit 7\n").unwrap();
        std::fs::set_permissions(&fail_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut fail_cfg = cfg;
        fail_cfg.binary = fail_bin.to_string_lossy().into_owned();
        let work_fail = tmp.join("work-fail");
        std::fs::create_dir_all(&work_fail).unwrap();
        let err = run_nanus_agent("prompt", &work_fail, Some("sk-test"), &fail_cfg)
            .await
            .unwrap_err();
        assert!(matches!(err, AssessorError::NanusFailed(_)));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
