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
from unittest import mock

SERVICE_ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(SERVICE_ROOT))

from assessor import lambda_proxy  # noqa: E402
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

    def test_stalled_client_with_full_queue_still_receives_end_of_stream(self) -> None:
        class TwoChunkLambdaClient:
            def invoke_with_response_stream(self, **_kwargs: Any) -> dict[str, Any]:
                return {
                    "EventStream": [
                        {"PayloadChunk": {"Payload": b"data: one\n\n"}},
                        {"PayloadChunk": {"Payload": b"data: [DONE]\n\n"}},
                        {"InvokeComplete": {}},
                    ]
                }

        real_write = lambda_proxy._LambdaProxyHandler._write_http_chunk

        def stalled_write(handler: Any, payload: bytes) -> None:
            if payload == b"data: one\n\n":
                time.sleep(0.9)
            real_write(handler, payload)

        with (
            mock.patch.object(lambda_proxy, "_CHUNK_QUEUE_MAXSIZE", 1),
            mock.patch.object(lambda_proxy._LambdaProxyHandler, "_write_http_chunk", stalled_write),
            LambdaOpenAiProxy(
                TwoChunkLambdaClient(),
                "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
                session_id="run-stalled",
            ) as proxy,
        ):
            req = json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8")
            # Reads to the terminal chunk; without one this raises a socket timeout.
            status, _, body = _post_raw(proxy.port, "/v1/chat/completions", req)
        self.assertEqual(status, 200)
        self.assertEqual(body, b"data: one\n\ndata: [DONE]\n\n")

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

    def test_validation_rejection_preserves_turn_one_and_chunked_request_safety(self) -> None:
        import socket

        invocations: list[dict[str, Any]] = []

        class RecordingLambdaClient:
            def invoke_with_response_stream(self, **kwargs: Any) -> dict[str, Any]:
                payload = json.loads(kwargs["Payload"].decode("utf-8"))
                invocations.append(payload)
                # Split telemetry JSON across multiple small PayloadChunks to test SSE boundary assembly.
                full_sse = (
                    b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini",'
                    b'"choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":"stop"}]}\n\n'
                    b'data: {"id":"c1","object":"chat.completion.chunk","model":"inkling-2-mini","choices":[],'
                    b'"pool":{"cartridge_mode":"pool","chunks":["core_curated","chunk_019"],"vram_hit":"paged",'
                    b'"ttft_ms":180.5,"decode_tok_s":85.0,"active_vram_mib":455.0}}\n\n'
                    b"data: [DONE]\n\n"
                )
                return {
                    "EventStream": [
                        {"PayloadChunk": {"Payload": full_sse[i : i + 17]}}
                        for i in range(0, len(full_sse), 17)
                    ]
                    + [{"InvokeComplete": {}}]
                }

        fn_arn = "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED"
        with LambdaOpenAiProxy(
            RecordingLambdaClient(),
            fn_arn,
            session_id="run-chunked",
            routing_query="routing query must survive prior 400",
            max_body_bytes=512,
        ) as proxy:
            # First send a bad 400 request; it MUST NOT advance turn counter or consume Turn-1 routing_query.
            status_bad, _, _ = _post_raw(proxy.port, "/v1/chat/completions", b'{"messages":[]}')
            self.assertEqual(status_bad, 400)

            # Negative hexadecimal chunk length MUST be rejected with 400 (never passed to rfile.read(-1)).
            with socket.create_connection(("127.0.0.1", proxy.port), timeout=5) as sock:
                sock.sendall(
                    b"POST /v1/chat/completions HTTP/1.1\r\n"
                    b"Host: 127.0.0.1\r\n"
                    b"Transfer-Encoding: chunked\r\n"
                    b"\r\n"
                    b"-1\r\n"
                    b"0\r\n\r\n"
                )
                raw_resp = sock.recv(4096)
            self.assertTrue(raw_resp.startswith(b"HTTP/1.1 400"))

            # Valid chunked HTTP/1.1 request still receives turn=1 and routing_query.
            chunk_body = json.dumps({"messages": [{"role": "user", "content": "chunked hello"}]}).encode("utf-8")
            framed = f"{len(chunk_body):x}\r\n".encode("ascii") + chunk_body + b"\r\n0\r\n\r\n"
            with socket.create_connection(("127.0.0.1", proxy.port), timeout=5) as sock:
                sock.sendall(
                    b"POST /v1/chat/completions HTTP/1.1\r\n"
                    b"Host: 127.0.0.1\r\n"
                    b"Transfer-Encoding: chunked\r\n"
                    b"\r\n" + framed
                )
                chunks_out = bytearray()
                while True:
                    part = sock.recv(4096)
                    if not part:
                        break
                    chunks_out.extend(part)
            self.assertTrue(chunks_out.startswith(b"HTTP/1.1 200"))
            self.assertEqual(len(invocations), 1)
            self.assertEqual(invocations[0]["turn"], 1)
            self.assertEqual(invocations[0]["routing_query"], "routing query must survive prior 400")
            self.assertEqual(proxy.pinned_chunks, ["core_curated", "chunk_019"])

    def test_mid_line_stream_error_adds_sse_boundary_and_rejects_non_finite_telemetry(self) -> None:
        from assessor.lambda_proxy import InferenceTelemetryCollector

        collector = InferenceTelemetryCollector()
        collector.record_pool_telemetry(
            {
                "cartridge_mode": "pool",
                "chunks": ["core_curated"],
                "ttft_ms": float("inf"),
                "decode_tok_s": float("nan"),
                "active_vram_mib": float("inf"),
            }
        )
        summary = collector.to_summary_dict()
        self.assertEqual(
            summary,
            {
                "cartridge_mode": "pool",
                "routed_chunks": ["core_curated"],
                "total_turns": 1,
            },
        )

        # Invalid projection fields and proxy init bounds are rejected cleanly.
        for bad_req in (
            {"messages": [{"role": "user", "content": "hi"}], "temperature": True},
            {"messages": [{"role": "user", "content": "hi"}], "temperature": 2.5},
            {"messages": [{"role": "user", "content": "hi"}], "top_p": 0.0},
            {"messages": [{"role": "user", "content": "hi"}], "reasoning_effort": "ultra"},
            {"messages": [{"role": "user", "content": "hi"}], "tools": ["not-a-dict"]},
            {"messages": [{"role": "user", "content": "hi"}], "model": "   "},
        ):
            with self.assertRaises(ValueError):
                project_openai_request(bad_req, session_id="run-1", turn=1, streaming=True)

        # Unstarted proxy close() must not deadlock.
        proxy_unstarted = LambdaOpenAiProxy(
            object(),
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
            session_id="run-unstarted",
        )
        proxy_unstarted.close()

        # Partial upstream SSE line followed by InvokeComplete error gets separated by \n\n.
        closed = {"stream_closed": False}

        class PartialStream:
            def __iter__(self) -> Any:
                yield {"PayloadChunk": {"Payload": b'data: {"id":"partial"'}}
                yield {"InvokeComplete": {"ErrorCode": "Runtime.Timeout"}}

            def close(self) -> None:
                closed["stream_closed"] = True

        class PartialClient:
            def invoke_with_response_stream(self, **_kwargs: Any) -> dict[str, Any]:
                return {"EventStream": PartialStream()}

        with LambdaOpenAiProxy(
            PartialClient(),
            "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED",
            session_id="run-partial",
        ) as proxy:
            req = json.dumps({"messages": [{"role": "user", "content": "hi"}]}).encode("utf-8")
            status, _, body = _post_raw(proxy.port, "/v1/chat/completions", req)
            self.assertEqual(status, 200)
            self.assertIn(b'\n\ndata: {"error":', body)
            self.assertTrue(closed["stream_closed"])


if __name__ == "__main__":
    unittest.main()
