"""Offline unit tests for the 127.0.0.1 OpenAI SSE-to-AWS-Lambda streaming IAM proxy."""

from __future__ import annotations

import http.client
import io
import json
import pathlib
import sys
import time
import unittest
from typing import Any

SERVICE_ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(SERVICE_ROOT))

from assessor.lambda_proxy import (  # noqa: E402
    INFERENCE_MAX_TOKENS_CEILING,
    LambdaOpenAiProxy,
    project_openai_request,
    synthesize_sse_from_completion,
)


def _post_raw(port: int, path: str, body: bytes, method: str = "POST") -> tuple[int, dict[str, str], bytes]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        headers = {"Content-Type": "application/json", "Content-Length": str(len(body))}
        conn.request(method, path, body=body, headers=headers)
        resp = conn.getresponse()
        data = resp.read()
        resp_headers = {k.lower(): v for k, v in resp.getheaders()}
        return resp.status, resp_headers, data
    finally:
        conn.close()


class _FakeTooManyRequests(Exception):
    def __init__(self) -> None:
        super().__init__("Rate exceeded")
        self.response = {"Error": {"Code": "TooManyRequestsException"}}


class LambdaProxyTests(unittest.TestCase):
    def test_project_openai_request_whitelists_fields_and_clamps_max_tokens(self) -> None:
        raw = {
            "model": "inkling-2-mini",
            "messages": [{"role": "user", "content": "Inspect repo"}],
            "tools": [{"type": "function", "function": {"name": "read_file", "parameters": {}}}],
            "max_tokens": 99_999,
            "temperature": 0.2,
            "stream": True,
            "stream_options": {"include_usage": True, "extra": "ignored"},
            "tool_choice": "auto",
            "parallel_tool_calls": True,
            "max_completion_tokens": 4096,
            "response_format": {"type": "json_object"},
        }
        out = project_openai_request(
            raw,
            session_id="run-123",
            turn=1,
            streaming=True,
            routing_query="antstanley/inky-lambda CUDA KV cartridges",
        )
        self.assertEqual(out["stream"], True)
        self.assertEqual(out["inky_response_format"], "openai_chat")
        self.assertEqual(out["session_id"], "run-123")
        self.assertEqual(out["turn"], 1)
        self.assertEqual(out["max_tokens"], INFERENCE_MAX_TOKENS_CEILING)
        self.assertEqual(out["stream_options"], {"include_usage": True})
        self.assertEqual(out["routing_query"], "antstanley/inky-lambda CUDA KV cartridges")
        for dropped in ("tool_choice", "parallel_tool_calls", "max_completion_tokens", "response_format"):
            self.assertNotIn(dropped, out)

        turn2 = project_openai_request(
            raw,
            session_id="run-123",
            turn=2,
            streaming=True,
            routing_query="ignored on turn 2",
            pinned_chunks=["core_curated", "chunk_042"],
        )
        self.assertEqual(turn2["pinned_chunks"], ["core_curated", "chunk_042"])
        self.assertNotIn("routing_query", turn2)

    def test_streaming_sse_passthrough_tool_calls_turn_pinning_and_telemetry(self) -> None:
        invocations: list[dict[str, Any]] = []

        class FakeStreamingLambdaClient:
            def invoke_with_response_stream(self, **kwargs: Any) -> dict[str, Any]:
                payload = json.loads(kwargs["Payload"].decode("utf-8"))
                invocations.append(payload)
                turn = payload["turn"]
                if turn == 1:
                    chunks = [
                        b'data: {"id":"cmpl-1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{"role":"assistant","reasoning_content":"Inspecting..."},"finish_reason":null}]}\n\n',
                        b'data: {"id":"cmpl-1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1_0","type":"function","function":{"name":"read_file","arguments":"{\\"path\\":\\"README.md\\"}"}}]},"finish_reason":null}]}\n\n',
                        b'data: {"id":"cmpl-1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}\n\n',
                        b'data: {"id":"cmpl-1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[],"usage":{"prefix_tokens":287000,"prompt_tokens":1420,"completion_tokens":88,"total_tokens":1508},"pool":{"cartridge_mode":"pool","chunks":["core_curated","chunk_042"],"vram_hit":"paged","ttft_ms":210.4,"decode_tok_s":84.2,"active_vram_mib":454.5}}\n\n',
                        b"data: [DONE]\n\n",
                    ]
                else:
                    chunks = [
                        b'data: {"id":"cmpl-2","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{"role":"assistant","content":"Done."},"finish_reason":"stop"}]}\n\n',
                        b'data: {"id":"cmpl-2","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[],"usage":{"prefix_tokens":287000,"prompt_tokens":1900,"completion_tokens":42,"total_tokens":1942},"pool":{"cartridge_mode":"pool","chunks":["core_curated","chunk_042"],"vram_hit":"slab_hit","ttft_ms":170.0,"decode_tok_s":84.6,"active_vram_mib":456.2}}\n\n',
                        b"data: [DONE]\n\n",
                    ]
                return {
                    "EventStream": [
                        *({"PayloadChunk": {"Payload": c}} for c in chunks),
                        {"InvokeComplete": {}},
                    ]
                }

        fn_arn = "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED"
        with LambdaOpenAiProxy(
            FakeStreamingLambdaClient(),
            fn_arn,
            session_id="run-stream-1",
            routing_query="inky-lambda CUDA kernels",
            streaming=True,
        ) as proxy:
            self.assertTrue(proxy.base_url.startswith("http://127.0.0.1:"))

            req1 = json.dumps({"model": "inkling-2-mini", "messages": [{"role": "user", "content": "hi"}], "stream": True}).encode("utf-8")
            status1, headers1, body1 = _post_raw(proxy.port, "/v1/chat/completions", req1)
            self.assertEqual(status1, 200)
            self.assertIn("text/event-stream", headers1.get("content-type", ""))
            self.assertIn(b'"tool_calls"', body1)
            self.assertIn(b"data: [DONE]", body1)
            self.assertEqual(proxy.pinned_chunks, ["core_curated", "chunk_042"])

            req2 = json.dumps(
                {
                    "model": "inkling-2-mini",
                    "messages": [
                        {"role": "user", "content": "hi"},
                        {"role": "tool", "tool_call_id": "call_1_0", "content": "# inky-lambda"},
                    ],
                    "stream": True,
                }
            ).encode("utf-8")
            status2, _, body2 = _post_raw(proxy.port, "/v1/chat/completions", req2)
            self.assertEqual(status2, 200)
            self.assertIn(b'"Done."', body2)

            self.assertEqual(len(invocations), 2)
            self.assertEqual(invocations[0]["turn"], 1)
            self.assertEqual(invocations[0]["routing_query"], "inky-lambda CUDA kernels")
            self.assertNotIn("pinned_chunks", invocations[0])
            self.assertEqual(invocations[1]["turn"], 2)
            self.assertEqual(invocations[1]["pinned_chunks"], ["core_curated", "chunk_042"])
            self.assertNotIn("routing_query", invocations[1])

            summary = proxy.telemetry_summary()
            self.assertEqual(
                summary,
                {
                    "cartridge_mode": "pool",
                    "routed_chunks": ["core_curated", "chunk_042"],
                    "total_turns": 2,
                    "avg_ttft_ms": 190,
                    "avg_decode_tok_s_x100": 8440,
                    "peak_active_vram_mib": 456,
                },
            )

    def test_keepalive_and_429_retry_before_first_chunk(self) -> None:
        attempts = {"count": 0}

        class SlowFlakyLambdaClient:
            def invoke_with_response_stream(self, **_kwargs: Any) -> dict[str, Any]:
                attempts["count"] += 1
                if attempts["count"] == 1:
                    raise _FakeTooManyRequests()
                time.sleep(0.14)
                return {
                    "EventStream": [
                        {
                            "PayloadChunk": {
                                "Payload": b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n'
                            }
                        },
                        {"InvokeComplete": {}},
                    ]
                }

        with LambdaOpenAiProxy(
            SlowFlakyLambdaClient(),
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
            session_id="run-keepalive",
            keepalive_seconds=0.04,
            retry_max_seconds=5.0,
        ) as proxy:
            req = json.dumps({"messages": [{"role": "user", "content": "wake"}]}).encode("utf-8")
            status, _, body = _post_raw(proxy.port, "/v1/chat/completions", req)
            self.assertEqual(status, 200)
            self.assertEqual(attempts["count"], 2)
            self.assertIn(b": keepalive\n\n", body)
            self.assertIn(b'"ok"', body)

    def test_buffered_fallback_synthesizes_openai_sse_frames(self) -> None:
        completion = {
            "id": "cmpl-buf-1",
            "object": "chat.completion",
            "model": "inkling-2-mini",
            "choices": [
                {
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "reasoning_content": "Checking files",
                        "content": "",
                        "tool_calls": [
                            {
                                "id": "call_1_0",
                                "type": "function",
                                "function": {"name": "list_dir", "arguments": '{"path":"repo"}'},
                            }
                        ],
                    },
                    "finish_reason": "tool_calls",
                }
            ],
            "usage": {"prefix_tokens": 91000, "prompt_tokens": 500, "completion_tokens": 40, "total_tokens": 540},
            "pool": {
                "cartridge_mode": "monolithic",
                "chunks": ["research_notes_684k"],
                "vram_hit": "full",
                "ttft_ms": 140,
                "decode_tok_s": 88.0,
                "active_vram_mib": 5867,
            },
        }
        frames = synthesize_sse_from_completion(completion)
        joined = b"".join(frames)
        self.assertIn(b'"reasoning_content":"Checking files"', joined)
        self.assertIn(b'"tool_calls"', joined)
        self.assertIn(b'"finish_reason":"tool_calls"', joined)
        self.assertTrue(joined.endswith(b"data: [DONE]\n\n"))

        class FakeBufferedLambdaClient:
            def invoke(self, **kwargs: Any) -> dict[str, Any]:
                payload = json.loads(kwargs["Payload"].decode("utf-8"))
                assert payload["stream"] is False
                return {"Payload": io.BytesIO(json.dumps(completion).encode("utf-8"))}

        with LambdaOpenAiProxy(
            FakeBufferedLambdaClient(),
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
            session_id="run-buffered",
            streaming=False,
        ) as proxy:
            req = json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8")
            status, _, body = _post_raw(proxy.port, "/v1/chat/completions", req)
            self.assertEqual(status, 200)
            self.assertIn(b'"list_dir"', body)
            self.assertIn(b"data: [DONE]", body)
            summary = proxy.telemetry_summary()
            self.assertIsNotNone(summary)
            assert summary is not None
            self.assertEqual(summary["cartridge_mode"], "monolithic")
            self.assertEqual(summary["avg_decode_tok_s_x100"], 8800)

    def test_negative_space_boundaries_and_sanitized_mid_stream_error(self) -> None:
        class ErrorStreamLambdaClient:
            def invoke_with_response_stream(self, **_kwargs: Any) -> dict[str, Any]:
                return {
                    "EventStream": [
                        {
                            "PayloadChunk": {
                                "Payload": b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[{"index":0,"delta":{"content":"partial"},"finish_reason":null}]}\n\n'
                            }
                        },
                        {
                            "InvokeComplete": {
                                "ErrorCode": "Runtime.ExitError",
                                "ErrorDetails": "arn:aws:sts::977033859625:assumed-role/secret-leak",
                            }
                        },
                    ]
                }

        with LambdaOpenAiProxy(
            ErrorStreamLambdaClient(),
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
            session_id="run-neg",
            max_body_bytes=256,
        ) as proxy:
            # 405 on GET
            status, _, _ = _post_raw(proxy.port, "/v1/chat/completions", b"", method="GET")
            self.assertEqual(status, 405)

            # 404 on wrong path
            status, _, _ = _post_raw(proxy.port, "/v1/models", b"{}")
            self.assertEqual(status, 404)

            # 413 on body > max_body_bytes
            oversized = b'{"messages":[{"role":"user","content":"' + (b"x" * 300) + b'"}]}'
            status, _, _ = _post_raw(proxy.port, "/v1/chat/completions", oversized)
            self.assertEqual(status, 413)

            # 400 on malformed JSON
            status, _, _ = _post_raw(proxy.port, "/v1/chat/completions", b"{not-json")
            self.assertEqual(status, 400)

            # 400 on missing messages
            status, _, _ = _post_raw(proxy.port, "/v1/chat/completions", b'{"messages":[]}')
            self.assertEqual(status, 400)

            # Mid-stream InvokeComplete error emits sanitized SSE error without leaking ARN/details.
            req = json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8")
            status, _, body = _post_raw(proxy.port, "/v1/chat/completions", req)
            self.assertEqual(status, 200)
            self.assertIn(b'"Runtime.ExitError"', body)
            self.assertNotIn(b"assumed-role", body)
            self.assertNotIn(b"secret-leak", body)


if __name__ == "__main__":
    unittest.main()
