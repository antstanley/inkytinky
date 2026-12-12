//! Deterministic OKF v0.2 project page validation, curated taxonomy normalization,
//! `ProjectAssessMessage` hygiene, and `nanus v0.1.0` runtime configuration.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use portal_types::limits::INFERENCE_PLATFORM_BYTES_MAX;
use portal_types::{
    AssessmentInferenceTelemetry, AssessmentOutput, ContentHash, CorpusPath,
    InferenceCartridgeMode, InklingRelevance, ProjectArchitecture, ProjectAssessMessage,
    ProjectTaxonomy, TaxonomyKind,
};
use serde_json::Value;
use thiserror::Error;

/// Maximum OKF Markdown byte size (`4 MiB`).
pub const CORPUS_DOCUMENT_BYTES_MAX: usize = 4_194_304;
/// Maximum normalized items per taxonomy dimension (technique / feature / method).
pub const PROJECT_DIMENSION_ITEMS_MAX: usize = 32;
/// Maximum verified research references persisted per project.
pub const PROJECT_RESEARCH_REFS_MAX: usize = 64;
/// Minimum allowed `nanus` timeout in seconds.
pub const NANUS_TIMEOUT_SECONDS_MIN: u64 = 30;
/// Maximum allowed `nanus` timeout in seconds.
pub const NANUS_TIMEOUT_SECONDS_MAX: u64 = 840;
/// Default `nanus` timeout for external LLM providers.
pub const NANUS_DEFAULT_TIMEOUT_SECONDS: u64 = 720;
/// Default `nanus` timeout for GPU Lambda inference runs.
pub const NANUS_DEFAULT_GPU_TIMEOUT_SECONDS: u64 = 780;
/// Default `nanus` context budget for GPU Lambda inference runs (`128 KiB` tokens).
pub const NANUS_DEFAULT_GPU_CONTEXT_BUDGET: u32 = 131_072;
/// Default `nanus` `max_tokens` for GPU Lambda inference runs (avoids `inky-lambda`'s 256 fallback).
pub const NANUS_DEFAULT_GPU_MAX_TOKENS: u32 = 8_192;

const BUILTIN_PROVIDERS: [&str; 5] = ["deepseek", "zai", "anthropic", "openai", "inception"];
const ALLOWED_CLONE_HOSTS: [&str; 5] = [
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "tangled.org",
    "tangled.sh",
];
const REQUIRED_OKF_SECTIONS: [&str; 5] = [
    "## Overview & Architecture",
    "## Techniques, Methods & Corpus Links",
    "## Performance Benchmarks",
    "## Correctness & Evaluation",
    "## Quick Start & Usage",
];

/// Validation and configuration errors returned before touching `/tmp`, `git`, S3, or `DynamoDB`.
#[derive(Debug, Error)]
pub enum ValidationError {
    /// Invalid configuration or runtime parameter.
    #[error("{0}")]
    InvalidInput(String),
    /// Invalid taxonomy manifest JSON or unsupported schema version.
    #[error("invalid taxonomy manifest: {0}")]
    InvalidTaxonomy(String),
    /// Invalid OKF v0.2 Markdown document.
    #[error("invalid OKF v0.2 markdown: {0}")]
    InvalidMarkdown(String),
    /// Invalid `AssessmentOutput` JSON emitted by `nanus`.
    #[error("invalid AssessmentOutput: {0}")]
    InvalidAssessmentOutput(String),
}

/// Configurable LLM backend settings for invoking `nanus v0.1.0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NanusRuntimeConfig {
    /// Provider name (built-in or custom OpenAI-compatible).
    pub provider: String,
    /// Model identifier passed to `nanus`.
    pub model: String,
    /// Optional explicit OpenAI/Anthropic base URL.
    pub base_url: Option<String>,
    /// Path or binary name for the `nanus` executable.
    pub binary: String,
    /// Subprocess wall-clock timeout in seconds (`30..=840`).
    pub timeout_seconds: u64,
    /// `nanus` context mode (`managed` or `legacy`).
    pub context_mode: String,
    /// Whether custom `OpenAI` providers request `stream_options.include_usage`.
    pub stream_usage: bool,
    /// Optional `nanus` context budget in estimated tokens.
    pub context_budget: Option<u32>,
    /// Optional `max_tokens` sent per completion turn.
    pub max_tokens: Option<u32>,
    /// Published GPU Lambda ARN (`...:$LATEST.PUBLISHED`) when routing through the loopback proxy.
    pub inference_lambda_arn: Option<String>,
    /// Whether the loopback proxy uses `InvokeWithResponseStream` (`true`) or buffered `Invoke` (`false`).
    pub inference_streaming: bool,
}

impl NanusRuntimeConfig {
    /// Returns `true` when `provider` maps to a `[providers.<name>]` table in `nanus-config.toml`.
    #[must_use]
    pub fn is_custom_provider(&self) -> bool {
        !BUILTIN_PROVIDERS.contains(&self.provider.as_str())
    }

    /// Returns `true` when `nanus` routes through the in-process IAM Lambda loopback proxy.
    #[must_use]
    pub const fn uses_gpu_lambda_proxy(&self) -> bool {
        self.inference_lambda_arn.is_some()
    }
}

/// Derives `nanus v0.1.0`'s fallback credential env var (`<NAME>_API_KEY`).
#[must_use]
pub fn nanus_credential_env_var(provider: &str) -> String {
    let prefix: String = provider
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{prefix}_API_KEY")
}

/// Validates a `ProjectAssessMessage` before creating `/tmp/work/<run_id>` or invoking `git`.
pub fn validate_assess_message(msg: &ProjectAssessMessage) -> Result<(), ValidationError> {
    if !is_valid_run_id(&msg.run_id) {
        return Err(ValidationError::InvalidInput(
            "Invalid run_id in assessment message".to_owned(),
        ));
    }
    let clone_url = msg.clone_url.as_str();
    let Some(after_scheme) = clone_url.strip_prefix("https://") else {
        return Err(ValidationError::InvalidInput(
            "clone_url must use https://".to_owned(),
        ));
    };
    let host = after_scheme
        .split_once('/')
        .map_or(after_scheme, |(h, _)| h)
        .to_ascii_lowercase();
    let has_forbidden = clone_url
        .chars()
        .any(|ch| matches!(ch, '?' | '#' | '\\') || (ch as u32) <= 0x20 || (ch as u32) == 0x7F);
    if !ALLOWED_CLONE_HOSTS.contains(&host.as_str()) || has_forbidden {
        return Err(ValidationError::InvalidInput(format!(
            "Disallowed or unsafe clone_url host: {host:?}"
        )));
    }
    Ok(())
}

/// Loads and validates `nanus v0.1.0` configuration from a key-value environment map.
#[allow(clippy::too_many_lines)]
pub fn load_nanus_config_from<F>(get_env: F) -> Result<NanusRuntimeConfig, ValidationError>
where
    F: Fn(&str) -> Option<String>,
{
    let provider = get_env("NANUS_PROVIDER")
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "anthropic".to_owned());
    let model = get_env("NANUS_MODEL")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "claude-sonnet-4-20250514".to_owned());
    let base_url = get_env("NANUS_BASE_URL")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    let inference_lambda_arn = get_env("NANUS_INFERENCE_LAMBDA_ARN")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());

    if let Some(ref arn) = inference_lambda_arn
        && !is_valid_published_lambda_arn(arn)
    {
        return Err(ValidationError::InvalidInput(
            "NANUS_INFERENCE_LAMBDA_ARN must be a published Lambda ARN ending in :$LATEST.PUBLISHED"
                .to_owned(),
        ));
    }

    let inference_streaming =
        parse_bool_env(get_env("NANUS_INFERENCE_STREAMING").as_deref(), true)?;
    let binary = get_env("NANUS_BIN")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "nanus".to_owned());

    let default_timeout = if inference_lambda_arn.is_some() {
        NANUS_DEFAULT_GPU_TIMEOUT_SECONDS
    } else {
        NANUS_DEFAULT_TIMEOUT_SECONDS
    };
    let timeout_seconds = match get_env("NANUS_TIMEOUT_SECONDS")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    {
        Some(raw) => raw.parse::<u64>().map_err(|_| {
            ValidationError::InvalidInput(format!("Invalid NANUS_TIMEOUT_SECONDS: {raw:?}"))
        })?,
        None => default_timeout,
    };
    if !(NANUS_TIMEOUT_SECONDS_MIN..=NANUS_TIMEOUT_SECONDS_MAX).contains(&timeout_seconds) {
        return Err(ValidationError::InvalidInput(format!(
            "NANUS_TIMEOUT_SECONDS {timeout_seconds} outside {NANUS_TIMEOUT_SECONDS_MIN}..={NANUS_TIMEOUT_SECONDS_MAX}"
        )));
    }

    let is_custom = !BUILTIN_PROVIDERS.contains(&provider.as_str());
    let default_context_mode = if is_custom { "legacy" } else { "managed" };
    let context_mode = get_env("NANUS_CONTEXT_MODE")
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default_context_mode.to_owned());
    if !matches!(context_mode.as_str(), "managed" | "legacy") {
        return Err(ValidationError::InvalidInput(format!(
            "NANUS_CONTEXT_MODE {context_mode:?} must be 'managed' or 'legacy'"
        )));
    }

    let stream_usage = parse_bool_env(get_env("NANUS_STREAM_USAGE").as_deref(), true)?;
    let mut context_budget = parse_optional_positive_u32(
        get_env("NANUS_CONTEXT_BUDGET").as_deref(),
        "NANUS_CONTEXT_BUDGET",
    )?;
    if context_budget.is_none() && inference_lambda_arn.is_some() {
        context_budget = Some(NANUS_DEFAULT_GPU_CONTEXT_BUDGET);
    }
    let mut max_tokens =
        parse_optional_positive_u32(get_env("NANUS_MAX_TOKENS").as_deref(), "NANUS_MAX_TOKENS")?;
    if max_tokens.is_none() && inference_lambda_arn.is_some() {
        max_tokens = Some(NANUS_DEFAULT_GPU_MAX_TOKENS);
    }

    if has_control_chars(&model) {
        return Err(ValidationError::InvalidInput(
            "NANUS_MODEL must not contain control characters".to_owned(),
        ));
    }

    if is_custom {
        if !is_valid_custom_provider_name(&provider) {
            return Err(ValidationError::InvalidInput(format!(
                "Custom NANUS_PROVIDER {provider:?} must match ^[a-z0-9][a-z0-9_-]{{0,63}}$"
            )));
        }
        let allow_omitted_base_url = inference_lambda_arn.is_some() && provider == "inkling-2-mini";
        match base_url.as_deref() {
            None if !allow_omitted_base_url => {
                return Err(ValidationError::InvalidInput(format!(
                    "Custom openai-chat-completions provider {provider:?} requires an http:// or https:// NANUS_BASE_URL"
                )));
            }
            Some(url) if !(url.starts_with("http://") || url.starts_with("https://")) => {
                return Err(ValidationError::InvalidInput(format!(
                    "Custom openai-chat-completions provider {provider:?} requires an http:// or https:// NANUS_BASE_URL"
                )));
            }
            _ => {}
        }
    } else {
        if inference_lambda_arn.is_some() {
            return Err(ValidationError::InvalidInput(format!(
                "NANUS_INFERENCE_LAMBDA_ARN requires a custom OpenAI-compatible provider (e.g. 'inkling-2-mini'), not built-in {provider:?}"
            )));
        }
        if let Some(ref url) = base_url
            && !(url.starts_with("http://") || url.starts_with("https://"))
        {
            return Err(ValidationError::InvalidInput(
                "NANUS_BASE_URL must start with http:// or https://".to_owned(),
            ));
        }
    }

    Ok(NanusRuntimeConfig {
        provider,
        model,
        base_url,
        binary,
        timeout_seconds,
        context_mode,
        stream_usage,
        context_budget,
        max_tokens,
        inference_lambda_arn,
        inference_streaming,
    })
}

/// Loads `NanusRuntimeConfig` from process environment variables.
pub fn load_nanus_config() -> Result<NanusRuntimeConfig, ValidationError> {
    load_nanus_config_from(|key| std::env::var(key).ok())
}

/// Renders a `config_version = 1` TOML config file for `nanus v0.1.0`.
pub fn render_nanus_config_toml(
    cfg: &NanusRuntimeConfig,
    workspace_root: &Path,
    nanus_home: &Path,
) -> Result<String, ValidationError> {
    let mut lines = vec![
        "config_version = 1".to_owned(),
        format!("provider = {}", toml_str(&cfg.provider)?),
        format!("model = {}", toml_str(&cfg.model)?),
        format!(
            "workspace_root = {}",
            toml_str(&workspace_root.to_string_lossy())?
        ),
        format!("home = {}", toml_str(&nanus_home.to_string_lossy())?),
        "sandbox_mode = \"workspace_write\"".to_owned(),
        "approval_policy = \"per_call\"".to_owned(),
        "remember_selection = false".to_owned(),
    ];

    if cfg.is_custom_provider() {
        let Some(ref base_url) = cfg.base_url else {
            return Err(ValidationError::InvalidInput(
                "Custom provider requires base_url before rendering nanus-config.toml".to_owned(),
            ));
        };
        lines.push(String::new());
        lines.push(format!("[providers.{}]", cfg.provider));
        lines.push("type = \"openai-chat-completions\"".to_owned());
        lines.push(format!("base_url = {}", toml_str(base_url)?));
        lines.push(format!("model = {}", toml_str(&cfg.model)?));
        lines.push(format!(
            "stream_usage = {}",
            if cfg.stream_usage { "true" } else { "false" }
        ));
        if let Some(max_tokens) = cfg.max_tokens {
            lines.push(format!("max_tokens = {max_tokens}"));
        }
        if let Some(budget) = cfg.context_budget {
            lines.push(format!("context_budget = {budget}"));
        }
    } else {
        if let Some(ref base_url) = cfg.base_url {
            lines.push(format!("base_url = {}", toml_str(base_url)?));
        }
        if let Some(max_tokens) = cfg.max_tokens {
            lines.push(format!("max_tokens = {max_tokens}"));
        }
        if let Some(budget) = cfg.context_budget {
            lines.push(format!("context_budget = {budget}"));
        }
    }

    Ok(format!("{}\n", lines.join("\n")))
}

/// Builds the exact `nanus v0.1.0` CLI argument list (excluding binary name) for one-shot assessment.
#[must_use]
pub fn build_nanus_args(cfg: &NanusRuntimeConfig, config_path: &Path, prompt: &str) -> Vec<String> {
    vec![
        "--config".to_owned(),
        config_path.to_string_lossy().into_owned(),
        "run".to_owned(),
        "--context-mode".to_owned(),
        cfg.context_mode.clone(),
        "--".to_owned(),
        prompt.to_owned(),
    ]
}

/// Normalizes arbitrary text into a lowercase kebab-case taxonomy lookup key.
#[must_use]
pub fn normalize_kebab(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_hyphen = true;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
            prev_hyphen = false;
        } else if !prev_hyphen {
            out.push('-');
            prev_hyphen = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Curated taxonomy normalizer backed by `config/project-taxonomy.json`.
#[derive(Debug, Clone)]
pub struct TaxonomyNormalizer {
    corpus_paths: HashMap<(TaxonomyKind, String), CorpusPath>,
    aliases: HashMap<(TaxonomyKind, String), String>,
}

impl TaxonomyNormalizer {
    /// Builds a [`TaxonomyNormalizer`] from a validated [`ProjectTaxonomy`].
    pub fn from_taxonomy(taxonomy: &ProjectTaxonomy) -> Result<Self, ValidationError> {
        if taxonomy.schema_version != 1 {
            return Err(ValidationError::InvalidTaxonomy(format!(
                "unsupported schema_version {}",
                taxonomy.schema_version
            )));
        }
        let mut corpus_paths = HashMap::new();
        let mut aliases = HashMap::new();
        for term in &taxonomy.terms {
            let canonical = normalize_kebab(&term.id);
            if canonical.is_empty() {
                continue;
            }
            if let Some(ref path) = term.corpus_path {
                corpus_paths.insert((term.kind, canonical.clone()), path.clone());
            }
            aliases.insert((term.kind, canonical.clone()), canonical.clone());
            let norm_label = normalize_kebab(&term.label);
            if !norm_label.is_empty() {
                aliases.insert((term.kind, norm_label), canonical.clone());
            }
            for alias in &term.aliases {
                let norm_alias = normalize_kebab(alias);
                if !norm_alias.is_empty() {
                    aliases.insert((term.kind, norm_alias), canonical.clone());
                }
            }
        }
        Ok(Self {
            corpus_paths,
            aliases,
        })
    }

    /// Parses a `config/project-taxonomy.json` string into a [`TaxonomyNormalizer`].
    pub fn from_json_str(raw: &str) -> Result<Self, ValidationError> {
        let taxonomy: ProjectTaxonomy = serde_json::from_str(raw)
            .map_err(|err| ValidationError::InvalidTaxonomy(err.to_string()))?;
        Self::from_taxonomy(&taxonomy)
    }

    /// Normalizes a list of raw strings into sorted, deduplicated canonical kebab-case IDs.
    #[must_use]
    pub fn normalize_list(&self, kind: TaxonomyKind, items: &[String]) -> Vec<String> {
        let mut seen = BTreeSet::new();
        for raw in items {
            let key = normalize_kebab(raw);
            if key.is_empty() {
                continue;
            }
            let canonical = self
                .aliases
                .get(&(kind, key.clone()))
                .cloned()
                .unwrap_or(key);
            seen.insert(canonical);
        }
        seen.into_iter().take(PROJECT_DIMENSION_ITEMS_MAX).collect()
    }

    /// Looks up the canonical corpus path linked to a normalized term ID, if any.
    #[must_use]
    pub fn corpus_path_for(&self, kind: TaxonomyKind, term_id: &str) -> Option<&CorpusPath> {
        self.corpus_paths.get(&(kind, normalize_kebab(term_id)))
    }
}

/// Validates and normalizes `nanus`'s untrusted `assessment.json` against canonical bounds and taxonomy.
#[allow(clippy::too_many_lines)]
pub fn validate_assessment_output<S: std::hash::BuildHasher>(
    raw: &Value,
    taxonomy: &TaxonomyNormalizer,
    known_corpus_paths: Option<&HashSet<String, S>>,
) -> Result<AssessmentOutput, ValidationError> {
    let Some(obj) = raw.as_object() else {
        return Err(ValidationError::InvalidAssessmentOutput(
            "AssessmentOutput must be a JSON object".to_owned(),
        ));
    };

    let display_name = obj
        .get("display_name")
        .and_then(Value::as_str)
        .map_or("", str::trim);
    let summary = obj
        .get("summary")
        .and_then(Value::as_str)
        .map_or("", str::trim);
    if display_name.is_empty() || summary.is_empty() {
        return Err(ValidationError::InvalidAssessmentOutput(
            "AssessmentOutput requires non-empty display_name and summary".to_owned(),
        ));
    }

    let raw_arches = coerce_string_list(obj.get("architectures"), "architectures")?;
    let mut normalized_arches = BTreeSet::new();
    for entry in &raw_arches {
        if let Some(arch) = ProjectArchitecture::parse_str(entry) {
            normalized_arches.insert(arch);
        }
    }
    let architectures = if normalized_arches.is_empty() {
        vec![ProjectArchitecture::Other]
    } else {
        normalized_arches.into_iter().collect()
    };

    let techniques = taxonomy.normalize_list(
        TaxonomyKind::Technique,
        &coerce_string_list(obj.get("techniques"), "techniques")?,
    );
    let features = taxonomy.normalize_list(
        TaxonomyKind::Feature,
        &coerce_string_list(obj.get("features"), "features")?,
    );
    let methods = taxonomy.normalize_list(
        TaxonomyKind::Method,
        &coerce_string_list(obj.get("methods"), "methods")?,
    );

    let mut ref_set = BTreeSet::new();
    for candidate in coerce_string_list(obj.get("research_refs"), "research_refs")? {
        let trimmed = candidate.trim();
        if let Ok(path) = CorpusPath::parse(trimmed.to_owned())
            && known_corpus_paths.is_none_or(|known| known.contains(path.as_str()))
        {
            ref_set.insert(path);
        }
    }
    for (kind, ids) in [
        (TaxonomyKind::Technique, &techniques),
        (TaxonomyKind::Feature, &features),
        (TaxonomyKind::Method, &methods),
    ] {
        for term_id in ids {
            if let Some(linked) = taxonomy.corpus_path_for(kind, term_id)
                && known_corpus_paths.is_none_or(|known| known.contains(linked.as_str()))
            {
                ref_set.insert(linked.clone());
            }
        }
    }
    let research_refs: Vec<CorpusPath> = ref_set
        .into_iter()
        .take(PROJECT_RESEARCH_REFS_MAX)
        .collect();

    let inkling_relevance = match obj
        .get("inkling_relevance")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("high") => InklingRelevance::High,
        Some("low") => InklingRelevance::Low,
        _ => InklingRelevance::Medium,
    };

    let primary_language = obj
        .get("primary_language")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let license = obj
        .get("license")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Ok(AssessmentOutput {
        display_name: display_name.to_owned(),
        summary: summary.to_owned(),
        architectures,
        techniques,
        features,
        methods,
        research_refs,
        primary_language,
        license,
        inkling_relevance,
    })
}

/// Verifies generated OKF v0.2 project Markdown frontmatter, required sections, and byte ceiling.
pub fn validate_okf_project_markdown(markdown: &str) -> Result<Vec<u8>, ValidationError> {
    let encoded = markdown.as_bytes();
    if encoded.is_empty() || encoded.len() > CORPUS_DOCUMENT_BYTES_MAX {
        return Err(ValidationError::InvalidMarkdown(format!(
            "OKF project markdown size {} outside 1..={CORPUS_DOCUMENT_BYTES_MAX}",
            encoded.len()
        )));
    }
    let normalized = markdown.replace("\r\n", "\n");
    let Some(after_open) = normalized.strip_prefix("---\n") else {
        return Err(ValidationError::InvalidMarkdown(
            "OKF v0.2 document must start with YAML frontmatter '---'".to_owned(),
        ));
    };
    let Some((frontmatter, body)) = after_open.split_once("\n---\n") else {
        return Err(ValidationError::InvalidMarkdown(
            "OKF v0.2 frontmatter missing closing '---'".to_owned(),
        ));
    };

    for required_field in ["type:", "title:", "resource:"] {
        let present = frontmatter.lines().any(|line| {
            line.strip_prefix(required_field)
                .is_some_and(|rest| !rest.trim().is_empty())
        });
        if !present {
            return Err(ValidationError::InvalidMarkdown(format!(
                "OKF v0.2 frontmatter missing required field '{required_field}'"
            )));
        }
    }

    if body.trim().chars().count() < 200 {
        return Err(ValidationError::InvalidMarkdown(
            "OKF v0.2 document body is unexpectedly short (minimum 200 chars)".to_owned(),
        ));
    }

    for section in REQUIRED_OKF_SECTIONS {
        let found = body.lines().any(|line| line.trim_end() == section);
        if !found {
            return Err(ValidationError::InvalidMarkdown(format!(
                "OKF v0.2 project page missing required section '{section}'"
            )));
        }
    }

    Ok(encoded.to_vec())
}

/// Computes an algorithm-qualified BLAKE3 digest (`blake3:<64-hex>`) matching `portal_types::ContentHash`.
pub fn compute_blake3_content_hash(payload: &[u8]) -> Result<ContentHash, ValidationError> {
    let hex = blake3::hash(payload).to_hex();
    ContentHash::parse(format!("blake3:{hex}"))
        .map_err(|err| ValidationError::InvalidInput(err.to_string()))
}

/// Resolved AWS Lambda Managed Instances (LMI) platform descriptor and pricing basis.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedInferencePlatform {
    /// Human-readable LMI/inference platform label (`<= 256` bytes).
    pub label: String,
    /// On-demand hourly EC2 instance rate in USD (before LMI 15% management fee).
    pub hourly_usd: f64,
}

/// Resolves the LMI GPU platform description and hourly USD rate from environment variables.
#[must_use]
pub fn resolve_inference_platform_from<F>(get_env: F, model: &str) -> ResolvedInferencePlatform
where
    F: Fn(&str) -> Option<String>,
{
    let accel_gib = get_env("INFERENCE_ACCELERATOR_GIB")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(48);
    let raw_types = get_env("INFERENCE_INSTANCE_TYPES")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let default_instance = if accel_gib <= 24 {
        "gr6.4xlarge"
    } else {
        "g6e.xlarge"
    };
    let primary_instance = raw_types
        .as_deref()
        .and_then(|s| s.split(',').map(str::trim).find(|p| !p.is_empty()))
        .unwrap_or(default_instance);
    let region = get_env("AWS_REGION")
        .or_else(|| get_env("AWS_DEFAULT_REGION"))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "us-east-1".to_owned());

    let (gpu_desc, default_hourly) = match primary_instance {
        "g6e.xlarge" => ("NVIDIA L40S 48 GiB", 1.861),
        "g6e.2xlarge" => ("NVIDIA L40S 48 GiB", 2.242),
        "g6e.4xlarge" => ("NVIDIA L40S 48 GiB", 3.006),
        "gr6.4xlarge" => ("NVIDIA L4 24 GiB", 1.850),
        "gr6.8xlarge" => ("NVIDIA L4 24 GiB", 2.616),
        "g6.xlarge" => ("NVIDIA L4 24 GiB", 0.805),
        "g6.2xlarge" => ("NVIDIA L4 24 GiB", 0.978),
        "g6.4xlarge" => ("NVIDIA L4 24 GiB", 1.323),
        "g6.8xlarge" => ("NVIDIA L4 24 GiB", 2.014),
        _ if accel_gib <= 24 => ("NVIDIA L4 24 GiB", 1.850),
        _ => ("NVIDIA L40S 48 GiB", 2.242),
    };

    let hourly_usd = get_env("INFERENCE_INSTANCE_HOURLY_USD")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(default_hourly);

    let custom_label = get_env("INFERENCE_PLATFORM_LABEL")
        .map(|s| sanitize_single_line(&s))
        .filter(|s| !s.is_empty());
    let raw_label = custom_label.unwrap_or_else(|| {
        sanitize_single_line(&format!(
            "AWS Lambda Managed Instances · {primary_instance} ({gpu_desc}, {region}) · {model}"
        ))
    });
    let truncated = truncate_utf8(&raw_label, INFERENCE_PLATFORM_BYTES_MAX);
    let label = if truncated.trim().is_empty() {
        "AWS Lambda Managed Instances".to_owned()
    } else {
        truncated
    };

    ResolvedInferencePlatform { label, hourly_usd }
}

/// Estimates end-to-end assessment cost in micro-USD (`1 USD = 1_000_000`).
///
/// Combines active GPU LMI compute (`hourly_usd * 1.15` including AWS LMI's 15% management fee
/// over `inference_ms`) with Stage-2 arm64 Lambda compute (`3,008 MiB` at `$0.0000133334 / GB-s`
/// over `overall_ms`).
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn estimate_assessment_cost_micro_usd(
    overall_ms: u64,
    inference_ms: u64,
    gpu_hourly_usd: f64,
) -> u64 {
    let safe_hourly = if gpu_hourly_usd.is_finite() && gpu_hourly_usd > 0.0 {
        gpu_hourly_usd
    } else {
        0.0
    };
    let lmi_fee_multiplier = 1.15_f64;
    let gpu_usd = (safe_hourly * lmi_fee_multiplier) * (inference_ms as f64 / 3_600_000.0);
    // 3008 MiB arm64 Lambda = 2.9375 GB * $0.0000133334/GB-s = $0.0000391668/s.
    let assessor_lambda_usd = 0.000_039_166_8_f64 * (overall_ms as f64 / 1_000.0);
    let total_micro = (gpu_usd + assessor_lambda_usd) * 1_000_000.0;
    if !total_micro.is_finite() || total_micro <= 0.0 {
        return 0;
    }
    let rounded = total_micro.round();
    if rounded >= (u64::MAX as f64) {
        u64::MAX
    } else {
        rounded as u64
    }
}

/// Structured assessment telemetry injected into OKF v0.2 YAML frontmatter (`assessment:`).
#[derive(Debug, Clone)]
pub struct DocumentAssessmentMetadata {
    /// UTC RFC 3339 completion timestamp.
    pub completed_at: String,
    /// Overall Stage-2 assessment wall-clock duration in milliseconds.
    pub overall_ms: u64,
    /// Provider name (e.g. `inkling-2-mini`).
    pub provider: String,
    /// Model identifier (e.g. `inkling-2-mini`).
    pub model: String,
    /// Optional GPU inference telemetry collected by the loopback proxy.
    pub telemetry: Option<AssessmentInferenceTelemetry>,
}

/// Deterministically injects (or replaces) the `assessment:` YAML block in OKF v0.2 frontmatter.
///
/// Called after `validate_okf_project_markdown` and before computing the BLAKE3 `ContentHash`
/// so the persisted S3 document carries verified telemetry right alongside the prose.
pub fn inject_assessment_frontmatter(
    markdown: &str,
    meta: &DocumentAssessmentMetadata,
) -> Result<Vec<u8>, ValidationError> {
    let normalized = markdown.replace("\r\n", "\n");
    let Some(after_open) = normalized.strip_prefix("---\n") else {
        return Err(ValidationError::InvalidMarkdown(
            "OKF v0.2 document must start with YAML frontmatter '---'".to_owned(),
        ));
    };
    let Some((frontmatter, body)) = after_open.split_once("\n---\n") else {
        return Err(ValidationError::InvalidMarkdown(
            "OKF v0.2 frontmatter missing closing '---'".to_owned(),
        ));
    };

    // Strip any pre-existing top-level `assessment:` block before emitting canonical metadata.
    let mut kept_lines: Vec<&str> = Vec::new();
    let mut skipping_assessment = false;
    for line in frontmatter.lines() {
        let is_indented = line.starts_with(' ') || line.starts_with('\t');
        if skipping_assessment {
            if is_indented || line.trim().is_empty() {
                continue;
            }
            skipping_assessment = false;
        }
        if !is_indented
            && line
                .strip_prefix("assessment:")
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        {
            skipping_assessment = true;
            continue;
        }
        kept_lines.push(line);
    }
    while kept_lines.last().is_some_and(|l| l.trim().is_empty()) {
        kept_lines.pop();
    }

    let block = render_assessment_yaml_block(meta);

    let rendered = if kept_lines.is_empty() {
        format!("---\n{}\n---\n{body}", block.join("\n"))
    } else {
        format!(
            "---\n{}\n{}\n---\n{body}",
            kept_lines.join("\n"),
            block.join("\n"),
        )
    };
    let encoded = rendered.into_bytes();
    if encoded.len() > CORPUS_DOCUMENT_BYTES_MAX {
        return Err(ValidationError::InvalidMarkdown(format!(
            "OKF project markdown with assessment metadata ({} bytes) exceeds {CORPUS_DOCUMENT_BYTES_MAX}",
            encoded.len()
        )));
    }
    Ok(encoded)
}

fn render_assessment_yaml_block(meta: &DocumentAssessmentMetadata) -> Vec<String> {
    let mut block: Vec<String> = vec![
        "assessment:".to_owned(),
        format!("  completed_at: {}", yaml_quoted(&meta.completed_at)),
        format!("  overall_ms: {}", meta.overall_ms),
        format!("  provider: {}", yaml_quoted(&meta.provider)),
        format!("  model: {}", yaml_quoted(&meta.model)),
    ];

    if let Some(ref tel) = meta.telemetry {
        if let Some(inf_ms) = tel.inference_duration_ms {
            block.push(format!("  inference_ms: {inf_ms}"));
        }
        if let Some(tok_x100) = tel.avg_decode_tok_s_x100 {
            block.push(format!(
                "  decode_tok_s: {}",
                format_hundredths_yaml(tok_x100)
            ));
        }
        if let Some(ttft_ms) = tel.avg_ttft_ms {
            block.push(format!("  avg_ttft_ms: {ttft_ms}"));
        }
        block.push(format!("  turns: {}", tel.total_turns));
        if let Some(prefix) = tel.context_prefix_tokens {
            block.push(format!("  context_prefix_tokens: {prefix}"));
        }
        if let Some(prompt) = tel.peak_prompt_tokens {
            block.push(format!("  peak_prompt_tokens: {prompt}"));
        }
        if let Some(comp) = tel.total_completion_tokens {
            block.push(format!("  total_completion_tokens: {comp}"));
        }
        if let Some(vram) = tel.peak_active_vram_mib {
            block.push(format!("  peak_vram_mib: {vram}"));
        }
        if let Some(cost_micro) = tel.estimated_cost_micro_usd {
            block.push(format!(
                "  estimated_cost_usd: {}",
                format_micro_usd_yaml(cost_micro)
            ));
        }
        if let Some(ref platform) = tel.inference_platform {
            block.push(format!("  platform: {}", yaml_quoted(platform)));
        }
        let mode_str = match tel.cartridge_mode {
            InferenceCartridgeMode::Pool => "pool",
            InferenceCartridgeMode::Monolithic => "monolithic",
            InferenceCartridgeMode::None => "none",
        };
        block.push(format!("  cartridge_mode: {}", yaml_quoted(mode_str)));
        if !tel.routed_chunks.is_empty() {
            block.push("  cartridges:".to_owned());
            for chunk in &tel.routed_chunks {
                block.push(format!("    - {}", yaml_quoted(chunk)));
            }
        }
    }

    block
}

#[allow(clippy::integer_division)]
fn format_hundredths_yaml(val_x100: u32) -> String {
    format!("{}.{:02}", val_x100 / 100, val_x100 % 100)
}

#[allow(clippy::integer_division)]
fn format_micro_usd_yaml(cost_micro: u64) -> String {
    let whole = cost_micro / 1_000_000;
    let frac = cost_micro % 1_000_000;
    let frac_str = format!("{frac:06}");
    let trimmed = frac_str.trim_end_matches('0');
    let kept = if trimmed.len() < 4 {
        &frac_str[..4]
    } else {
        trimmed
    };
    format!("{whole}.{kept}")
}

fn sanitize_single_line(raw: &str) -> String {
    raw.chars()
        .map(|ch| {
            let cp = ch as u32;
            if cp < 0x20 || cp == 0x7F { ' ' } else { ch }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn yaml_quoted(raw: &str) -> String {
    let clean = sanitize_single_line(raw);
    serde_json::to_string(&clean).unwrap_or_else(|_| "\"\"".to_owned())
}

fn truncate_utf8(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    raw[..end].trim_end().to_owned()
}

fn coerce_string_list(
    raw_value: Option<&Value>,
    field_name: &str,
) -> Result<Vec<String>, ValidationError> {
    let Some(val) = raw_value else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(ValidationError::InvalidAssessmentOutput(format!(
            "AssessmentOutput field {field_name:?} must be a JSON array"
        )));
    };
    Ok(arr
        .iter()
        .filter_map(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

fn parse_bool_env(raw: Option<&str>, default: bool) -> Result<bool, ValidationError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    match val.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(ValidationError::InvalidInput(format!(
            "Invalid boolean environment value: {val:?}"
        ))),
    }
}

fn parse_optional_positive_u32(
    raw: Option<&str>,
    name: &str,
) -> Result<Option<u32>, ValidationError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let parsed = val.parse::<u32>().map_err(|_| {
        ValidationError::InvalidInput(format!("{name} must be a positive integer, got {val:?}"))
    })?;
    if parsed == 0 {
        return Err(ValidationError::InvalidInput(format!(
            "{name} must be >= 1, got 0"
        )));
    }
    Ok(Some(parsed))
}

fn has_control_chars(s: &str) -> bool {
    s.chars()
        .any(|ch| (ch as u32) < 0x20 || (ch as u32) == 0x7F)
}

fn toml_str(value: &str) -> Result<String, ValidationError> {
    if has_control_chars(value) {
        return Err(ValidationError::InvalidInput(format!(
            "TOML string must not contain control characters: {value:?}"
        )));
    }
    serde_json::to_string(value).map_err(|err| ValidationError::InvalidInput(err.to_string()))
}

fn is_valid_run_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_valid_custom_provider_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn is_valid_published_lambda_arn(arn: &str) -> bool {
    let Some(rest) = arn.strip_prefix("arn:aws:lambda:") else {
        return false;
    };
    let Some(without_suffix) = rest.strip_suffix(":$LATEST.PUBLISHED") else {
        return false;
    };
    let mut parts = without_suffix.split(':');
    let Some(region) = parts.next() else {
        return false;
    };
    let Some(account) = parts.next() else {
        return false;
    };
    let Some(kind) = parts.next() else {
        return false;
    };
    let Some(func_name) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    !region.is_empty()
        && region
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && account.len() == 12
        && account.bytes().all(|b| b.is_ascii_digit())
        && kind == "function"
        && !func_name.is_empty()
        && func_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use portal_types::{
        AbsoluteUrl, AssessmentTrigger, GitCommitSha, ProjectForge, ProjectSlug, Timestamp,
    };
    use std::path::PathBuf;

    fn load_repo_taxonomy() -> TaxonomyNormalizer {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/project-taxonomy.json");
        let raw = std::fs::read_to_string(&path).unwrap();
        TaxonomyNormalizer::from_json_str(&raw).unwrap()
    }

    #[test]
    fn normalizes_aliases_and_strips_hallucinated_corpus_paths() {
        let taxonomy = load_repo_taxonomy();
        let known: HashSet<String> = [
            "notes/article/inkling-ikv.md",
            "notes/web/inkling-model-card.md",
            "notes/web/nvidia-matmul.md",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let raw = serde_json::json!({
            "display_name": "inky-lambda",
            "summary": "Hand-fused Rust + CUDA engine for Inkling 2 Mini on Lambda Managed GPU.",
            "architectures": ["CUDA", "apple-silicon", "wgpu", "hip", "invalid_arch"],
            "techniques": ["IKV", "Walsh-Hadamard", "custom CUDA"],
            "features": ["Lambda GPU"],
            "methods": ["MoE"],
            "research_refs": [
                "notes/article/inkling-ikv.md",
                "notes/papers/hallucinated-paper.md",
                "../escape.md"
            ],
            "primary_language": " Rust ",
            "license": " MIT ",
            "inkling_relevance": "high"
        });
        let out = validate_assessment_output(&raw, &taxonomy, Some(&known)).unwrap();
        assert_eq!(
            out.architectures,
            vec![
                ProjectArchitecture::Cuda,
                ProjectArchitecture::Metal,
                ProjectArchitecture::Webgpu,
                ProjectArchitecture::Rocm,
            ]
        );
        assert_eq!(
            out.techniques,
            vec!["fused-cuda-kernels", "kv-cartridges", "sparse-kv-paging"]
        );
        assert_eq!(out.primary_language.as_deref(), Some("Rust"));
        assert_eq!(out.license.as_deref(), Some("MIT"));
        assert_eq!(out.inkling_relevance, InklingRelevance::High);
        let refs: Vec<&str> = out.research_refs.iter().map(CorpusPath::as_str).collect();
        assert!(refs.contains(&"notes/article/inkling-ikv.md"));
        assert!(refs.contains(&"notes/web/nvidia-matmul.md"));
        assert!(!refs.contains(&"notes/papers/hallucinated-paper.md"));
    }

    #[test]
    fn validate_assessment_output_edge_cases_and_bounds() {
        let taxonomy = load_repo_taxonomy();

        assert!(
            validate_assessment_output(
                &serde_json::json!(["not-an-object"]),
                &taxonomy,
                None::<&HashSet<String>>
            )
            .is_err()
        );
        assert!(
            validate_assessment_output(
                &serde_json::json!({"display_name": " ", "summary": "ok"}),
                &taxonomy,
                None::<&HashSet<String>>
            )
            .is_err()
        );
        assert!(
            validate_assessment_output(
                &serde_json::json!({
                    "display_name": "proj",
                    "summary": "ok",
                    "techniques": "not-an-array"
                }),
                &taxonomy,
                None::<&HashSet<String>>
            )
            .is_err()
        );

        let many_techniques: Vec<String> = (0..50).map(|i| format!("tech-{i:02}")).collect();
        let out = validate_assessment_output(
            &serde_json::json!({
                "display_name": "proj",
                "summary": "summary",
                "architectures": ["unknown"],
                "techniques": many_techniques,
                "inkling_relevance": "unknown-value"
            }),
            &taxonomy,
            None::<&HashSet<String>>,
        )
        .unwrap();
        assert_eq!(out.architectures, vec![ProjectArchitecture::Other]);
        assert_eq!(out.techniques.len(), PROJECT_DIMENSION_ITEMS_MAX);
        assert_eq!(out.inkling_relevance, InklingRelevance::Medium);
    }

    #[test]
    fn validates_okf_frontmatter_sections_crlf_and_rejects_invalid() {
        let valid_md = concat!(
            "---\n",
            "type: project\n",
            "title: inky-lambda\n",
            "resource: https://github.com/antstanley/inky-lambda\n",
            "---\n\n",
            "# inky-lambda\n\n",
            "Hand-fused Rust and CUDA inference engine targeting Inkling 2 Mini on serverless GPUs.\n\n",
            "## Overview & Architecture\n\nRust + CUDA runtime targeting AWS Lambda Managed GPU.\n\n",
            "## Techniques, Methods & Corpus Links\n\nUses pre-processed KV cartridges and 4-bit KV.\n\n",
            "## Performance Benchmarks\n\nTTFT drops from 10.7s to 123ms on L40S.\n\n",
            "## Correctness & Evaluation\n\nValidated up to 476k tokens hidden-text retrieval.\n\n",
            "## Quick Start & Usage\n\nRun cargo build --release.\n"
        );
        let bytes = validate_okf_project_markdown(valid_md).unwrap();
        let hash = compute_blake3_content_hash(&bytes).unwrap();
        assert!(hash.as_str().starts_with("blake3:"));
        assert_eq!(hash.as_str().len(), 71);

        // CRLF line endings are accepted.
        let crlf_md = valid_md.replace('\n', "\r\n");
        assert!(validate_okf_project_markdown(&crlf_md).is_ok());

        // Missing frontmatter / closing delimiter / required fields / short body / missing section.
        assert!(validate_okf_project_markdown("").is_err());
        assert!(validate_okf_project_markdown("# No frontmatter").is_err());
        assert!(validate_okf_project_markdown("---\ntype: project\ntitle: x\n").is_err());
        assert!(
            validate_okf_project_markdown(&valid_md.replace(
                "resource: https://github.com/antstanley/inky-lambda",
                "resource:   "
            ))
            .is_err()
        );
        assert!(
            validate_okf_project_markdown(&valid_md.replace("## Quick Start & Usage", "## Other"))
                .is_err()
        );
        assert!(
            validate_okf_project_markdown(
                "---\ntype: project\ntitle: stub\nresource: https://github.com/a/b\n---\n\nStub without sections."
            )
            .is_err()
        );
    }

    #[test]
    fn gpu_lambda_proxy_defaults_toml_rendering_and_negative_configs() {
        let gpu_arn =
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED";
        let env = HashMap::from([
            ("NANUS_PROVIDER", "inkling-2-mini"),
            ("NANUS_MODEL", "inkling-2-mini"),
            ("NANUS_INFERENCE_LAMBDA_ARN", gpu_arn),
        ]);
        let cfg = load_nanus_config_from(|k| env.get(k).map(|v| (*v).to_owned())).unwrap();
        assert!(cfg.uses_gpu_lambda_proxy());
        assert!(cfg.is_custom_provider());
        assert_eq!(cfg.context_mode, "legacy");
        assert_eq!(cfg.context_budget, Some(NANUS_DEFAULT_GPU_CONTEXT_BUDGET));
        assert_eq!(cfg.max_tokens, Some(NANUS_DEFAULT_GPU_MAX_TOKENS));
        assert_eq!(cfg.timeout_seconds, NANUS_DEFAULT_GPU_TIMEOUT_SECONDS);
        assert!(cfg.base_url.is_none());
        assert_eq!(
            nanus_credential_env_var(&cfg.provider),
            "INKLING_2_MINI_API_KEY"
        );
        assert_eq!(nanus_credential_env_var("anthropic"), "ANTHROPIC_API_KEY");

        // Rendering a custom provider without base_url fails cleanly.
        assert!(
            render_nanus_config_toml(&cfg, Path::new("/tmp/work/r1"), Path::new("/tmp/work/r1/h"))
                .is_err()
        );

        let mut with_url = cfg.clone();
        with_url.base_url = Some("http://127.0.0.1:43210/v1".to_owned());
        let toml = render_nanus_config_toml(
            &with_url,
            Path::new("/tmp/work/r1"),
            Path::new("/tmp/work/r1/nanus-home"),
        )
        .unwrap();
        assert!(toml.contains("config_version = 1"));
        assert!(toml.contains("[providers.inkling-2-mini]"));
        assert!(toml.contains("type = \"openai-chat-completions\""));
        assert!(toml.contains("base_url = \"http://127.0.0.1:43210/v1\""));
        assert!(toml.contains("context_budget = 131072"));
        assert!(toml.contains("max_tokens = 8192"));

        // Built-in anthropic defaults & TOML (no [providers.*] table).
        let builtin = load_nanus_config_from(|_| None).unwrap();
        assert!(!builtin.is_custom_provider());
        assert_eq!(builtin.context_mode, "managed");
        let builtin_toml = render_nanus_config_toml(
            &builtin,
            Path::new("/tmp/work/r2"),
            Path::new("/tmp/work/r2/h"),
        )
        .unwrap();
        assert!(!builtin_toml.contains("[providers."));

        // Control characters in model or workspace path are rejected.
        let ctrl_model = HashMap::from([("NANUS_MODEL", "bad\nmodel")]);
        assert!(load_nanus_config_from(|k| ctrl_model.get(k).map(|v| (*v).to_owned())).is_err());
        assert!(
            render_nanus_config_toml(
                &builtin,
                Path::new("/tmp/bad\npath"),
                Path::new("/tmp/work/h")
            )
            .is_err()
        );

        // Negative config cases: unpublished ARN, built-in with GPU ARN, bad timeout, bad context_mode,
        // zero budget, custom provider without base_url, non-http base_url.
        for bad_env in [
            HashMap::from([
                ("NANUS_PROVIDER", "inkling-2-mini"),
                (
                    "NANUS_INFERENCE_LAMBDA_ARN",
                    "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod",
                ),
            ]),
            HashMap::from([
                ("NANUS_PROVIDER", "anthropic"),
                ("NANUS_INFERENCE_LAMBDA_ARN", gpu_arn),
            ]),
            HashMap::from([("NANUS_TIMEOUT_SECONDS", "10")]),
            HashMap::from([("NANUS_TIMEOUT_SECONDS", "900")]),
            HashMap::from([("NANUS_CONTEXT_MODE", "turbo")]),
            HashMap::from([("NANUS_STREAM_USAGE", "maybe")]),
            HashMap::from([("NANUS_CONTEXT_BUDGET", "0")]),
            HashMap::from([("NANUS_MAX_TOKENS", "0")]),
            HashMap::from([("NANUS_PROVIDER", "my-custom")]),
            HashMap::from([
                ("NANUS_PROVIDER", "my-custom"),
                ("NANUS_BASE_URL", "ftp://example.com"),
            ]),
            HashMap::from([("NANUS_PROVIDER", "bad provider!")]),
        ] {
            assert!(
                load_nanus_config_from(|k| bad_env.get(k).map(|v| (*v).to_owned())).is_err(),
                "expected config error for {bad_env:?}"
            );
        }
    }

    #[test]
    fn validates_assess_message_and_rejects_disallowed_hosts() {
        let slug = ProjectSlug::parse("github-antstanley-inky-lambda").unwrap();
        let canonical = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda").unwrap();
        let clone = AbsoluteUrl::parse("https://github.com/antstanley/inky-lambda.git").unwrap();
        let sha = GitCommitSha::parse("a".repeat(40)).unwrap();
        let ts = Timestamp::parse("2026-12-12T00:00:00Z").unwrap();
        let valid = ProjectAssessMessage {
            run_id: "sub-1765360800-abcdef123456".to_owned(),
            slug,
            canonical_repo_url: canonical,
            clone_url: clone,
            forge: ProjectForge::Github,
            default_branch: "main".to_owned(),
            commit_sha: sha,
            trigger: AssessmentTrigger::Submission,
            enqueued_at: ts,
        };
        assert!(validate_assess_message(&valid).is_ok());

        for bad_id in ["", "../../etc/passwd", ".hidden", "has space", "a/b"] {
            let mut bad_run = valid.clone();
            bad_run.run_id = bad_id.to_owned();
            assert!(validate_assess_message(&bad_run).is_err());
        }

        for bad_url in [
            "https://evil.example/org/repo.git",
            "https://user@github.com/org/repo.git",
            "https://github.com/org/repo.git?x=1",
            "https://github.com/org/repo.git#frag",
        ] {
            if let Ok(parsed) = AbsoluteUrl::parse(bad_url) {
                let mut bad_host = valid.clone();
                bad_host.clone_url = parsed;
                assert!(validate_assess_message(&bad_host).is_err());
            }
        }
    }

    #[test]
    fn all_seed_project_pages_conform_to_okf_template() {
        let seed_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/seed-project-pages");
        let entries = std::fs::read_dir(&seed_dir).unwrap();
        let mut count: usize = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("md") {
                let content = std::fs::read_to_string(&path).unwrap();
                let encoded = validate_okf_project_markdown(&content).unwrap();
                assert!(encoded.len() > 1_000);
                count = count.saturating_add(1);
            }
        }
        assert!(count >= 5);
    }

    #[test]
    fn resolves_lmi_platform_estimates_cost_and_injects_okf_assessment_frontmatter() {
        let env = HashMap::from([
            ("INFERENCE_INSTANCE_TYPES", "g6e.2xlarge"),
            ("INFERENCE_ACCELERATOR_GIB", "48"),
            ("AWS_REGION", "us-east-1"),
        ]);
        let platform = resolve_inference_platform_from(
            |k| env.get(k).map(|v| (*v).to_owned()),
            "inkling-2-mini",
        );
        assert!(platform.label.contains("g6e.2xlarge"));
        assert!(platform.label.contains("NVIDIA L40S 48 GiB"));
        assert!(platform.label.contains("us-east-1"));

        let cost_micro = estimate_assessment_cost_micro_usd(240_000, 190_000, platform.hourly_usd);
        // ~$0.1455 (145_500 micro-USD) for 190s active L40S LMI + 240s arm64 Lambda.
        assert!((140_000..=155_000).contains(&cost_micro));

        let base_md = concat!(
            "---\n",
            "type: project\n",
            "title: inky-lambda\n",
            "resource: https://github.com/antstanley/inky-lambda\n",
            "assessment:\n",
            "  stale: true\n",
            "---\n\n",
            "# inky-lambda\n\nBody content.\n"
        );
        let meta = DocumentAssessmentMetadata {
            completed_at: "2026-12-12T22:10:05Z".to_owned(),
            overall_ms: 240_000,
            provider: "inkling-2-mini".to_owned(),
            model: "inkling-2-mini".to_owned(),
            telemetry: Some(AssessmentInferenceTelemetry {
                cartridge_mode: InferenceCartridgeMode::Pool,
                routed_chunks: vec!["core_curated".to_owned(), "web_01".to_owned()],
                total_turns: 6,
                avg_ttft_ms: Some(25_850),
                avg_decode_tok_s_x100: Some(8_253),
                peak_active_vram_mib: Some(633),
                inference_duration_ms: Some(190_000),
                context_prefix_tokens: Some(457_754),
                peak_prompt_tokens: Some(24_927),
                total_completion_tokens: Some(5_038),
                estimated_cost_micro_usd: Some(cost_micro),
                inference_platform: Some(platform.label),
            }),
        };
        let injected =
            String::from_utf8(inject_assessment_frontmatter(base_md, &meta).unwrap()).unwrap();
        assert!(!injected.contains("stale: true"));
        assert!(injected.contains("completed_at: \"2026-12-12T22:10:05Z\""));
        assert!(injected.contains("overall_ms: 240000"));
        assert!(injected.contains("inference_ms: 190000"));
        assert!(injected.contains("decode_tok_s: 82.53"));
        assert!(injected.contains("context_prefix_tokens: 457754"));
        assert!(injected.contains("peak_prompt_tokens: 24927"));
        assert!(injected.contains("total_completion_tokens: 5038"));
        assert!(injected.contains("cartridge_mode: \"pool\""));
        assert!(injected.contains("- \"core_curated\""));
        assert!(injected.contains("- \"web_01\""));
    }

    #[test]
    fn platform_resolution_cost_precision_and_frontmatter_edge_cases() {
        // 24 GiB fallback when INFERENCE_INSTANCE_TYPES is unset selects L4, not L40S.
        let env_24 = HashMap::from([("INFERENCE_ACCELERATOR_GIB", "24")]);
        let plat_24 = resolve_inference_platform_from(
            |k| env_24.get(k).map(|v| (*v).to_owned()),
            "inkling-2-mini",
        );
        assert!(plat_24.label.contains("gr6.4xlarge"));
        assert!(plat_24.label.contains("NVIDIA L4 24 GiB"));

        // g6.4xlarge maps to NVIDIA L4 24 GiB even without INFERENCE_ACCELERATOR_GIB.
        let env_g6_4x = HashMap::from([("INFERENCE_INSTANCE_TYPES", "g6.4xlarge")]);
        let plat_g6_4x = resolve_inference_platform_from(
            |k| env_g6_4x.get(k).map(|v| (*v).to_owned()),
            "inkling-2-mini",
        );
        assert!(plat_g6_4x.label.contains("NVIDIA L4 24 GiB"));

        // Control chars & >256-byte custom label are sanitized and bounded to INFERENCE_PLATFORM_BYTES_MAX.
        let long_label = format!("  Custom\nPlatform\t{}  ", "x".repeat(300));
        let plat_custom = resolve_inference_platform_from(
            |k| {
                if k == "INFERENCE_PLATFORM_LABEL" {
                    Some(long_label.clone())
                } else {
                    None
                }
            },
            "inkling-2-mini",
        );
        assert!(!plat_custom.label.contains('\n'));
        assert!(!plat_custom.label.contains('\t'));
        assert!(plat_custom.label.len() <= INFERENCE_PLATFORM_BYTES_MAX);
        assert_ne!(plat_custom.label.trim(), "");

        // Tiny micro-USD costs preserve exact precision (never rounded to 0.0000), CRLF and tab-delimited
        // pre-existing `assessment:` blocks are cleanly replaced, and full OKF pages stay valid after injection.
        let mut full_md = String::from(
            "---\r\ntype: project\r\ntitle: inky-lambda\r\nresource: https://github.com/antstanley/inky-lambda\r\nassessment:\t# old\r\n  stale: true\r\n---\r\n\r\n# inky-lambda\r\n\r\n",
        );
        for sec in REQUIRED_OKF_SECTIONS {
            full_md.push_str(sec);
            full_md.push_str(
                "\r\n\r\nDetailed engineering description of the component and benchmarks.\r\n\r\n",
            );
        }
        let tiny_meta = DocumentAssessmentMetadata {
            completed_at: "2026-12-12T22:10:05Z".to_owned(),
            overall_ms: 1_000,
            provider: "inkling-2-mini".to_owned(),
            model: "inkling-2-mini".to_owned(),
            telemetry: Some(AssessmentInferenceTelemetry {
                cartridge_mode: InferenceCartridgeMode::Pool,
                routed_chunks: vec!["core_curated".to_owned()],
                total_turns: 1,
                avg_ttft_ms: Some(120),
                avg_decode_tok_s_x100: Some(8_005),
                peak_active_vram_mib: Some(400),
                inference_duration_ms: Some(500),
                context_prefix_tokens: Some(100_000),
                peak_prompt_tokens: Some(500),
                total_completion_tokens: Some(40),
                estimated_cost_micro_usd: Some(45),
                inference_platform: Some("Custom \"quoted\" \\ platform".to_owned()),
            }),
        };
        let injected_full =
            String::from_utf8(inject_assessment_frontmatter(&full_md, &tiny_meta).unwrap())
                .unwrap();
        assert!(!injected_full.contains("stale: true"));
        assert!(!injected_full.contains("# old"));
        assert!(injected_full.contains("decode_tok_s: 80.05"));
        assert!(injected_full.contains("estimated_cost_usd: 0.000045"));
        assert!(injected_full.contains(r#"platform: "Custom \"quoted\" \\ platform""#));
        assert!(validate_okf_project_markdown(&injected_full).is_ok());
        // Re-injection is strictly idempotent.
        let reinjected =
            String::from_utf8(inject_assessment_frontmatter(&injected_full, &tiny_meta).unwrap())
                .unwrap();
        assert_eq!(reinjected, injected_full);
    }
}
