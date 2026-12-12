//! In-process `127.0.0.1` `OpenAI` SSE-to-AWS-Lambda streaming IAM proxy for `nanus v0.1.0`.
//!
//! Bridges `nanus` `POST http://127.0.0.1:<ephemeral>/v1/chat/completions` turns into IAM-signed
//! `lambda:InvokeWithResponseStream` calls against `inky-lambda-gpu-prod:$LATEST.PUBLISHED`,
//! flushing live `OpenAI` SSE `PayloadChunk` frames directly to `nanus` with `: keepalive`
//! heartbeats during cold GPU wakes, bounded 300s `429` contention retry backoff, Turn-1
//! cartridge chunk pinning, passive per-turn telemetry logging, and a synthetic-SSE buffered
//! `lambda:InvokeFunction` fallback (`NANUS_INFERENCE_STREAMING=false`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use aws_sdk_lambda::Client as LambdaClient;
use aws_sdk_lambda::primitives::Blob;
use aws_sdk_lambda::types::{
    InvocationType, InvokeWithResponseStreamResponseEvent, ResponseStreamingInvocationType,
};
use portal_types::{AssessmentInferenceTelemetry, InferenceCartridgeMode};
use rand::Rng as _;
use serde_json::{Map, Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tracing::{debug, error, info, warn};

/// Maximum accepted HTTP request body (`5.5 MiB`, safely below Lambda's `6 MiB` invoke limit).
pub const INFERENCE_PROXY_MAX_BODY_BYTES: usize = 5_767_168;
/// SDK read timeout for a single streaming GPU inference turn (seconds).
pub const INFERENCE_PROXY_READ_TIMEOUT_SECONDS: u64 = 840;
/// Socket read timeout while reading an HTTP request from `nanus`.
pub const INFERENCE_PROXY_SOCKET_TIMEOUT_SECONDS: u64 = 30;
/// Interval between `: keepalive\n\n` SSE comments before the first GPU chunk arrives.
pub const INFERENCE_PROXY_KEEPALIVE_SECONDS: f64 = 15.0;
/// Maximum total backoff window for cold scale-to-zero / `429` throttling on a single turn.
pub const INFERENCE_PROXY_RETRY_MAX_SECONDS: f64 = 300.0;
/// Upper bound applied to `max_tokens` forwarded to `inky-lambda`.
pub const INFERENCE_MAX_TOKENS_CEILING: u64 = 16_384;
/// Maximum characters forwarded in Turn-1 `routing_query`.
pub const INFERENCE_ROUTING_QUERY_MAX_CHARS: usize = 8_192;
/// Maximum cartridge chunk IDs pinned for Turn 2..N.
pub const INFERENCE_PINNED_CHUNKS_MAX: usize = 4;
/// Maximum unique routed chunk IDs persisted on `AssessmentInferenceTelemetry`.
pub const INFERENCE_TELEMETRY_CHUNKS_MAX: usize = 8;
/// Maximum tool definitions accepted in one `OpenAI` chat request.
pub const INFERENCE_TOOLS_MAX: usize = 64;

const MAX_SSE_INSPECT_LINE_BYTES: usize = 262_144;
const MAX_HTTP_HEADER_LINES: usize = 128;
const MAX_HTTP_HEADER_LINE_BYTES: usize = 8_192;
const MAX_CHUNKED_BODY_CHUNKS: usize = 65_536;
const MAX_CHUNKED_TRAILER_LINES: usize = 64;
const CHUNK_QUEUE_CAPACITY: usize = 256;
const ALLOWED_REASONING_EFFORTS: [&str; 6] = ["none", "minimal", "low", "medium", "high", "xhigh"];

/// Upstream Lambda invocation error classified for throttling retry vs terminal failure.
#[derive(Debug, Error)]
pub enum InvokeError {
    /// Retriable AWS throttling / cold scale-to-zero wake (`TooManyRequestsException` / `429`).
    #[error("GPU inference throttled ({code}): {message}")]
    Throttled {
        /// Sanitized AWS error code.
        code: String,
        /// Diagnostic message.
        message: String,
    },
    /// Non-retriable upstream Lambda invocation error.
    #[error("GPU inference invocation failed ({code}): {message}")]
    Failed {
        /// Sanitized AWS error code.
        code: String,
        /// Diagnostic message.
        message: String,
    },
}

/// One event produced by a streaming GPU Lambda invocation.
#[derive(Debug, Clone)]
pub enum LambdaStreamEvent {
    /// Raw SSE payload bytes emitted by `inky-lambda`.
    PayloadChunk(Vec<u8>),
    /// Terminal stream completion with optional AWS runtime error code.
    InvokeComplete {
        /// Non-`None` when Lambda reported a runtime or function error trailer.
        error_code: Option<String>,
    },
    /// Transport-level stream read error mid-response.
    StreamError {
        /// Sanitized error code.
        code: String,
        /// Diagnostic message.
        message: String,
    },
}

/// Buffered non-streaming Lambda response (`NANUS_INFERENCE_STREAMING=false`).
#[derive(Debug, Clone)]
pub struct LambdaBufferedResponse {
    /// Raw UTF-8 JSON payload returned by `inky-lambda`.
    pub payload: Vec<u8>,
    /// Non-`None` when Lambda returned a `FunctionError` header.
    pub function_error: Option<String>,
}

/// Abstract AWS Lambda invocation port enabling offline loopback proxy tests.
#[async_trait]
pub trait LambdaInvoker: Send + Sync {
    /// Starts a `lambda:InvokeWithResponseStream` call and returns a receiver of stream events.
    async fn invoke_stream(
        &self,
        function_arn: &str,
        payload: Vec<u8>,
    ) -> Result<mpsc::Receiver<LambdaStreamEvent>, InvokeError>;

    /// Executes a buffered `lambda:InvokeFunction` call (`NANUS_INFERENCE_STREAMING=false`).
    async fn invoke_buffered(
        &self,
        function_arn: &str,
        payload: Vec<u8>,
    ) -> Result<LambdaBufferedResponse, InvokeError>;
}

/// Production [`LambdaInvoker`] backed by `aws_sdk_lambda::Client`.
pub struct AwsLambdaInvoker {
    client: LambdaClient,
}

impl AwsLambdaInvoker {
    /// Wraps a configured `aws_sdk_lambda::Client` (with SDK retries disabled and 840s read timeout).
    #[must_use]
    pub const fn new(client: LambdaClient) -> Self {
        Self { client }
    }
}

#[async_trait]
impl LambdaInvoker for AwsLambdaInvoker {
    async fn invoke_stream(
        &self,
        function_arn: &str,
        payload: Vec<u8>,
    ) -> Result<mpsc::Receiver<LambdaStreamEvent>, InvokeError> {
        let output = self
            .client
            .invoke_with_response_stream()
            .function_name(function_arn)
            .invocation_type(ResponseStreamingInvocationType::RequestResponse)
            .payload(Blob::new(payload))
            .send()
            .await
            .map_err(|err| classify_sdk_error(&err))?;

        let mut event_stream = output.event_stream;
        let (tx, rx) = mpsc::channel(CHUNK_QUEUE_CAPACITY);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = tx.closed() => break,
                    next = event_stream.recv() => {
                        match next {
                            Ok(Some(InvokeWithResponseStreamResponseEvent::PayloadChunk(chunk))) => {
                                if let Some(blob) = chunk.payload() {
                                    let bytes = blob.as_ref().to_vec();
                                    if !bytes.is_empty()
                                        && tx
                                            .send(LambdaStreamEvent::PayloadChunk(bytes))
                                            .await
                                            .is_err()
                                    {
                                        break;
                                    }
                                }
                            }
                            Ok(Some(InvokeWithResponseStreamResponseEvent::InvokeComplete(complete))) => {
                                let error_code = complete.error_code().map(str::to_owned);
                                let _ = tx
                                    .send(LambdaStreamEvent::InvokeComplete { error_code })
                                    .await;
                                break;
                            }
                            Ok(Some(_)) => {}
                            Ok(None) => break,
                            Err(err) => {
                                let _ = tx
                                    .send(LambdaStreamEvent::StreamError {
                                        code: sanitize_error_code("StreamReadError"),
                                        message: aws_sdk_lambda::error::DisplayErrorContext(&err)
                                            .to_string(),
                                    })
                                    .await;
                                break;
                            }
                        }
                    }
                }
            }
        });
        Ok(rx)
    }

    async fn invoke_buffered(
        &self,
        function_arn: &str,
        payload: Vec<u8>,
    ) -> Result<LambdaBufferedResponse, InvokeError> {
        let output = self
            .client
            .invoke()
            .function_name(function_arn)
            .invocation_type(InvocationType::RequestResponse)
            .payload(Blob::new(payload))
            .send()
            .await
            .map_err(|err| classify_sdk_error(&err))?;

        let bytes = output
            .payload()
            .map(|b| b.as_ref().to_vec())
            .unwrap_or_default();
        Ok(LambdaBufferedResponse {
            payload: bytes,
            function_error: output.function_error().map(str::to_owned),
        })
    }
}

fn classify_sdk_error<E>(
    err: &aws_sdk_lambda::error::SdkError<E, aws_sdk_lambda::config::http::HttpResponse>,
) -> InvokeError
where
    E: std::error::Error + Send + Sync + 'static + aws_sdk_lambda::error::ProvideErrorMetadata,
{
    let code_raw = err
        .as_service_error()
        .and_then(aws_sdk_lambda::error::ProvideErrorMetadata::code)
        .unwrap_or("LambdaInvokeError");
    let code = sanitize_error_code(code_raw);
    let http_status = err.raw_response().map(|r| r.status().as_u16());
    let message = aws_sdk_lambda::error::DisplayErrorContext(err).to_string();
    let is_throttled = http_status == Some(429)
        || matches!(
            code_raw,
            "TooManyRequestsException" | "ServiceException" | "ThrottlingException"
        )
        || message.contains("TooManyRequestsException");
    if is_throttled {
        InvokeError::Throttled { code, message }
    } else {
        InvokeError::Failed { code, message }
    }
}

/// Sanitizes an error code to ASCII `[A-Za-z0-9._-]` bounded to 64 bytes.
#[must_use]
pub fn sanitize_error_code(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "inference_error".to_owned()
    } else {
        cleaned
    }
}

/// Whitelists and projects a `nanus` `OpenAI` chat request into `InferenceInvocationRequest`.
///
/// Drops unsupported `OpenAI` extras (such as `tool_choice`, `parallel_tool_calls`, or
/// `max_completion_tokens`) to satisfy `inky-lambda`'s strict contract.
#[allow(clippy::too_many_lines)]
pub fn project_openai_request(
    raw_body: &Value,
    session_id: &str,
    turn: u32,
    streaming: bool,
    routing_query: Option<&str>,
    pinned_chunks: Option<&[String]>,
) -> Result<Value, String> {
    let session_trimmed = session_id.trim();
    if session_trimmed.is_empty() {
        return Err("session_id must be a non-empty string".to_owned());
    }
    let Some(obj) = raw_body.as_object() else {
        return Err("Request body must be a JSON object".to_owned());
    };
    let Some(messages) = obj.get("messages").and_then(Value::as_array) else {
        return Err("Request body requires a non-empty 'messages' array".to_owned());
    };
    if messages.is_empty() {
        return Err("Request body requires a non-empty 'messages' array".to_owned());
    }
    if !messages.iter().all(Value::is_object) {
        return Err("Every item in 'messages' must be a JSON object".to_owned());
    }

    let mut out = Map::new();
    out.insert("stream".to_owned(), Value::Bool(streaming));
    out.insert(
        "inky_response_format".to_owned(),
        Value::String("openai_chat".to_owned()),
    );
    out.insert(
        "session_id".to_owned(),
        Value::String(session_trimmed.to_owned()),
    );
    out.insert("turn".to_owned(), Value::from(turn.clamp(1, 512)));
    out.insert("messages".to_owned(), Value::Array(messages.clone()));

    if let Some(val) = obj.get("model")
        && !val.is_null()
    {
        let Some(model) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err("model must be a non-empty string".to_owned());
        };
        out.insert("model".to_owned(), Value::String(model.to_owned()));
    }

    if let Some(val) = obj.get("tools")
        && !val.is_null()
    {
        let Some(tools) = val.as_array() else {
            return Err(format!(
                "tools must be an array of at most {INFERENCE_TOOLS_MAX} objects"
            ));
        };
        if tools.len() > INFERENCE_TOOLS_MAX {
            return Err(format!(
                "tools must be an array of at most {INFERENCE_TOOLS_MAX} objects"
            ));
        }
        if !tools.iter().all(Value::is_object) {
            return Err("Every item in 'tools' must be a JSON object".to_owned());
        }
        out.insert("tools".to_owned(), Value::Array(tools.clone()));
    }

    if let Some(val) = obj.get("max_tokens")
        && !val.is_null()
    {
        let Some(n) = val.as_u64().filter(|&n| n >= 1) else {
            return Err("max_tokens must be a positive integer".to_owned());
        };
        out.insert(
            "max_tokens".to_owned(),
            Value::from(n.min(INFERENCE_MAX_TOKENS_CEILING)),
        );
    }

    if let Some(val) = obj.get("temperature")
        && !val.is_null()
    {
        let Some(temp) = val.as_f64() else {
            return Err("temperature must be a number in 0..=2".to_owned());
        };
        if !temp.is_finite() || !(0.0..=2.0).contains(&temp) {
            return Err("temperature must be a finite number in 0..=2".to_owned());
        }
        out.insert("temperature".to_owned(), json!(temp));
    }

    if let Some(val) = obj.get("top_p")
        && !val.is_null()
    {
        let Some(top_p) = val.as_f64() else {
            return Err("top_p must be a number in (0, 1]".to_owned());
        };
        if !top_p.is_finite() || top_p <= 0.0 || top_p > 1.0 {
            return Err("top_p must be a finite number in (0, 1]".to_owned());
        }
        out.insert("top_p".to_owned(), json!(top_p));
    }

    if let Some(val) = obj.get("reasoning_effort")
        && !val.is_null()
    {
        let Some(effort) = val.as_str() else {
            return Err("reasoning_effort must be a string".to_owned());
        };
        if !ALLOWED_REASONING_EFFORTS.contains(&effort) {
            return Err(format!("Unsupported reasoning_effort: {effort:?}"));
        }
        out.insert(
            "reasoning_effort".to_owned(),
            Value::String(effort.to_owned()),
        );
    }

    for bool_key in ["include_thinking", "use_prefix"] {
        if let Some(val) = obj.get(bool_key)
            && !val.is_null()
        {
            let Some(b) = val.as_bool() else {
                return Err(format!("{bool_key} must be a boolean"));
            };
            out.insert(bool_key.to_owned(), Value::Bool(b));
        }
    }

    if let Some(val) = obj.get("stream_options")
        && let Some(so) = val.as_object()
        && let Some(inc) = so.get("include_usage").and_then(Value::as_bool)
    {
        out.insert("stream_options".to_owned(), json!({ "include_usage": inc }));
    }

    if let Some(chunks) = pinned_chunks {
        let cleaned: Vec<Value> = chunks
            .iter()
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .take(INFERENCE_PINNED_CHUNKS_MAX)
            .map(|c| Value::String(c.to_owned()))
            .collect();
        if !cleaned.is_empty() {
            out.insert("pinned_chunks".to_owned(), Value::Array(cleaned));
        }
    } else if let Some(rq) = routing_query.map(str::trim).filter(|s| !s.is_empty()) {
        let truncated: String = rq.chars().take(INFERENCE_ROUTING_QUERY_MAX_CHARS).collect();
        out.insert("routing_query".to_owned(), Value::String(truncated));
    }

    Ok(Value::Object(out))
}

/// Re-encodes a buffered `chat.completion` JSON payload into `OpenAI` SSE chunks + `[DONE]`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn synthesize_sse_from_completion(resp_obj: &Value) -> Vec<Vec<u8>> {
    let chunk_id = resp_obj
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("chatcmpl-buffered");
    let model = resp_obj
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("inkling-2-mini");
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let emit = |frames: &mut Vec<Vec<u8>>, payload: &Value| {
        if let Ok(encoded) = serde_json::to_string(payload) {
            frames.push(format!("data: {encoded}\n\n").into_bytes());
        }
    };

    let mut finish_reason = "stop".to_owned();
    if let Some(choice) = resp_obj
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_object)
    {
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str)
            && !fr.is_empty()
        {
            fr.clone_into(&mut finish_reason);
        }
        let msg = choice.get("message").and_then(Value::as_object);
        let mut emitted_role = false;

        let make_delta = |emitted_role: &mut bool, key: &str, val: Value| -> Value {
            let mut m = Map::new();
            if !*emitted_role {
                *emitted_role = true;
                m.insert("role".to_owned(), Value::String("assistant".to_owned()));
            }
            m.insert(key.to_owned(), val);
            Value::Object(m)
        };

        if let Some(reasoning) = msg
            .and_then(|m| m.get("reasoning_content"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let delta = make_delta(
                &mut emitted_role,
                "reasoning_content",
                Value::String(reasoning.to_owned()),
            );
            emit(
                &mut frames,
                &json!({
                    "id": chunk_id,
                    "object": "chat.completion.chunk",
                    "model": model,
                    "choices": [{"index": 0, "delta": delta, "finish_reason": null}]
                }),
            );
        }

        if let Some(content) = msg
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let delta = make_delta(
                &mut emitted_role,
                "content",
                Value::String(content.to_owned()),
            );
            emit(
                &mut frames,
                &json!({
                    "id": chunk_id,
                    "object": "chat.completion.chunk",
                    "model": model,
                    "choices": [{"index": 0, "delta": delta, "finish_reason": null}]
                }),
            );
        }

        if let Some(tool_calls) = msg
            .and_then(|m| m.get("tool_calls"))
            .and_then(Value::as_array)
            .filter(|arr| !arr.is_empty())
        {
            let mut normalized = Vec::new();
            for (idx, tc) in tool_calls.iter().take(256).enumerate() {
                if let Some(tc_obj) = tc.as_object() {
                    let mut item = tc_obj.clone();
                    item.entry("index".to_owned())
                        .or_insert_with(|| Value::from(idx));
                    normalized.push(Value::Object(item));
                }
            }
            if !normalized.is_empty() {
                let delta = make_delta(&mut emitted_role, "tool_calls", Value::Array(normalized));
                emit(
                    &mut frames,
                    &json!({
                        "id": chunk_id,
                        "object": "chat.completion.chunk",
                        "model": model,
                        "choices": [{"index": 0, "delta": delta, "finish_reason": null}]
                    }),
                );
            }
        }
    }

    emit(
        &mut frames,
        &json!({
            "id": chunk_id,
            "object": "chat.completion.chunk",
            "model": model,
            "choices": [{"index": 0, "delta": {}, "finish_reason": finish_reason}]
        }),
    );

    let usage = resp_obj.get("usage").filter(|v| v.is_object());
    let pool = resp_obj.get("pool").filter(|v| v.is_object());
    if usage.is_some() || pool.is_some() {
        let mut tail = Map::new();
        tail.insert("id".to_owned(), Value::String(chunk_id.to_owned()));
        tail.insert(
            "object".to_owned(),
            Value::String("chat.completion.chunk".to_owned()),
        );
        tail.insert("model".to_owned(), Value::String(model.to_owned()));
        tail.insert("choices".to_owned(), Value::Array(Vec::new()));
        if let Some(u) = usage {
            tail.insert("usage".to_owned(), u.clone());
        }
        if let Some(p) = pool {
            tail.insert("pool".to_owned(), p.clone());
        }
        emit(&mut frames, &Value::Object(tail));
    }

    frames.push(b"data: [DONE]\n\n".to_vec());
    frames
}

#[derive(Default)]
struct CollectorState {
    turn_counter: u32,
    cartridge_mode: Option<InferenceCartridgeMode>,
    routed_chunks: Vec<String>,
    pinned_chunks: Option<Vec<String>>,
    ttft_samples: Vec<f64>,
    decode_samples: Vec<f64>,
    peak_vram_mib: Option<f64>,
    inference_duration_ms: u64,
    has_inference_duration: bool,
    context_prefix_tokens: Option<u64>,
    peak_prompt_tokens: Option<u64>,
    total_completion_tokens: u64,
    has_completion_tokens: bool,
    telemetry_turns: u32,
}

/// Thread-safe accumulator of per-turn GPU cartridge telemetry and Turn-1 pinned chunks.
#[derive(Default)]
pub struct InferenceTelemetryCollector {
    state: Mutex<CollectorState>,
}

impl InferenceTelemetryCollector {
    /// Creates an empty [`InferenceTelemetryCollector`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `(upcoming_turn, pinned_chunks, has_telemetry)` without advancing turn counter.
    #[must_use]
    pub fn peek_turn_state(&self) -> (u32, Option<Vec<String>>, bool) {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            guard.turn_counter.saturating_add(1),
            guard.pinned_chunks.clone(),
            guard.telemetry_turns > 0,
        )
    }

    /// Advances the turn counter and returns `(turn, pinned_chunks, has_telemetry)`.
    #[must_use]
    pub fn next_turn(&self) -> (u32, Option<Vec<String>>, bool) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.turn_counter = guard.turn_counter.saturating_add(1);
        (
            guard.turn_counter,
            guard.pinned_chunks.clone(),
            guard.telemetry_turns > 0,
        )
    }

    /// Ingests a `pool` telemetry object emitted on the final chunk of one GPU turn.
    pub fn record_pool_telemetry(&self, pool: &Map<String, Value>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.telemetry_turns = guard.telemetry_turns.saturating_add(1);

        if let Some(mode_str) = pool.get("cartridge_mode").and_then(Value::as_str) {
            let parsed = match mode_str {
                "pool" => Some(InferenceCartridgeMode::Pool),
                "monolithic" => Some(InferenceCartridgeMode::Monolithic),
                "none" => Some(InferenceCartridgeMode::None),
                _ => None,
            };
            if let Some(mode) = parsed {
                guard.cartridge_mode = Some(mode);
            }
        }

        if let Some(chunks) = pool.get("chunks").and_then(Value::as_array) {
            let valid: Vec<String> = chunks
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            if guard.pinned_chunks.is_none() && !valid.is_empty() {
                guard.pinned_chunks = Some(
                    valid
                        .iter()
                        .take(INFERENCE_PINNED_CHUNKS_MAX)
                        .cloned()
                        .collect(),
                );
            }
            for chunk in valid {
                if !guard.routed_chunks.contains(&chunk)
                    && guard.routed_chunks.len() < INFERENCE_TELEMETRY_CHUNKS_MAX
                {
                    guard.routed_chunks.push(chunk);
                }
            }
        }

        if let Some(ttft) = pool.get("ttft_ms").and_then(Value::as_f64)
            && ttft.is_finite()
            && ttft >= 0.0
        {
            guard.ttft_samples.push(ttft);
        }

        if let Some(dec) = pool.get("decode_tok_s").and_then(Value::as_f64)
            && dec.is_finite()
            && dec >= 0.0
        {
            guard.decode_samples.push(dec);
        }

        if let Some(vram) = pool.get("active_vram_mib").and_then(Value::as_f64)
            && vram.is_finite()
            && vram >= 0.0
        {
            let replace = guard.peak_vram_mib.is_none_or(|prev| vram > prev);
            if replace {
                guard.peak_vram_mib = Some(vram);
            }
        }
    }

    /// Ingests per-turn token usage (`prefix_tokens`, `prompt_tokens`, `completion_tokens`).
    pub fn record_turn_usage(
        &self,
        prefix_tokens: Option<u64>,
        prompt_tokens: Option<u64>,
        completion_tokens: Option<u64>,
    ) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(prefix) = prefix_tokens
            && guard.context_prefix_tokens.is_none_or(|prev| prefix > prev)
        {
            guard.context_prefix_tokens = Some(prefix);
        }
        if let Some(prompt) = prompt_tokens
            && guard.peak_prompt_tokens.is_none_or(|prev| prompt > prev)
        {
            guard.peak_prompt_tokens = Some(prompt);
        }
        if let Some(comp) = completion_tokens {
            guard.total_completion_tokens = guard.total_completion_tokens.saturating_add(comp);
            guard.has_completion_tokens = true;
        }
    }

    /// Ingests an `OpenAI` `usage` object (`prefix_tokens`, `prompt_tokens`, `completion_tokens`).
    pub fn record_usage_telemetry(&self, usage: &Map<String, Value>) {
        self.record_turn_usage(
            usage.get("prefix_tokens").and_then(Value::as_u64),
            usage.get("prompt_tokens").and_then(Value::as_u64),
            usage.get("completion_tokens").and_then(Value::as_u64),
        );
    }

    /// Adds active GPU inference wall-clock duration for one completed turn (excluding `429` wait).
    pub fn record_turn_inference_ms(&self, duration_ms: u64) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.inference_duration_ms = guard.inference_duration_ms.saturating_add(duration_ms);
        guard.has_inference_duration = true;
    }

    /// Produces a validated integer-unit [`AssessmentInferenceTelemetry`] summary.
    #[must_use]
    pub fn to_summary(&self) -> Option<AssessmentInferenceTelemetry> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cartridge_mode = guard.cartridge_mode?;
        if guard.telemetry_turns == 0 {
            return None;
        }
        let avg_ttft_ms = mean_f64(&guard.ttft_samples).map(round_to_u64);
        let avg_decode_tok_s_x100 =
            mean_f64(&guard.decode_samples).map(|mean| round_to_u32(mean * 100.0));
        let peak_active_vram_mib = guard.peak_vram_mib.map(round_to_u32);

        let summary = AssessmentInferenceTelemetry {
            cartridge_mode,
            routed_chunks: guard
                .routed_chunks
                .iter()
                .take(INFERENCE_TELEMETRY_CHUNKS_MAX)
                .cloned()
                .collect(),
            total_turns: guard.telemetry_turns,
            avg_ttft_ms,
            avg_decode_tok_s_x100,
            peak_active_vram_mib,
            inference_duration_ms: guard
                .has_inference_duration
                .then_some(guard.inference_duration_ms),
            context_prefix_tokens: guard.context_prefix_tokens,
            peak_prompt_tokens: guard.peak_prompt_tokens,
            total_completion_tokens: guard
                .has_completion_tokens
                .then_some(guard.total_completion_tokens),
            estimated_cost_micro_usd: None,
            inference_platform: None,
        };
        summary.validate().ok()?;
        Some(summary)
    }
}

#[allow(clippy::cast_precision_loss)]
fn mean_f64(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let sum: f64 = samples.iter().copied().sum();
    let count = samples.len() as f64;
    let avg = sum / count;
    avg.is_finite().then_some(avg)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn round_to_u64(val: f64) -> u64 {
    if val.is_infinite() && val.is_sign_positive() {
        return u64::MAX;
    }
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let rounded = val.round();
    if rounded >= (u64::MAX as f64) {
        u64::MAX
    } else {
        rounded as u64
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn round_to_u32(val: f64) -> u32 {
    if val.is_infinite() && val.is_sign_positive() {
        return u32::MAX;
    }
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let rounded = val.round();
    if rounded >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        rounded as u32
    }
}

/// Line-buffered passive SSE observer that extracts `pool` telemetry and logs one per-turn summary.
struct PassiveSseInspector {
    collector: Arc<InferenceTelemetryCollector>,
    turn: u32,
    buf: Vec<u8>,
    discard_until_nl: bool,
    finish_reason: Option<String>,
    prefix_tokens: Option<u64>,
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    ttft_ms: Option<f64>,
    decode_tok_s: Option<f64>,
    tool_names: Vec<String>,
}

impl PassiveSseInspector {
    fn new(collector: Arc<InferenceTelemetryCollector>, turn: u32) -> Self {
        Self {
            collector,
            turn,
            buf: Vec::new(),
            discard_until_nl: false,
            finish_reason: None,
            prefix_tokens: None,
            prompt_tokens: None,
            completion_tokens: None,
            ttft_ms: None,
            decode_tok_s: None,
            tool_names: Vec::new(),
        }
    }

    fn feed(&mut self, chunk: &[u8]) {
        let mut pos: usize = 0;
        while pos < chunk.len() {
            let slice = &chunk[pos..];
            if self.discard_until_nl {
                if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                    pos = pos.saturating_add(nl).saturating_add(1);
                    self.discard_until_nl = false;
                } else {
                    return;
                }
                continue;
            }
            if let Some(nl) = slice.iter().position(|&b| b == b'\n') {
                let segment = &slice[..nl];
                if self.buf.len().saturating_add(segment.len()) <= MAX_SSE_INSPECT_LINE_BYTES {
                    self.buf.extend_from_slice(segment);
                    while self.buf.ends_with(b"\r") {
                        self.buf.pop();
                    }
                    let line = std::mem::take(&mut self.buf);
                    self.inspect_line(&line);
                } else {
                    self.buf.clear();
                }
                pos = pos.saturating_add(nl).saturating_add(1);
            } else {
                if self.buf.len().saturating_add(slice.len()) > MAX_SSE_INSPECT_LINE_BYTES {
                    self.buf.clear();
                    self.discard_until_nl = true;
                } else {
                    self.buf.extend_from_slice(slice);
                }
                return;
            }
        }
    }

    fn flush(&mut self) {
        if !self.buf.is_empty() && !self.discard_until_nl {
            while self.buf.ends_with(b"\r") {
                self.buf.pop();
            }
            let line = std::mem::take(&mut self.buf);
            self.inspect_line(&line);
        }
        self.buf.clear();
        self.discard_until_nl = false;
        self.collector.record_turn_usage(
            self.prefix_tokens,
            self.prompt_tokens,
            self.completion_tokens,
        );

        let ttft_rounded = self.ttft_ms.map(|v| (v * 10.0).round() / 10.0);
        let dec_rounded = self.decode_tok_s.map(|v| (v * 10.0).round() / 10.0);
        let tools_preview: Vec<&str> = self.tool_names.iter().take(8).map(String::as_str).collect();
        info!(
            turn = self.turn,
            finish = ?self.finish_reason,
            prompt_toks = ?self.prompt_tokens,
            comp_toks = ?self.completion_tokens,
            ttft_ms = ?ttft_rounded,
            dec_tok_s = ?dec_rounded,
            tools = ?tools_preview,
            "GPU inference turn complete"
        );
    }

    fn inspect_line(&mut self, raw_line: &[u8]) {
        let Some(rest) = raw_line.strip_prefix(b"data:") else {
            return;
        };
        let Ok(payload_str) = std::str::from_utf8(rest) else {
            return;
        };
        let trimmed = payload_str.trim();
        if trimmed.is_empty() || trimmed == "[DONE]" {
            return;
        }
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(trimmed) else {
            return;
        };

        if let Some(ch0) = obj
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_object)
        {
            if let Some(fr) = ch0.get("finish_reason").and_then(Value::as_str)
                && !fr.is_empty()
            {
                self.finish_reason = Some(fr.to_owned());
            }
            if let Some(tcs) = ch0
                .get("delta")
                .and_then(Value::as_object)
                .and_then(|d| d.get("tool_calls"))
                .and_then(Value::as_array)
            {
                for tc in tcs {
                    if let Some(name) = tc
                        .as_object()
                        .and_then(|t| t.get("function"))
                        .and_then(Value::as_object)
                        .and_then(|f| f.get("name"))
                        .and_then(Value::as_str)
                        && !name.is_empty()
                        && self.tool_names.len() < 16
                    {
                        self.tool_names.push(name.chars().take(64).collect());
                    }
                }
            }
        }

        if let Some(usage) = obj.get("usage").and_then(Value::as_object) {
            if let Some(pref) = usage.get("prefix_tokens").and_then(Value::as_u64) {
                self.prefix_tokens = Some(pref);
            }
            if let Some(pt) = usage.get("prompt_tokens").and_then(Value::as_u64) {
                self.prompt_tokens = Some(pt);
            }
            if let Some(ct) = usage.get("completion_tokens").and_then(Value::as_u64) {
                self.completion_tokens = Some(ct);
            }
        }

        if let Some(pool) = obj.get("pool").and_then(Value::as_object) {
            if let Some(ttft) = pool.get("ttft_ms").and_then(Value::as_f64)
                && ttft.is_finite()
            {
                self.ttft_ms = Some(ttft);
            }
            if let Some(dec) = pool.get("decode_tok_s").and_then(Value::as_f64)
                && dec.is_finite()
            {
                self.decode_tok_s = Some(dec);
            }
            self.collector.record_pool_telemetry(pool);
        }
    }
}

/// Configuration for [`LambdaOpenAiProxy`].
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// Target published GPU Lambda ARN (`...:$LATEST.PUBLISHED`).
    pub function_arn: String,
    /// Assessment correlation `session_id` (`run_id`).
    pub session_id: String,
    /// Optional Turn-1 corpus routing query extracted from the cloned repository.
    pub routing_query: Option<String>,
    /// Whether to use `InvokeWithResponseStream` (`true`) or buffered `Invoke` (`false`).
    pub streaming: bool,
    /// SSE keepalive interval before the first chunk arrives.
    pub keepalive_interval: Duration,
    /// Maximum cold-wake / `429` retry backoff duration per turn.
    pub retry_max_duration: Duration,
    /// Maximum accepted HTTP request body bytes (`<= 5.5 MiB`).
    pub max_body_bytes: usize,
}

impl ProxyConfig {
    /// Constructs a [`ProxyConfig`] with production defaults (`15s` keepalive, `300s` cold-wake retry).
    pub fn new(
        function_arn: impl Into<String>,
        session_id: impl Into<String>,
        routing_query: Option<String>,
        streaming: bool,
    ) -> Result<Self, String> {
        let arn = function_arn.into().trim().to_owned();
        let sid = session_id.into().trim().to_owned();
        if arn.is_empty() {
            return Err("function_arn must be non-empty".to_owned());
        }
        if sid.is_empty() {
            return Err("session_id must be non-empty".to_owned());
        }
        Ok(Self {
            function_arn: arn,
            session_id: sid,
            routing_query,
            streaming,
            keepalive_interval: Duration::from_secs_f64(INFERENCE_PROXY_KEEPALIVE_SECONDS),
            retry_max_duration: Duration::from_secs_f64(INFERENCE_PROXY_RETRY_MAX_SECONDS),
            max_body_bytes: INFERENCE_PROXY_MAX_BODY_BYTES,
        })
    }
}

struct SharedProxyState {
    invoker: Arc<dyn LambdaInvoker>,
    cfg: ProxyConfig,
    collector: Arc<InferenceTelemetryCollector>,
}

/// Running in-process `127.0.0.1` OpenAI-compatible SSE loopback proxy.
pub struct LambdaOpenAiProxy {
    base_url: String,
    addr: SocketAddr,
    collector: Arc<InferenceTelemetryCollector>,
    shutdown_tx: watch::Sender<bool>,
    accept_task: JoinHandle<()>,
}

impl LambdaOpenAiProxy {
    /// Binds an ephemeral `127.0.0.1:0` socket and starts serving `POST /v1/chat/completions`.
    pub async fn start(invoker: Arc<dyn LambdaInvoker>, cfg: ProxyConfig) -> Result<Self, String> {
        if cfg.max_body_bytes == 0 || cfg.max_body_bytes > INFERENCE_PROXY_MAX_BODY_BYTES {
            return Err(format!(
                "max_body_bytes must be within 1..={INFERENCE_PROXY_MAX_BODY_BYTES}"
            ));
        }
        if cfg.keepalive_interval.is_zero() {
            return Err("keepalive_interval must be positive".to_owned());
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|err| format!("failed binding 127.0.0.1 loopback proxy: {err}"))?;
        let addr = listener
            .local_addr()
            .map_err(|err| format!("failed reading proxy local_addr: {err}"))?;
        assert!(
            addr.ip().is_loopback(),
            "loopback proxy must bind 127.0.0.1"
        );

        let collector = Arc::new(InferenceTelemetryCollector::new());
        let shared = Arc::new(SharedProxyState {
            invoker,
            cfg,
            collector: Arc::clone(&collector),
        });
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let accept_task = tokio::spawn(async move {
            let mut active: JoinSet<()> = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = wait_true(&mut shutdown_rx) => {
                        break;
                    }
                    Some(_) = active.join_next(), if !active.is_empty() => {}
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let state = Arc::clone(&shared);
                                let rx = shutdown_rx.clone();
                                active.spawn(async move {
                                    handle_connection(stream, state, rx).await;
                                });
                            }
                            Err(err) => {
                                warn!("loopback proxy accept error: {err}");
                            }
                        }
                    }
                }
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                while active.join_next().await.is_some() {}
            })
            .await;
            active.abort_all();
        });

        Ok(Self {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            addr,
            collector,
            shutdown_tx,
            accept_task,
        })
    }

    /// Returns the ephemeral loopback `OpenAI` base URL (`http://127.0.0.1:<port>/v1`).
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns the bound loopback socket address.
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns the current aggregate telemetry snapshot without stopping the proxy.
    #[must_use]
    pub fn telemetry_summary(&self) -> Option<AssessmentInferenceTelemetry> {
        self.collector.to_summary()
    }

    /// Gracefully stops the accept loop and returns aggregate telemetry collected during the run.
    pub async fn shutdown(self) -> Option<AssessmentInferenceTelemetry> {
        let _ = self.shutdown_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(5), self.accept_task).await;
        self.collector.to_summary()
    }
}

fn format_sse_error_frame(message: &str, safe_code: &str, needs_leading_boundary: bool) -> Vec<u8> {
    let prefix = if needs_leading_boundary { "\n\n" } else { "" };
    let payload = json!({
        "error": {
            "message": message,
            "type": "server_error",
            "code": safe_code,
        }
    });
    let encoded = serde_json::to_string(&payload).unwrap_or_else(|_| {
        "{\"error\":{\"message\":\"Upstream GPU inference error\",\"type\":\"server_error\",\"code\":\"inference_error\"}}".to_owned()
    });
    format!("{prefix}data: {encoded}\n\n").into_bytes()
}

async fn write_json_error(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    status: u16,
    reason: &str,
    message: &str,
    code: &str,
    send_body: bool,
) {
    let body = serde_json::to_string(&json!({
        "error": {
            "message": message,
            "type": "invalid_request_error",
            "code": code,
        }
    }))
    .unwrap_or_else(|_| "{\"error\":{\"message\":\"invalid request\",\"type\":\"invalid_request_error\",\"code\":\"invalid_request\"}}".to_owned());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = writer.write_all(header.as_bytes()).await;
    if send_body {
        let _ = writer.write_all(body.as_bytes()).await;
    }
    let _ = writer.flush().await;
}

async fn write_http_chunk(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.is_empty() {
        return Ok(());
    }
    let header = format!("{:x}\r\n", payload.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(payload).await?;
    writer.write_all(b"\r\n").await?;
    writer.flush().await
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

async fn read_request_head<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
) -> Result<Option<ParsedHttpRequest>, String> {
    let mut request_line = String::new();
    let n = read_bounded_line(reader, &mut request_line, MAX_HTTP_HEADER_LINE_BYTES).await?;
    if n == 0 {
        return Ok(None);
    }
    let trimmed = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed.split_whitespace();
    let Some(method) = parts.next() else {
        return Err("Malformed HTTP request line".to_owned());
    };
    let Some(raw_target) = parts.next() else {
        return Err("Malformed HTTP request target".to_owned());
    };
    let path = raw_target
        .split_once('?')
        .map_or(raw_target, |(p, _)| p)
        .to_owned();

    let mut headers = Vec::new();
    for _ in 0..MAX_HTTP_HEADER_LINES {
        let mut line = String::new();
        let read = read_bounded_line(reader, &mut line, MAX_HTTP_HEADER_LINE_BYTES).await?;
        if read == 0 {
            return Err("Truncated HTTP request headers".to_owned());
        }
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.is_empty() {
            return Ok(Some(ParsedHttpRequest {
                method: method.to_owned(),
                path,
                headers,
            }));
        }
        if let Some((name, val)) = clean.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), val.trim().to_owned()));
        }
    }
    Err("Too many HTTP request headers".to_owned())
}

async fn read_bounded_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    out: &mut String,
    max_bytes: usize,
) -> Result<usize, String> {
    out.clear();
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .await
            .map_err(|err| format!("HTTP read error: {err}"))?;
        if avail.is_empty() {
            break;
        }
        if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
            let take = nl.saturating_add(1);
            if buf.len().saturating_add(take) > max_bytes {
                return Err("HTTP header line exceeds maximum length".to_owned());
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            break;
        }
        let len = avail.len();
        if buf.len().saturating_add(len) > max_bytes {
            return Err("HTTP header line exceeds maximum length".to_owned());
        }
        buf.extend_from_slice(avail);
        reader.consume(len);
    }
    let count = buf.len();
    *out = String::from_utf8(buf).map_err(|_| "HTTP header contains invalid UTF-8".to_owned())?;
    Ok(count)
}

enum BodyReadError {
    BadRequest(String),
    LengthRequired,
    PayloadTooLarge,
}

enum BodyFraming {
    Chunked,
    Fixed(usize),
}

fn parse_body_framing(
    headers: &[(String, String)],
    max_bytes: usize,
) -> Result<BodyFraming, BodyReadError> {
    let is_chunked = headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    if is_chunked {
        return Ok(BodyFraming::Chunked);
    }

    let mut parsed_len: Option<usize> = None;
    for (k, raw_len) in headers {
        if k != "content-length" {
            continue;
        }
        let trimmed = raw_len.trim();
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BodyReadError::BadRequest(
                "Invalid Content-Length header".to_owned(),
            ));
        }
        let len = trimmed
            .parse::<usize>()
            .map_err(|_| BodyReadError::BadRequest("Invalid Content-Length header".to_owned()))?;
        if let Some(prev) = parsed_len
            && prev != len
        {
            return Err(BodyReadError::BadRequest(
                "Conflicting Content-Length headers".to_owned(),
            ));
        }
        parsed_len = Some(len);
    }
    let Some(content_len) = parsed_len else {
        return Err(BodyReadError::LengthRequired);
    };
    if content_len > max_bytes {
        return Err(BodyReadError::PayloadTooLarge);
    }
    Ok(BodyFraming::Fixed(content_len))
}

async fn read_bounded_body<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    framing: BodyFraming,
    max_bytes: usize,
) -> Result<Vec<u8>, BodyReadError> {
    match framing {
        BodyFraming::Chunked => {
            let mut out = Vec::new();
            for _ in 0..MAX_CHUNKED_BODY_CHUNKS {
                let mut size_line = String::new();
                let read = read_bounded_line(reader, &mut size_line, 65)
                    .await
                    .map_err(BodyReadError::BadRequest)?;
                if read == 0 || !size_line.ends_with('\n') || size_line.len() > 64 {
                    return Err(BodyReadError::BadRequest(
                        "Malformed or truncated HTTP chunk size header".to_owned(),
                    ));
                }
                let size_hex = size_line
                    .split_once(';')
                    .map_or(size_line.as_str(), |(s, _)| s)
                    .trim();
                if size_hex.is_empty() || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(BodyReadError::BadRequest(
                        "Invalid hexadecimal HTTP chunk size".to_owned(),
                    ));
                }
                let chunk_len = usize::from_str_radix(size_hex, 16)
                    .map_err(|_| BodyReadError::BadRequest("Invalid HTTP chunk size".to_owned()))?;
                if chunk_len == 0 {
                    for _ in 0..MAX_CHUNKED_TRAILER_LINES {
                        let mut trailer = String::new();
                        let n = read_bounded_line(reader, &mut trailer, 4_096)
                            .await
                            .map_err(BodyReadError::BadRequest)?;
                        if n == 0 || trailer == "\r\n" || trailer == "\n" {
                            break;
                        }
                    }
                    return Ok(out);
                }
                if out.len().saturating_add(chunk_len) > max_bytes {
                    return Err(BodyReadError::PayloadTooLarge);
                }
                let mut buf = Vec::with_capacity(chunk_len.min(65_536));
                let mut limited = reader.take(u64::try_from(chunk_len).unwrap_or(u64::MAX));
                limited.read_to_end(&mut buf).await.map_err(|_| {
                    BodyReadError::BadRequest("Truncated chunked HTTP body".to_owned())
                })?;
                if buf.len() != chunk_len {
                    return Err(BodyReadError::BadRequest(
                        "Truncated chunked HTTP body".to_owned(),
                    ));
                }
                out.extend_from_slice(&buf);
                let mut crlf = [0u8; 2];
                reader.read_exact(&mut crlf).await.map_err(|_| {
                    BodyReadError::BadRequest("Truncated HTTP chunk CRLF terminator".to_owned())
                })?;
                if crlf != *b"\r\n" {
                    return Err(BodyReadError::BadRequest(
                        "Invalid HTTP chunk CRLF terminator".to_owned(),
                    ));
                }
            }
            Err(BodyReadError::BadRequest(
                "Chunked HTTP request exceeded maximum chunk count".to_owned(),
            ))
        }
        BodyFraming::Fixed(content_len) => {
            let mut body = Vec::with_capacity(content_len.min(65_536));
            let mut limited = reader.take(u64::try_from(content_len).unwrap_or(u64::MAX));
            limited
                .read_to_end(&mut body)
                .await
                .map_err(|_| BodyReadError::BadRequest("Truncated HTTP request body".to_owned()))?;
            if body.len() != content_len {
                return Err(BodyReadError::BadRequest(
                    "Truncated HTTP request body".to_owned(),
                ));
            }
            Ok(body)
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn handle_connection(
    stream: TcpStream,
    state: Arc<SharedProxyState>,
    shutdown_rx: watch::Receiver<bool>,
) {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let read_timeout = Duration::from_secs(INFERENCE_PROXY_SOCKET_TIMEOUT_SECONDS);
    let head = match tokio::time::timeout(read_timeout, read_request_head(&mut reader)).await {
        Ok(Ok(Some(req))) => req,
        Ok(Ok(None)) => return,
        Ok(Err(msg)) => {
            write_json_error(
                &mut write_half,
                400,
                "Bad Request",
                &msg,
                "invalid_request",
                true,
            )
            .await;
            return;
        }
        Err(_) => {
            write_json_error(
                &mut write_half,
                408,
                "Request Timeout",
                "Timed out reading request headers",
                "request_timeout",
                true,
            )
            .await;
            return;
        }
    };

    if head.method != "POST" {
        let send_body = head.method != "HEAD";
        write_json_error(
            &mut write_half,
            405,
            "Method Not Allowed",
            "Method not allowed; use POST /v1/chat/completions",
            "method_not_allowed",
            send_body,
        )
        .await;
        return;
    }

    if head.path != "/v1/chat/completions" {
        write_json_error(
            &mut write_half,
            404,
            "Not Found",
            "Endpoint not found",
            "not_found",
            true,
        )
        .await;
        return;
    }

    let framing = match parse_body_framing(&head.headers, state.cfg.max_body_bytes) {
        Ok(f) => f,
        Err(BodyReadError::LengthRequired) => {
            write_json_error(
                &mut write_half,
                411,
                "Length Required",
                "Content-Length header required",
                "length_required",
                true,
            )
            .await;
            return;
        }
        Err(BodyReadError::PayloadTooLarge) => {
            write_json_error(
                &mut write_half,
                413,
                "Payload Too Large",
                "Request payload exceeds 5.5 MiB proxy limit",
                "payload_too_large",
                true,
            )
            .await;
            return;
        }
        Err(BodyReadError::BadRequest(msg)) => {
            write_json_error(
                &mut write_half,
                400,
                "Bad Request",
                &msg,
                "invalid_body",
                true,
            )
            .await;
            return;
        }
    };

    let expects_continue = head
        .headers
        .iter()
        .any(|(k, v)| k == "expect" && v.eq_ignore_ascii_case("100-continue"));
    if expects_continue
        && (write_half
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .await
            .is_err()
            || write_half.flush().await.is_err())
    {
        return;
    }

    let body_bytes = match tokio::time::timeout(
        read_timeout,
        read_bounded_body(&mut reader, framing, state.cfg.max_body_bytes),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(BodyReadError::LengthRequired)) => {
            write_json_error(
                &mut write_half,
                411,
                "Length Required",
                "Content-Length header required",
                "length_required",
                true,
            )
            .await;
            return;
        }
        Ok(Err(BodyReadError::PayloadTooLarge)) => {
            write_json_error(
                &mut write_half,
                413,
                "Payload Too Large",
                "Request payload exceeds 5.5 MiB proxy limit",
                "payload_too_large",
                true,
            )
            .await;
            return;
        }
        Ok(Err(BodyReadError::BadRequest(msg))) => {
            write_json_error(
                &mut write_half,
                400,
                "Bad Request",
                &msg,
                "invalid_body",
                true,
            )
            .await;
            return;
        }
        Err(_) => {
            write_json_error(
                &mut write_half,
                408,
                "Request Timeout",
                "Timed out reading request body",
                "request_timeout",
                true,
            )
            .await;
            return;
        }
    };

    let Ok(raw_json) = serde_json::from_slice::<Value>(&body_bytes) else {
        write_json_error(
            &mut write_half,
            400,
            "Bad Request",
            "Malformed JSON request body",
            "invalid_json",
            true,
        )
        .await;
        return;
    };

    // Validate before advancing turn counter so 400/413 rejections never consume Turn 1.
    let (upcoming_turn, pinned_chunks, has_telemetry) = state.collector.peek_turn_state();
    let use_routing_query = if pinned_chunks.is_none() && !has_telemetry {
        state.cfg.routing_query.as_deref()
    } else {
        None
    };
    let projected = match project_openai_request(
        &raw_json,
        &state.cfg.session_id,
        upcoming_turn,
        state.cfg.streaming,
        use_routing_query,
        pinned_chunks.as_deref(),
    ) {
        Ok(val) => val,
        Err(msg) => {
            write_json_error(
                &mut write_half,
                400,
                "Bad Request",
                &msg,
                "invalid_request",
                true,
            )
            .await;
            return;
        }
    };

    let mut payload_bytes = match serde_json::to_vec(&projected) {
        Ok(b) => b,
        Err(err) => {
            write_json_error(
                &mut write_half,
                500,
                "Internal Server Error",
                &err.to_string(),
                "serialization_error",
                true,
            )
            .await;
            return;
        }
    };
    if payload_bytes.len() > state.cfg.max_body_bytes {
        write_json_error(
            &mut write_half,
            413,
            "Payload Too Large",
            "Projected invocation payload exceeds 5.5 MiB limit",
            "payload_too_large",
            true,
        )
        .await;
        return;
    }

    let (turn, committed_pinned, committed_has_telemetry) = state.collector.next_turn();
    if turn != upcoming_turn
        || committed_pinned != pinned_chunks
        || committed_has_telemetry != has_telemetry
    {
        let rq = if committed_pinned.is_none() && !committed_has_telemetry {
            state.cfg.routing_query.as_deref()
        } else {
            None
        };
        let Ok(reprojected) = project_openai_request(
            &raw_json,
            &state.cfg.session_id,
            turn,
            state.cfg.streaming,
            rq,
            committed_pinned.as_deref(),
        ) else {
            write_json_error(
                &mut write_half,
                400,
                "Bad Request",
                "Failed re-projecting request",
                "invalid_request",
                true,
            )
            .await;
            return;
        };
        let Ok(re_bytes) = serde_json::to_vec(&reprojected) else {
            return;
        };
        if re_bytes.len() > state.cfg.max_body_bytes {
            write_json_error(
                &mut write_half,
                413,
                "Payload Too Large",
                "Projected invocation payload exceeds 5.5 MiB limit",
                "payload_too_large",
                true,
            )
            .await;
            return;
        }
        payload_bytes = re_bytes;
    }

    // Flush HTTP/1.1 chunked SSE headers immediately so nanus never hits a TTFB timeout
    // during cold scale-to-zero GPU wakes or 429 retry backoff.
    let sse_headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
    if write_half.write_all(sse_headers.as_bytes()).await.is_err()
        || write_half.flush().await.is_err()
    {
        return;
    }

    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(CHUNK_QUEUE_CAPACITY);
    let (req_cancel_tx, req_cancel_rx) = watch::channel(false);

    let worker_state = Arc::clone(&state);
    let worker_shutdown = shutdown_rx.clone();
    let worker_handle = tokio::spawn(async move {
        run_proxy_worker(
            worker_state,
            turn,
            payload_bytes,
            tx,
            req_cancel_rx,
            worker_shutdown,
        )
        .await;
    });

    let mut received_first_chunk = false;
    let mut client_disconnected = false;
    let mut writer_shutdown = shutdown_rx;

    loop {
        if *writer_shutdown.borrow() {
            break;
        }
        let wait_timeout = if received_first_chunk {
            Duration::from_secs(5)
        } else {
            state.cfg.keepalive_interval
        };
        tokio::select! {
            biased;
            _ = wait_true(&mut writer_shutdown) => {
                break;
            }
            maybe_chunk = tokio::time::timeout(wait_timeout, rx.recv()) => {
                match maybe_chunk {
                    Ok(Some(chunk)) => {
                        received_first_chunk = true;
                        if write_http_chunk(&mut write_half, &chunk).await.is_err() {
                            client_disconnected = true;
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        if !received_first_chunk
                            && write_http_chunk(&mut write_half, b": keepalive\n\n").await.is_err()
                        {
                            client_disconnected = true;
                            break;
                        }
                    }
                }
            }
        }
    }

    if client_disconnected {
        warn!(turn, "Client closed loopback SSE connection early");
    } else if !*writer_shutdown.borrow() {
        let _ = write_half.write_all(b"0\r\n\r\n").await;
        let _ = write_half.flush().await;
    }

    // Drop `rx` before signalling cancellation so a blocked `tx.send(...)` unblocks immediately.
    drop(rx);
    let _ = req_cancel_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(5), worker_handle).await;
}

async fn wait_true(rx: &mut watch::Receiver<bool>) -> bool {
    rx.wait_for(|&v| v).await.is_ok()
}

async fn wait_cancelled(
    req_cancel: &mut watch::Receiver<bool>,
    proxy_shutdown: &mut watch::Receiver<bool>,
) {
    let fallback: u8 = tokio::select! {
        biased;
        fired = wait_true(req_cancel) => u8::from(!fired),
        fired = wait_true(proxy_shutdown) => if fired { 0 } else { 2 },
    };
    if fallback == 1 {
        let _ = wait_true(proxy_shutdown).await;
    } else if fallback == 2 {
        let _ = wait_true(req_cancel).await;
    }
}

async fn send_cancellable(
    tx: &mpsc::Sender<Vec<u8>>,
    frame: Vec<u8>,
    req_cancel: &mut watch::Receiver<bool>,
    proxy_shutdown: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        biased;
        () = wait_cancelled(req_cancel, proxy_shutdown) => false,
        res = tx.send(frame) => res.is_ok(),
    }
}

enum RetryOutcome<T> {
    Ok((T, Instant)),
    Cancelled,
    Failed { code: String },
}

async fn invoke_with_retry<T, F, Fut>(
    turn: u32,
    retry_max_duration: Duration,
    req_cancel: &mut watch::Receiver<bool>,
    proxy_shutdown: &mut watch::Receiver<bool>,
    mut op: F,
) -> RetryOutcome<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, InvokeError>>,
{
    let deadline = Instant::now()
        .checked_add(retry_max_duration)
        .unwrap_or_else(Instant::now);
    let mut backoff_secs: f64 = 1.0;
    let mut attempt: u32 = 0;

    loop {
        if *req_cancel.borrow() || *proxy_shutdown.borrow() {
            debug!(turn, "GPU inference worker cancelled before invoke");
            return RetryOutcome::Cancelled;
        }
        attempt = attempt.saturating_add(1);
        let attempt_started = Instant::now();
        let outcome = tokio::select! {
            biased;
            () = wait_cancelled(req_cancel, proxy_shutdown) => {
                debug!(turn, "GPU inference worker cancelled during invoke");
                return RetryOutcome::Cancelled;
            }
            res = op() => res,
        };
        match outcome {
            Ok(val) => return RetryOutcome::Ok((val, attempt_started)),
            Err(InvokeError::Throttled { code, message }) => {
                let now = Instant::now();
                if now >= deadline {
                    error!(
                        turn,
                        error_code = %code,
                        "GPU inference cold-wake/429 retry budget exhausted: {message}"
                    );
                    return RetryOutcome::Failed { code };
                }
                let remaining = deadline.saturating_duration_since(now).as_secs_f64();
                let jitter: f64 = rand::thread_rng().gen_range(0.0..=0.5);
                let sleep_secs = (backoff_secs + jitter).min(remaining.max(0.05));
                warn!(
                    turn,
                    attempt,
                    backoff_secs = (sleep_secs * 100.0).round() / 100.0,
                    "GPU inference throttled, backing off"
                );
                tokio::select! {
                    biased;
                    () = wait_cancelled(req_cancel, proxy_shutdown) => {
                        return RetryOutcome::Cancelled;
                    }
                    () = tokio::time::sleep(Duration::from_secs_f64(sleep_secs)) => {}
                }
                backoff_secs = (backoff_secs * 2.0).min(15.0);
            }
            Err(InvokeError::Failed { code, message }) => {
                error!(turn, error_code = %code, "GPU inference proxy worker failed: {message}");
                return RetryOutcome::Failed { code };
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn run_proxy_worker(
    state: Arc<SharedProxyState>,
    turn: u32,
    payload_bytes: Vec<u8>,
    tx: mpsc::Sender<Vec<u8>>,
    mut req_cancel: watch::Receiver<bool>,
    mut proxy_shutdown: watch::Receiver<bool>,
) {
    let mut inspector = PassiveSseInspector::new(Arc::clone(&state.collector), turn);
    let mut sent_any_bytes = false;
    let mut ended_with_boundary = true;

    if state.cfg.streaming {
        let (mut stream_rx, attempt_started) = match invoke_with_retry(
            turn,
            state.cfg.retry_max_duration,
            &mut req_cancel,
            &mut proxy_shutdown,
            || {
                let invoker = Arc::clone(&state.invoker);
                let arn = state.cfg.function_arn.clone();
                let body = payload_bytes.clone();
                async move { invoker.invoke_stream(&arn, body).await }
            },
        )
        .await
        {
            RetryOutcome::Ok(ok) => ok,
            RetryOutcome::Cancelled => return,
            RetryOutcome::Failed { code } => {
                let _ = send_cancellable(
                    &tx,
                    format_sse_error_frame(
                        "Upstream GPU inference request failed",
                        &sanitize_error_code(&code),
                        false,
                    ),
                    &mut req_cancel,
                    &mut proxy_shutdown,
                )
                .await;
                return;
            }
        };

        loop {
            if *req_cancel.borrow() || *proxy_shutdown.borrow() {
                break;
            }
            let next = tokio::select! {
                biased;
                () = wait_cancelled(&mut req_cancel, &mut proxy_shutdown) => None,
                ev = stream_rx.recv() => ev,
            };
            let Some(ev) = next else {
                break;
            };
            match ev {
                LambdaStreamEvent::PayloadChunk(data) => {
                    if !data.is_empty() {
                        inspector.feed(&data);
                        sent_any_bytes = true;
                        ended_with_boundary =
                            data.ends_with(b"\n\n") || data.ends_with(b"\r\n\r\n");
                        if !send_cancellable(&tx, data, &mut req_cancel, &mut proxy_shutdown).await
                        {
                            break;
                        }
                    }
                }
                LambdaStreamEvent::InvokeComplete { error_code } => {
                    if let Some(code) = error_code {
                        let safe = sanitize_error_code(&code);
                        error!(turn, error_code = %safe, "GPU inference stream InvokeComplete error");
                        let frame = format_sse_error_frame(
                            "Upstream GPU inference invocation failed",
                            &safe,
                            sent_any_bytes && !ended_with_boundary,
                        );
                        let _ = send_cancellable(&tx, frame, &mut req_cancel, &mut proxy_shutdown)
                            .await;
                    }
                    break;
                }
                LambdaStreamEvent::StreamError { code, message } => {
                    let safe = sanitize_error_code(&code);
                    error!(turn, error_code = %safe, "GPU inference stream error: {message}");
                    let frame = format_sse_error_frame(
                        "Upstream GPU inference request failed",
                        &safe,
                        sent_any_bytes && !ended_with_boundary,
                    );
                    let _ =
                        send_cancellable(&tx, frame, &mut req_cancel, &mut proxy_shutdown).await;
                    break;
                }
            }
        }
        inspector.flush();
        let turn_ms = u64::try_from(attempt_started.elapsed().as_millis()).unwrap_or(u64::MAX);
        state.collector.record_turn_inference_ms(turn_ms);
    } else {
        let (resp, attempt_started) = match invoke_with_retry(
            turn,
            state.cfg.retry_max_duration,
            &mut req_cancel,
            &mut proxy_shutdown,
            || {
                let invoker = Arc::clone(&state.invoker);
                let arn = state.cfg.function_arn.clone();
                let body = payload_bytes.clone();
                async move { invoker.invoke_buffered(&arn, body).await }
            },
        )
        .await
        {
            RetryOutcome::Ok(ok) => ok,
            RetryOutcome::Cancelled => return,
            RetryOutcome::Failed { code } => {
                let _ = send_cancellable(
                    &tx,
                    format_sse_error_frame(
                        "Upstream GPU inference request failed",
                        &sanitize_error_code(&code),
                        false,
                    ),
                    &mut req_cancel,
                    &mut proxy_shutdown,
                )
                .await;
                return;
            }
        };

        if let Some(func_err) = resp.function_error {
            let safe = sanitize_error_code(&func_err);
            error!(turn, error_code = %safe, "GPU buffered inference FunctionError");
            let _ = send_cancellable(
                &tx,
                format_sse_error_frame("Upstream GPU inference invocation failed", &safe, false),
                &mut req_cancel,
                &mut proxy_shutdown,
            )
            .await;
            return;
        }
        match serde_json::from_slice::<Value>(&resp.payload) {
            Ok(parsed) if parsed.is_object() => {
                if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
                    state.collector.record_usage_telemetry(usage);
                }
                if let Some(pool) = parsed.get("pool").and_then(Value::as_object) {
                    state.collector.record_pool_telemetry(pool);
                }
                let turn_ms =
                    u64::try_from(attempt_started.elapsed().as_millis()).unwrap_or(u64::MAX);
                state.collector.record_turn_inference_ms(turn_ms);
                for frame in synthesize_sse_from_completion(&parsed) {
                    if !send_cancellable(&tx, frame, &mut req_cancel, &mut proxy_shutdown).await {
                        break;
                    }
                }
            }
            _ => {
                let _ = send_cancellable(
                    &tx,
                    format_sse_error_frame(
                        "Upstream GPU inference request failed",
                        "InvalidResponse",
                        false,
                    ),
                    &mut req_cancel,
                    &mut proxy_shutdown,
                )
                .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const TEST_ARN: &str =
        "arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED";

    struct MockInvoker {
        captured: Mutex<Vec<Value>>,
        throttles_before_ok: AtomicUsize,
        invoke_attempts: AtomicUsize,
        first_chunk_delay: Duration,
        stream_events: Mutex<Vec<Vec<LambdaStreamEvent>>>,
        buffered_resp: Mutex<Option<LambdaBufferedResponse>>,
        stream_dropped: Arc<AtomicBool>,
        flood_forever: bool,
    }

    impl MockInvoker {
        fn streaming(turns: Vec<Vec<LambdaStreamEvent>>, throttles: usize) -> Self {
            Self {
                captured: Mutex::new(Vec::new()),
                throttles_before_ok: AtomicUsize::new(throttles),
                invoke_attempts: AtomicUsize::new(0),
                first_chunk_delay: Duration::ZERO,
                stream_events: Mutex::new(turns),
                buffered_resp: Mutex::new(None),
                stream_dropped: Arc::new(AtomicBool::new(false)),
                flood_forever: false,
            }
        }

        fn buffered(resp: LambdaBufferedResponse) -> Self {
            Self {
                captured: Mutex::new(Vec::new()),
                throttles_before_ok: AtomicUsize::new(0),
                invoke_attempts: AtomicUsize::new(0),
                first_chunk_delay: Duration::ZERO,
                stream_events: Mutex::new(Vec::new()),
                buffered_resp: Mutex::new(Some(resp)),
                stream_dropped: Arc::new(AtomicBool::new(false)),
                flood_forever: false,
            }
        }
    }

    #[async_trait]
    impl LambdaInvoker for MockInvoker {
        async fn invoke_stream(
            &self,
            _function_arn: &str,
            payload: Vec<u8>,
        ) -> Result<mpsc::Receiver<LambdaStreamEvent>, InvokeError> {
            self.invoke_attempts.fetch_add(1, Ordering::SeqCst);
            let rem = self.throttles_before_ok.load(Ordering::SeqCst);
            if rem > 0 {
                self.throttles_before_ok
                    .store(rem.saturating_sub(1), Ordering::SeqCst);
                return Err(InvokeError::Throttled {
                    code: "TooManyRequestsException".to_owned(),
                    message: "cold wake".to_owned(),
                });
            }
            if let Ok(parsed) = serde_json::from_slice::<Value>(&payload)
                && let Ok(mut guard) = self.captured.lock()
            {
                guard.push(parsed);
            }
            let delay = self.first_chunk_delay;
            let dropped_flag = Arc::clone(&self.stream_dropped);
            let flood = self.flood_forever;
            let events = self
                .stream_events
                .lock()
                .ok()
                .and_then(|mut q| {
                    if q.is_empty() {
                        None
                    } else {
                        Some(q.remove(0))
                    }
                })
                .unwrap_or_default();
            let (tx, rx) = mpsc::channel(32);
            tokio::spawn(async move {
                if !delay.is_zero() {
                    tokio::select! {
                        () = tx.closed() => {
                            dropped_flag.store(true, Ordering::SeqCst);
                            return;
                        }
                        () = tokio::time::sleep(delay) => {}
                    }
                }
                if flood {
                    loop {
                        if tx
                            .send(LambdaStreamEvent::PayloadChunk(
                                b"data: {\"choices\":[]}\n\n".to_vec(),
                            ))
                            .await
                            .is_err()
                        {
                            dropped_flag.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    return;
                }
                for ev in events {
                    if tx.send(ev).await.is_err() {
                        dropped_flag.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            });
            Ok(rx)
        }

        async fn invoke_buffered(
            &self,
            _function_arn: &str,
            payload: Vec<u8>,
        ) -> Result<LambdaBufferedResponse, InvokeError> {
            self.invoke_attempts.fetch_add(1, Ordering::SeqCst);
            let rem = self.throttles_before_ok.load(Ordering::SeqCst);
            if rem > 0 {
                self.throttles_before_ok
                    .store(rem.saturating_sub(1), Ordering::SeqCst);
                return Err(InvokeError::Throttled {
                    code: "TooManyRequestsException".to_owned(),
                    message: "cold wake".to_owned(),
                });
            }
            if let Ok(parsed) = serde_json::from_slice::<Value>(&payload)
                && let Ok(mut guard) = self.captured.lock()
            {
                guard.push(parsed);
            }
            Ok(self
                .buffered_resp
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or(LambdaBufferedResponse {
                    payload: b"{}".to_vec(),
                    function_error: None,
                }))
        }
    }

    async fn raw_http_request(addr: SocketAddr, raw: &[u8]) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(raw).await.unwrap();
        stream.flush().await.unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).await.unwrap();
        String::from_utf8_lossy(&resp).into_owned()
    }

    #[test]
    fn project_openai_request_whitelists_fields_clamps_and_rejects_invalid() {
        let raw = json!({
            "model": "inkling-2-mini",
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 99_999,
            "temperature": 0.2,
            "top_p": 0.9,
            "reasoning_effort": "medium",
            "include_thinking": true,
            "use_prefix": true,
            "tool_choice": "auto",
            "parallel_tool_calls": true,
            "max_completion_tokens": 4096,
            "response_format": {"type": "json_object"},
            "stream_options": {"include_usage": true, "extra": "ignored"}
        });
        let projected =
            project_openai_request(&raw, "run-1", 1, true, Some("Project: test"), None).unwrap();
        assert_eq!(projected["max_tokens"], INFERENCE_MAX_TOKENS_CEILING);
        assert_eq!(projected["routing_query"], "Project: test");
        assert_eq!(projected["stream_options"], json!({"include_usage": true}));
        assert!(projected.get("tool_choice").is_none());
        assert!(projected.get("parallel_tool_calls").is_none());
        assert!(projected.get("max_completion_tokens").is_none());
        assert!(projected.get("response_format").is_none());

        let pinned = ["core_curated".to_owned(), "chunk_01".to_owned()];
        let turn2 =
            project_openai_request(&raw, "run-1", 2, true, Some("ignored"), Some(&pinned)).unwrap();
        assert_eq!(turn2["pinned_chunks"], json!(["core_curated", "chunk_01"]));
        assert!(turn2.get("routing_query").is_none());

        for bad in [
            json!("not-an-object"),
            json!({"messages": []}),
            json!({"messages": ["not-an-obj"]}),
            json!({"messages": [{"role": "user"}], "model": "   "}),
            json!({"messages": [{"role": "user"}], "tools": ["not-an-obj"]}),
            json!({"messages": [{"role": "user"}], "max_tokens": 0}),
            json!({"messages": [{"role": "user"}], "max_tokens": true}),
            json!({"messages": [{"role": "user"}], "temperature": true}),
            json!({"messages": [{"role": "user"}], "temperature": 2.5}),
            json!({"messages": [{"role": "user"}], "top_p": 0.0}),
            json!({"messages": [{"role": "user"}], "top_p": 1.1}),
            json!({"messages": [{"role": "user"}], "reasoning_effort": "ultra"}),
            json!({"messages": [{"role": "user"}], "include_thinking": "yes"}),
        ] {
            assert!(
                project_openai_request(&bad, "run-1", 1, true, None, None).is_err(),
                "expected projection failure for {bad}"
            );
        }
    }

    #[test]
    fn telemetry_collector_rejects_non_finite_and_negative_values() {
        let collector = InferenceTelemetryCollector::new();
        let mut pool = Map::new();
        pool.insert("cartridge_mode".to_owned(), json!("pool"));
        pool.insert("chunks".to_owned(), json!(["core_curated", "  ", "web_01"]));
        pool.insert("ttft_ms".to_owned(), json!(-5.0));
        pool.insert("decode_tok_s".to_owned(), json!(-1.0));
        pool.insert("active_vram_mib".to_owned(), json!(-10.0));
        collector.record_pool_telemetry(&pool);

        let summary = collector.to_summary().unwrap();
        assert_eq!(summary.cartridge_mode, InferenceCartridgeMode::Pool);
        assert_eq!(summary.routed_chunks, vec!["core_curated", "web_01"]);
        assert_eq!(summary.total_turns, 1);
        assert!(summary.avg_ttft_ms.is_none());
        assert!(summary.avg_decode_tok_s_x100.is_none());
        assert!(summary.peak_active_vram_mib.is_none());

        assert_eq!(round_to_u32(f64::NAN), 0);
        assert_eq!(round_to_u32(f64::NEG_INFINITY), 0);
        assert_eq!(round_to_u32(f64::INFINITY), u32::MAX);
        assert_eq!(round_to_u64(f64::NAN), 0);
        assert_eq!(round_to_u64(f64::INFINITY), u64::MAX);
    }

    #[test]
    fn passive_sse_inspector_discards_oversized_lines_and_recovers() {
        let collector = Arc::new(InferenceTelemetryCollector::new());
        let mut inspector = PassiveSseInspector::new(Arc::clone(&collector), 1);

        let huge = format!("data: {}\n", "x".repeat(MAX_SSE_INSPECT_LINE_BYTES + 128));
        inspector.feed(huge.as_bytes());
        inspector.feed(
            b"data: {\"choices\":[],\"pool\":{\"cartridge_mode\":\"pool\",\"chunks\":[\"c1\"],\"ttft_ms\":120.0}}\n\n",
        );
        inspector.flush();

        let summary = collector.to_summary().unwrap();
        assert_eq!(summary.routed_chunks, vec!["c1"]);
        assert_eq!(summary.avg_ttft_ms, Some(120));
    }

    #[test]
    fn synthesize_sse_emits_reasoning_content_tool_calls_usage_and_done() {
        let resp = json!({
            "id": "cmp-1",
            "model": "inkling-2-mini",
            "choices": [{
                "index": 0,
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "reasoning_content": "thinking...",
                    "content": "reading",
                    "tool_calls": [
                        {"id": "call_1", "type": "function", "function": {"name": "read", "arguments": "{}"}}
                    ]
                }
            }],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5},
            "pool": {"cartridge_mode": "pool", "chunks": ["core_curated"]}
        });
        let frames = synthesize_sse_from_completion(&resp);
        let joined: String = frames
            .iter()
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect();
        assert!(joined.contains("\"reasoning_content\":\"thinking...\""));
        assert!(joined.contains("\"content\":\"reading\""));
        assert!(joined.contains("\"index\":0"));
        assert!(joined.contains("\"finish_reason\":\"tool_calls\""));
        assert!(joined.contains("\"usage\":{\"completion_tokens\":5,\"prompt_tokens\":10}"));
        assert!(joined.ends_with("data: [DONE]\n\n"));
    }

    #[tokio::test]
    async fn streaming_proxy_pins_turn1_chunks_and_collects_telemetry() {
        let turn1_sse = concat!(
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"read\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prefix_tokens\":457754,\"prompt_tokens\":120,\"completion_tokens\":25,\"total_tokens\":145},\"pool\":{\"cartridge_mode\":\"pool\",\"chunks\":[\"core_curated\",\"web_01\"],\"ttft_ms\":210.5,\"decode_tok_s\":84.4,\"active_vram_mib\":463.8}}\n\n",
            "data: [DONE]\n\n"
        );
        let turn2_sse = concat!(
            "data: {\"id\":\"c2\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"id\":\"c2\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prefix_tokens\":457754,\"prompt_tokens\":840,\"completion_tokens\":75,\"total_tokens\":915},\"pool\":{\"cartridge_mode\":\"pool\",\"chunks\":[\"core_curated\",\"web_01\"],\"ttft_ms\":190.5,\"decode_tok_s\":86.0,\"active_vram_mib\":490.2}}\n\n",
            "data: [DONE]\n\n"
        );
        let invoker = Arc::new(MockInvoker::streaming(
            vec![
                vec![
                    LambdaStreamEvent::PayloadChunk(turn1_sse.as_bytes().to_vec()),
                    LambdaStreamEvent::InvokeComplete { error_code: None },
                ],
                vec![
                    LambdaStreamEvent::PayloadChunk(turn2_sse.as_bytes().to_vec()),
                    LambdaStreamEvent::InvokeComplete { error_code: None },
                ],
            ],
            0,
        ));
        let cfg =
            ProxyConfig::new(TEST_ARN, "run-e2e", Some("Project: test".to_owned()), true).unwrap();
        let proxy = LambdaOpenAiProxy::start(invoker.clone(), cfg)
            .await
            .unwrap();

        let body = r#"{"model":"inkling-2-mini","messages":[{"role":"user","content":"hello"}]}"#;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let r1 = raw_http_request(proxy.addr(), req.as_bytes()).await;
        assert!(r1.starts_with("HTTP/1.1 200 OK"));
        assert!(r1.contains("data: [DONE]"));

        let r2 = raw_http_request(proxy.addr(), req.as_bytes()).await;
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains("\"content\":\"done\""));

        let summary = proxy.shutdown().await.unwrap();
        assert_eq!(summary.cartridge_mode, InferenceCartridgeMode::Pool);
        assert_eq!(summary.routed_chunks, vec!["core_curated", "web_01"]);
        assert_eq!(summary.total_turns, 2);
        assert_eq!(summary.avg_ttft_ms, Some(201));
        assert_eq!(summary.avg_decode_tok_s_x100, Some(8_520));
        assert_eq!(summary.peak_active_vram_mib, Some(490));
        assert!(summary.inference_duration_ms.is_some());
        assert_eq!(summary.context_prefix_tokens, Some(457_754));
        assert_eq!(summary.peak_prompt_tokens, Some(840));
        assert_eq!(summary.total_completion_tokens, Some(100));

        let captured = invoker.captured.lock().unwrap();
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0]["turn"], 1);
        assert_eq!(captured[0]["routing_query"], "Project: test");
        assert_eq!(captured[1]["turn"], 2);
        assert_eq!(
            captured[1]["pinned_chunks"],
            json!(["core_curated", "web_01"])
        );
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn http_validation_errors_chunked_encoding_and_turn1_preservation() {
        let turn1_sse = concat!(
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"pool\":{\"cartridge_mode\":\"pool\",\"chunks\":[\"core_curated\",\"chunk_019\"]}}\n\n",
            "data: [DONE]\n\n"
        );
        let invoker = Arc::new(MockInvoker::streaming(
            vec![vec![
                LambdaStreamEvent::PayloadChunk(turn1_sse.as_bytes().to_vec()),
                LambdaStreamEvent::InvokeComplete { error_code: None },
            ]],
            0,
        ));
        let mut cfg = ProxyConfig::new(
            TEST_ARN,
            "run-http",
            Some("routing query must survive prior 400".to_owned()),
            true,
        )
        .unwrap();
        cfg.max_body_bytes = 512;

        // Zero keepalive interval or zero max_body_bytes rejected at start().
        let mut bad_cfg = cfg.clone();
        bad_cfg.keepalive_interval = Duration::ZERO;
        assert!(
            LambdaOpenAiProxy::start(invoker.clone(), bad_cfg)
                .await
                .is_err()
        );

        let proxy = LambdaOpenAiProxy::start(invoker.clone(), cfg)
            .await
            .unwrap();

        // 405 GET & HEAD (HEAD must omit response body).
        let get_resp = raw_http_request(
            proxy.addr(),
            b"GET /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await;
        assert!(get_resp.starts_with("HTTP/1.1 405 Method Not Allowed"));
        let head_resp = raw_http_request(
            proxy.addr(),
            b"HEAD /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await;
        assert!(head_resp.starts_with("HTTP/1.1 405 Method Not Allowed"));
        assert!(head_resp.ends_with("\r\n\r\n"));

        // 404 unknown path.
        let r404 = raw_http_request(
            proxy.addr(),
            b"POST /v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}",
        )
        .await;
        assert!(r404.starts_with("HTTP/1.1 404 Not Found"));

        // 411 missing Content-Length.
        let r411 = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await;
        assert!(r411.starts_with("HTTP/1.1 411 Length Required"));

        // 400 signed / conflicting Content-Length.
        let r_plus = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: +2\r\n\r\n{}",
        )
        .await;
        assert!(r_plus.starts_with("HTTP/1.1 400 Bad Request"));

        let r_conflict = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n{}",
        )
        .await;
        assert!(r_conflict.starts_with("HTTP/1.1 400 Bad Request"));

        // 413 oversized fixed & chunked bodies.
        let r413 = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 1024\r\n\r\n",
        )
        .await;
        assert!(r413.starts_with("HTTP/1.1 413 Payload Too Large"));

        let r413_chunked = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\n\r\n300\r\n",
        )
        .await;
        assert!(r413_chunked.starts_with("HTTP/1.1 413 Payload Too Large"));

        // 400 negative chunk size and malformed JSON and invalid request schema.
        let r_neg_chunk = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\n0\r\n\r\n",
        )
        .await;
        assert!(r_neg_chunk.starts_with("HTTP/1.1 400 Bad Request"));

        let r_bad_json = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 4\r\n\r\n{bad",
        )
        .await;
        assert!(r_bad_json.starts_with("HTTP/1.1 400 Bad Request"));

        let r_bad_req = raw_http_request(
            proxy.addr(),
            b"POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 15\r\n\r\n{\"messages\":[]}",
        )
        .await;
        assert!(r_bad_req.starts_with("HTTP/1.1 400 Bad Request"));

        // Valid chunked request with Expect: 100-continue, chunk extension, and trailer MUST still get turn=1 + routing_query!
        let chunk_body = r#"{"messages":[{"role":"user","content":"chunked hello"}]}"#;
        let framed = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nExpect: 100-continue\r\nTransfer-Encoding: chunked\r\n\r\n{:x};ext=1\r\n{}\r\n0\r\nX-Trailer: ok\r\n\r\n",
            chunk_body.len(),
            chunk_body
        );
        let r_ok = raw_http_request(proxy.addr(), framed.as_bytes()).await;
        assert!(r_ok.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK"));
        assert!(r_ok.contains("data: [DONE]"));

        let summary = proxy.shutdown().await.unwrap();
        assert_eq!(summary.routed_chunks, vec!["core_curated", "chunk_019"]);
        let captured = invoker.captured.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0]["turn"], 1);
        assert_eq!(
            captured[0]["routing_query"],
            "routing query must survive prior 400"
        );
    }

    #[tokio::test]
    async fn keepalive_429_retry_and_mid_stream_error_boundary_framing() {
        // 1. Slow first chunk + 1 throttle triggers `: keepalive\n\n` and recovers on retry.
        let mut invoker_retry = MockInvoker::streaming(
            vec![vec![
                LambdaStreamEvent::PayloadChunk(b"data: {\"id\":\"partial\"".to_vec()),
                LambdaStreamEvent::InvokeComplete {
                    error_code: Some("Runtime.Timeout".to_owned()),
                },
            ]],
            1,
        );
        invoker_retry.first_chunk_delay = Duration::from_millis(80);
        let invoker_retry = Arc::new(invoker_retry);

        let mut cfg = ProxyConfig::new(TEST_ARN, "run-retry", None, true).unwrap();
        cfg.keepalive_interval = Duration::from_millis(30);
        cfg.retry_max_duration = Duration::from_secs(5);
        let proxy = LambdaOpenAiProxy::start(invoker_retry.clone(), cfg)
            .await
            .unwrap();

        let body = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let resp = raw_http_request(proxy.addr(), req.as_bytes()).await;
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains(": keepalive\n\n"));
        assert!(resp.contains("\n\ndata: {\"error\":"));
        assert!(resp.contains("Runtime.Timeout"));
        assert_eq!(invoker_retry.invoke_attempts.load(Ordering::SeqCst), 2);
        let _ = proxy.shutdown().await;

        // 2. Retry exhaustion emits sanitized SSE error frame.
        let invoker_exhaust = Arc::new(MockInvoker::streaming(Vec::new(), 10));
        let mut cfg_exhaust = ProxyConfig::new(TEST_ARN, "run-exhaust", None, true).unwrap();
        cfg_exhaust.retry_max_duration = Duration::ZERO;
        let proxy_exhaust = LambdaOpenAiProxy::start(invoker_exhaust, cfg_exhaust)
            .await
            .unwrap();
        let resp_exhaust = raw_http_request(proxy_exhaust.addr(), req.as_bytes()).await;
        assert!(resp_exhaust.contains("TooManyRequestsException"));
        let _ = proxy_exhaust.shutdown().await;
    }

    #[tokio::test]
    async fn client_disconnect_cancels_flooding_stream_without_deadlock() {
        let mut invoker = MockInvoker::streaming(Vec::new(), 0);
        invoker.flood_forever = true;
        let invoker = Arc::new(invoker);
        let cfg = ProxyConfig::new(TEST_ARN, "run-cancel", None, true).unwrap();
        let proxy = LambdaOpenAiProxy::start(invoker.clone(), cfg)
            .await
            .unwrap();

        let body = r#"{"messages":[{"role":"user","content":"hi"}]}"#;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut stream = TcpStream::connect(proxy.addr()).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let mut header_buf = [0u8; 64];
        let _ = stream.read(&mut header_buf).await;
        drop(stream);

        let started = Instant::now();
        let _ = proxy.shutdown().await;
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(invoker.stream_dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn streaming_proxy_does_not_double_count_multiple_usage_chunks_in_single_turn() {
        let turn1_sse = concat!(
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hi\"}}],\"usage\":{\"prefix_tokens\":400000,\"prompt_tokens\":100,\"completion_tokens\":10}}\n\n",
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prefix_tokens\":457754,\"prompt_tokens\":120,\"completion_tokens\":25,\"total_tokens\":145},\"pool\":{\"cartridge_mode\":\"pool\",\"chunks\":[\"core_curated\"],\"ttft_ms\":200.0,\"decode_tok_s\":80.0,\"active_vram_mib\":450.0}}\n\n",
            "data: [DONE]\n\n"
        );
        let invoker = Arc::new(MockInvoker::streaming(
            vec![vec![
                LambdaStreamEvent::PayloadChunk(turn1_sse.as_bytes().to_vec()),
                LambdaStreamEvent::InvokeComplete { error_code: None },
            ]],
            0,
        ));
        let cfg = ProxyConfig::new(TEST_ARN, "run-multi-usage", None, true).unwrap();
        let proxy = LambdaOpenAiProxy::start(invoker, cfg).await.unwrap();
        let body = r#"{"model":"inkling-2-mini","messages":[{"role":"user","content":"hi"}]}"#;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let resp = raw_http_request(proxy.addr(), req.as_bytes()).await;
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        let summary = proxy.shutdown().await.unwrap();
        assert_eq!(summary.context_prefix_tokens, Some(457_754));
        assert_eq!(summary.peak_prompt_tokens, Some(120));
        // Final turn usage (25), NOT 10 + 25 = 35.
        assert_eq!(summary.total_completion_tokens, Some(25));
    }

    #[tokio::test]
    async fn buffered_fallback_success_and_function_error() {
        let resp_json = json!({
            "id": "buf-1",
            "model": "inkling-2-mini",
            "choices": [{
                "index": 0,
                "finish_reason": "stop",
                "message": {"role": "assistant", "content": "hello buffered"}
            }],
            "usage": {
                "prefix_tokens": 457_754,
                "prompt_tokens": 512,
                "completion_tokens": 88,
                "total_tokens": 600
            },
            "pool": {
                "cartridge_mode": "pool",
                "chunks": ["core_curated"],
                "ttft_ms": 150.0,
                "decode_tok_s": 88.0,
                "active_vram_mib": 450.0
            }
        });
        let invoker = Arc::new(MockInvoker::buffered(LambdaBufferedResponse {
            payload: serde_json::to_vec(&resp_json).unwrap(),
            function_error: None,
        }));
        let cfg = ProxyConfig::new(TEST_ARN, "run-buf", None, false).unwrap();
        let proxy = LambdaOpenAiProxy::start(invoker, cfg).await.unwrap();
        let body = r#"{"model":"inkling-2-mini","messages":[{"role":"user","content":"hi"}]}"#;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let resp = raw_http_request(proxy.addr(), req.as_bytes()).await;
        assert!(resp.contains("hello buffered"));
        assert!(resp.contains("data: [DONE]"));
        let tel = proxy.shutdown().await.unwrap();
        assert_eq!(tel.total_turns, 1);
        assert!(tel.inference_duration_ms.is_some());
        assert_eq!(tel.context_prefix_tokens, Some(457_754));
        assert_eq!(tel.peak_prompt_tokens, Some(512));
        assert_eq!(tel.total_completion_tokens, Some(88));

        // Buffered FunctionError surfaces sanitized SSE error frame.
        let err_invoker = Arc::new(MockInvoker::buffered(LambdaBufferedResponse {
            payload: b"{\"errorMessage\":\"boom\"}".to_vec(),
            function_error: Some("Unhandled".to_owned()),
        }));
        let cfg2 = ProxyConfig::new(TEST_ARN, "run-buf-err", None, false).unwrap();
        let proxy2 = LambdaOpenAiProxy::start(err_invoker, cfg2).await.unwrap();
        let resp2 = raw_http_request(proxy2.addr(), req.as_bytes()).await;
        assert!(resp2.contains("Unhandled"));
        let _ = proxy2.shutdown().await;
    }
}
