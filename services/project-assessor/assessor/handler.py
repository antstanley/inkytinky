"""Stage-2 arm64 Lambda container microVM handler running git + configurable nanus v0.1.0."""

from __future__ import annotations

import dataclasses
import json
import logging
import os
import shutil
import subprocess
import time
import unicodedata
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

import boto3

from assessor.lambda_proxy import (
    INFERENCE_PROXY_READ_TIMEOUT_SECONDS,
    LambdaOpenAiProxy,
)
from assessor.validate import (
    NanusRuntimeConfig,
    TaxonomyNormalizer,
    build_nanus_command,
    compute_blake3_content_hash,
    load_nanus_config,
    nanus_credential_env_var,
    render_nanus_config_toml,
    validate_assess_message,
    validate_assessment_output,
    validate_okf_project_markdown,
)

logger = logging.getLogger(__name__)
logger.setLevel(logging.INFO)

WORK_ROOT = Path("/tmp/work")
DEFAULT_TAXONOMY_PATH = Path(__file__).resolve().parent.parent / "config" / "project-taxonomy.json"
DEFAULT_TEMPLATE_PATH = Path(__file__).resolve().parent.parent / "config" / "project-page-template.md"
CORPUS_CATALOG_DOCS_MAX = 2_500
CORPUS_LIST_PAGES_MAX = 50
DEFAULT_SQS_MAX_RECEIVE_COUNT = 3
ROUTING_QUERY_BYTES_MAX = 2_048
ROUTING_QUERY_README_READ_BYTES_MAX = 4_096
ROUTING_QUERY_FILENAME_CHARS_MAX = 64
# Wall clock held back from nanus for output validation, the S3/DynamoDB commit, and failure records.
ASSESS_COMMIT_RESERVE_SECONDS = 45
NANUS_TIMEOUT_SECONDS_MIN = 30
# Delay before a failed job is retried (or dead-lettered) when all jobs share one FIFO group.
ASSESS_RETRY_VISIBILITY_SECONDS = 30


def _now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _single_line(text: str) -> str:
    """Flattens untrusted repository text to one line of UTF-8-encodable, printable characters.

    Replaces control/format characters, lone surrogates (how Python represents undecodable
    filenames), and Unicode line separators with spaces, then collapses whitespace.
    """
    printable = "".join(
        " " if unicodedata.category(ch)[0] == "C" or unicodedata.category(ch) in ("Zl", "Zp") else ch
        for ch in text
    )
    return " ".join(printable.split())


def extract_routing_query(repo_dir: Path, slug: str, max_bytes: int = ROUTING_QUERY_BYTES_MAX) -> str:
    """Deterministically builds a bounded Turn-1 Router v2 query from repo slug, README, and top files."""
    if max_bytes < 1:
        raise ValueError(f"max_bytes must be >= 1, got {max_bytes}")
    parts: list[str] = [f"Project: {slug}"]
    if repo_dir.is_dir():
        top_names = sorted(p.name for p in repo_dir.iterdir() if not p.name.startswith("."))[:32]
        top_entries = [
            name for raw in top_names if (name := _single_line(raw)[:ROUTING_QUERY_FILENAME_CHARS_MAX])
        ]
        if top_entries:
            parts.append("Files: " + ", ".join(top_entries))
        for readme_name in ("README.md", "README.MD", "readme.md", "README.rst", "README.txt", "README"):
            candidate = repo_dir / readme_name
            if candidate.is_symlink() or not candidate.is_file():
                continue
            try:
                with candidate.open("rb") as fh:
                    raw = fh.read(ROUTING_QUERY_README_READ_BYTES_MAX).decode("utf-8", errors="ignore")
            except OSError:
                raw = ""
            cleaned = _single_line(raw)
            if cleaned:
                parts.append(cleaned)
            break
    combined = "\n".join(parts)
    encoded = combined.encode("utf-8")
    if len(encoded) <= max_bytes:
        return combined
    return encoded[:max_bytes].decode("utf-8", errors="ignore").rstrip()


def _create_lambda_client() -> Any:
    from botocore.config import Config as BotocoreConfig

    # total_max_attempts counts the first call, so 1 disables SDK retries: LambdaOpenAiProxy owns
    # throttling backoff, and a hidden retry would silently re-run a whole GPU turn.
    return boto3.client(
        "lambda",
        config=BotocoreConfig(
            read_timeout=INFERENCE_PROXY_READ_TIMEOUT_SECONDS,
            retries={"total_max_attempts": 1, "mode": "standard"},
        ),
    )


def _clamp_nanus_timeout(nanus_cfg: NanusRuntimeConfig, deadline: float | None) -> NanusRuntimeConfig:
    """Shrinks the nanus budget so a slow clone cannot push the run past the hard Lambda timeout.

    `deadline` is the `time.monotonic()` instant at which Lambda kills the microVM. A hard kill
    records no failed run, so running out of time must surface as an ordinary exception instead.
    """
    if deadline is None:
        return nanus_cfg
    available = int(deadline - time.monotonic()) - ASSESS_COMMIT_RESERVE_SECONDS
    if available < NANUS_TIMEOUT_SECONDS_MIN:
        raise TimeoutError(f"Only {available}s left for nanus before the Lambda deadline")
    if available >= nanus_cfg.timeout_seconds:
        return nanus_cfg
    return dataclasses.replace(nanus_cfg, timeout_seconds=available)


def _build_nanus_prompt(
    msg: dict[str, Any],
    repo_dir: Path,
    taxonomy_json: str,
    template_md: str,
    corpus_catalog: list[str],
    output_md_path: Path,
    output_json_path: Path,
) -> str:
    # Exclude opaque auto-expanded / source-hash stubs (`notes/expanded/`, `*/source-*.md`) from
    # the prompt listing so every turn stays compact (~1.5k tokens vs ~7k+); `known_paths` still
    # admits all corpus paths during deterministic output validation.
    curated_corpus = [
        p
        for p in corpus_catalog
        if not p.startswith("notes/expanded/") and "/source-" not in p
    ]
    sample_corpus = "\n".join(f"- {p}" for p in curated_corpus[:150])
    try:
        compact_taxonomy = json.dumps(json.loads(taxonomy_json), separators=(",", ":"))
    except Exception:
        compact_taxonomy = taxonomy_json
    return (
        "You are assessing an open-source Inkling 2 Mini ecosystem repository.\n"
        f"Repository URL: {msg['canonical_repo_url']}\n"
        f"Verified commit SHA: {msg['commit_sha']}\n"
        "Workspace repository directory (read-only source): repo/\n\n"
        "Constraints & Fast Workflow (finish in <= 8 tool calls):\n"
        "- Shell execution (`bash`) is disabled in this sandbox; use ONLY `glob`, `grep`, `read`, and `write` tools with workspace-relative paths.\n"
        "- Do not modify any files inside repo/.\n"
        "- Step 1: Use `glob` on `repo/` and `read` `repo/README.md` plus build manifest (`repo/Cargo.toml`, `repo/pyproject.toml`, or `repo/package.json`).\n"
        "- Step 2: Read only targeted sections (<= 150 lines each) of 2-4 key docs, benchmark/eval, or kernel/KV files. Do NOT exhaustively read every file.\n"
        "- Step 3: Immediately call `write` (with `mode: \"overwrite\"`) for `project.md` and `assessment.json` and finish.\n\n"
        "Tasks:\n"
        "1. Write a thorough OKF v0.2 Markdown project report strictly following the canonical "
        "template below using `write` with `file_path: \"project.md\"` and `mode: \"overwrite\"`:\n"
        "   - Populate EVERY required section (Overview & Architecture, Techniques, Methods & "
        "Corpus Links, Performance Benchmarks, Correctness & Evaluation, Repository Structure & "
        "Key Components, Quick Start & Usage, Corpus References & Further Reading).\n"
        "   - Extract real benchmark numbers, hardware testbeds, eval metrics, CLI flags, and "
        "code paths from the repository. Never fabricate numbers — write 'Not reported in "
        "repository' when a metric is absent.\n"
        "   - Include relative Markdown links (e.g. [Inkling IKV](../article/inkling-ikv.md)) and "
        "[^label] footnote citations to referenced Inkling corpus research notes and techniques.\n"
        "2. Write a JSON AssessmentOutput file using `write` with `file_path: \"assessment.json\"` and `mode: \"overwrite\"`:\n"
        "   Fields: display_name, summary, architectures (cuda|metal|cpu|vulkan|webgpu|rocm|tpu|mlx|other), "
        "techniques, features, methods (normalized to the curated taxonomy IDs below), "
        "research_refs (exact corpus paths from the catalog below), primary_language, license, "
        "inkling_relevance (high|medium|low).\n\n"
        f"Canonical OKF v0.2 Project Page Template:\n```markdown\n{template_md}\n```\n\n"
        f"Curated taxonomy JSON:\n{compact_taxonomy}\n\n"
        f"Available Inkling corpus paths:\n{sample_corpus}\n"
    )


def _shallow_clone(clone_url: str, expected_sha: str, target_dir: Path) -> str:
    cmd = [
        "git",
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
        "clone",
        "--depth",
        "1",
        "--single-branch",
        "--no-tags",
        "--filter=blob:limit=1m",
        "--",
        clone_url,
        str(target_dir),
    ]
    env = {**os.environ, "GIT_TERMINAL_PROMPT": "0"}
    subprocess.run(cmd, check=True, timeout=120, env=env, capture_output=True, text=True)
    head = subprocess.run(
        ["git", "-C", str(target_dir), "rev-parse", "HEAD"],
        check=True,
        timeout=15,
        capture_output=True,
        text=True,
    ).stdout.strip()
    if head != expected_sha:
        # Branch advanced between Stage 1 and Stage 2; pin deterministically when reachable.
        subprocess.run(
            ["git", "-C", str(target_dir), "fetch", "--depth", "1", "origin", expected_sha],
            check=False,
            timeout=60,
            env=env,
            capture_output=True,
            text=True,
        )
        subprocess.run(
            ["git", "-C", str(target_dir), "checkout", "--detach", expected_sha],
            check=False,
            timeout=15,
            env=env,
            capture_output=True,
            text=True,
        )
        head = subprocess.run(
            ["git", "-C", str(target_dir), "rev-parse", "HEAD"],
            check=True,
            timeout=15,
            capture_output=True,
            text=True,
        ).stdout.strip()
    return head


def _run_nanus_agent(
    prompt: str,
    work_dir: Path,
    api_key: str | None,
    nanus_cfg: NanusRuntimeConfig,
) -> None:
    """Invokes the pinned nanus v0.1.0 binary inside the isolated microVM workspace.

    Generates a per-job `nanus-config.toml` (`config_version = 1`) confining tools to `work_dir`
    under `sandbox_mode = "workspace_write"` with `approval_policy = "per_call"` and `stdin=DEVNULL`
    so shell execution is automatically denied while repository reads and output file writes succeed.
    """
    nanus_home = work_dir / "nanus-home"
    nanus_home.mkdir(parents=True, exist_ok=True)
    config_path = work_dir / "nanus-config.toml"
    config_toml = render_nanus_config_toml(nanus_cfg, workspace_root=work_dir, nanus_home=nanus_home)
    config_path.write_text(config_toml, encoding="utf-8")

    env = {k: v for k, v in os.environ.items() if k != "NANUS_CONFIG"}
    env["NANUS_HOME"] = str(nanus_home)
    env["NO_COLOR"] = "1"
    if api_key:
        env[nanus_credential_env_var(nanus_cfg.provider)] = api_key

    cmd = build_nanus_command(nanus_cfg, config_path, prompt)
    try:
        subprocess.run(
            cmd,
            cwd=str(work_dir),
            stdin=subprocess.DEVNULL,
            check=True,
            timeout=nanus_cfg.timeout_seconds,
            env=env,
            capture_output=True,
            text=True,
        )
    except subprocess.TimeoutExpired as exc:
        raw_err = exc.stderr.decode("utf-8", errors="replace") if isinstance(exc.stderr, bytes) else (exc.stderr or "")
        raw_out = exc.stdout.decode("utf-8", errors="replace") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
        logger.error(
            "nanus timed out after %ss; stderr=%r; stdout=%r",
            nanus_cfg.timeout_seconds,
            raw_err.strip()[-4096:],
            raw_out.strip()[-2048:],
        )
        raise
    except subprocess.CalledProcessError as exc:
        stderr_tail = (exc.stderr or "").strip()[-4096:]
        stdout_tail = (exc.stdout or "").strip()[-2048:]
        logger.error(
            "nanus exited with code %s; stderr=%r; stdout=%r",
            exc.returncode,
            stderr_tail,
            stdout_tail,
        )
        raise


def _load_secret(secrets_client: Any, secret_arn: str, *, optional: bool) -> str | None:
    if not secret_arn.strip():
        if optional:
            return None
        raise RuntimeError("NANUS_LLM_SECRET_ARN is required for built-in nanus providers")
    try:
        resp = secrets_client.get_secret_value(SecretId=secret_arn)
    except Exception:
        if optional:
            return None
        raise
    raw = resp.get("SecretString", "").strip()
    if not raw:
        if optional:
            return None
        raise RuntimeError("NANUS_LLM_SECRET_ARN returned empty SecretString")
    return raw


def _load_corpus_catalog(s3_client: Any, bucket: str) -> list[str]:
    """Resolves the complete admitted corpus path catalog from `index-state/scope.json`
    by combining explicit `include_paths` with S3 listings of every `include_prefixes` directory.
    """
    try:
        obj = s3_client.get_object(Bucket=bucket, Key="index-state/scope.json")
        scope = json.loads(obj["Body"].read().decode("utf-8"))
    except Exception:
        logger.warning("Could not load index-state/scope.json from s3://%s", bucket, exc_info=True)
        return []

    excluded = {str(p) for p in scope.get("exclude_paths", []) if isinstance(p, str)}
    paths: set[str] = {
        str(p)
        for p in scope.get("include_paths", [])
        if isinstance(p, str) and p.endswith(".md") and p not in excluded
    }

    pages_used = 0
    for raw_prefix in scope.get("include_prefixes", []):
        if not isinstance(raw_prefix, str) or not raw_prefix.strip():
            continue
        s3_prefix = f"corpus/{raw_prefix.lstrip('/')}"
        token: str | None = None
        while pages_used < CORPUS_LIST_PAGES_MAX and len(paths) < CORPUS_CATALOG_DOCS_MAX:
            kwargs: dict[str, Any] = {"Bucket": bucket, "Prefix": s3_prefix, "MaxKeys": 1000}
            if token:
                kwargs["ContinuationToken"] = token
            try:
                resp = s3_client.list_objects_v2(**kwargs)
            except Exception:
                logger.warning(
                    "Could not list s3://%s/%s while building corpus catalog",
                    bucket,
                    s3_prefix,
                    exc_info=True,
                )
                break
            pages_used += 1
            for entry in resp.get("Contents", []):
                key = str(entry.get("Key", ""))
                if not key.startswith("corpus/") or not key.endswith(".md"):
                    continue
                rel_path = key[len("corpus/") :]
                if rel_path not in excluded:
                    paths.add(rel_path)
                    if len(paths) >= CORPUS_CATALOG_DOCS_MAX:
                        break
            if resp.get("IsTruncated") and resp.get("NextContinuationToken"):
                token = str(resp["NextContinuationToken"])
            else:
                break

    return sorted(paths)[:CORPUS_CATALOG_DOCS_MAX]


def _is_conditional_check_failed(exc: Exception) -> bool:
    response = getattr(exc, "response", None)
    if isinstance(response, dict):
        code = response.get("Error", {}).get("Code")
        if code == "ConditionalCheckFailedException":
            return True
    return type(exc).__name__ == "ConditionalCheckFailedException"


def _process_record(
    msg: dict[str, Any],
    dynamo: Any,
    s3: Any,
    secrets: Any,
    table_name: str,
    corpus_bucket: str,
    llm_secret_arn: str,
    *,
    lambda_client: Any = None,
    receive_count: int = 1,
    max_receive_count: int = DEFAULT_SQS_MAX_RECEIVE_COUNT,
    deadline: float | None = None,
) -> dict[str, Any]:
    validated_msg = validate_assess_message(msg)
    slug = str(validated_msg["slug"])
    run_id = str(validated_msg["run_id"])
    commit_sha = str(validated_msg["commit_sha"])
    started_ts = time.monotonic()

    # Paired lease verification: ensure this run_id holds the active DynamoDB deduplication lease.
    item_resp = dynamo.get_item(
        TableName=table_name,
        Key={"pk": {"S": f"PROJECT#{slug}"}, "sk": {"S": "METADATA"}},
    )
    item = item_resp.get("Item")
    if not item:
        return {"slug": slug, "status": "not_found"}
    record = json.loads(item["payload_json"]["S"])
    if record.get("assessment_lease_run_id") != run_id:
        return {"slug": slug, "status": "skipped_stale_lease"}

    work_dir = WORK_ROOT / run_id
    repo_dir = work_dir / "repo"
    output_md_path = work_dir / "project.md"
    output_json_path = work_dir / "assessment.json"
    inference_telemetry: dict[str, Any] | None = None

    try:
        work_dir.mkdir(parents=True, exist_ok=True)
        actual_sha = _shallow_clone(str(validated_msg["clone_url"]), commit_sha, repo_dir)

        taxonomy_text = DEFAULT_TAXONOMY_PATH.read_text(encoding="utf-8")
        template_text = DEFAULT_TEMPLATE_PATH.read_text(encoding="utf-8")
        taxonomy = TaxonomyNormalizer(json.loads(taxonomy_text))
        corpus_catalog = _load_corpus_catalog(s3, corpus_bucket)
        known_paths = set(corpus_catalog) if corpus_catalog else None

        nanus_cfg = load_nanus_config()
        prompt_msg = {**validated_msg, "commit_sha": actual_sha}
        prompt = _build_nanus_prompt(
            msg=prompt_msg,
            repo_dir=repo_dir,
            taxonomy_json=taxonomy_text,
            template_md=template_text,
            corpus_catalog=corpus_catalog,
            output_md_path=output_md_path,
            output_json_path=output_json_path,
        )

        nanus_cfg = _clamp_nanus_timeout(nanus_cfg, deadline)
        if nanus_cfg.uses_gpu_lambda_proxy:
            assert nanus_cfg.inference_lambda_arn is not None
            routing_query = extract_routing_query(repo_dir, slug)
            client = lambda_client if lambda_client is not None else _create_lambda_client()
            with LambdaOpenAiProxy(
                client,
                nanus_cfg.inference_lambda_arn,
                session_id=run_id,
                routing_query=routing_query,
                streaming=nanus_cfg.inference_streaming,
            ) as proxy:
                try:
                    effective_cfg = dataclasses.replace(nanus_cfg, base_url=proxy.base_url)
                    _run_nanus_agent(
                        prompt=prompt,
                        work_dir=work_dir,
                        api_key=None,
                        nanus_cfg=effective_cfg,
                    )
                finally:
                    inference_telemetry = proxy.telemetry_summary()
        else:
            api_key = _load_secret(
                secrets,
                llm_secret_arn,
                optional=nanus_cfg.is_custom_provider,
            )
            _run_nanus_agent(
                prompt=prompt,
                work_dir=work_dir,
                api_key=api_key,
                nanus_cfg=nanus_cfg,
            )

        raw_output = json.loads(output_json_path.read_text(encoding="utf-8"))
        validated = validate_assessment_output(raw_output, taxonomy, known_paths)
        markdown_text = output_md_path.read_text(encoding="utf-8")
        markdown_bytes = validate_okf_project_markdown(markdown_text)
        source_hash = compute_blake3_content_hash(markdown_bytes)
        corpus_path = f"notes/projects/{slug}.md"

        # Upload OKF v0.2 page to S3 corpus/notes/projects/<slug>.md (auto-indexed by indexer-lambda).
        s3.put_object(
            Bucket=corpus_bucket,
            Key=f"corpus/{corpus_path}",
            Body=markdown_bytes,
            ContentType="text/markdown; charset=utf-8",
        )

        now_iso = _now_iso()
        duration_ms = int((time.monotonic() - started_ts) * 1000)
        record.update(
            {
                "display_name": validated["display_name"],
                "summary": validated["summary"],
                "architectures": validated["architectures"],
                "techniques": validated["techniques"],
                "features": validated["features"],
                "methods": validated["methods"],
                "research_refs": validated["research_refs"],
                "last_assessed_commit": actual_sha,
                "latest_seen_commit": actual_sha,
                "corpus_path": corpus_path,
                "source_hash": source_hash,
                "status": "ready",
                "last_assessed_at": now_iso,
                "updated_at": now_iso,
                "assessment_count": int(record.get("assessment_count", 0)) + 1,
            }
        )
        record.pop("status_reason", None)
        record.pop("assessment_lease_run_id", None)
        record.pop("assessment_lease_expires_at", None)
        for opt in ("primary_language", "license"):
            if opt in validated:
                record[opt] = validated[opt]
            else:
                record.pop(opt, None)

        if not _put_project_record(dynamo, table_name, record, expected_lease_run_id=run_id):
            logger.warning("Lease superseded before commit for slug=%s run_id=%s", slug, run_id)
            return {"slug": slug, "status": "skipped_stale_lease"}

        run_summary: dict[str, Any] = {
            "run_id": run_id,
            "slug": slug,
            "trigger": validated_msg["trigger"],
            "status": "ready",
            "commit_sha": actual_sha,
            "duration_ms": duration_ms,
            "message": f"assessed with nanus ({nanus_cfg.provider}/{nanus_cfg.model})",
            "started_at": validated_msg["enqueued_at"],
            "completed_at": now_iso,
        }
        if inference_telemetry is not None:
            run_summary["inference_telemetry"] = inference_telemetry
        _put_run_record(dynamo, table_name, run_summary)
        return {"slug": slug, "status": "ready", "corpus_path": corpus_path}
    except Exception as exc:
        now_iso = _now_iso()
        duration_ms = int((time.monotonic() - started_ts) * 1000)
        reason = f"Stage-2 assessment failed: {type(exc).__name__}"
        is_final_attempt = receive_count >= max_receive_count
        logger.exception(
            "Stage-2 assessment failed for slug=%s run_id=%s attempt=%d/%d",
            slug,
            run_id,
            receive_count,
            max_receive_count,
        )
        if is_final_attempt:
            # Release the lease and mark failed only on the terminal SQS attempt so intermediate
            # SQS retries still hold the lease and actually re-run instead of skipping as stale.
            record["status"] = "failed"
            record["status_reason"] = reason
            record["updated_at"] = now_iso
            record.pop("assessment_lease_run_id", None)
            record.pop("assessment_lease_expires_at", None)
            _put_project_record(dynamo, table_name, record, expected_lease_run_id=run_id)
        failed_run: dict[str, Any] = {
            "run_id": f"{run_id}-a{receive_count}" if not is_final_attempt else run_id,
            "slug": slug,
            "trigger": validated_msg["trigger"],
            "status": "failed",
            "commit_sha": commit_sha,
            "duration_ms": duration_ms,
            "error_code": "internal_error",
            "message": reason,
            "started_at": validated_msg["enqueued_at"],
            "completed_at": now_iso,
        }
        if inference_telemetry is not None:
            failed_run["inference_telemetry"] = inference_telemetry
        _put_run_record(dynamo, table_name, failed_run)
        raise
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)


def _put_project_record(
    dynamo: Any,
    table_name: str,
    record: dict[str, Any],
    *,
    expected_lease_run_id: str | None = None,
) -> bool:
    checked = record.get("last_checked_at") or "0000-00-00T00:00:00Z"
    kwargs: dict[str, Any] = {
        "TableName": table_name,
        "Item": {
            "pk": {"S": f"PROJECT#{record['slug']}"},
            "sk": {"S": "METADATA"},
            "gsi1_pk": {"S": "PROJECTS"},
            "gsi1_sk": {"S": f"{record['updated_at']}#{record['slug']}"},
            "gsi2_pk": {"S": f"STATUS#{record['status']}"},
            "gsi2_sk": {"S": f"{checked}#{record['slug']}"},
            "status": {"S": record["status"]},
            "payload_json": {"S": json.dumps(record, separators=(",", ":"))},
        },
    }
    if expected_lease_run_id is not None:
        kwargs["ConditionExpression"] = "attribute_exists(pk) AND lease_run_id = :run_id"
        kwargs["ExpressionAttributeValues"] = {":run_id": {"S": expected_lease_run_id}}
    try:
        dynamo.put_item(**kwargs)
        return True
    except Exception as exc:
        if expected_lease_run_id is not None and _is_conditional_check_failed(exc):
            return False
        raise


def _put_run_record(dynamo: Any, table_name: str, run: dict[str, Any]) -> None:
    ttl_epoch = int(time.time()) + 90 * 86_400
    dynamo.put_item(
        TableName=table_name,
        Item={
            "pk": {"S": f"ASSESSMENT#{run['slug']}"},
            "sk": {"S": f"RUN#{run['started_at']}#{run['run_id']}"},
            "payload_json": {"S": json.dumps(run, separators=(",", ":"))},
            "ttl_epoch": {"N": str(ttl_epoch)},
        },
    )


def _release_failed_message(sqs: Any, queue_url: str, receipt_handle: str) -> None:
    """Shortens a failed message's visibility timeout so it stops blocking its FIFO group.

    Best effort: if this fails, SQS still redelivers after the queue's full visibility timeout.
    """
    try:
        sqs.change_message_visibility(
            QueueUrl=queue_url,
            ReceiptHandle=receipt_handle,
            VisibilityTimeout=ASSESS_RETRY_VISIBILITY_SECONDS,
        )
    except Exception:
        logger.warning("Could not release failed SQS message early", exc_info=True)


def lambda_handler(event: dict[str, Any], context: Any) -> dict[str, Any]:
    """AWS Lambda SQS FIFO entrypoint (batchSize = 1)."""
    deadline = (
        time.monotonic() + context.get_remaining_time_in_millis() / 1000 if context is not None else None
    )
    table_name = os.environ["PROJECTS_TABLE_NAME"]
    corpus_bucket = os.environ["CORPUS_BUCKET_NAME"]
    llm_secret_arn = os.environ.get("NANUS_LLM_SECRET_ARN", "")
    max_receive_count = max(1, int(os.environ.get("SQS_MAX_RECEIVE_COUNT", str(DEFAULT_SQS_MAX_RECEIVE_COUNT))))

    dynamo = boto3.client("dynamodb")
    s3 = boto3.client("s3")
    secrets = boto3.client("secretsmanager") if llm_secret_arn.strip() else None
    lambda_client = _create_lambda_client() if os.environ.get("NANUS_INFERENCE_LAMBDA_ARN", "").strip() else None

    # Set only in GPU mode, where every project shares one FIFO group and a failed message would
    # otherwise stall all assessments for the queue's full visibility timeout on each attempt.
    release_queue_url = os.environ.get("PROJECT_ASSESS_RELEASE_QUEUE_URL", "").strip()
    sqs = boto3.client("sqs") if release_queue_url else None

    failures: list[dict[str, str]] = []
    for sqs_record in event.get("Records", []):
        msg_id = str(sqs_record.get("messageId", ""))
        attrs = sqs_record.get("attributes") or {}
        try:
            receive_count = max(1, int(attrs.get("ApproximateReceiveCount", "1")))
        except (TypeError, ValueError):
            receive_count = 1
        try:
            msg = json.loads(sqs_record["body"])
            _process_record(
                msg,
                dynamo,
                s3,
                secrets,
                table_name,
                corpus_bucket,
                llm_secret_arn,
                lambda_client=lambda_client,
                receive_count=receive_count,
                max_receive_count=max_receive_count,
                deadline=deadline,
            )
        except Exception:
            logger.exception("Unhandled error processing SQS record messageId=%s", msg_id)
            receipt_handle = str(sqs_record.get("receiptHandle", ""))
            if sqs is not None and receipt_handle:
                _release_failed_message(sqs, release_queue_url, receipt_handle)
            if msg_id:
                failures.append({"itemIdentifier": msg_id})
    return {"batchItemFailures": failures}
