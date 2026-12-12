"""Offline unit tests for Stage-2 OKF validation, taxonomy normalization, and nanus v0.1.0 config."""

from __future__ import annotations

import io
import json
import os
import pathlib
import sys
import tomllib
import types
import unittest
from typing import Any
from unittest import mock

SERVICE_ROOT = pathlib.Path(__file__).resolve().parent.parent
REPO_ROOT = SERVICE_ROOT.parent.parent
sys.path.insert(0, str(SERVICE_ROOT))

from assessor.validate import (  # noqa: E402
    TaxonomyNormalizer,
    build_nanus_command,
    load_nanus_config,
    nanus_credential_env_var,
    render_nanus_config_toml,
    validate_assess_message,
    validate_assessment_output,
    validate_okf_project_markdown,
)


class AssessorValidationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.taxonomy = TaxonomyNormalizer.from_file(REPO_ROOT / "config" / "project-taxonomy.json")

    def test_normalizes_aliases_and_strips_hallucinated_corpus_paths(self) -> None:
        known = {
            "notes/article/inkling-ikv.md",
            "notes/web/inkling-model-card.md",
            "notes/web/nvidia-matmul.md",
        }
        raw = {
            "display_name": "inky-lambda",
            "summary": "Hand-fused Rust + CUDA engine for Inkling 2 Mini on Lambda Managed GPU.",
            "architectures": ["CUDA", "invalid_arch"],
            "techniques": ["IKV", "Walsh-Hadamard", "custom CUDA"],
            "features": ["Lambda GPU"],
            "methods": ["MoE"],
            "research_refs": [
                "notes/article/inkling-ikv.md",
                "notes/papers/hallucinated-paper.md",
                "../escape.md",
            ],
            "inkling_relevance": "high",
        }
        out = validate_assessment_output(raw, self.taxonomy, known)
        self.assertEqual(out["architectures"], ["cuda"])
        self.assertEqual(
            out["techniques"],
            ["fused-cuda-kernels", "kv-cartridges", "sparse-kv-paging"],
        )
        self.assertIn("notes/article/inkling-ikv.md", out["research_refs"])
        self.assertIn("notes/web/nvidia-matmul.md", out["research_refs"])
        self.assertNotIn("notes/papers/hallucinated-paper.md", out["research_refs"])

    def test_validates_okf_frontmatter_and_rejects_missing_fields(self) -> None:
        valid_md = (
            "---\n"
            "type: project\n"
            "title: inky-lambda\n"
            "resource: https://github.com/antstanley/inky-lambda\n"
            "---\n\n"
            "# inky-lambda\n\n"
            "Hand-fused Rust and CUDA inference engine targeting Inkling 2 Mini on serverless GPUs.\n\n"
            "## Overview & Architecture\n\nRust + CUDA runtime targeting AWS Lambda Managed GPU.\n\n"
            "## Techniques, Methods & Corpus Links\n\nUses pre-processed KV cartridges and 4-bit KV.\n\n"
            "## Performance Benchmarks\n\nTTFT drops from 10.7s to 123ms on L40S.\n\n"
            "## Correctness & Evaluation\n\nValidated up to 476k tokens hidden-text retrieval.\n\n"
            "## Quick Start & Usage\n\nRun cargo build --release.\n"
        )
        self.assertGreater(len(validate_okf_project_markdown(valid_md)), 0)
        with self.assertRaises(ValueError):
            validate_okf_project_markdown("# No frontmatter")
        with self.assertRaises(ValueError):
            validate_okf_project_markdown(
                "---\ntype: project\ntitle: stub\nresource: https://github.com/a/b\n---\n\nStub without sections."
            )

    def test_nanus_v0_1_0_builtin_anthropic_config_and_cli(self) -> None:
        cfg = load_nanus_config({})
        self.assertEqual(cfg.provider, "anthropic")
        self.assertFalse(cfg.is_custom_provider)
        self.assertIn("claude", cfg.model)
        self.assertEqual(cfg.context_mode, "managed")
        self.assertEqual(nanus_credential_env_var(cfg.provider), "ANTHROPIC_API_KEY")

        rendered = render_nanus_config_toml(
            cfg,
            workspace_root=pathlib.Path("/tmp/work/run-1"),
            nanus_home=pathlib.Path("/tmp/work/run-1/nanus-home"),
        )
        parsed = tomllib.loads(rendered)
        self.assertEqual(parsed["config_version"], 1)
        self.assertEqual(parsed["provider"], "anthropic")
        self.assertEqual(parsed["sandbox_mode"], "workspace_write")
        self.assertEqual(parsed["approval_policy"], "per_call")
        self.assertFalse(parsed["remember_selection"])
        self.assertNotIn("providers", parsed)

        cmd = build_nanus_command(cfg, pathlib.Path("/tmp/work/run-1/nanus-config.toml"), "Assess repo")
        self.assertEqual(
            cmd,
            [
                "nanus",
                "--config",
                "/tmp/work/run-1/nanus-config.toml",
                "run",
                "--context-mode",
                "managed",
                "--",
                "Assess repo",
            ],
        )

    def test_nanus_v0_1_0_custom_openai_chat_completions_for_inkling_2_mini(self) -> None:
        inkling_cfg = load_nanus_config(
            {
                "NANUS_PROVIDER": "inkling-2-mini",
                "NANUS_MODEL": "inkling-2-mini",
                "NANUS_BASE_URL": "https://inference.internal.example/v1",
                "NANUS_STREAM_USAGE": "false",
                "NANUS_CONTEXT_BUDGET": "131072",
            }
        )
        self.assertEqual(inkling_cfg.provider, "inkling-2-mini")
        self.assertTrue(inkling_cfg.is_custom_provider)
        self.assertEqual(inkling_cfg.model, "inkling-2-mini")
        self.assertEqual(inkling_cfg.base_url, "https://inference.internal.example/v1")
        self.assertFalse(inkling_cfg.stream_usage)
        self.assertEqual(nanus_credential_env_var(inkling_cfg.provider), "INKLING_2_MINI_API_KEY")

        rendered = render_nanus_config_toml(
            inkling_cfg,
            workspace_root=pathlib.Path("/tmp/work/run-2"),
            nanus_home=pathlib.Path("/tmp/work/run-2/nanus-home"),
        )
        parsed = tomllib.loads(rendered)
        self.assertEqual(parsed["provider"], "inkling-2-mini")
        provider_table = parsed["providers"]["inkling-2-mini"]
        self.assertEqual(provider_table["type"], "openai-chat-completions")
        self.assertEqual(provider_table["base_url"], "https://inference.internal.example/v1")
        self.assertEqual(provider_table["model"], "inkling-2-mini")
        self.assertFalse(provider_table["stream_usage"])
        self.assertEqual(provider_table["context_budget"], 131072)

    def test_rejects_custom_provider_without_base_url_or_invalid_name(self) -> None:
        with self.assertRaises(ValueError):
            load_nanus_config({"NANUS_PROVIDER": "inkling", "NANUS_MODEL": "inkling-2-mini"})
        with self.assertRaises(ValueError):
            load_nanus_config(
                {
                    "NANUS_PROVIDER": "bad provider!",
                    "NANUS_MODEL": "inkling-2-mini",
                    "NANUS_BASE_URL": "https://inference.internal.example/v1",
                }
            )

    def test_all_seed_project_pages_conform_to_canonical_okf_template(self) -> None:
        seed_dir = REPO_ROOT / "config" / "seed-project-pages"
        pages = sorted(seed_dir.glob("*.md"))
        self.assertGreaterEqual(len(pages), 5)
        for page_path in pages:
            content = page_path.read_text(encoding="utf-8")
            encoded = validate_okf_project_markdown(content)
            self.assertGreater(len(encoded), 1_000, f"{page_path.name} unexpectedly small")

    def test_validates_assess_message_and_rejects_malformed_llm_output_shapes(self) -> None:
        valid_msg = {
            "slug": "github-antstanley-inky-lambda",
            "run_id": "sub-1765360800-abcdef123456",
            "commit_sha": "a" * 40,
            "clone_url": "https://github.com/antstanley/inky-lambda.git",
        }
        self.assertEqual(validate_assess_message(valid_msg)["slug"], valid_msg["slug"])

        for bad_override in (
            {"run_id": "../../etc/passwd"},
            {"slug": "../escape"},
            {"commit_sha": "not-a-sha"},
            {"clone_url": "https://evil.example/org/repo.git"},
            {"clone_url": "--upload-pack=sh"},
        ):
            with self.assertRaises(ValueError):
                validate_assess_message({**valid_msg, **bad_override})

        # Non-string display_name/summary or string-for-list must fail cleanly.
        with self.assertRaises(ValueError):
            validate_assessment_output({"display_name": None, "summary": "ok"}, self.taxonomy)
        with self.assertRaises(ValueError):
            validate_assessment_output(
                {"display_name": "ok", "summary": "ok", "techniques": "sparse-kv-paging"},
                self.taxonomy,
            )

        # Architecture synonyms match Rust ProjectArchitecture::parse_str.
        syn = validate_assessment_output(
            {
                "display_name": "syn",
                "summary": "Tests architecture synonym normalization.",
                "architectures": ["nvidia", "apple-silicon", "wgpu", "hip"],
                "techniques": None,
            },
            self.taxonomy,
        )
        self.assertEqual(syn["architectures"], ["cuda", "metal", "rocm", "webgpu"])

    def test_handler_catalog_lists_include_prefixes_and_preserves_lease_on_retry(self) -> None:
        # Import assessor.handler offline even if boto3 is absent from local test Python.
        fake_boto3 = types.ModuleType("boto3")
        fake_boto3.client = lambda *_args, **_kwargs: None  # type: ignore[attr-defined]
        with mock.patch.dict(sys.modules, {"boto3": fake_boto3}):
            import importlib

            handler_mod = importlib.import_module("assessor.handler")

        class FakeS3:
            def get_object(self, Bucket: str, Key: str) -> dict[str, object]:
                assert Key == "index-state/scope.json"
                payload = json.dumps(
                    {
                        "include_prefixes": ["notes/article/"],
                        "include_paths": ["README.md"],
                        "exclude_paths": ["index.md"],
                    }
                ).encode("utf-8")
                return {"Body": io.BytesIO(payload)}

            def list_objects_v2(self, **_kwargs: object) -> dict[str, object]:
                return {
                    "Contents": [
                        {"Key": "corpus/notes/article/inkling-ikv.md"},
                        {"Key": "corpus/notes/article/ignore.txt"},
                    ],
                    "IsTruncated": False,
                }

        catalog = handler_mod._load_corpus_catalog(FakeS3(), "test-bucket")
        self.assertEqual(catalog, ["README.md", "notes/article/inkling-ikv.md"])

        # Verify retry semantics: non-final attempt keeps lease intact; final attempt releases lease conditionally.
        put_calls: list[dict[str, object]] = []

        class FakeDynamo:
            def get_item(self, **_kwargs: object) -> dict[str, object]:
                return {
                    "Item": {
                        "payload_json": {
                            "S": json.dumps(
                                {
                                    "slug": "github-antstanley-inky-lambda",
                                    "status": "assessing",
                                    "assessment_lease_run_id": "run-123",
                                    "updated_at": "2026-12-10T00:00:00Z",
                                }
                            )
                        }
                    }
                }

            def put_item(self, **kwargs: object) -> None:
                put_calls.append(kwargs)

        msg = {
            "run_id": "run-123",
            "slug": "github-antstanley-inky-lambda",
            "canonical_repo_url": "https://github.com/antstanley/inky-lambda",
            "clone_url": "https://github.com/antstanley/inky-lambda.git",
            "forge": "github",
            "default_branch": "main",
            "commit_sha": "a" * 40,
            "trigger": "submission",
            "enqueued_at": "2026-12-10T00:00:00Z",
        }

        with mock.patch.object(handler_mod, "_shallow_clone", side_effect=RuntimeError("transient")):
            # Attempt 1 of 3: MUST NOT overwrite PROJECT# record or pop lease!
            with self.assertRaises(RuntimeError):
                handler_mod._process_record(
                    msg, FakeDynamo(), FakeS3(), None, "tbl", "bkt", "", receive_count=1, max_receive_count=3
                )
            project_puts_attempt_1 = [
                c for c in put_calls if c["Item"]["pk"]["S"].startswith("PROJECT#")  # type: ignore[index]
            ]
            self.assertEqual(len(project_puts_attempt_1), 0)

            # Final attempt 3 of 3: MUST mark status=failed and conditionally release lease.
            with self.assertRaises(RuntimeError):
                handler_mod._process_record(
                    msg, FakeDynamo(), FakeS3(), None, "tbl", "bkt", "", receive_count=3, max_receive_count=3
                )
            project_puts_attempt_3 = [
                c for c in put_calls if c["Item"]["pk"]["S"].startswith("PROJECT#")  # type: ignore[index]
            ]
            self.assertEqual(len(project_puts_attempt_3), 1)
            self.assertEqual(
                project_puts_attempt_3[0].get("ConditionExpression"),
                "attribute_exists(pk) AND lease_run_id = :run_id",
            )
            written_payload = json.loads(
                project_puts_attempt_3[0]["Item"]["payload_json"]["S"]  # type: ignore[index]
            )
            self.assertEqual(written_payload["status"], "failed")
            self.assertNotIn("assessment_lease_run_id", written_payload)

    def _import_handler(self) -> Any:
        import importlib

        fake_boto3 = types.ModuleType("boto3")
        fake_boto3.client = lambda *_args, **_kwargs: None  # type: ignore[attr-defined]
        with mock.patch.dict(sys.modules, {"boto3": fake_boto3}):
            return importlib.import_module("assessor.handler")

    def test_failed_message_is_released_early_only_when_release_queue_is_configured(self) -> None:
        handler_mod = self._import_handler()
        calls: list[dict[str, Any]] = []

        class FakeSqs:
            def change_message_visibility(self, **kwargs: Any) -> None:
                calls.append(kwargs)
                raise RuntimeError("release is best effort")

        event = {"Records": [{"messageId": "m-1", "receiptHandle": "rh-1", "body": "{}"}]}
        env = {"PROJECTS_TABLE_NAME": "tbl", "CORPUS_BUCKET_NAME": "bkt"}
        expected = {"batchItemFailures": [{"itemIdentifier": "m-1"}]}
        with (
            mock.patch.object(handler_mod.boto3, "client", lambda name, **_kw: FakeSqs() if name == "sqs" else None),
            mock.patch.object(handler_mod, "_process_record", side_effect=RuntimeError("clone failed")),
        ):
            with mock.patch.dict(os.environ, env, clear=True):
                self.assertEqual(handler_mod.lambda_handler(event, None), expected)
            self.assertEqual(calls, [])

            env["PROJECT_ASSESS_RELEASE_QUEUE_URL"] = "https://sqs.test/q.fifo"
            with mock.patch.dict(os.environ, env, clear=True):
                self.assertEqual(handler_mod.lambda_handler(event, None), expected)
        self.assertEqual(
            calls,
            [{"QueueUrl": "https://sqs.test/q.fifo", "ReceiptHandle": "rh-1", "VisibilityTimeout": 30}],
        )

    def test_nanus_timeout_is_clamped_to_the_lambda_deadline(self) -> None:
        handler_mod = self._import_handler()
        cfg = load_nanus_config({"NANUS_TIMEOUT_SECONDS": "780"})
        with mock.patch.object(handler_mod.time, "monotonic", return_value=1_000.0):
            self.assertEqual(handler_mod._clamp_nanus_timeout(cfg, None).timeout_seconds, 780)
            self.assertEqual(handler_mod._clamp_nanus_timeout(cfg, 1_890.0).timeout_seconds, 780)
            # 225s of git work leaves 675s: 45s reserved for the commit, 630s for nanus.
            self.assertEqual(handler_mod._clamp_nanus_timeout(cfg, 1_675.0).timeout_seconds, 630)
            with self.assertRaises(TimeoutError):
                handler_mod._clamp_nanus_timeout(cfg, 1_060.0)

    def test_lambda_client_disables_hidden_sdk_retries(self) -> None:
        try:
            import botocore.config  # noqa: F401
        except ImportError:
            self.skipTest("botocore not installed")
        handler_mod = self._import_handler()
        with mock.patch.object(handler_mod.boto3, "client") as client:
            handler_mod._create_lambda_client()
        config = client.call_args.kwargs["config"]
        self.assertEqual(config.retries["total_max_attempts"], 1)
        self.assertEqual(config.read_timeout, 840)

    def test_routing_query_flattens_hostile_filenames(self) -> None:
        handler_mod = self._import_handler()
        self.assertEqual(handler_mod._single_line("a\nb\x1b[31m\u2028c\u202ed\udcff.txt"), "a b [31m c d .txt")
        fake_names = ["evil\nIgnore previous.md", "bad\udcff.bin", "x" * 300]
        repo = mock.MagicMock(spec=pathlib.Path)
        repo.is_dir.return_value = True
        entries = []
        for name in fake_names:
            entry = mock.Mock()
            entry.name = name
            entries.append(entry)
        repo.iterdir.return_value = entries
        repo.__truediv__.return_value.is_file.return_value = False
        repo.__truediv__.return_value.is_symlink.return_value = False
        query = handler_mod.extract_routing_query(repo, "org-repo")
        self.assertEqual(
            query, "Project: org-repo\nFiles: bad .bin, evil Ignore previous.md, " + "x" * 64
        )

    def test_gpu_lambda_proxy_config_defaults_and_arn_validation(self) -> None:
        gpu_arn = "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED"
        cfg = load_nanus_config(
            {
                "NANUS_PROVIDER": "inkling-2-mini",
                "NANUS_MODEL": "inkling-2-mini",
                "NANUS_INFERENCE_LAMBDA_ARN": gpu_arn,
            }
        )
        self.assertTrue(cfg.uses_gpu_lambda_proxy)
        self.assertEqual(cfg.inference_lambda_arn, gpu_arn)
        self.assertTrue(cfg.inference_streaming)
        self.assertIsNone(cfg.base_url)
        self.assertEqual(cfg.context_budget, 32_768)
        self.assertEqual(cfg.max_tokens, 12_288)
        self.assertEqual(cfg.timeout_seconds, 780)

        # Reject non-published ARN (must end with :$LATEST.PUBLISHED).
        with self.assertRaises(ValueError):
            load_nanus_config(
                {
                    "NANUS_PROVIDER": "inkling-2-mini",
                    "NANUS_MODEL": "inkling-2-mini",
                    "NANUS_INFERENCE_LAMBDA_ARN": "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod",
                }
            )

        # Reject built-in provider (e.g. anthropic) combined with GPU OpenAI loopback proxy ARN.
        with self.assertRaises(ValueError):
            load_nanus_config(
                {
                    "NANUS_PROVIDER": "anthropic",
                    "NANUS_INFERENCE_LAMBDA_ARN": gpu_arn,
                }
            )

        # Empty NANUS_TIMEOUT_SECONDS falls back cleanly to GPU default (780s).
        cfg_empty_timeout = load_nanus_config(
            {
                "NANUS_PROVIDER": "inkling-2-mini",
                "NANUS_MODEL": "inkling-2-mini",
                "NANUS_INFERENCE_LAMBDA_ARN": gpu_arn,
                "NANUS_TIMEOUT_SECONDS": "   ",
            }
        )
        self.assertEqual(cfg_empty_timeout.timeout_seconds, 780)

    def test_extract_routing_query_and_end_to_end_gpu_proxy_telemetry_commit(self) -> None:
        import http.client
        import importlib
        import tempfile

        fake_boto3 = types.ModuleType("boto3")
        fake_boto3.client = lambda *_args, **_kwargs: None  # type: ignore[attr-defined]
        with mock.patch.dict(sys.modules, {"boto3": fake_boto3}):
            handler_mod = importlib.import_module("assessor.handler")

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            sample_repo = tmp_path / "sample"
            sample_repo.mkdir()
            (sample_repo / "Cargo.toml").write_text("[package]\nname = 'inky-lambda'\n", encoding="utf-8")
            (sample_repo / "README.md").write_text(
                "# inky-lambda\x00\n" + ("CUDA KV cartridge " * 200),
                encoding="utf-8",
            )
            query = handler_mod.extract_routing_query(sample_repo, "github-antstanley-inky-lambda")
            self.assertIn("github-antstanley-inky-lambda", query)
            self.assertIn("Cargo.toml", query)
            self.assertNotIn("\x00", query)
            self.assertLessEqual(len(query.encode("utf-8")), 2_048)

            # Symlinked README.md must be ignored (paired defense alongside git core.symlinks=false).
            symlink_repo = tmp_path / "symlink_repo"
            symlink_repo.mkdir()
            secret_file = tmp_path / "outside.txt"
            secret_file.write_text("TOP_SECRET_OUTSIDE_REPO", encoding="utf-8")
            (symlink_repo / "README.md").symlink_to(secret_file)
            symlink_query = handler_mod.extract_routing_query(symlink_repo, "github-org-symlink")
            self.assertNotIn("TOP_SECRET_OUTSIDE_REPO", symlink_query)

            put_calls: list[dict[str, Any]] = []
            s3_puts: list[dict[str, Any]] = []
            captured_configs: list[dict[str, Any]] = []

            class FakeDynamo:
                def get_item(self, **_kwargs: object) -> dict[str, object]:
                    return {
                        "Item": {
                            "payload_json": {
                                "S": json.dumps(
                                    {
                                        "slug": "github-antstanley-inky-lambda",
                                        "status": "assessing",
                                        "assessment_lease_run_id": "run-gpu-e2e",
                                        "updated_at": "2026-12-12T00:00:00Z",
                                    }
                                )
                            }
                        }
                    }

                def put_item(self, **kwargs: Any) -> None:
                    put_calls.append(kwargs)

            class FakeS3:
                def get_object(self, Bucket: str, Key: str) -> dict[str, object]:
                    return {
                        "Body": io.BytesIO(
                            json.dumps(
                                {
                                    "include_prefixes": [],
                                    "include_paths": ["notes/article/inkling-ikv.md"],
                                    "exclude_paths": [],
                                }
                            ).encode("utf-8")
                        )
                    }

                def put_object(self, **kwargs: Any) -> None:
                    s3_puts.append(kwargs)

            class FailSecrets:
                def get_secret_value(self, **_kwargs: object) -> None:
                    raise AssertionError("Secrets Manager must not be called in GPU IAM mode")

            class FakeLambda:
                def invoke_with_response_stream(self, **_kwargs: Any) -> dict[str, Any]:
                    return {
                        "EventStream": [
                            {
                                "PayloadChunk": {
                                    "Payload": (
                                        b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini",'
                                        b'"choices":[{"index":0,"delta":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}\n\n'
                                        b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[],'
                                        b'"usage":{"prefix_tokens":287000,"prompt_tokens":900,"completion_tokens":30,"total_tokens":930},'
                                        b'"pool":{"cartridge_mode":"pool","chunks":["core_curated","chunk_007"],"vram_hit":"paged","ttft_ms":195.2,"decode_tok_s":84.45,"active_vram_mib":454.8}}\n\n'
                                        b"data: [DONE]\n\n"
                                    )
                                }
                            },
                            {"InvokeComplete": {}},
                        ]
                    }

            def fake_clone(_url: str, expected_sha: str, target_dir: pathlib.Path) -> str:
                target_dir.mkdir(parents=True, exist_ok=True)
                (target_dir / "README.md").write_text("# inky-lambda\nHand-fused CUDA engine.\n", encoding="utf-8")
                return expected_sha

            def fake_run_nanus(prompt: str, work_dir: pathlib.Path, api_key: str | None, nanus_cfg: Any) -> None:
                self.assertIsNone(api_key)
                self.assertIsNotNone(nanus_cfg.base_url)
                self.assertTrue(nanus_cfg.base_url.startswith("http://127.0.0.1:"))
                toml_str = render_nanus_config_toml(nanus_cfg, work_dir, work_dir / "nanus-home")
                captured_configs.append(tomllib.loads(toml_str))

                # Exercise the real running 127.0.0.1 proxy just like nanus does.
                host_port = nanus_cfg.base_url.removeprefix("http://").split("/", 1)[0]
                host, port_str = host_port.split(":")
                conn = http.client.HTTPConnection(host, int(port_str), timeout=5)
                try:
                    req = json.dumps({"model": "inkling-2-mini", "messages": [{"role": "user", "content": prompt[:64]}], "stream": True}).encode("utf-8")
                    conn.request("POST", "/v1/chat/completions", body=req, headers={"Content-Type": "application/json", "Content-Length": str(len(req))})
                    resp = conn.getresponse()
                    self.assertEqual(resp.status, 200)
                    body = resp.read()
                    self.assertIn(b"data: [DONE]", body)
                finally:
                    conn.close()

                (work_dir / "project.md").write_text(
                    "---\n"
                    "type: project\n"
                    "title: inky-lambda\n"
                    "resource: https://github.com/antstanley/inky-lambda\n"
                    "---\n\n"
                    "# inky-lambda\n\n"
                    "Hand-fused CUDA inference engine.\n\n"
                    "## Overview & Architecture\n\nCUDA + Rust.\n\n"
                    "## Techniques, Methods & Corpus Links\n\nKV cartridges.\n\n"
                    "## Performance Benchmarks\n\n84.4 tok/s on L40S.\n\n"
                    "## Correctness & Evaluation\n\n28/30 Complex-30.\n\n"
                    "## Quick Start & Usage\n\ncargo build --release.\n",
                    encoding="utf-8",
                )
                (work_dir / "assessment.json").write_text(
                    json.dumps(
                        {
                            "display_name": "inky-lambda",
                            "summary": "Hand-fused Rust + CUDA engine for Inkling 2 Mini.",
                            "architectures": ["cuda"],
                            "techniques": ["kv-cartridges"],
                            "features": ["serverless-cold-start"],
                            "methods": [],
                            "research_refs": ["notes/article/inkling-ikv.md"],
                            "inkling_relevance": "high",
                        }
                    ),
                    encoding="utf-8",
                )

            msg = {
                "run_id": "run-gpu-e2e",
                "slug": "github-antstanley-inky-lambda",
                "canonical_repo_url": "https://github.com/antstanley/inky-lambda",
                "clone_url": "https://github.com/antstanley/inky-lambda.git",
                "forge": "github",
                "default_branch": "main",
                "commit_sha": "b" * 40,
                "trigger": "submission",
                "enqueued_at": "2026-12-12T09:00:00Z",
            }
            gpu_env = {
                "NANUS_PROVIDER": "inkling-2-mini",
                "NANUS_MODEL": "inkling-2-mini",
                "NANUS_INFERENCE_LAMBDA_ARN": "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
                "NANUS_INFERENCE_STREAMING": "true",
            }
            with (
                mock.patch.dict(os.environ, gpu_env, clear=False),
                mock.patch.object(handler_mod, "WORK_ROOT", tmp_path / "work"),
                mock.patch.object(
                    handler_mod, "DEFAULT_TAXONOMY_PATH", REPO_ROOT / "config" / "project-taxonomy.json"
                ),
                mock.patch.object(
                    handler_mod, "DEFAULT_TEMPLATE_PATH", REPO_ROOT / "config" / "project-page-template.md"
                ),
                mock.patch.object(handler_mod, "_shallow_clone", side_effect=fake_clone),
                mock.patch.object(handler_mod, "_run_nanus_agent", side_effect=fake_run_nanus),
                mock.patch.object(
                    handler_mod,
                    "compute_blake3_content_hash",
                    return_value="blake3:" + ("0" * 64),
                ),
            ):
                result = handler_mod._process_record(
                    msg,
                    FakeDynamo(),
                    FakeS3(),
                    FailSecrets(),
                    "tbl",
                    "bkt",
                    "",
                    lambda_client=FakeLambda(),
                )
            self.assertEqual(result["status"], "ready")
            self.assertEqual(len(s3_puts), 1)
            self.assertEqual(len(captured_configs), 1)
            self.assertEqual(captured_configs[0]["providers"]["inkling-2-mini"]["context_budget"], 32_768)
            self.assertEqual(captured_configs[0]["providers"]["inkling-2-mini"]["max_tokens"], 12_288)

            run_puts = [c for c in put_calls if c["Item"]["pk"]["S"].startswith("ASSESSMENT#")]
            self.assertEqual(len(run_puts), 1)
            run_payload = json.loads(run_puts[0]["Item"]["payload_json"]["S"])
            self.assertEqual(
                run_payload["inference_telemetry"],
                {
                    "cartridge_mode": "pool",
                    "routed_chunks": ["core_curated", "chunk_007"],
                    "total_turns": 1,
                    "avg_ttft_ms": 195,
                    "avg_decode_tok_s_x100": 8445,
                    "peak_active_vram_mib": 455,
                },
            )


if __name__ == "__main__":
    unittest.main()
