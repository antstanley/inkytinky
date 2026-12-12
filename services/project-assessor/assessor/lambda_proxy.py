"""In-process 127.0.0.1 OpenAI SSE-to-AWS-Lambda streaming IAM proxy for nanus v0.1.0.

Bridges `nanus` `POST http://127.0.0.1:<ephemeral>/v1/chat/completions` turns into IAM-signed
`lambda:InvokeWithResponseStream` calls against `inky-lambda-gpu-prod:$LATEST.PUBLISHED`,
flushing live OpenAI SSE `PayloadChunk` frames directly to `nanus` with `: keepalive` heartbeats
during cold GPU wakes, bounded `429` contention retry backoff, Turn-1 cartridge chunk pinning,
and a synthetic-SSE inline `lambda:InvokeFunction` fallback (`NANUS_INFERENCE_STREAMING=false`).
"""

from __future__ import annotations

import http.server
import json
import logging
import math
import queue
import random
import threading
import time
from typing import Any

logger = logging.getLogger(__name__)
logger.setLevel(logging.INFO)

INFERENCE_PROXY_MAX_BODY_BYTES = 5_767_168  # 5.5 MiB (< AWS Lambda 6 MiB invoke request limit)
INFERENCE_PROXY_READ_TIMEOUT_SECONDS = 840
INFERENCE_PROXY_SOCKET_TIMEOUT_SECONDS = 30.0
INFERENCE_PROXY_KEEPALIVE_SECONDS = 15.0
INFERENCE_PROXY_RETRY_MAX_SECONDS = 300.0
INFERENCE_MAX_TOKENS_CEILING = 16_384
INFERENCE_ROUTING_QUERY_MAX_CHARS = 8_192
INFERENCE_PINNED_CHUNKS_MAX = 4
INFERENCE_TELEMETRY_CHUNKS_MAX = 8
INFERENCE_TOOLS_MAX = 64
_MAX_SSE_INSPECT_LINE_BYTES = 262_144
_MAX_CHUNKED_BODY_CHUNKS = 65_536
_MAX_CHUNKED_TRAILER_LINES = 64
_CHUNK_QUEUE_MAXSIZE = 256
_U32_MAX = 4_294_967_295
_U64_MAX = 18_446_744_073_709_551_615

_ALLOWED_CARTRIDGE_MODES = frozenset({"pool", "monolithic", "none"})
_ALLOWED_REASONING_EFFORTS = frozenset({"none", "minimal", "low", "medium", "high", "xhigh"})
_ALLOWED_REQUEST_FIELDS = frozenset(
    {
        "model",
        "messages",
        "tools",
        "max_tokens",
        "temperature",
        "top_p",
        "reasoning_effort",
        "include_thinking",
        "stream_options",
        "use_prefix",
    }
)


class _ProxyCancelledError(Exception):
    """Internal signal raised when the client disconnects or the proxy shuts down."""


def _is_too_many_requests(exc: Exception) -> bool:
    response = getattr(exc, "response", None)
    if isinstance(response, dict):
        code = str(response.get("Error", {}).get("Code", ""))
        if code in {"TooManyRequestsException", "ServiceException", "ThrottlingException"}:
            return True
        status = response.get("ResponseMetadata", {}).get("HTTPStatusCode")
        if status == 429:
            return True
    name = type(exc).__name__
    return name in {"TooManyRequestsException", "ServiceException", "ThrottlingException"}


def _sanitize_error_code(raw: Any) -> str:
    if not isinstance(raw, str) or not raw.strip():
        return "inference_error"
    cleaned = "".join(ch for ch in raw.strip() if ch.isascii() and (ch.isalnum() or ch in "._-"))
    return cleaned[:64] or "inference_error"


def project_openai_request(
    raw_body: Any,
    *,
    session_id: str,
    turn: int,
    streaming: bool,
    routing_query: str | None = None,
    pinned_chunks: list[str] | None = None,
) -> dict[str, Any]:
    """Whitelists and projects a `nanus` OpenAI chat request into `InferenceInvocationRequest`.

    Explicitly drops unsupported OpenAI extras (such as `tool_choice`, `parallel_tool_calls`,
    `max_completion_tokens`, or OpenAI's object-typed `response_format`) to satisfy
    `InferenceInvocationRequest`'s `additionalProperties: false` contract.
    """
    if not isinstance(session_id, str) or not session_id.strip():
        raise ValueError("session_id must be a non-empty string")
    if not isinstance(raw_body, dict):
        raise ValueError("Request body must be a JSON object")
    messages = raw_body.get("messages")
    if not isinstance(messages, list) or len(messages) == 0:
        raise ValueError("Request body requires a non-empty 'messages' array")
    if not all(isinstance(msg, dict) for msg in messages):
        raise ValueError("Every item in 'messages' must be a JSON object")

    projected: dict[str, Any] = {
        "stream": bool(streaming),
        "inky_response_format": "openai_chat",
        "session_id": session_id.strip(),
        "turn": max(1, min(int(turn), 512)),
        "messages": messages,
    }
    for key in _ALLOWED_REQUEST_FIELDS:
        if key == "messages" or key not in raw_body:
            continue
        val = raw_body[key]
        if val is None:
            continue
        if key == "model":
            if not isinstance(val, str) or not val.strip():
                raise ValueError("model must be a non-empty string")
            projected[key] = val.strip()
        elif key == "tools":
            if not isinstance(val, list) or len(val) > INFERENCE_TOOLS_MAX:
                raise ValueError(f"tools must be an array of at most {INFERENCE_TOOLS_MAX} objects")
            if not all(isinstance(tool, dict) for tool in val):
                raise ValueError("Every item in 'tools' must be a JSON object")
            projected[key] = val
        elif key == "max_tokens":
            if isinstance(val, bool) or not isinstance(val, int) or val < 1:
                raise ValueError("max_tokens must be a positive integer")
            projected[key] = min(val, INFERENCE_MAX_TOKENS_CEILING)
        elif key == "temperature":
            if isinstance(val, bool) or not isinstance(val, (int, float)):
                raise ValueError("temperature must be a number in 0..=2")
            temp_f = float(val)
            if not math.isfinite(temp_f) or temp_f < 0.0 or temp_f > 2.0:
                raise ValueError("temperature must be a finite number in 0..=2")
            projected[key] = temp_f
        elif key == "top_p":
            if isinstance(val, bool) or not isinstance(val, (int, float)):
                raise ValueError("top_p must be a number in (0, 1]")
            top_p_f = float(val)
            if not math.isfinite(top_p_f) or top_p_f <= 0.0 or top_p_f > 1.0:
                raise ValueError("top_p must be a finite number in (0, 1]")
            projected[key] = top_p_f
        elif key == "reasoning_effort":
            if not isinstance(val, str) or val not in _ALLOWED_REASONING_EFFORTS:
                raise ValueError(
                    f"reasoning_effort must be one of {sorted(_ALLOWED_REASONING_EFFORTS)}"
                )
            projected[key] = val
        elif key in {"include_thinking", "use_prefix"}:
            if not isinstance(val, bool):
                raise ValueError(f"{key} must be a boolean")
            projected[key] = val
        elif key == "stream_options":
            if isinstance(val, dict) and isinstance(val.get("include_usage"), bool):
                projected[key] = {"include_usage": val["include_usage"]}

    if pinned_chunks:
        cleaned_pinned = [c.strip() for c in pinned_chunks if isinstance(c, str) and c.strip()]
        if cleaned_pinned:
            projected["pinned_chunks"] = cleaned_pinned[:INFERENCE_PINNED_CHUNKS_MAX]
    elif routing_query and routing_query.strip():
        projected["routing_query"] = routing_query.strip()[:INFERENCE_ROUTING_QUERY_MAX_CHARS]

    return projected


def synthesize_sse_from_completion(resp_obj: dict[str, Any]) -> list[bytes]:
    """Re-encodes a buffered `chat.completion` JSON payload into OpenAI SSE chunks + `[DONE]`."""
    chunk_id = str(resp_obj.get("id") or "chatcmpl-buffered")
    model = str(resp_obj.get("model") or "inkling-2-mini")
    choices = resp_obj.get("choices")
    frames: list[bytes] = []

    def _emit(payload: dict[str, Any]) -> None:
        encoded = f"data: {json.dumps(payload, separators=(',', ':'))}\n\n".encode("utf-8")
        frames.append(encoded)

    finish_reason = "stop"
    if isinstance(choices, list) and choices and isinstance(choices[0], dict):
        choice = choices[0]
        finish_reason = str(choice.get("finish_reason") or "stop")
        msg = choice.get("message") if isinstance(choice.get("message"), dict) else {}

        emitted_role = False

        def _delta_with_role(fields: dict[str, Any]) -> dict[str, Any]:
            nonlocal emitted_role
            if not emitted_role:
                emitted_role = True
                return {"role": "assistant", **fields}
            return fields

        reasoning = msg.get("reasoning_content")
        if isinstance(reasoning, str) and reasoning:
            _emit(
                {
                    "id": chunk_id,
                    "object": "chat.completion.chunk",
                    "model": model,
                    "choices": [
                        {"index": 0, "delta": _delta_with_role({"reasoning_content": reasoning}), "finish_reason": None}
                    ],
                }
            )

        content = msg.get("content")
        if isinstance(content, str) and content:
            _emit(
                {
                    "id": chunk_id,
                    "object": "chat.completion.chunk",
                    "model": model,
                    "choices": [
                        {"index": 0, "delta": _delta_with_role({"content": content}), "finish_reason": None}
                    ],
                }
            )

        tool_calls = msg.get("tool_calls")
        if isinstance(tool_calls, list) and tool_calls:
            normalized_calls: list[dict[str, Any]] = []
            for idx, call in enumerate(tool_calls[:256]):
                if not isinstance(call, dict):
                    continue
                item = dict(call)
                item.setdefault("index", idx)
                normalized_calls.append(item)
            if normalized_calls:
                _emit(
                    {
                        "id": chunk_id,
                        "object": "chat.completion.chunk",
                        "model": model,
                        "choices": [
                            {"index": 0, "delta": _delta_with_role({"tool_calls": normalized_calls}), "finish_reason": None}
                        ],
                    }
                )

    _emit(
        {
            "id": chunk_id,
            "object": "chat.completion.chunk",
            "model": model,
            "choices": [{"index": 0, "delta": {}, "finish_reason": finish_reason}],
        }
    )

    usage = resp_obj.get("usage")
    pool = resp_obj.get("pool")
    if isinstance(usage, dict) or isinstance(pool, dict):
        tail: dict[str, Any] = {
            "id": chunk_id,
            "object": "chat.completion.chunk",
            "model": model,
            "choices": [],
        }
        if isinstance(usage, dict):
            tail["usage"] = usage
        if isinstance(pool, dict):
            tail["pool"] = pool
        _emit(tail)

    frames.append(b"data: [DONE]\n\n")
    return frames


class InferenceTelemetryCollector:
    """Thread-safe accumulator of per-turn GPU cartridge telemetry and Turn-1 pinned chunks."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._turn_counter = 0
        self._cartridge_mode: str | None = None
        self._routed_chunks: list[str] = []
        self._pinned_chunks: list[str] | None = None
        self._ttft_samples: list[float] = []
        self._decode_samples: list[float] = []
        self._peak_vram_mib: float | None = None
        self._telemetry_turns = 0

    def peek_turn_state(self) -> tuple[int, list[str] | None, bool]:
        """Returns `(upcoming_turn, pinned_chunks, has_telemetry)` without advancing turn counter."""
        with self._lock:
            pinned = list(self._pinned_chunks) if self._pinned_chunks else None
            return self._turn_counter + 1, pinned, self._telemetry_turns > 0

    def next_turn(self) -> tuple[int, list[str] | None]:
        with self._lock:
            self._turn_counter += 1
            pinned = list(self._pinned_chunks) if self._pinned_chunks else None
            return self._turn_counter, pinned

    @property
    def pinned_chunks(self) -> list[str] | None:
        with self._lock:
            return list(self._pinned_chunks) if self._pinned_chunks else None

    def record_pool_telemetry(self, pool: Any) -> None:
        if not isinstance(pool, dict):
            return
        with self._lock:
            self._telemetry_turns += 1
            mode = pool.get("cartridge_mode")
            if isinstance(mode, str) and mode in _ALLOWED_CARTRIDGE_MODES:
                self._cartridge_mode = mode

            chunks = pool.get("chunks")
            if isinstance(chunks, list):
                valid_chunks = [c.strip() for c in chunks if isinstance(c, str) and c.strip()]
                if self._pinned_chunks is None and valid_chunks:
                    self._pinned_chunks = valid_chunks[:INFERENCE_PINNED_CHUNKS_MAX]
                for chunk in valid_chunks:
                    if chunk not in self._routed_chunks and len(self._routed_chunks) < INFERENCE_TELEMETRY_CHUNKS_MAX:
                        self._routed_chunks.append(chunk)

            ttft = pool.get("ttft_ms")
            if isinstance(ttft, (int, float)) and not isinstance(ttft, bool):
                ttft_f = float(ttft)
                if math.isfinite(ttft_f) and ttft_f >= 0.0:
                    self._ttft_samples.append(ttft_f)

            decode = pool.get("decode_tok_s")
            if isinstance(decode, (int, float)) and not isinstance(decode, bool):
                decode_f = float(decode)
                if math.isfinite(decode_f) and decode_f >= 0.0:
                    self._decode_samples.append(decode_f)

            vram = pool.get("active_vram_mib")
            if isinstance(vram, (int, float)) and not isinstance(vram, bool):
                vram_f = float(vram)
                if math.isfinite(vram_f) and vram_f >= 0.0:
                    if self._peak_vram_mib is None or vram_f > self._peak_vram_mib:
                        self._peak_vram_mib = vram_f

    def to_summary_dict(self) -> dict[str, Any] | None:
        """Builds an integer-unit `AssessmentInferenceTelemetry` dict matching portal-types + Valibot."""
        with self._lock:
            if self._telemetry_turns == 0 or self._cartridge_mode is None:
                return None
            summary: dict[str, Any] = {
                "cartridge_mode": self._cartridge_mode,
                "routed_chunks": list(self._routed_chunks[:INFERENCE_TELEMETRY_CHUNKS_MAX]),
                "total_turns": min(self._telemetry_turns, _U32_MAX),
            }
            if self._ttft_samples:
                mean_ttft = sum(self._ttft_samples) / len(self._ttft_samples)
                summary["avg_ttft_ms"] = min(max(0, int(round(mean_ttft))), _U64_MAX)
            if self._decode_samples:
                mean_tok_s = sum(self._decode_samples) / len(self._decode_samples)
                summary["avg_decode_tok_s_x100"] = min(max(0, int(round(mean_tok_s * 100.0))), _U32_MAX)
            if self._peak_vram_mib is not None:
                summary["peak_active_vram_mib"] = min(max(0, int(round(self._peak_vram_mib))), _U32_MAX)
            return summary


class _PassiveSseInspector:
    """Line-buffered SSE observer that extracts `pool` telemetry without altering forwarded bytes."""

    def __init__(self, collector: InferenceTelemetryCollector, turn: int | None = None) -> None:
        self._collector = collector
        self._turn = turn
        self._buf = bytearray()
        self._discard_until_nl = False
        self._finish_reason: str | None = None
        self._prompt_tokens: int | None = None
        self._completion_tokens: int | None = None
        self._ttft_ms: float | None = None
        self._decode_tok_s: float | None = None
        self._tool_names: list[str] = []

    def feed(self, chunk: bytes) -> None:
        if not chunk:
            return
        pos = 0
        chunk_len = len(chunk)
        while pos < chunk_len:
            if self._discard_until_nl:
                nl = chunk.find(b"\n", pos)
                if nl < 0:
                    return
                pos = nl + 1
                self._discard_until_nl = False
                continue
            nl = chunk.find(b"\n", pos)
            if nl < 0:
                remaining = chunk_len - pos
                if len(self._buf) + remaining > _MAX_SSE_INSPECT_LINE_BYTES:
                    self._buf.clear()
                    self._discard_until_nl = True
                else:
                    self._buf.extend(chunk[pos:])
                return
            segment = chunk[pos:nl]
            if len(self._buf) + len(segment) <= _MAX_SSE_INSPECT_LINE_BYTES:
                self._buf.extend(segment)
                raw_line = bytes(self._buf).rstrip(b"\r")
                self._buf.clear()
                self._inspect_line(raw_line)
            else:
                self._buf.clear()
            pos = nl + 1

    def flush(self) -> None:
        if self._buf and not self._discard_until_nl:
            self._inspect_line(bytes(self._buf).rstrip(b"\r"))
        self._buf.clear()
        self._discard_until_nl = False
        if self._turn is not None:
            logger.info(
                "GPU turn=%d finish=%s prompt_toks=%s comp_toks=%s ttft_ms=%s dec_tok_s=%s tools=%s",
                self._turn,
                self._finish_reason,
                self._prompt_tokens,
                self._completion_tokens,
                None if self._ttft_ms is None else round(self._ttft_ms, 1),
                None if self._decode_tok_s is None else round(self._decode_tok_s, 1),
                self._tool_names[:8],
            )

    def _inspect_line(self, raw_line: bytes) -> None:
        if not raw_line.startswith(b"data:"):
            return
        payload = raw_line[5:].strip()
        if not payload or payload == b"[DONE]":
            return
        try:
            parsed = json.loads(payload.decode("utf-8"))
        except Exception:
            return
        if not isinstance(parsed, dict):
            return
        choices = parsed.get("choices")
        if isinstance(choices, list) and choices and isinstance(choices[0], dict):
            ch0 = choices[0]
            fr = ch0.get("finish_reason")
            if isinstance(fr, str) and fr:
                self._finish_reason = fr
            delta = ch0.get("delta")
            if isinstance(delta, dict):
                tcs = delta.get("tool_calls")
                if isinstance(tcs, list):
                    for tc in tcs:
                        fn = tc.get("function") if isinstance(tc, dict) else None
                        name = fn.get("name") if isinstance(fn, dict) else None
                        if isinstance(name, str) and name and len(self._tool_names) < 16:
                            self._tool_names.append(name[:64])
        usage = parsed.get("usage")
        if isinstance(usage, dict):
            pt = usage.get("prompt_tokens")
            ct = usage.get("completion_tokens")
            if isinstance(pt, int) and not isinstance(pt, bool):
                self._prompt_tokens = pt
            if isinstance(ct, int) and not isinstance(ct, bool):
                self._completion_tokens = ct
        pool = parsed.get("pool")
        if isinstance(pool, dict):
            ttft = pool.get("ttft_ms")
            dec = pool.get("decode_tok_s")
            if isinstance(ttft, (int, float)) and not isinstance(ttft, bool) and math.isfinite(float(ttft)):
                self._ttft_ms = float(ttft)
            if isinstance(dec, (int, float)) and not isinstance(dec, bool) and math.isfinite(float(dec)):
                self._decode_tok_s = float(dec)
            self._collector.record_pool_telemetry(pool)


class _LambdaProxyServer(http.server.ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(
        self,
        lambda_client: Any,
        function_arn: str,
        session_id: str,
        routing_query: str | None,
        streaming: bool,
        keepalive_seconds: float,
        retry_max_seconds: float,
        max_body_bytes: int,
    ) -> None:
        self.lambda_client = lambda_client
        self.function_arn = function_arn
        self.session_id = session_id
        self.routing_query = routing_query
        self.streaming = streaming
        self.keepalive_seconds = keepalive_seconds
        self.retry_max_seconds = retry_max_seconds
        self.max_body_bytes = max_body_bytes
        self.collector = InferenceTelemetryCollector()
        self.cancel_event = threading.Event()
        super().__init__(("127.0.0.1", 0), _LambdaProxyHandler)
        bound_host, _ = self.server_address
        assert bound_host == "127.0.0.1", f"Loopback proxy refused non-loopback bind: {bound_host}"


def _format_sse_error_frame(message: str, safe_code: str, *, needs_leading_boundary: bool) -> bytes:
    prefix = "\n\n" if needs_leading_boundary else ""
    return (
        f"{prefix}data: "
        + json.dumps(
            {
                "error": {
                    "message": message,
                    "type": "server_error",
                    "code": safe_code,
                }
            },
            separators=(",", ":"),
        )
        + "\n\n"
    ).encode("utf-8")


class _LambdaProxyHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = INFERENCE_PROXY_SOCKET_TIMEOUT_SECONDS
    server: _LambdaProxyServer  # type: ignore[assignment]

    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        logger.debug("lambda_proxy: " + format, *args)

    def _send_json_error(self, status: int, message: str, code: str, *, send_body: bool = True) -> None:
        body = json.dumps(
            {"error": {"message": message, "type": "invalid_request_error", "code": code}},
            separators=(",", ":"),
        ).encode("utf-8")
        self.close_connection = True
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        if send_body:
            self.wfile.write(body)
        self.wfile.flush()

    def _write_http_chunk(self, payload: bytes) -> None:
        if not payload:
            return
        header = f"{len(payload):x}\r\n".encode("ascii")
        self.wfile.write(header)
        self.wfile.write(payload)
        self.wfile.write(b"\r\n")
        self.wfile.flush()

    def _finish_http_chunks(self) -> None:
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def _read_bounded_body(self) -> bytes | None:
        max_bytes = self.server.max_body_bytes
        transfer_encoding = self.headers.get("Transfer-Encoding", "").lower()
        if "chunked" in transfer_encoding:
            chunks = bytearray()
            chunk_count = 0
            while True:
                chunk_count += 1
                if chunk_count > _MAX_CHUNKED_BODY_CHUNKS:
                    raise ValueError("Chunked HTTP request exceeded maximum chunk count")
                size_line = self.rfile.readline(65)
                if not size_line or not size_line.endswith(b"\n") or len(size_line) > 64:
                    raise ValueError("Malformed or truncated HTTP chunk size header")
                size_str = size_line.split(b";", 1)[0].strip()
                if not size_str or not all(ch in b"0123456789abcdefABCDEF" for ch in size_str):
                    raise ValueError("Invalid hexadecimal HTTP chunk size")
                chunk_len = int(size_str, 16)
                if chunk_len < 0:
                    raise ValueError("Invalid negative HTTP chunk size")
                if chunk_len == 0:
                    # Drain optional bounded trailer headers until blank CRLF line.
                    for _ in range(_MAX_CHUNKED_TRAILER_LINES):
                        trailer = self.rfile.readline(4096)
                        if not trailer or trailer in (b"\r\n", b"\n"):
                            break
                    break
                if len(chunks) + chunk_len > max_bytes:
                    self._send_json_error(413, "Request payload exceeds 5.5 MiB proxy limit", "payload_too_large")
                    return None
                data = self.rfile.read(chunk_len)
                if len(data) != chunk_len:
                    raise ValueError("Truncated chunked HTTP request body")
                chunks.extend(data)
                crlf = self.rfile.read(2)
                if crlf != b"\r\n":
                    raise ValueError("Invalid HTTP chunk CRLF terminator")
            return bytes(chunks)

        raw_len = self.headers.get("Content-Length")
        if raw_len is None:
            self._send_json_error(411, "Content-Length header required", "length_required")
            return None
        try:
            content_length = int(raw_len.strip())
        except ValueError:
            self._send_json_error(400, "Invalid Content-Length header", "invalid_length")
            return None
        if content_length < 0:
            self._send_json_error(400, "Invalid Content-Length header", "invalid_length")
            return None
        if content_length > max_bytes:
            self._send_json_error(413, "Request payload exceeds 5.5 MiB proxy limit", "payload_too_large")
            return None
        body = self.rfile.read(content_length)
        if len(body) != content_length:
            raise ValueError("Truncated HTTP request body")
        return body

    def _invoke_with_retry(
        self,
        payload_bytes: bytes,
        streaming: bool,
        cancel_event: threading.Event,
    ) -> Any:
        deadline = time.monotonic() + self.server.retry_max_seconds
        backoff = 1.0
        attempt = 0
        while True:
            if cancel_event.is_set() or self.server.cancel_event.is_set():
                raise _ProxyCancelledError()
            attempt += 1
            try:
                if streaming:
                    return self.server.lambda_client.invoke_with_response_stream(
                        FunctionName=self.server.function_arn,
                        InvocationType="RequestResponse",
                        Payload=payload_bytes,
                    )
                return self.server.lambda_client.invoke(
                    FunctionName=self.server.function_arn,
                    InvocationType="RequestResponse",
                    Payload=payload_bytes,
                )
            except Exception as exc:
                now = time.monotonic()
                if not _is_too_many_requests(exc) or now >= deadline:
                    raise
                sleep_for = min(backoff + random.uniform(0.0, 0.5), max(0.05, deadline - now))
                logger.warning(
                    "GPU inference throttled (attempt=%d), backing off %.2fs",
                    attempt,
                    sleep_for,
                )
                if cancel_event.wait(sleep_for) or self.server.cancel_event.is_set():
                    raise _ProxyCancelledError() from None
                backoff = min(backoff * 2.0, 15.0)

    def do_GET(self) -> None:  # noqa: N802
        self._send_json_error(405, "Method not allowed; use POST /v1/chat/completions", "method_not_allowed")

    def do_HEAD(self) -> None:  # noqa: N802
        self._send_json_error(
            405,
            "Method not allowed; use POST /v1/chat/completions",
            "method_not_allowed",
            send_body=False,
        )

    do_PUT = do_GET
    do_DELETE = do_GET
    do_PATCH = do_GET
    do_OPTIONS = do_GET

    def do_POST(self) -> None:  # noqa: N802
        path = self.path.split("?", 1)[0]
        if path != "/v1/chat/completions":
            self._send_json_error(404, "Endpoint not found", "not_found")
            return

        try:
            body_bytes = self._read_bounded_body()
        except ValueError as exc:
            self._send_json_error(400, str(exc), "invalid_body")
            return
        if body_bytes is None:
            return

        try:
            raw_json = json.loads(body_bytes.decode("utf-8"))
        except Exception:
            self._send_json_error(400, "Malformed JSON request body", "invalid_json")
            return

        # Validate and project before advancing the turn counter so 400/413 rejections never burn Turn 1.
        upcoming_turn, pinned_chunks, has_telemetry = self.server.collector.peek_turn_state()
        use_routing_query = self.server.routing_query if (pinned_chunks is None and not has_telemetry) else None
        try:
            projected = project_openai_request(
                raw_json,
                session_id=self.server.session_id,
                turn=upcoming_turn,
                streaming=self.server.streaming,
                routing_query=use_routing_query,
                pinned_chunks=pinned_chunks,
            )
        except ValueError as exc:
            self._send_json_error(400, str(exc), "invalid_request")
            return

        payload_bytes = json.dumps(projected, separators=(",", ":")).encode("utf-8")
        if len(payload_bytes) > self.server.max_body_bytes:
            self._send_json_error(413, "Projected invocation payload exceeds 5.5 MiB limit", "payload_too_large")
            return

        turn, committed_pinned = self.server.collector.next_turn()
        if turn != upcoming_turn or committed_pinned != pinned_chunks:
            projected = project_openai_request(
                raw_json,
                session_id=self.server.session_id,
                turn=turn,
                streaming=self.server.streaming,
                routing_query=self.server.routing_query if (committed_pinned is None and not has_telemetry) else None,
                pinned_chunks=committed_pinned,
            )
            payload_bytes = json.dumps(projected, separators=(",", ":")).encode("utf-8")
            if len(payload_bytes) > self.server.max_body_bytes:
                self._send_json_error(413, "Projected invocation payload exceeds 5.5 MiB limit", "payload_too_large")
                return

        # Flush HTTP/1.1 chunked SSE headers immediately so nanus never hits a TTFB timeout
        # while the GPU environment performs a ~74s scale-from-zero wake or 429 retry backoff.
        self.close_connection = True
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.flush()

        chunk_queue: queue.Queue[bytes | None] = queue.Queue(maxsize=_CHUNK_QUEUE_MAXSIZE)
        req_cancel = threading.Event()
        inspector = _PassiveSseInspector(self.server.collector, turn=turn)

        def _enqueue(item: bytes | None) -> bool:
            while not (req_cancel.is_set() or self.server.cancel_event.is_set()):
                try:
                    chunk_queue.put(item, timeout=0.2)
                    return True
                except queue.Full:
                    continue
            return False

        def _worker() -> None:
            sent_any_bytes = False
            ended_with_boundary = True
            try:
                resp = self._invoke_with_retry(payload_bytes, self.server.streaming, req_cancel)
                if self.server.streaming:
                    event_stream = resp.get("EventStream")
                    if event_stream is None:
                        raise RuntimeError("Lambda InvokeWithResponseStream returned no EventStream")
                    try:
                        for event in event_stream:
                            if req_cancel.is_set() or self.server.cancel_event.is_set():
                                break
                            if not isinstance(event, dict):
                                continue
                            if "PayloadChunk" in event:
                                raw_chunk = event["PayloadChunk"].get("Payload", b"")
                                if isinstance(raw_chunk, (bytes, bytearray)) and raw_chunk:
                                    data = bytes(raw_chunk)
                                    inspector.feed(data)
                                    sent_any_bytes = True
                                    ended_with_boundary = data.endswith(b"\n\n") or data.endswith(b"\r\n\r\n")
                                    if not _enqueue(data):
                                        break
                            elif "InvokeComplete" in event:
                                complete = event["InvokeComplete"]
                                err_code = complete.get("ErrorCode") if isinstance(complete, dict) else None
                                if err_code:
                                    safe_code = _sanitize_error_code(err_code)
                                    logger.error("GPU inference stream InvokeComplete error_code=%s", safe_code)
                                    err_frame = _format_sse_error_frame(
                                        "Upstream GPU inference invocation failed",
                                        safe_code,
                                        needs_leading_boundary=sent_any_bytes and not ended_with_boundary,
                                    )
                                    _enqueue(err_frame)
                                    sent_any_bytes = True
                                    ended_with_boundary = True
                    finally:
                        close_fn = getattr(event_stream, "close", None)
                        if callable(close_fn):
                            try:
                                close_fn()
                            except Exception:
                                pass
                    inspector.flush()
                else:
                    func_err = resp.get("FunctionError")
                    payload_stream = resp.get("Payload")
                    try:
                        raw_payload = payload_stream.read() if hasattr(payload_stream, "read") else b""
                    finally:
                        close_fn = getattr(payload_stream, "close", None)
                        if callable(close_fn):
                            try:
                                close_fn()
                            except Exception:
                                pass
                    if func_err:
                        safe_code = _sanitize_error_code(func_err)
                        logger.error("GPU buffered inference FunctionError=%s", safe_code)
                        _enqueue(
                            _format_sse_error_frame(
                                "Upstream GPU inference invocation failed",
                                safe_code,
                                needs_leading_boundary=False,
                            )
                        )
                    else:
                        parsed_resp = json.loads(raw_payload.decode("utf-8"))
                        if not isinstance(parsed_resp, dict):
                            raise ValueError("Buffered inference response must be a JSON object")
                        if isinstance(parsed_resp.get("pool"), dict):
                            self.server.collector.record_pool_telemetry(parsed_resp["pool"])
                        for frame in synthesize_sse_from_completion(parsed_resp):
                            if not _enqueue(frame):
                                break
            except _ProxyCancelledError:
                logger.debug("GPU inference worker cancelled for turn=%d", turn)
            except Exception as exc:
                safe_code = _sanitize_error_code(type(exc).__name__)
                logger.exception("GPU inference proxy worker failed: %s", safe_code)
                _enqueue(
                    _format_sse_error_frame(
                        "Upstream GPU inference request failed",
                        safe_code,
                        needs_leading_boundary=sent_any_bytes and not ended_with_boundary,
                    )
                )
            finally:
                # Must not be dropped when the queue is full: the consumer waits on it to end the response.
                _enqueue(None)

        worker_thread = threading.Thread(target=_worker, daemon=True)
        worker_thread.start()

        received_first_chunk = False
        try:
            while not self.server.cancel_event.is_set():
                timeout = self.server.keepalive_seconds if not received_first_chunk else 5.0
                try:
                    item = chunk_queue.get(timeout=timeout)
                except queue.Empty:
                    if not received_first_chunk:
                        self._write_http_chunk(b": keepalive\n\n")
                    continue
                if item is None:
                    break
                received_first_chunk = True
                self._write_http_chunk(item)
            if not self.server.cancel_event.is_set():
                self._finish_http_chunks()
        except (BrokenPipeError, ConnectionResetError, OSError):
            logger.warning("Client closed loopback SSE connection early for turn=%d", turn)
        finally:
            req_cancel.set()
            worker_thread.join(timeout=5.0)


class LambdaOpenAiProxy:
    """Context manager running an ephemeral 127.0.0.1 OpenAI SSE proxy for one `nanus` run."""

    def __init__(
        self,
        lambda_client: Any,
        function_arn: str,
        *,
        session_id: str,
        routing_query: str | None = None,
        streaming: bool = True,
        keepalive_seconds: float = INFERENCE_PROXY_KEEPALIVE_SECONDS,
        retry_max_seconds: float = INFERENCE_PROXY_RETRY_MAX_SECONDS,
        max_body_bytes: int = INFERENCE_PROXY_MAX_BODY_BYTES,
    ) -> None:
        if not function_arn.strip():
            raise ValueError("function_arn must be non-empty")
        if not session_id.strip():
            raise ValueError("session_id must be non-empty")
        if not math.isfinite(keepalive_seconds) or keepalive_seconds <= 0.0:
            raise ValueError("keepalive_seconds must be positive")
        if not math.isfinite(retry_max_seconds) or retry_max_seconds < 0.0:
            raise ValueError("retry_max_seconds must be >= 0")
        if max_body_bytes < 1 or max_body_bytes > INFERENCE_PROXY_MAX_BODY_BYTES:
            raise ValueError(f"max_body_bytes must be within 1..={INFERENCE_PROXY_MAX_BODY_BYTES}")
        self._server = _LambdaProxyServer(
            lambda_client=lambda_client,
            function_arn=function_arn.strip(),
            session_id=session_id.strip(),
            routing_query=routing_query,
            streaming=streaming,
            keepalive_seconds=keepalive_seconds,
            retry_max_seconds=retry_max_seconds,
            max_body_bytes=max_body_bytes,
        )
        self._thread: threading.Thread | None = None

    @property
    def port(self) -> int:
        return int(self._server.server_address[1])

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}/v1"

    @property
    def pinned_chunks(self) -> list[str] | None:
        return self._server.collector.pinned_chunks

    def telemetry_summary(self) -> dict[str, Any] | None:
        return self._server.collector.to_summary_dict()

    def start(self) -> LambdaOpenAiProxy:
        if self._thread is not None:
            return self
        self._thread = threading.Thread(
            target=self._server.serve_forever,
            kwargs={"poll_interval": 0.1},
            daemon=True,
        )
        self._thread.start()
        return self

    def close(self) -> None:
        self._server.cancel_event.set()
        if self._thread is not None:
            self._server.shutdown()
            self._thread.join(timeout=5.0)
            self._thread = None
        self._server.server_close()

    def __enter__(self) -> LambdaOpenAiProxy:
        return self.start()

    def __exit__(self, _exc_type: Any, _exc: Any, _tb: Any) -> None:
        self.close()
