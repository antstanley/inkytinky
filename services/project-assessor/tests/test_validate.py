"""Offline unit tests for Stage-2 OKF validation, taxonomy normalization, and nanus v0.1.0 config."""

from __future__ import annotations

import io
import json
import pathlib
import sys
import tomllib
import types
import unittest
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


if __name__ == "__main__":
    unittest.main()
