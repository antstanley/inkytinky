/**
 * Typed same-origin `/api/v1/*` HTTP client validating every response with `valibot`.
 *
 * Returns explicit `Result<T, AppError>` values and applies `API_REQUEST_TIMEOUT_MS_MAX`.
 */

import * as v from 'valibot';
import { invariant } from '#lib/assert.ts';
import { API_REQUEST_TIMEOUT_MS_MAX, PRESIGN_BATCH_ITEMS_MAX } from '#lib/limits.ts';
import {
  type AppError,
  type BatchPresignResponse,
  BatchPresignResponseSchema,
  CorpusPathSchema,
  ErrorEnvelopeSchema,
  type HealthResponse,
  HealthResponseSchema,
  type IndexStatusResponse,
  IndexStatusResponseSchema,
  type PresignResponse,
  PresignResponseSchema,
  type ProjectArchitecture,
  type ProjectDetailResponse,
  ProjectDetailResponseSchema,
  type ProjectForge,
  type ProjectListResponse,
  ProjectListResponseSchema,
  type ProjectMatrixResponse,
  ProjectMatrixResponseSchema,
  ProjectSlugSchema,
  type ProjectStatus,
  type Result,
  type SubmitProjectResponse,
  SubmitProjectResponseSchema,
  VersionHintSchema,
  err,
  ok,
} from '#lib/schemas.ts';

/** Optional dependency injection for tests (deterministic fetch & cancellation signal). */
export interface ApiRequestOptions {
  readonly fetch?: typeof globalThis.fetch;
  readonly signal?: AbortSignal;
}

/** Calls `GET /api/v1/health`. */
export function getHealth(options?: ApiRequestOptions): Promise<Result<HealthResponse, AppError>> {
  return requestJson('/api/v1/health', { method: 'GET' }, HealthResponseSchema, options);
}

/** Calls `GET /api/v1/index/status`. */
export function getIndexStatus(
  options?: ApiRequestOptions,
): Promise<Result<IndexStatusResponse, AppError>> {
  return requestJson('/api/v1/index/status', { method: 'GET' }, IndexStatusResponseSchema, options);
}

/** Calls `GET /api/v1/documents/presign?path=...[&v=...]`. */
export async function presignDocument(
  path: string,
  versionHint?: string,
  options?: ApiRequestOptions,
): Promise<Result<PresignResponse, AppError>> {
  const checkedPath = v.safeParse(CorpusPathSchema, path);
  if (!checkedPath.success) {
    return err({ code: 'invalid_path', message: `Invalid corpus path: ${path}` });
  }
  const params = new URLSearchParams({ path: checkedPath.output });
  if (versionHint !== undefined) {
    const checkedHint = v.safeParse(VersionHintSchema, versionHint);
    if (!checkedHint.success) {
      return err({ code: 'invalid_request', message: 'Invalid 16-hex version_hint' });
    }
    params.set('v', checkedHint.output);
  }
  return requestJson(
    `/api/v1/documents/presign?${params.toString()}`,
    { method: 'GET' },
    PresignResponseSchema,
    options,
  );
}

/**
 * Calls `POST /api/v1/documents/presign` for `1..=20` corpus documents.
 * @public
 */
export async function presignBatch(
  items: readonly { readonly path: string; readonly version_hint?: string }[],
  options?: ApiRequestOptions,
): Promise<Result<BatchPresignResponse, AppError>> {
  if (items.length === 0 || items.length > PRESIGN_BATCH_ITEMS_MAX) {
    return err({
      code: 'invalid_request',
      message: `Batch presign requires 1..=${PRESIGN_BATCH_ITEMS_MAX} items`,
    });
  }
  return requestJson(
    '/api/v1/documents/presign',
    {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ items }),
    },
    BatchPresignResponseSchema,
    options,
  );
}

/** Query filters for `GET /api/v1/projects`. */
export interface ProjectListFilterParams {
  readonly architectures?: readonly ProjectArchitecture[];
  readonly forge?: ProjectForge;
  readonly status?: ProjectStatus;
  readonly q?: string;
}

/** Calls `GET /api/v1/projects`. */
export function listProjects(
  filters?: ProjectListFilterParams,
  options?: ApiRequestOptions,
): Promise<Result<ProjectListResponse, AppError>> {
  const params = new URLSearchParams();
  if (filters?.architectures !== undefined && filters.architectures.length > 0) {
    params.set('arch', filters.architectures.join(','));
  }
  if (filters?.forge !== undefined) {
    params.set('forge', filters.forge);
  }
  if (filters?.status !== undefined) {
    params.set('status', filters.status);
  }
  if (filters?.q !== undefined && filters.q.trim().length > 0) {
    params.set('q', filters.q.trim());
  }
  const suffix = params.size > 0 ? `?${params.toString()}` : '';
  return requestJson(
    `/api/v1/projects${suffix}`,
    { method: 'GET' },
    ProjectListResponseSchema,
    options,
  );
}

/** Calls `GET /api/v1/projects/matrix[?arch=...]`. */
export function getProjectMatrix(
  architectures?: readonly ProjectArchitecture[],
  options?: ApiRequestOptions,
): Promise<Result<ProjectMatrixResponse, AppError>> {
  const params = new URLSearchParams();
  if (architectures !== undefined && architectures.length > 0) {
    params.set('arch', architectures.join(','));
  }
  const suffix = params.size > 0 ? `?${params.toString()}` : '';
  return requestJson(
    `/api/v1/projects/matrix${suffix}`,
    { method: 'GET' },
    ProjectMatrixResponseSchema,
    options,
  );
}

/** Calls `GET /api/v1/projects/{slug}`. */
export async function getProject(
  slug: string,
  options?: ApiRequestOptions,
): Promise<Result<ProjectDetailResponse, AppError>> {
  const checked = v.safeParse(ProjectSlugSchema, slug);
  if (!checked.success) {
    return err({ code: 'invalid_request', message: `Invalid project slug: ${slug}` });
  }
  return requestJson(
    `/api/v1/projects/${encodeURIComponent(checked.output)}`,
    { method: 'GET' },
    ProjectDetailResponseSchema,
    options,
  );
}

/** Calls `POST /api/v1/projects`. */
export function submitProject(
  repoUrl: string,
  options?: ApiRequestOptions,
): Promise<Result<SubmitProjectResponse, AppError>> {
  return requestJson(
    '/api/v1/projects',
    {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ repo_url: repoUrl.trim() }),
    },
    SubmitProjectResponseSchema,
    options,
  );
}

async function requestJson<S extends v.BaseSchema<unknown, unknown, v.BaseIssue<unknown>>>(
  url: string,
  init: RequestInit,
  schema: S,
  options?: ApiRequestOptions,
): Promise<Result<v.InferOutput<S>, AppError>> {
  invariant(url.startsWith('/api/v1/'), 'portal API requests must stay same-origin under /api/v1/');
  const fetchFn = options?.fetch ?? globalThis.fetch;
  const timeoutSignal = AbortSignal.timeout(API_REQUEST_TIMEOUT_MS_MAX);
  const signal = options?.signal ? AbortSignal.any([options.signal, timeoutSignal]) : timeoutSignal;

  let response: Response;
  try {
    response = await fetchFn(url, { ...init, signal, cache: 'no-store' });
  } catch (caught: unknown) {
    return err({
      code: 'upstream_error',
      message: `Network request to ${url} failed: ${caught instanceof Error ? caught.message : String(caught)}`,
    });
  }

  let parsedBody: unknown;
  try {
    parsedBody = await response.json();
  } catch {
    return err({
      code: response.ok ? 'internal_error' : 'upstream_error',
      message: `API endpoint ${url} returned non-JSON body (HTTP ${response.status})`,
      status: response.status,
    });
  }

  if (!response.ok) {
    const env = v.safeParse(ErrorEnvelopeSchema, parsedBody);
    if (env.success) {
      const appErr: AppError = {
        code: env.output.code,
        message: env.output.message,
        status: response.status,
        ...(env.output.request_id !== undefined ? { request_id: env.output.request_id } : {}),
        ...(env.output.details !== undefined ? { details: env.output.details } : {}),
      };
      return err(appErr);
    }
    return err({
      code: response.status === 404 ? 'not_found' : 'upstream_error',
      message: `API request failed with HTTP ${response.status}`,
      status: response.status,
    });
  }

  const checked = v.safeParse(schema, parsedBody);
  if (!checked.success) {
    return err({
      code: 'internal_error',
      message: `API response violated schema: ${checked.issues[0]?.message ?? 'unknown mismatch'}`,
      status: response.status,
    });
  }
  return ok(checked.output);
}
