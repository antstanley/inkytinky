/**
 * Server-side typed client for calling the portal Rust API (`api-lambda` behind API Gateway
 * HTTP API v2 in AWS, or `portal-dev` locally) and rendering corpus Markdown documents during SSR.
 */

import { GetSecretValueCommand, SecretsManagerClient } from '@aws-sdk/client-secrets-manager';
import * as v from 'valibot';
import type { ProjectListFilterParams } from '#lib/api/client.ts';
import { API_REQUEST_TIMEOUT_MS_MAX, SIGNED_DOC_FETCH_TIMEOUT_MS_MAX } from '#lib/limits.ts';
import { splitFrontmatter } from '#lib/markdown/frontmatter.ts';
import { verifyContentHash } from '#lib/markdown/integrity.ts';
import type { LoadedDocument } from '#lib/markdown/loader.ts';
import {
  type AppError,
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
  type ProjectListResponse,
  ProjectListResponseSchema,
  type ProjectMatrixResponse,
  ProjectMatrixResponseSchema,
  ProjectSlugSchema,
  type Result,
  err,
  ok,
} from '#lib/schemas.ts';
import { extractMarkdownOgExcerpt } from '#lib/seo/og.ts';
import { renderServerMarkdownDocument } from '#lib/server/markdown.ts';

const DEFAULT_DEV_BACKEND_ORIGIN = 'http://127.0.0.1:8787';
const ORIGIN_VERIFY_CACHE_TTL_MS = 5 * 60 * 1_000;
const ORIGIN_VERIFY_FORCE_REFRESH_MIN_INTERVAL_MS = 10 * 1_000;
const SECRETS_LOOKUP_TIMEOUT_MS = 5_000;

/** Server-rendered corpus document plus a plain-text OG excerpt fallback. */
export interface ServerLoadedDocument extends LoadedDocument {
  readonly ogExcerpt: string | undefined;
}

/** Optional overrides for deterministic unit tests. */
export interface ServerBackendOptions {
  readonly fetch?: typeof globalThis.fetch;
  readonly apiOrigin?: string;
  readonly originVerifyHeader?: string | null;
}

interface CachedOriginSecret {
  readonly value: string;
  readonly fetchedAtMs: number;
  readonly expiresAtMs: number;
}

let cachedOriginSecret: CachedOriginSecret | null = null;
let inflightOriginSecret: Promise<string | null> | null = null;
let secretsClient: SecretsManagerClient | null = null;

function resolveApiOrigin(override?: string): string {
  const raw =
    override ??
    process.env['API_ORIGIN'] ??
    process.env['PORTAL_DEV_BACKEND'] ??
    DEFAULT_DEV_BACKEND_ORIGIN;
  return raw.trim().replace(/\/+$/, '');
}

async function resolveOriginVerifyHeader(
  override?: string | null,
  forceRefresh = false,
): Promise<string | null> {
  if (override !== undefined) {
    return override;
  }

  const direct = process.env['ORIGIN_VERIFY_HEADER_VALUE']?.trim();
  if (direct !== undefined && direct.length > 0) {
    return direct;
  }

  const secretArn = process.env['ORIGIN_VERIFY_SECRET_ARN']?.trim();
  if (secretArn === undefined || secretArn.length === 0) {
    return null;
  }

  const now = Date.now();
  if (cachedOriginSecret !== null && cachedOriginSecret.expiresAtMs > now) {
    if (
      !forceRefresh ||
      now - cachedOriginSecret.fetchedAtMs < ORIGIN_VERIFY_FORCE_REFRESH_MIN_INTERVAL_MS
    ) {
      return cachedOriginSecret.value;
    }
  }

  if (inflightOriginSecret !== null) {
    return inflightOriginSecret;
  }

  inflightOriginSecret = (async () => {
    try {
      if (secretsClient === null) {
        secretsClient = new SecretsManagerClient({});
      }
      const res = await secretsClient.send(new GetSecretValueCommand({ SecretId: secretArn }), {
        abortSignal: AbortSignal.timeout(SECRETS_LOOKUP_TIMEOUT_MS),
      });
      const secret = res.SecretString?.trim();
      if (secret === undefined || secret.length === 0) {
        cachedOriginSecret = null;
        return null;
      }
      const fetchedAtMs = Date.now();
      cachedOriginSecret = {
        value: secret,
        fetchedAtMs,
        expiresAtMs: fetchedAtMs + ORIGIN_VERIFY_CACHE_TTL_MS,
      };
      return secret;
    } finally {
      inflightOriginSecret = null;
    }
  })();

  return inflightOriginSecret;
}

/** Rewrites local `portal-dev` `https://localhost:<port>/corpus/...` URLs to the dev backend origin. */
function resolveServerCorpusFetchUrl(signedUrl: string, apiOrigin: string): string {
  if (!apiOrigin.startsWith('http://127.0.0.1') && !apiOrigin.startsWith('http://localhost')) {
    return signedUrl;
  }
  try {
    const parsed = new URL(signedUrl);
    if (
      parsed.protocol === 'https:' &&
      (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1')
    ) {
      return `${apiOrigin}${parsed.pathname}${parsed.search}`;
    }
  } catch {
    return signedUrl;
  }
  return signedUrl;
}

async function serverRequestJson<S extends v.BaseSchema<unknown, unknown, v.BaseIssue<unknown>>>(
  path: string,
  schema: S,
  options?: ServerBackendOptions,
): Promise<Result<v.InferOutput<S>, AppError>> {
  const apiOrigin = resolveApiOrigin(options?.apiOrigin);
  const fetchFn = options?.fetch ?? globalThis.fetch;
  const url = `${apiOrigin}${path}`;

  const executeAttempt = async (forceRefreshSecret: boolean): Promise<Response | AppError> => {
    let originVerify: string | null;
    try {
      originVerify = await resolveOriginVerifyHeader(
        options?.originVerifyHeader,
        forceRefreshSecret,
      );
    } catch (caught: unknown) {
      return {
        code: 'upstream_error',
        message: `Origin verification secret lookup failed: ${caught instanceof Error ? caught.message : String(caught)}`,
      };
    }

    const headers: Record<string, string> = {
      accept: 'application/json',
    };
    if (originVerify !== null && originVerify.length > 0) {
      headers['x-origin-verify'] = originVerify;
    }

    try {
      return await fetchFn(url, {
        method: 'GET',
        headers,
        signal: AbortSignal.timeout(API_REQUEST_TIMEOUT_MS_MAX),
      });
    } catch (caught: unknown) {
      return {
        code: 'upstream_error',
        message: `SSR API request to ${path} failed: ${caught instanceof Error ? caught.message : String(caught)}`,
      };
    }
  };

  let responseOrErr = await executeAttempt(false);
  if (!(responseOrErr instanceof Response)) {
    return err(responseOrErr);
  }

  // If the rotated X-Origin-Verify secret caused a 403, refresh Secrets Manager once and retry.
  if (
    responseOrErr.status === 403 &&
    options?.originVerifyHeader === undefined &&
    (process.env['ORIGIN_VERIFY_SECRET_ARN']?.trim().length ?? 0) > 0
  ) {
    await responseOrErr.body?.cancel().catch(() => undefined);
    responseOrErr = await executeAttempt(true);
    if (!(responseOrErr instanceof Response)) {
      return err(responseOrErr);
    }
  }

  const response = responseOrErr;
  let parsedBody: unknown;
  try {
    parsedBody = await response.json();
  } catch {
    return err({
      code: response.ok ? 'internal_error' : 'upstream_error',
      message: `SSR API endpoint ${path} returned non-JSON body (HTTP ${response.status})`,
      status: response.status,
    });
  }

  if (!response.ok) {
    const env = v.safeParse(ErrorEnvelopeSchema, parsedBody);
    if (env.success) {
      return err({
        code: env.output.code,
        message: env.output.message,
        status: response.status,
        ...(env.output.request_id !== undefined ? { request_id: env.output.request_id } : {}),
        ...(env.output.details !== undefined ? { details: env.output.details } : {}),
      });
    }
    return err({
      code: response.status === 404 ? 'not_found' : 'upstream_error',
      message: `SSR API request failed with HTTP ${response.status}`,
      status: response.status,
    });
  }

  const checked = v.safeParse(schema, parsedBody);
  if (!checked.success) {
    return err({
      code: 'internal_error',
      message: `SSR API response violated schema: ${checked.issues[0]?.message ?? 'unknown mismatch'}`,
      status: response.status,
    });
  }
  return ok(checked.output);
}

/** Server-side `GET /api/v1/health`. */
export function serverGetHealth(
  options?: ServerBackendOptions,
): Promise<Result<HealthResponse, AppError>> {
  return serverRequestJson('/api/v1/health', HealthResponseSchema, options);
}

/** Server-side `GET /api/v1/index/status`. */
export function serverGetIndexStatus(
  options?: ServerBackendOptions,
): Promise<Result<IndexStatusResponse, AppError>> {
  return serverRequestJson('/api/v1/index/status', IndexStatusResponseSchema, options);
}

/** Server-side `GET /api/v1/projects/matrix[?arch=...]`. */
export function serverGetProjectMatrix(
  architectures?: readonly ProjectArchitecture[],
  options?: ServerBackendOptions,
): Promise<Result<ProjectMatrixResponse, AppError>> {
  const params = new URLSearchParams();
  if (architectures !== undefined && architectures.length > 0) {
    params.set('arch', architectures.join(','));
  }
  const suffix = params.size > 0 ? `?${params.toString()}` : '';
  return serverRequestJson(
    `/api/v1/projects/matrix${suffix}`,
    ProjectMatrixResponseSchema,
    options,
  );
}

/** Server-side `GET /api/v1/projects`. */
export function serverListProjects(
  filters?: ProjectListFilterParams,
  options?: ServerBackendOptions,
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
  return serverRequestJson(`/api/v1/projects${suffix}`, ProjectListResponseSchema, options);
}

/** Server-side `GET /api/v1/projects/{slug}`. */
export async function serverGetProject(
  slug: string,
  options?: ServerBackendOptions,
): Promise<Result<ProjectDetailResponse, AppError>> {
  const checked = v.safeParse(ProjectSlugSchema, slug);
  if (!checked.success) {
    return err({ code: 'invalid_request', message: `Invalid project slug: ${slug}`, status: 400 });
  }
  return serverRequestJson(
    `/api/v1/projects/${encodeURIComponent(checked.output)}`,
    ProjectDetailResponseSchema,
    options,
  );
}

async function serverPresignDocument(
  path: string,
  options?: ServerBackendOptions,
): Promise<Result<PresignResponse, AppError>> {
  const params = new URLSearchParams({ path });
  return serverRequestJson(
    `/api/v1/documents/presign?${params.toString()}`,
    PresignResponseSchema,
    options,
  );
}

/**
 * Fetches, decodes, parses frontmatter, computes BLAKE3 digest, and DOMPurify-renders a corpus
 * Markdown document on the server for SSR HTML and accurate Open Graph metadata.
 *
 * Client-side hydration subsequently verifies the digest against the local `okf-search-wasm`
 * Web Worker index (`archival_unindexed` -> `verified` or `mismatch`).
 */
export async function serverLoadDocument(
  rawPath: string,
  options?: ServerBackendOptions,
): Promise<Result<ServerLoadedDocument, AppError>> {
  const checkedPath = v.safeParse(CorpusPathSchema, rawPath);
  if (!checkedPath.success) {
    return err({ code: 'invalid_path', message: `Invalid corpus path: ${rawPath}`, status: 400 });
  }
  const path = checkedPath.output;

  const presignRes = await serverPresignDocument(path, options);
  if (!presignRes.ok) {
    return presignRes;
  }

  const apiOrigin = resolveApiOrigin(options?.apiOrigin);
  const fetchFn = options?.fetch ?? globalThis.fetch;
  const fetchUrl = resolveServerCorpusFetchUrl(presignRes.value.url, apiOrigin);
  try {
    const parsedUrl = new URL(fetchUrl);
    if (parsedUrl.protocol !== 'https:' && parsedUrl.protocol !== 'http:') {
      return err({
        code: 'upstream_error',
        message: `SSR corpus Markdown presign returned unsupported protocol: ${parsedUrl.protocol}`,
      });
    }
  } catch {
    return err({
      code: 'upstream_error',
      message: 'SSR corpus Markdown presign returned a malformed URL',
    });
  }

  let response: Response;
  try {
    response = await fetchFn(fetchUrl, {
      method: 'GET',
      signal: AbortSignal.timeout(SIGNED_DOC_FETCH_TIMEOUT_MS_MAX),
    });
  } catch (caught: unknown) {
    return err({
      code: 'upstream_error',
      message: `SSR corpus Markdown fetch failed: ${caught instanceof Error ? caught.message : String(caught)}`,
    });
  }

  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    return err({
      code:
        response.status === 404
          ? 'not_found'
          : response.status === 403
            ? 'forbidden'
            : 'upstream_error',
      message: `SSR corpus Markdown download failed with HTTP ${response.status}`,
      status: response.status,
    });
  }

  let bytes: Uint8Array;
  try {
    bytes = new Uint8Array(await response.arrayBuffer());
  } catch (caught: unknown) {
    return err({
      code: 'upstream_error',
      message: `SSR corpus Markdown body read failed: ${caught instanceof Error ? caught.message : String(caught)}`,
    });
  }
  const verification = verifyContentHash(bytes, null);
  const markdownText = new TextDecoder('utf-8', { fatal: false }).decode(bytes);
  const split = splitFrontmatter(markdownText);
  const rendered = renderServerMarkdownDocument(split.body, path);
  const ogExcerpt = split.metadata?.description ?? extractMarkdownOgExcerpt(split.body);

  return ok({
    path,
    entityId: null,
    lookupItem: null,
    frontmatter: split.metadata,
    verification,
    html: rendered.html,
    headings: rendered.headings,
    contentLength: presignRes.value.content_length,
    etag: presignRes.value.etag,
    ogExcerpt,
  });
}
