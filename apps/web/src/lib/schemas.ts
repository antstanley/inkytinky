/**
 * Valibot boundary schemas mirroring `.specs/canonical-types.schema.json` and
 * `.specs/portal/specs/canonical-types.schema.json` with canonical `snake_case` wire keys.
 */

import * as v from 'valibot';
import {
  CORPUS_PATH_BYTES_MAX,
  PRESIGN_BATCH_ITEMS_MAX,
  PUBLIC_MANIFEST_URL,
} from '#lib/limits.ts';

const NonEmptyStringSchema = v.pipe(
  v.string(),
  v.check((s) => /\S/.test(s), 'must contain at least one non-whitespace character'),
);

const TimestampSchema = v.pipe(
  v.string(),
  v.regex(/^\d{4}-\d{2}-\d{2}[Tt]\d{2}:\d{2}:\d{2}(\.\d+)?([Zz]|[+-]\d{2}:\d{2})$/),
  v.check((s) => !Number.isNaN(Date.parse(s)), 'invalid calendar timestamp'),
);

const AbsoluteUrlSchema = v.pipe(
  v.string(),
  v.regex(/^[a-z][a-z0-9+.-]*:\/\/\S+$/),
  v.check((s) => !containsControlChar(s), 'URL must not contain ASCII control characters'),
);

/** Returns `true` if `raw` contains percent-encoded '.', '/', '\\', or NUL smuggling sequences. */
function containsEncodedTraversal(raw: string): boolean {
  return /%(2e|2f|5c|00)/i.test(raw);
}

/** Returns `true` if `raw` contains ASCII C0 control characters or DEL. */
function containsControlChar(raw: string): boolean {
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      return true;
    }
  }
  return false;
}

/** Validated POSIX relative corpus `.md` path enforcing positive and negative space bounds. */
export const CorpusPathSchema = v.pipe(
  v.string(),
  v.minLength(4),
  v.check(
    (s) => new TextEncoder().encode(s).byteLength <= CORPUS_PATH_BYTES_MAX,
    `path exceeds ${CORPUS_PATH_BYTES_MAX} UTF-8 bytes`,
  ),
  v.check(
    (s) =>
      s.endsWith('.md') &&
      !s.startsWith('/') &&
      !s.endsWith('/') &&
      !s.includes('\\') &&
      !s.includes('//') &&
      !containsControlChar(s) &&
      !containsEncodedTraversal(s) &&
      s.split('/').every((seg) => seg.length > 0 && seg !== '.' && seg !== '..') &&
      s.split('/').at(-1) !== '.md',
    'invalid normalized POSIX .md corpus path',
  ),
);
export type CorpusPath = v.InferOutput<typeof CorpusPathSchema>;

/** 16-character lowercase hexadecimal BLAKE3 prefix for CloudFront `?v=` cache busting. */
export const VersionHintSchema = v.pipe(v.string(), v.regex(/^[0-9a-f]{16}$/));
export type VersionHint = v.InferOutput<typeof VersionHintSchema>;

/** Algorithm-qualified BLAKE3 digest (`blake3:<64-lowercase-hex>`). */
export const ContentHashSchema = v.pipe(v.string(), v.regex(/^blake3:[0-9a-f]{64}$/));
export type ContentHash = v.InferOutput<typeof ContentHashSchema>;

/** Stable machine-readable error codes shared across Rust API, indexer, and SPA. */
const ErrorCodeSchema = v.picklist([
  'invalid_request',
  'invalid_path',
  'not_found',
  'forbidden',
  'method_not_allowed',
  'payload_too_large',
  'rate_limited',
  'index_not_ready',
  'conflict',
  'upstream_error',
  'internal_error',
]);
export type ErrorCode = v.InferOutput<typeof ErrorCodeSchema>;

/** Canonical API error envelope. */
export const ErrorEnvelopeSchema = v.strictObject({
  code: ErrorCodeSchema,
  message: NonEmptyStringSchema,
  request_id: v.optional(NonEmptyStringSchema),
  details: v.optional(v.record(v.string(), v.unknown())),
});

/** Liveness response from `GET /api/v1/health`. */
export const HealthResponseSchema = v.strictObject({
  status: v.literal('ok'),
  service: NonEmptyStringSchema,
  version: NonEmptyStringSchema,
  checked_at: TimestampSchema,
});
export type HealthResponse = v.InferOutput<typeof HealthResponseSchema>;

/** Compact mirror of `okf-search` `VersionVector`. */
const IndexVersionSummarySchema = v.strictObject({
  okf_profile: NonEmptyStringSchema,
  parser_extraction: v.pipe(v.number(), v.integer(), v.minValue(1)),
  metadata_policy: v.pipe(v.number(), v.integer(), v.minValue(1)),
  analyzer_chunker: v.pipe(v.number(), v.integer(), v.minValue(1)),
  snapshot_format: v.pipe(v.number(), v.integer(), v.minValue(1)),
  wire_schema: v.pipe(v.number(), v.integer(), v.minValue(1)),
});

/** Public status summary returned by `GET /api/v1/index/status`. */
export const IndexStatusResponseSchema = v.strictObject({
  manifest_url: v.literal(PUBLIC_MANIFEST_URL),
  manifest_etag: NonEmptyStringSchema,
  generation_id: NonEmptyStringSchema,
  published_at: TimestampSchema,
  shard_count: v.pipe(
    v.number(),
    v.integer(),
    v.minValue(1),
    v.maxValue(256),
    v.check((n) => (n & (n - 1)) === 0, 'shard_count must be a power of two'),
  ),
  meta_shards: v.pipe(v.number(), v.integer(), v.minValue(1), v.maxValue(256)),
  regions_shards: v.pipe(v.number(), v.integer(), v.minValue(1), v.maxValue(256)),
  document_count: v.pipe(v.number(), v.integer(), v.minValue(0)),
  concept_count: v.pipe(v.number(), v.integer(), v.minValue(0)),
  versions: IndexVersionSummarySchema,
});
export type IndexStatusResponse = v.InferOutput<typeof IndexStatusResponseSchema>;

/** Single CloudFront signed URL response returned by `GET /api/v1/documents/presign`. */
export const PresignResponseSchema = v.strictObject({
  path: CorpusPathSchema,
  url: AbsoluteUrlSchema,
  expires_at: TimestampSchema,
  ttl_seconds: v.pipe(v.number(), v.integer(), v.minValue(30), v.maxValue(900)),
  content_length: v.pipe(v.number(), v.integer(), v.minValue(0)),
  etag: NonEmptyStringSchema,
  version_hint: v.optional(VersionHintSchema),
});
export type PresignResponse = v.InferOutput<typeof PresignResponseSchema>;

/** Per-document item inside `BatchPresignResponse`. */
const BatchPresignItemSchema = v.strictObject({
  path: NonEmptyStringSchema,
  status: v.picklist(['ok', 'not_found', 'invalid_path']),
  signed: v.optional(PresignResponseSchema),
  error: v.optional(ErrorEnvelopeSchema),
});

/** Batch presign response returned by `POST /api/v1/documents/presign`. */
export const BatchPresignResponseSchema = v.strictObject({
  items: v.pipe(
    v.array(BatchPresignItemSchema),
    v.minLength(1),
    v.maxLength(PRESIGN_BATCH_ITEMS_MAX),
  ),
  issued_at: TimestampSchema,
});
export type BatchPresignResponse = v.InferOutput<typeof BatchPresignResponseSchema>;

/** Progressive browser `okf-search-wasm` hydration stage. */
const HydrationStageSchema = v.picklist([
  'idle',
  'loading_manifest',
  'meta_ready',
  'regions_ready',
  'error',
]);
export type HydrationStage = v.InferOutput<typeof HydrationStageSchema>;

/** Typed Web Worker RPC command sent from UI main thread to `okf.worker.ts`. */
export const WorkerRpcRequestSchema = v.strictObject({
  id: v.pipe(v.number(), v.integer(), v.minValue(1)),
  op: v.picklist([
    'init_index',
    'reload_index',
    'lookup',
    'search',
    'relations',
    'status',
    'diagnostics',
    'dispose',
  ]),
  payload: v.record(v.string(), v.unknown()),
});
export type WorkerRpcRequest = v.InferOutput<typeof WorkerRpcRequestSchema>;

/** Typed Web Worker RPC response or unsolicited stage broadcast. */
export const WorkerRpcResponseSchema = v.strictObject({
  kind: v.picklist(['stage_update', 'ok', 'error']),
  id: v.optional(v.pipe(v.number(), v.integer(), v.minValue(1))),
  stage: v.optional(HydrationStageSchema),
  loaded_shards: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  total_shards: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  data: v.optional(v.unknown()),
  error: v.optional(ErrorEnvelopeSchema),
});
export type WorkerRpcResponse = v.InferOutput<typeof WorkerRpcResponseSchema>;

/** Discriminated application error returned across API, worker, and loader boundaries. */
export interface AppError {
  readonly code: ErrorCode;
  readonly message: string;
  readonly status?: number;
  readonly request_id?: string;
}

/** Explicit Result union so expected boundary errors never escape as untyped exceptions. */
export type Result<T, E = AppError> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly error: E };

/** Helper constructing a successful `Result`. */
export function ok<T>(value: T): Result<T, never> {
  return { ok: true, value };
}

/** Helper constructing a failed `Result`. */
export function err<E>(error: E): Result<never, E> {
  return { ok: false, error };
}
