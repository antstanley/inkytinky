/**
 * End-to-end signed Markdown retrieval, single 403 retry, BLAKE3 integrity verification,
 * prose withholding on hash mismatch, and bounded in-memory LRU caching.
 *
 * Security invariants (Spec 05):
 * - Signed URLs live strictly in transient memory for the single `fetch()`.
 * - Signed URLs are NEVER persisted into cache entries, storage, or `location`.
 * - On BLAKE3 mismatch against an indexed `source_hash`, prose is strictly withheld.
 */

import type { LookupResult, SearchItem, SearchRequest, SearchResult } from 'okf-search-wasm';
import * as v from 'valibot';
import { type ApiRequestOptions, presignDocument } from '#lib/api/client.ts';
import { invariant } from '#lib/assert.ts';
import {
  DEFAULT_BUNDLE_KEY,
  READER_DOC_CACHE_ENTRIES_MAX,
  SIGNED_DOC_FETCH_TIMEOUT_MS_MAX,
  SIGNED_DOC_RETRY_ON_403_MAX,
} from '#lib/limits.ts';
import { type DocumentFrontmatter, splitFrontmatter } from '#lib/markdown/frontmatter.ts';
import { type IntegrityVerification, verifyContentHash } from '#lib/markdown/integrity.ts';
import {
  type RenderedMarkdown,
  type TocHeading,
  renderMarkdownDocument,
} from '#lib/markdown/render.ts';
import {
  type AppError,
  type ContentHash,
  ContentHashSchema,
  type CorpusPath,
  CorpusPathSchema,
  type PresignResponse,
  type Result,
  type VersionHint,
  VersionHintSchema,
  err,
  ok,
} from '#lib/schemas.ts';

/** Fully verified (or hash-mismatch-withheld) document ready for `/doc/[...path]`. */
export interface LoadedDocument {
  readonly path: CorpusPath;
  readonly entityId: string | null;
  readonly lookupItem: SearchItem | null;
  readonly frontmatter: DocumentFrontmatter | null;
  readonly verification: IntegrityVerification;
  readonly html: string | null;
  readonly headings: readonly TocHeading[];
  readonly contentLength: number;
  readonly etag: string;
  readonly ogExcerpt?: string | undefined;
}

/** Injectable dependencies enabling deterministic unit and browser testing. */
interface DocumentLoaderDeps {
  readonly lookupByPath?: (path: CorpusPath) => Promise<Result<LookupResult, AppError>>;
  /**
   * Optional metadata-search hook used when `lookup()` returns empty `context.source_identities`
   * (standard `okf-search` behavior) to retrieve the authoritative `blake3:<64-hex>` digest.
   */
  readonly searchMetadata?: (request: SearchRequest) => Promise<Result<SearchResult, AppError>>;
  readonly presign?: (
    path: CorpusPath,
    versionHint?: VersionHint,
    options?: ApiRequestOptions,
  ) => Promise<Result<PresignResponse, AppError>>;
  readonly fetch?: typeof globalThis.fetch;
  readonly renderMarkdown?: (body: string, path: CorpusPath) => RenderedMarkdown;
  readonly signal?: AbortSignal;
}

/** Extracts `blake3:<64-hex>` for `path` from a result `context.source_identities` table. */
function extractHashFromSourceIdentities(
  sourceIdentities: Readonly<Record<string, Readonly<Record<string, unknown>>>>,
  path: CorpusPath,
): ContentHash | null {
  for (const record of Object.values(sourceIdentities)) {
    const rel = record['relative_path'];
    const bundle = record['bundle_key'];
    const hash = record['indexed_hash'];
    if (
      rel === path &&
      (bundle === undefined || bundle === DEFAULT_BUNDLE_KEY) &&
      typeof hash === 'string'
    ) {
      const checked = v.safeParse(ContentHashSchema, hash);
      if (checked.success) {
        return checked.output;
      }
    }
  }
  return null;
}

/** Extracts `blake3:<64-hex>` for `path` from a `LookupResult`'s `source_identities` or excerpts. */
function extractIndexedHash(lookup: LookupResult, path: CorpusPath): ContentHash | null {
  const fromIdentities = extractHashFromSourceIdentities(lookup.context.source_identities, path);
  if (fromIdentities !== null) {
    return fromIdentities;
  }
  const excerptHash = lookup.items[0]?.excerpts[0]?.source_hash;
  if (typeof excerptHash === 'string') {
    const checked = v.safeParse(ContentHashSchema, excerptHash);
    if (checked.success) {
      return checked.output;
    }
  }
  return null;
}

function buildMetadataHashQuery(path: CorpusPath, item: SearchItem): string {
  const raw = `${item.title} ${path.replace(/\.md$/, '')}`;
  const tokens = raw.split(/[^a-zA-Z0-9]+/).filter((token) => token.length >= 2);
  const unique = [...new Set(tokens)].slice(0, 8);
  return unique.length > 0 ? unique.join(' ') : 'notes';
}

/**
 * Extracts the 16-hex CloudFront `?v=` cache-busting hint from a `ContentHash`.
 * @public
 */
export function extractVersionHint(hash: ContentHash | null): VersionHint | undefined {
  if (hash === null) {
    return undefined;
  }
  const candidate = hash.slice(7, 23);
  const parsed = v.safeParse(VersionHintSchema, candidate);
  return parsed.success ? parsed.output : undefined;
}

/**
 * Rewrites same-host `https://localhost:<port>/corpus/...` signed URLs to relative same-origin
 * paths ONLY when the page itself is running over local `http:` dev server so Vite proxy forwards
 * signed requests to `portal-dev serve` without TLS errors. Production (`https:`) returns unchanged.
 */
function resolveSignedFetchUrl(signedUrl: string): string {
  if (typeof window === 'undefined' || window.location.protocol !== 'http:') {
    return signedUrl;
  }
  try {
    const parsed = new URL(signedUrl);
    if (parsed.protocol === 'https:' && parsed.host === window.location.host) {
      return `${parsed.pathname}${parsed.search}`;
    }
  } catch {
    return signedUrl;
  }
  return signedUrl;
}

/**
 * Bounded in-memory LRU cache + retrieval orchestrator for `/doc/[...path]`.
 * @public
 */
export class DocumentLoader {
  private readonly cache = new Map<string, LoadedDocument>();

  /** Clears all cached documents (called on index reload so stale hashes are purged). */
  clearCache(): void {
    this.cache.clear();
  }

  /** Returns the current number of cached verified documents. */
  cacheSize(): number {
    return this.cache.size;
  }

  /** Executes the 6-step Spec 05 retrieval, 403-once-retry, BLAKE3 verify, and render pipeline. */
  async load(
    rawPath: string,
    deps: DocumentLoaderDeps = {},
  ): Promise<Result<LoadedDocument, AppError>> {
    const checkedPath = v.safeParse(CorpusPathSchema, rawPath);
    if (!checkedPath.success) {
      return err({ code: 'invalid_path', message: `Invalid corpus path: ${rawPath}` });
    }
    const path = checkedPath.output;

    const { lookupItem, indexedHash } = await resolveIndexMetadata(
      path,
      deps.lookupByPath,
      deps.searchMetadata,
    );
    const cacheKey = `${path}::${indexedHash ?? 'archival'}`;
    const cached = this.getCached(cacheKey);
    if (cached !== undefined) {
      return ok(cached);
    }

    const versionHint = extractVersionHint(indexedHash);
    const downloaded = await downloadWithSingle403Retry(path, versionHint, deps);
    if (!downloaded.ok) {
      return downloaded;
    }

    const { bytes, presign } = downloaded.value;
    const verification = verifyContentHash(bytes, indexedHash);
    const entityId = lookupItem?.entity_id ?? null;

    if (verification.status === 'mismatch') {
      // Security invariant: strictly withhold prose and do NOT cache mismatched content.
      return ok({
        path,
        entityId,
        lookupItem,
        frontmatter: null,
        verification,
        html: null,
        headings: [],
        contentLength: presign.content_length,
        etag: presign.etag,
      });
    }

    const markdownText = new TextDecoder('utf-8', { fatal: false }).decode(bytes);
    const split = splitFrontmatter(markdownText);
    const renderFn = deps.renderMarkdown ?? renderMarkdownDocument;
    const rendered = renderFn(split.body, path);

    const doc: LoadedDocument = {
      path,
      entityId,
      lookupItem,
      frontmatter: split.metadata,
      verification,
      html: rendered.html,
      headings: rendered.headings,
      contentLength: presign.content_length,
      etag: presign.etag,
    };
    this.putCached(cacheKey, doc);
    return ok(doc);
  }

  private getCached(key: string): LoadedDocument | undefined {
    const hit = this.cache.get(key);
    if (hit !== undefined) {
      // Refresh recency in Map insertion order.
      this.cache.delete(key);
      this.cache.set(key, hit);
    }
    return hit;
  }

  private putCached(key: string, doc: LoadedDocument): void {
    invariant(doc.verification.status !== 'mismatch', 'never cache hash-mismatched documents');
    if (this.cache.has(key)) {
      this.cache.delete(key);
    }
    this.cache.set(key, doc);
    while (this.cache.size > READER_DOC_CACHE_ENTRIES_MAX) {
      const oldestKey = this.cache.keys().next().value;
      if (oldestKey === undefined) {
        break;
      }
      this.cache.delete(oldestKey);
    }
    invariant(
      this.cache.size <= READER_DOC_CACHE_ENTRIES_MAX,
      'document cache must stay within READER_DOC_CACHE_ENTRIES_MAX',
    );
  }
}

async function resolveIndexMetadata(
  path: CorpusPath,
  lookupByPath?: (path: CorpusPath) => Promise<Result<LookupResult, AppError>>,
  searchMetadata?: (request: SearchRequest) => Promise<Result<SearchResult, AppError>>,
): Promise<{ lookupItem: SearchItem | null; indexedHash: ContentHash | null }> {
  if (lookupByPath === undefined) {
    return { lookupItem: null, indexedHash: null };
  }
  const lookupRes = await lookupByPath(path);
  if (!lookupRes.ok) {
    return { lookupItem: null, indexedHash: null };
  }
  const item = lookupRes.value.items.find((entry) => entry.relative_path === path) ?? null;
  let hash = extractIndexedHash(lookupRes.value, path);
  if (hash === null && item !== null && searchMetadata !== undefined) {
    const searchRes = await searchMetadata({
      query: buildMetadataHashQuery(path, item),
      intent: 'terms',
      filters: { path_glob: path },
      options: { ranking: 'metadata', term_match: 'any' },
      limits: { limit: 5 },
    });
    if (searchRes.ok) {
      hash = extractHashFromSourceIdentities(searchRes.value.context.source_identities, path);
    }
  }
  return { lookupItem: item, indexedHash: hash };
}

async function downloadWithSingle403Retry(
  path: CorpusPath,
  versionHint: VersionHint | undefined,
  deps: DocumentLoaderDeps,
): Promise<Result<{ readonly bytes: Uint8Array; readonly presign: PresignResponse }, AppError>> {
  const presignFn = deps.presign ?? presignDocument;
  const fetchFn = deps.fetch ?? globalThis.fetch;
  const maxAttempts = SIGNED_DOC_RETRY_ON_403_MAX + 1;
  invariant(maxAttempts === 2, 'signed document download must allow at most 1 retry on 403');

  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    const apiOpts: ApiRequestOptions = {
      ...(deps.fetch !== undefined ? { fetch: deps.fetch } : {}),
      ...(deps.signal !== undefined ? { signal: deps.signal } : {}),
    };
    const signedRes = await presignFn(path, versionHint, apiOpts);
    if (!signedRes.ok) {
      return signedRes;
    }

    const fetchUrl = resolveSignedFetchUrl(signedRes.value.url);
    const timeoutSignal = AbortSignal.timeout(SIGNED_DOC_FETCH_TIMEOUT_MS_MAX);
    const signal = deps.signal ? AbortSignal.any([deps.signal, timeoutSignal]) : timeoutSignal;

    let response: Response;
    try {
      response = await fetchFn(fetchUrl, { method: 'GET', signal, cache: 'no-store' });
    } catch (caught: unknown) {
      return err({
        code: 'upstream_error',
        message: `Signed Markdown fetch failed: ${caught instanceof Error ? caught.message : String(caught)}`,
      });
    }

    if (response.status === 403 && attempt < maxAttempts) {
      continue;
    }
    if (!response.ok) {
      return err({
        code:
          response.status === 404
            ? 'not_found'
            : response.status === 403
              ? 'forbidden'
              : 'upstream_error',
        message: `Signed Markdown download failed with HTTP ${response.status}`,
        status: response.status,
      });
    }

    const buffer = await response.arrayBuffer();
    return ok({ bytes: new Uint8Array(buffer), presign: signedRes.value });
  }

  return err({
    code: 'forbidden',
    message: 'Signed Markdown URL expired after retry',
    status: 403,
  });
}

/** Shared singleton document loader for `/doc/[...path]`. */
export const documentLoader = new DocumentLoader();
