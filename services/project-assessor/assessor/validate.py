"""Deterministic OKF v0.2 project page validation, curated taxonomy normalization, and nanus v0.1.0 config."""

from __future__ import annotations

import json
import os
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any

CORPUS_DOCUMENT_BYTES_MAX = 4_194_304
CORPUS_PATH_BYTES_MAX = 1_024
PROJECT_DIMENSION_ITEMS_MAX = 32
PROJECT_RESEARCH_REFS_MAX = 64

NANUS_VERSION = "v0.1.0"
NANUS_COMMIT = "81f2788105f51dd0d0231e567a2f23ae67e955ba"
NANUS_BUILTIN_PROVIDERS = frozenset({"deepseek", "zai", "anthropic", "openai", "inception"})
NANUS_ALLOWED_CONTEXT_MODES = frozenset({"managed", "legacy"})
NANUS_DEFAULT_GPU_CONTEXT_BUDGET = 32_768
NANUS_DEFAULT_GPU_MAX_TOKENS = 12_288
NANUS_DEFAULT_GPU_TIMEOUT_SECONDS = 780
NANUS_CUSTOM_PROVIDER_NAME_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
INFERENCE_LAMBDA_ARN_RE = re.compile(
    r"^arn:aws:lambda:[a-z0-9-]+:\d{12}:function:[a-zA-Z0-9-_]+:\$LATEST\.PUBLISHED$"
)
PROJECT_SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$")
RUN_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
GIT_COMMIT_SHA_RE = re.compile(r"^[0-9a-f]{40}$")
ALLOWED_CLONE_HOSTS = frozenset({"github.com", "gitlab.com", "bitbucket.org", "tangled.org", "tangled.sh"})

ALLOWED_ARCHITECTURES = frozenset(
    {"cuda", "metal", "cpu", "vulkan", "webgpu", "rocm", "tpu", "mlx", "other"}
)
ARCHITECTURE_SYNONYMS: dict[str, str] = {
    "nvidia": "cuda",
    "apple-silicon": "metal",
    "apple_silicon": "metal",
    "wgpu": "webgpu",
    "hip": "rocm",
}
ALLOWED_RELEVANCE = frozenset({"high", "medium", "low"})
REQUIRED_OKF_SECTIONS = (
    "## Overview & Architecture",
    "## Techniques, Methods & Corpus Links",
    "## Performance Benchmarks",
    "## Correctness & Evaluation",
    "## Quick Start & Usage",
)
CORPUS_PATH_RE = re.compile(
    r"^(?!/)(?!.*\\)(?!.*//)(?!\.\.?(/|$))(?!.*/\.\.?(/|$))[^\x00-\x1f\x7f]+\.md$"
)


def validate_assess_message(msg: Any) -> dict[str, Any]:
    """Validates untrusted SQS ProjectAssessMessage fields before touching /tmp or git."""
    if not isinstance(msg, dict):
        raise ValueError("ProjectAssessMessage must be a JSON object")
    slug = msg.get("slug")
    run_id = msg.get("run_id")
    commit_sha = msg.get("commit_sha")
    clone_url = msg.get("clone_url")
    if not isinstance(slug, str) or not PROJECT_SLUG_RE.match(slug):
        raise ValueError("Invalid project slug in assessment message")
    if not isinstance(run_id, str) or not RUN_ID_RE.match(run_id):
        raise ValueError("Invalid run_id in assessment message")
    if not isinstance(commit_sha, str) or not GIT_COMMIT_SHA_RE.match(commit_sha):
        raise ValueError("Invalid commit_sha in assessment message")
    if not isinstance(clone_url, str) or not clone_url.startswith("https://"):
        raise ValueError("clone_url must use https://")
    after_scheme = clone_url[len("https://") :]
    host = after_scheme.split("/", 1)[0].lower()
    if (
        host not in ALLOWED_CLONE_HOSTS
        or any(ch in clone_url for ch in ("?", "#", "\\"))
        or any(ord(ch) <= 0x20 or ord(ch) == 0x7F for ch in clone_url)
    ):
        raise ValueError(f"Disallowed or unsafe clone_url host: {host!r}")
    return msg


@dataclass(frozen=True)
class NanusRuntimeConfig:
    """Configurable LLM backend settings for invoking nanus v0.1.0 (built-ins or custom OpenAI-compatible)."""

    provider: str
    model: str
    base_url: str | None
    binary: str
    timeout_seconds: int
    context_mode: str = "managed"
    stream_usage: bool = True
    context_budget: int | None = None
    max_tokens: int | None = None
    inference_lambda_arn: str | None = None
    inference_streaming: bool = True

    @property
    def is_custom_provider(self) -> bool:
        """Returns True when `provider` maps to a `[providers.<name>]` openai-chat-completions table."""
        return self.provider not in NANUS_BUILTIN_PROVIDERS

    @property
    def uses_gpu_lambda_proxy(self) -> bool:
        """Returns True when `nanus` routes through the in-process IAM Lambda loopback proxy."""
        return self.inference_lambda_arn is not None


def nanus_credential_env_var(provider: str) -> str:
    """Derives nanus v0.1.0's fallback credential env var (`EnvBackend::variable` -> `<NAME>_API_KEY`)."""
    chars = [ch.upper() if ch.isascii() and ch.isalnum() else "_" for ch in provider]
    return f"{''.join(chars)}_API_KEY"


def _parse_bool_env(raw: str | None, default: bool) -> bool:
    if raw is None or not raw.strip():
        return default
    lowered = raw.strip().lower()
    if lowered in {"1", "true", "yes", "on"}:
        return True
    if lowered in {"0", "false", "no", "off"}:
        return False
    raise ValueError(f"Invalid boolean environment value: {raw!r}")


def _parse_optional_positive_int(raw: str | None, name: str) -> int | None:
    if raw is None or not raw.strip():
        return None
    val = int(raw.strip())
    if val < 1:
        raise ValueError(f"{name} must be >= 1, got {val}")
    return val


def load_nanus_config(env: dict[str, str] | None = None) -> NanusRuntimeConfig:
    """Loads and validates nanus v0.1.0 provider/model/endpoint settings from environment variables."""
    source = env if env is not None else os.environ
    provider = (source.get("NANUS_PROVIDER", "anthropic").strip() or "anthropic").lower()
    model = source.get("NANUS_MODEL", "claude-sonnet-4-20250514").strip() or "claude-sonnet-4-20250514"
    raw_base = source.get("NANUS_BASE_URL", "").strip()
    base_url = raw_base if raw_base else None
    raw_lambda_arn = source.get("NANUS_INFERENCE_LAMBDA_ARN", "").strip()
    inference_lambda_arn = raw_lambda_arn if raw_lambda_arn else None
    if inference_lambda_arn is not None and not INFERENCE_LAMBDA_ARN_RE.match(inference_lambda_arn):
        raise ValueError(
            "NANUS_INFERENCE_LAMBDA_ARN must be a published Lambda ARN ending in :$LATEST.PUBLISHED"
        )
    inference_streaming = _parse_bool_env(source.get("NANUS_INFERENCE_STREAMING"), default=True)

    binary = source.get("NANUS_BIN", "nanus").strip() or "nanus"
    default_timeout = NANUS_DEFAULT_GPU_TIMEOUT_SECONDS if inference_lambda_arn is not None else 720
    raw_timeout = source.get("NANUS_TIMEOUT_SECONDS", "").strip()
    timeout_seconds = int(raw_timeout) if raw_timeout else default_timeout
    if timeout_seconds < 30 or timeout_seconds > 840:
        raise ValueError(f"NANUS_TIMEOUT_SECONDS {timeout_seconds} outside 30..=840")

    default_context_mode = "legacy" if provider not in NANUS_BUILTIN_PROVIDERS else "managed"
    context_mode = (source.get("NANUS_CONTEXT_MODE", "").strip() or default_context_mode).lower()
    if context_mode not in NANUS_ALLOWED_CONTEXT_MODES:
        raise ValueError(
            f"NANUS_CONTEXT_MODE {context_mode!r} must be one of {sorted(NANUS_ALLOWED_CONTEXT_MODES)}"
        )

    stream_usage = _parse_bool_env(source.get("NANUS_STREAM_USAGE"), default=True)
    context_budget = _parse_optional_positive_int(source.get("NANUS_CONTEXT_BUDGET"), "NANUS_CONTEXT_BUDGET")
    if context_budget is None and inference_lambda_arn is not None:
        context_budget = NANUS_DEFAULT_GPU_CONTEXT_BUDGET
    max_tokens = _parse_optional_positive_int(source.get("NANUS_MAX_TOKENS"), "NANUS_MAX_TOKENS")
    if max_tokens is None and inference_lambda_arn is not None:
        max_tokens = NANUS_DEFAULT_GPU_MAX_TOKENS

    if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in model):
        raise ValueError("NANUS_MODEL must not contain control characters")

    if provider not in NANUS_BUILTIN_PROVIDERS:
        if not NANUS_CUSTOM_PROVIDER_NAME_RE.match(provider):
            raise ValueError(
                f"Custom NANUS_PROVIDER {provider!r} must match ^[a-z0-9][a-z0-9_-]{{0,63}}$"
            )
        allow_omitted_base_url = inference_lambda_arn is not None and provider == "inkling-2-mini"
        if base_url is None:
            if not allow_omitted_base_url:
                raise ValueError(
                    f"Custom openai-chat-completions provider {provider!r} requires an http:// or https:// NANUS_BASE_URL"
                )
        elif not (base_url.startswith("http://") or base_url.startswith("https://")):
            raise ValueError(
                f"Custom openai-chat-completions provider {provider!r} requires an http:// or https:// NANUS_BASE_URL"
            )
    else:
        if inference_lambda_arn is not None:
            raise ValueError(
                f"NANUS_INFERENCE_LAMBDA_ARN requires a custom OpenAI-compatible provider (e.g. 'inkling-2-mini'), not built-in {provider!r}"
            )
        if base_url is not None and not (base_url.startswith("http://") or base_url.startswith("https://")):
            raise ValueError("NANUS_BASE_URL must start with http:// or https://")

    return NanusRuntimeConfig(
        provider=provider,
        model=model,
        base_url=base_url,
        binary=binary,
        timeout_seconds=timeout_seconds,
        context_mode=context_mode,
        stream_usage=stream_usage,
        context_budget=context_budget,
        max_tokens=max_tokens,
        inference_lambda_arn=inference_lambda_arn,
        inference_streaming=inference_streaming,
    )


def _toml_str(value: str) -> str:
    if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in value):
        raise ValueError(f"TOML string must not contain control characters: {value!r}")
    return json.dumps(value)


def render_nanus_config_toml(
    cfg: NanusRuntimeConfig,
    workspace_root: Path,
    nanus_home: Path,
) -> str:
    """Renders a `config_version = 1` TOML config file for nanus v0.1.0.

    Built-in providers (`anthropic`, `openai`, `deepseek`, `zai`, `inception`) configure
    top-level keys directly. Any other provider name emits a `[providers.<name>]` table with
    `type = "openai-chat-completions"` so endpoints like `inkling-2-mini` work natively.
    """
    lines = [
        "config_version = 1",
        f"provider = {_toml_str(cfg.provider)}",
        f"model = {_toml_str(cfg.model)}",
        f"workspace_root = {_toml_str(str(workspace_root))}",
        f"home = {_toml_str(str(nanus_home))}",
        'sandbox_mode = "workspace_write"',
        'approval_policy = "per_call"',
        "remember_selection = false",
    ]
    if not cfg.is_custom_provider:
        if cfg.base_url:
            lines.append(f"base_url = {_toml_str(cfg.base_url)}")
        if cfg.max_tokens is not None:
            lines.append(f"max_tokens = {cfg.max_tokens}")
        if cfg.context_budget is not None:
            lines.append(f"context_budget = {cfg.context_budget}")
    else:
        assert cfg.base_url is not None
        lines.extend(
            [
                "",
                f"[providers.{cfg.provider}]",
                'type = "openai-chat-completions"',
                f"base_url = {_toml_str(cfg.base_url)}",
                f"model = {_toml_str(cfg.model)}",
                f"stream_usage = {'true' if cfg.stream_usage else 'false'}",
            ]
        )
        if cfg.max_tokens is not None:
            lines.append(f"max_tokens = {cfg.max_tokens}")
        if cfg.context_budget is not None:
            lines.append(f"context_budget = {cfg.context_budget}")
    return "\n".join(lines) + "\n"


def build_nanus_command(cfg: NanusRuntimeConfig, config_path: Path, prompt: str) -> list[str]:
    """Builds the exact `nanus` v0.1.0 CLI invocation for headless one-shot assessment."""
    return [
        cfg.binary,
        "--config",
        str(config_path),
        "run",
        "--context-mode",
        cfg.context_mode,
        "--",
        prompt,
    ]


def normalize_kebab(raw: str) -> str:
    """Normalizes arbitrary text into a lowercase kebab-case taxonomy lookup key."""
    cleaned = re.sub(r"[^a-z0-9]+", "-", raw.strip().lower()).strip("-")
    return cleaned


class TaxonomyNormalizer:
    """Loads config/project-taxonomy.json to normalize tags and attach corpus links."""

    def __init__(self, taxonomy_data: dict[str, Any]) -> None:
        if taxonomy_data.get("schema_version") != 1:
            raise ValueError("Unsupported taxonomy schema_version")
        self._terms: dict[tuple[str, str], dict[str, Any]] = {}
        self._aliases: dict[tuple[str, str], str] = {}
        for term in taxonomy_data.get("terms", []):
            kind = str(term["kind"])
            canonical = normalize_kebab(str(term["id"]))
            self._terms[(kind, canonical)] = term
            self._aliases[(kind, canonical)] = canonical
            self._aliases[(kind, normalize_kebab(str(term["label"])))] = canonical
            for alias in term.get("aliases", []):
                norm_alias = normalize_kebab(str(alias))
                if norm_alias:
                    self._aliases[(kind, norm_alias)] = canonical

    @classmethod
    def from_file(cls, path: Path) -> TaxonomyNormalizer:
        return cls(json.loads(path.read_text(encoding="utf-8")))

    def normalize_list(self, kind: str, items: list[str]) -> list[str]:
        seen: set[str] = set()
        for raw in items:
            key = normalize_kebab(str(raw))
            if not key:
                continue
            seen.add(self._aliases.get((kind, key), key))
        return sorted(seen)[:PROJECT_DIMENSION_ITEMS_MAX]

    def corpus_path_for(self, kind: str, term_id: str) -> str | None:
        term = self._terms.get((kind, normalize_kebab(term_id)))
        if not term:
            return None
        path = term.get("corpus_path")
        return str(path) if isinstance(path, str) and path else None

    def label_for(self, kind: str, term_id: str) -> str:
        term = self._terms.get((kind, normalize_kebab(term_id)))
        if term and isinstance(term.get("label"), str):
            return str(term["label"])
        return term_id.replace("-", " ").title()


def _coerce_string_list(raw_value: Any, field_name: str) -> list[str]:
    if raw_value is None:
        return []
    if not isinstance(raw_value, list):
        raise ValueError(f"AssessmentOutput field {field_name!r} must be a JSON array")
    return [item for item in raw_value if isinstance(item, str) and item.strip()]


def _is_valid_corpus_path(candidate: str) -> bool:
    return (
        len(candidate.encode("utf-8")) <= CORPUS_PATH_BYTES_MAX
        and bool(CORPUS_PATH_RE.match(candidate))
    )


def validate_assessment_output(
    raw: dict[str, Any],
    taxonomy: TaxonomyNormalizer,
    known_corpus_paths: set[str] | None = None,
) -> dict[str, Any]:
    """Validates and normalizes nanus's AssessmentOutput against canonical bounds and taxonomy."""
    if not isinstance(raw, dict):
        raise ValueError("AssessmentOutput must be a JSON object")
    raw_name = raw.get("display_name")
    raw_summary = raw.get("summary")
    display_name = raw_name.strip() if isinstance(raw_name, str) else ""
    summary = raw_summary.strip() if isinstance(raw_summary, str) else ""
    if not display_name or not summary:
        raise ValueError("AssessmentOutput requires non-empty display_name and summary")

    raw_arches = _coerce_string_list(raw.get("architectures"), "architectures")
    normalized_arches: set[str] = set()
    for entry in raw_arches:
        lowered = entry.strip().lower()
        canonical = ARCHITECTURE_SYNONYMS.get(lowered, lowered)
        if canonical in ALLOWED_ARCHITECTURES:
            normalized_arches.add(canonical)
    arches = sorted(normalized_arches) or ["other"]

    techniques = taxonomy.normalize_list(
        "technique", _coerce_string_list(raw.get("techniques"), "techniques")
    )
    features = taxonomy.normalize_list(
        "feature", _coerce_string_list(raw.get("features"), "features")
    )
    methods = taxonomy.normalize_list(
        "method", _coerce_string_list(raw.get("methods"), "methods")
    )

    # Collect verified research refs + auto-include corpus notes linked from normalized taxonomy terms.
    ref_set: set[str] = set()
    for path in _coerce_string_list(raw.get("research_refs"), "research_refs"):
        candidate = path.strip()
        if not _is_valid_corpus_path(candidate):
            continue
        if known_corpus_paths is None or candidate in known_corpus_paths:
            ref_set.add(candidate)

    for kind, ids in (("technique", techniques), ("feature", features), ("method", methods)):
        for term_id in ids:
            linked = taxonomy.corpus_path_for(kind, term_id)
            if linked and _is_valid_corpus_path(linked):
                if known_corpus_paths is None or linked in known_corpus_paths:
                    ref_set.add(linked)

    research_refs = sorted(ref_set)[:PROJECT_RESEARCH_REFS_MAX]
    raw_rel = raw.get("inkling_relevance")
    relevance = raw_rel.strip().lower() if isinstance(raw_rel, str) else "medium"
    if relevance not in ALLOWED_RELEVANCE:
        relevance = "medium"

    out: dict[str, Any] = {
        "display_name": display_name,
        "summary": summary,
        "architectures": arches,
        "techniques": techniques,
        "features": features,
        "methods": methods,
        "research_refs": research_refs,
        "inkling_relevance": relevance,
    }
    for opt_key in ("primary_language", "license"):
        val = raw.get(opt_key)
        if isinstance(val, str) and val.strip():
            out[opt_key] = val.strip()
    return out


def validate_okf_project_markdown(markdown: str) -> bytes:
    """Verifies generated OKF v0.2 project Markdown structure and byte ceiling."""
    encoded = markdown.encode("utf-8")
    if len(encoded) == 0 or len(encoded) > CORPUS_DOCUMENT_BYTES_MAX:
        raise ValueError(f"OKF project markdown size {len(encoded)} outside 1..={CORPUS_DOCUMENT_BYTES_MAX}")
    normalized = markdown.replace("\r\n", "\n")
    if not normalized.startswith("---\n"):
        raise ValueError("OKF v0.2 document must start with YAML frontmatter '---'")
    parts = normalized.split("\n---\n", 1)
    if len(parts) != 2:
        raise ValueError("OKF v0.2 frontmatter missing closing '---'")
    frontmatter, body = parts
    for required_field in ("type:", "title:", "resource:"):
        if not re.search(rf"(?m)^{re.escape(required_field)}\s*\S", frontmatter):
            raise ValueError(f"OKF v0.2 frontmatter missing required field '{required_field}'")
    if len(body.strip()) < 200:
        raise ValueError("OKF v0.2 document body is unexpectedly short (minimum 200 chars)")
    for section in REQUIRED_OKF_SECTIONS:
        if not re.search(rf"(?m)^{re.escape(section)}\s*$", body):
            raise ValueError(f"OKF v0.2 project page missing required section '{section}'")
    return encoded


def compute_blake3_content_hash(payload: bytes) -> str:
    """Computes algorithm-qualified BLAKE3 digest matching okf-search ContentHash."""
    try:
        from blake3 import blake3 as blake3_hasher  # type: ignore[import-not-found]
    except ImportError as exc:
        raise RuntimeError(
            "blake3 package is required to compute canonical ContentHash digests"
        ) from exc
    digest = blake3_hasher(payload).hexdigest()
    return f"blake3:{digest}"
