/**
 * Valibot boundary schemas mirroring `.specs/canonical-types.schema.json` and
 * `.specs/portal/specs/canonical-types.schema.json` with canonical `snake_case` wire keys.
 */

import * as v from 'valibot';
import {
  CORPUS_PATH_BYTES_MAX,
  PRESIGN_BATCH_ITEMS_MAX,
  PROJECTS_LIST_MAX,
  PROJECT_RECENT_RUNS_MAX,
  PROJECT_SLUG_BYTES_MAX,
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

const HttpsUrlSchema = v.pipe(
  v.string(),
  v.regex(/^https:\/\/\S+$/),
  v.check((s) => !containsControlChar(s), 'HTTPS URL must not contain ASCII control characters'),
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
  readonly details?: Record<string, unknown>;
}

/** Allowlisted Git hosting forges for tracked Inkling projects. */
export const ProjectForgeSchema = v.picklist(['github', 'gitlab', 'bitbucket', 'tangled']);
export type ProjectForge = v.InferOutput<typeof ProjectForgeSchema>;

/** Deterministic URL-safe project slug. */
export const ProjectSlugSchema = v.pipe(
  v.string(),
  v.minLength(3),
  v.maxLength(PROJECT_SLUG_BYTES_MAX),
  v.regex(/^[a-z0-9][a-z0-9-]{1,126}[a-z0-9]$/),
);

/** Project assessment lifecycle status. */
export const ProjectStatusSchema = v.picklist([
  'queued',
  'verifying',
  'assessing',
  'ready',
  'rejected',
  'failed',
]);
export type ProjectStatus = v.InferOutput<typeof ProjectStatusSchema>;

/** Canonical compute platform / architecture label. */
export const ProjectArchitectureSchema = v.picklist([
  'cuda',
  'metal',
  'cpu',
  'vulkan',
  'webgpu',
  'rocm',
  'tpu',
  'mlx',
  'other',
]);
export type ProjectArchitecture = v.InferOutput<typeof ProjectArchitectureSchema>;

/** Matrix axis category. */
const MatrixDimensionKindSchema = v.picklist(['technique', 'feature', 'method', 'research']);
export type MatrixDimensionKind = v.InferOutput<typeof MatrixDimensionKindSchema>;

/** Assessment trigger source. */
const AssessmentTriggerSchema = v.picklist(['submission', 'daily_refresh', 'manual']);

/** 40-char lowercase hex git commit SHA. */
const GitCommitShaSchema = v.pipe(v.string(), v.regex(/^[0-9a-f]{40}$/));

/** Full canonical DynamoDB `ProjectRecord`. */
const ProjectRecordSchema = v.strictObject({
  slug: ProjectSlugSchema,
  display_name: NonEmptyStringSchema,
  summary: v.optional(NonEmptyStringSchema),
  forge: ProjectForgeSchema,
  canonical_repo_url: HttpsUrlSchema,
  clone_url: HttpsUrlSchema,
  default_branch: v.optional(NonEmptyStringSchema),
  last_assessed_commit: v.optional(GitCommitShaSchema),
  latest_seen_commit: v.optional(GitCommitShaSchema),
  corpus_path: v.optional(CorpusPathSchema),
  source_hash: v.optional(ContentHashSchema),
  status: ProjectStatusSchema,
  status_reason: v.optional(NonEmptyStringSchema),
  assessment_lease_run_id: v.optional(NonEmptyStringSchema),
  assessment_lease_expires_at: v.optional(TimestampSchema),
  architectures: v.array(ProjectArchitectureSchema),
  techniques: v.array(NonEmptyStringSchema),
  features: v.array(NonEmptyStringSchema),
  methods: v.array(NonEmptyStringSchema),
  research_refs: v.array(CorpusPathSchema),
  primary_language: v.optional(NonEmptyStringSchema),
  license: v.optional(NonEmptyStringSchema),
  submitted_at: TimestampSchema,
  last_checked_at: v.optional(TimestampSchema),
  last_assessed_at: v.optional(TimestampSchema),
  updated_at: TimestampSchema,
  assessment_count: v.pipe(v.number(), v.integer(), v.minValue(0)),
});

/** Compact project summary used in directory and matrix views. */
const ProjectSummarySchema = v.strictObject({
  slug: ProjectSlugSchema,
  display_name: NonEmptyStringSchema,
  summary: v.optional(NonEmptyStringSchema),
  forge: ProjectForgeSchema,
  canonical_repo_url: HttpsUrlSchema,
  corpus_path: v.optional(CorpusPathSchema),
  status: ProjectStatusSchema,
  architectures: v.array(ProjectArchitectureSchema),
  techniques: v.array(NonEmptyStringSchema),
  features: v.array(NonEmptyStringSchema),
  methods: v.array(NonEmptyStringSchema),
  research_refs: v.array(CorpusPathSchema),
  primary_language: v.optional(NonEmptyStringSchema),
  last_assessed_commit: v.optional(GitCommitShaSchema),
  last_assessed_at: v.optional(TimestampSchema),
  updated_at: TimestampSchema,
});
export type ProjectSummary = v.InferOutput<typeof ProjectSummarySchema>;

/** Per-architecture count summary. */
const ArchitectureCountSchema = v.strictObject({
  architecture: ProjectArchitectureSchema,
  count: v.pipe(v.number(), v.integer(), v.minValue(0)),
});

/** Cartridge loading strategy inside `inky-lambda-gpu-prod`. */
const InferenceCartridgeModeSchema = v.picklist(['pool', 'monolithic', 'none']);

/** Optional aggregate GPU inference telemetry attached to an assessment run. */
const AssessmentInferenceTelemetrySchema = v.strictObject({
  cartridge_mode: InferenceCartridgeModeSchema,
  routed_chunks: v.pipe(v.array(NonEmptyStringSchema), v.maxLength(8)),
  total_turns: v.pipe(v.number(), v.integer(), v.minValue(1)),
  avg_ttft_ms: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  avg_decode_tok_s_x100: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  peak_active_vram_mib: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  inference_duration_ms: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  context_prefix_tokens: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  peak_prompt_tokens: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  total_completion_tokens: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  estimated_cost_micro_usd: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  inference_platform: v.optional(v.pipe(NonEmptyStringSchema, v.maxLength(256))),
});

/** Audit record for one verification or assessment run. */
const AssessmentRunSummarySchema = v.strictObject({
  run_id: NonEmptyStringSchema,
  slug: ProjectSlugSchema,
  trigger: AssessmentTriggerSchema,
  status: ProjectStatusSchema,
  commit_sha: v.optional(GitCommitShaSchema),
  duration_ms: v.optional(v.pipe(v.number(), v.integer(), v.minValue(0))),
  error_code: v.optional(ErrorCodeSchema),
  message: v.optional(NonEmptyStringSchema),
  started_at: TimestampSchema,
  completed_at: v.optional(TimestampSchema),
  inference_telemetry: v.optional(AssessmentInferenceTelemetrySchema),
});

/** Response payload for `GET /api/v1/projects`. */
export const ProjectListResponseSchema = v.strictObject({
  projects: v.pipe(v.array(ProjectSummarySchema), v.maxLength(PROJECTS_LIST_MAX)),
  total_count: v.pipe(v.number(), v.integer(), v.minValue(0)),
  architectures: v.array(ArchitectureCountSchema),
  generated_at: TimestampSchema,
});
export type ProjectListResponse = v.InferOutput<typeof ProjectListResponseSchema>;

/** Response payload for `GET /api/v1/projects/{slug}`. */
export const ProjectDetailResponseSchema = v.strictObject({
  project: ProjectRecordSchema,
  recent_runs: v.pipe(v.array(AssessmentRunSummarySchema), v.maxLength(PROJECT_RECENT_RUNS_MAX)),
});
export type ProjectDetailResponse = v.InferOutput<typeof ProjectDetailResponseSchema>;

/** One technique/feature/method/research axis row in the Home ecosystem matrix. */
const MatrixDimensionSchema = v.strictObject({
  id: NonEmptyStringSchema,
  kind: MatrixDimensionKindSchema,
  label: NonEmptyStringSchema,
  corpus_path: v.optional(CorpusPathSchema),
  project_count: v.pipe(v.number(), v.integer(), v.minValue(1)),
});

/** Sparse cell coordinate in the Home ecosystem matrix. */
const MatrixCellSchema = v.strictObject({
  project_slug: ProjectSlugSchema,
  dimension_id: NonEmptyStringSchema,
});

/** Response payload for `GET /api/v1/projects/matrix`. */
export const ProjectMatrixResponseSchema = v.strictObject({
  projects: v.pipe(v.array(ProjectSummarySchema), v.maxLength(PROJECTS_LIST_MAX)),
  architectures: v.array(ArchitectureCountSchema),
  dimensions: v.array(MatrixDimensionSchema),
  cells: v.array(MatrixCellSchema),
  selected_architectures: v.array(ProjectArchitectureSchema),
  generated_at: TimestampSchema,
});
export type ProjectMatrixResponse = v.InferOutput<typeof ProjectMatrixResponseSchema>;

/** Response payload for `POST /api/v1/projects`. */
export const SubmitProjectResponseSchema = v.strictObject({
  project: ProjectRecordSchema,
  already_existed: v.boolean(),
});
export type SubmitProjectResponse = v.InferOutput<typeof SubmitProjectResponseSchema>;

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
