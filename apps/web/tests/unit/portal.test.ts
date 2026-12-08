import type { LookupResult } from 'okf-search-wasm';
import * as v from 'valibot';
import { describe, expect, it } from 'vite-plus/test';
import { presignBatch } from '#lib/api/client.ts';
import { MASCOT_CALIBRATION_ALT, MASCOT_CALIBRATION_L2A } from '#lib/banner/calibration.ts';
import { BANNER_L2A, BANNER_L2A_ALT } from '#lib/banner/l2a.ts';
import { MASCOT_VISOR_ALT, MASCOT_VISOR_L2A } from '#lib/banner/visor.ts';
import { CORPUS_PATH_BYTES_MAX, READER_DOC_CACHE_ENTRIES_MAX } from '#lib/limits.ts';
import { splitFrontmatter } from '#lib/markdown/frontmatter.ts';
import { computeBlake3Hash, verifyContentHash } from '#lib/markdown/integrity.ts';
import { DocumentLoader, extractVersionHint } from '#lib/markdown/loader.ts';
import { resolveCorpusLink, slugifyHeading } from '#lib/markdown/render.ts';
import {
  BatchPresignResponseSchema,
  CorpusPathSchema,
  HealthResponseSchema,
  IndexStatusResponseSchema,
  PresignResponseSchema,
  WorkerRpcRequestSchema,
  WorkerRpcResponseSchema,
  ok,
} from '#lib/schemas.ts';
import { isSafeHttpUrl, normalizeRelationEdges } from '#lib/search/helpers.ts';

function fakeLookupResult(path: string, indexedHash: string): LookupResult {
  return {
    context: {
      schema_version: 1,
      generation_id: 'gen_test_01',
      as_of: '2026-12-06T00:00:00Z',
      freshness: 'unchecked',
      versions: {
        okf_profile: 'okf-v0.2',
        parser_extraction: 1,
        metadata_policy: 1,
        analyzer_chunker: 1,
        unicode: [16, 0, 0],
        store_format: 1,
        snapshot_format: 2,
        ranker_policy: 1,
        wire_schema: 1,
      },
      bundles: [],
      coverage: {
        complete: true,
        skipped_oversized_files: 0,
        skipped_binary_files: 0,
        skipped_invalid_utf8_files: 0,
        skipped_symlink_entries: 0,
        quarantined_files: 0,
        unreadable_entries: 0,
      },
      staleness: {
        changed_count: 0,
        changed_paths: [],
      },
      source_identities: {
        [`inkling:${path}`]: {
          bundle_key: 'inkling',
          relative_path: path,
          indexed_hash: indexedHash,
        },
      },
      sources_table: {},
    },
    ambiguous: false,
    items: [
      {
        entity_id: 'ent_0001',
        entity_kind: 'concept',
        bundle_key: 'inkling',
        relative_path: path,
        title: 'Test Document',
        tags: [],
        metadata_inherited: false,
        connected: true,
        excerpts: [],
        omitted_regions: 0,
      },
    ],
    total_matches: { kind: 'exact', value: 1 },
    truncations: [],
  };
}

describe('CorpusPathSchema positive and negative bounds', () => {
  it('accepts valid normalized POSIX .md paths up to 1024 UTF-8 bytes', () => {
    expect(v.safeParse(CorpusPathSchema, 'README.md').success).toBe(true);
    expect(v.safeParse(CorpusPathSchema, 'notes/article/inkling-ikv.md').success).toBe(true);

    const exactLimit = `${'a'.repeat(CORPUS_PATH_BYTES_MAX - 3)}.md`;
    expect(exactLimit.length).toBe(CORPUS_PATH_BYTES_MAX);
    expect(v.safeParse(CorpusPathSchema, exactLimit).success).toBe(true);
  });

  it('rejects traversal, encoding smuggling, control bytes, non-.md, and >1024 bytes', () => {
    const invalid = [
      '',
      '.md',
      'notes/.md',
      '/notes/a.md',
      'notes/../secret.md',
      'notes/%2e%2e/secret.md',
      'notes/%2Fsecret.md',
      'notes\\a.md',
      'notes//a.md',
      'notes/a.txt',
      'notes/a.MD',
      'notes/bad\u0000.md',
      `${'a'.repeat(CORPUS_PATH_BYTES_MAX - 2)}.md`,
    ];
    for (const candidate of invalid) {
      expect(
        v.safeParse(CorpusPathSchema, candidate).success,
        `expected reject: ${candidate}`,
      ).toBe(false);
    }
  });
});

describe('Canonical wire schemas', () => {
  it('validates HealthResponse, IndexStatusResponse, PresignResponse, BatchPresignResponse, WorkerRpc', async () => {
    expect(
      v.safeParse(HealthResponseSchema, {
        status: 'ok',
        service: 'inkling-portal-api',
        version: '0.1.0',
        checked_at: '2026-12-06T00:00:00Z',
      }).success,
    ).toBe(true);

    expect(
      v.safeParse(IndexStatusResponseSchema, {
        manifest_url: '/index/manifest.osnm',
        manifest_etag: '"etag-1"',
        generation_id: 'gen_1',
        published_at: '2026-12-06T00:00:00Z',
        shard_count: 4,
        meta_shards: 4,
        regions_shards: 4,
        document_count: 907,
        concept_count: 907,
        versions: {
          okf_profile: 'okf-v0.2',
          parser_extraction: 1,
          metadata_policy: 1,
          analyzer_chunker: 1,
          snapshot_format: 2,
          wire_schema: 1,
        },
      }).success,
    ).toBe(true);

    expect(
      v.safeParse(IndexStatusResponseSchema, {
        manifest_url: '/index/manifest.osnm',
        manifest_etag: '"etag-1"',
        generation_id: 'gen_1',
        published_at: '2026-12-06T00:00:00Z',
        shard_count: 3,
        meta_shards: 3,
        regions_shards: 3,
        document_count: 1,
        concept_count: 1,
        versions: {
          okf_profile: '0.2',
          parser_extraction: 1,
          metadata_policy: 1,
          analyzer_chunker: 1,
          snapshot_format: 1,
          wire_schema: 1,
        },
      }).success,
    ).toBe(false);

    expect(
      v.safeParse(HealthResponseSchema, {
        status: 'ok',
        service: 'inkling-portal-api',
        version: '0.1.0',
        checked_at: '2026-99-99T00:00:00Z',
      }).success,
    ).toBe(false);

    const sampleSigned = {
      path: 'notes/article/inkling-ikv.md',
      url: 'https://portal.example/corpus/notes/article/inkling-ikv.md?Policy=abc&Signature=def&Key-Pair-Id=K1',
      expires_at: '2026-12-06T00:05:00Z',
      ttl_seconds: 300,
      content_length: 1234,
      etag: '"abc"',
      version_hint: '0123456789abcdef',
    };
    expect(v.safeParse(PresignResponseSchema, sampleSigned).success).toBe(true);
    expect(
      v.safeParse(BatchPresignResponseSchema, {
        items: [{ path: sampleSigned.path, status: 'ok', signed: sampleSigned }],
        issued_at: '2026-12-06T00:00:00Z',
      }).success,
    ).toBe(true);

    expect(
      v.safeParse(WorkerRpcRequestSchema, { id: 1, op: 'search', payload: { query: 'kv' } })
        .success,
    ).toBe(true);
    expect(
      v.safeParse(WorkerRpcResponseSchema, {
        kind: 'stage_update',
        stage: 'meta_ready',
        loaded_shards: 4,
        total_shards: 8,
      }).success,
    ).toBe(true);

    const emptyBatch = await presignBatch([]);
    expect(emptyBatch.ok).toBe(false);
    const okBatch = await presignBatch([{ path: sampleSigned.path }], {
      fetch: async () =>
        new Response(
          JSON.stringify({
            items: [{ path: sampleSigned.path, status: 'ok', signed: sampleSigned }],
            issued_at: '2026-12-06T00:00:00Z',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
    });
    expect(okBatch.ok).toBe(true);
  });
});

describe('OKF frontmatter parser', () => {
  it('extracts scalars, tags, nested trust/lifecycle, and sources declarations', () => {
    const md = `\uFEFF---\r\ntype: Research Paper\r\ntitle: "CloneCloud: elastic execution"\r\ndescription: Findings and coverage.\r\nresource: https://example.edu/paper.pdf\r\ntags: [academic, literature-review]\r\nreview_scope: "All extracted PDF text"\r\ntrust:\r\n  tier: human_reviewed\r\nsources:\r\n  - id: finding-1\r\n    resource: https://example.edu/paper.pdf#page=1\r\n  - id: finding-2\r\n    resource: https://example.edu/paper.pdf#page=3\r\n\r\n---\r\n\r\n# Findings\r\n\r\nBody text.[^finding-1]\r\n`;

    const split = splitFrontmatter(md);
    expect(split.hasFrontmatter).toBe(true);
    expect(split.metadata.type).toBe('Research Paper');
    expect(split.metadata.title).toBe('CloneCloud: elastic execution');
    expect(split.metadata.tags).toEqual(['academic', 'literature-review']);
    expect(split.metadata.trust).toBe('human_reviewed');
    expect(split.metadata.sources).toHaveLength(2);
    expect(split.metadata.sources[0]).toEqual({
      id: 'finding-1',
      resource: 'https://example.edu/paper.pdf#page=1',
    });
    expect(split.body.startsWith('# Findings')).toBe(true);
  });
});

describe('Pure POSIX corpus link resolver & heading slugs', () => {
  it('rewrites sibling and parent relative .md links and preserves fragments', () => {
    expect(resolveCorpusLink('notes/github/erisinky.md', 'technical-report.md')).toBe(
      '/doc/notes/github/technical-report.md',
    );
    expect(resolveCorpusLink('notes/github/erisinky.md', '../article/inkling-ikv.md#metrics')).toBe(
      '/doc/notes/article/inkling-ikv.md#metrics',
    );
    expect(resolveCorpusLink('notes/github/erisinky.md', '../../README.md')).toBe('/doc/README.md');
  });

  it('rejects corpus-root escape, external URLs, and javascript: URIs', () => {
    expect(resolveCorpusLink('notes/github/erisinky.md', '../../../escape.md')).toBeNull();
    expect(
      resolveCorpusLink('notes/github/erisinky.md', 'https://arxiv.org/abs/2510.12872'),
    ).toBeNull();
    expect(resolveCorpusLink('notes/github/erisinky.md', 'javascript:alert(1)')).toBeNull();
    expect(resolveCorpusLink('notes/github/erisinky.md', '../diagram.png')).toBeNull();
    expect(slugifyHeading('KV-Cache & Sparse Paging (v2)')).toBe('kv-cache-sparse-paging-v2');
  });
});

describe('Pure-JS BLAKE3 integrity verification', () => {
  it('matches canonical empty-input BLAKE3 digest and classifies match/mismatch/archival', () => {
    const empty = new Uint8Array(0);
    const emptyDigest = computeBlake3Hash(empty);
    expect(emptyDigest).toBe(
      'blake3:af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262',
    );
    expect(extractVersionHint(emptyDigest)).toBe('af1349b9f5f9a1a6');

    const payload = new TextEncoder().encode('# Hello Inkling\n');
    const digest = computeBlake3Hash(payload);
    expect(verifyContentHash(payload, digest).status).toBe('verified');
    expect(verifyContentHash(payload, emptyDigest).status).toBe('mismatch');
    expect(verifyContentHash(payload, null).status).toBe('archival_unindexed');
  });
});

describe('DocumentLoader retrieval, 403 once-retry, mismatch withholding, and LRU bounds', () => {
  it('verifies matching BLAKE3 digest and serves second load from LRU cache without re-presign', async () => {
    const loader = new DocumentLoader();
    const rawMd = '---\ntitle: Sample\n---\n\n# Sample\n\nVerified prose.';
    const rawBytes = new TextEncoder().encode(rawMd);
    const digest = computeBlake3Hash(rawBytes);

    let presignCalls = 0;
    const res1 = await loader.load('notes/article/inkling-ikv.md', {
      lookupByPath: async (p) => ok(fakeLookupResult(p, digest)),
      presign: async (p, versionHint) => {
        presignCalls += 1;
        expect(versionHint).toBe(digest.slice(7, 23));
        return ok({
          path: p,
          url: `https://portal.example/corpus/${p}?v=${versionHint}`,
          expires_at: '2026-12-06T00:05:00Z',
          ttl_seconds: 300,
          content_length: rawBytes.byteLength,
          etag: '"etag-ok"',
        });
      },
      fetch: async () => new Response(rawBytes, { status: 200 }),
      renderMarkdown: (body) => ({ html: `<p>${body}</p>`, headings: [] }),
    });

    expect(res1.ok).toBe(true);
    if (res1.ok) {
      expect(res1.value.verification.status).toBe('verified');
      expect(res1.value.html).toContain('Verified prose.');
    }
    expect(presignCalls).toBe(1);
    expect(loader.cacheSize()).toBe(1);

    const res2 = await loader.load('notes/article/inkling-ikv.md', {
      lookupByPath: async (p) => ok(fakeLookupResult(p, digest)),
      presign: async () => {
        presignCalls += 1;
        throw new Error('should have hit LRU cache');
      },
    });
    expect(res2.ok).toBe(true);
    expect(presignCalls).toBe(1);
  });

  it('retries signed fetch ONCE on HTTP 403 and stops after 1 retry on repeated 403', async () => {
    const loader = new DocumentLoader();
    const body = new TextEncoder().encode('# Retried OK');
    const digest = computeBlake3Hash(body);

    let presignCount = 0;
    let fetchCount = 0;
    const recovered = await loader.load('notes/github/erisinky.md', {
      lookupByPath: async (p) => ok(fakeLookupResult(p, digest)),
      presign: async (p) => {
        presignCount += 1;
        return ok({
          path: p,
          url: `https://portal.example/corpus/${p}?attempt=${presignCount}`,
          expires_at: '2026-12-06T00:05:00Z',
          ttl_seconds: 300,
          content_length: body.byteLength,
          etag: '"e"',
        });
      },
      fetch: async () => {
        fetchCount += 1;
        return fetchCount === 1
          ? new Response('Expired', { status: 403 })
          : new Response(body, { status: 200 });
      },
      renderMarkdown: (b) => ({ html: b, headings: [] }),
    });
    expect(recovered.ok).toBe(true);
    expect(presignCount).toBe(2);
    expect(fetchCount).toBe(2);

    // Repeated 403 MUST stop after exactly 2 total attempts (1 initial + 1 retry).
    loader.clearCache();
    let failPresignCount = 0;
    const failed = await loader.load('notes/github/erisinky.md', {
      presign: async (p) => {
        failPresignCount += 1;
        return ok({
          path: p,
          url: `https://portal.example/corpus/${p}?attempt=${failPresignCount}`,
          expires_at: '2026-12-06T00:05:00Z',
          ttl_seconds: 300,
          content_length: 10,
          etag: '"e"',
        });
      },
      fetch: async () => new Response('Forbidden', { status: 403 }),
    });
    expect(failed.ok).toBe(false);
    if (!failed.ok) {
      expect(failed.error.code).toBe('forbidden');
    }
    expect(failPresignCount).toBe(2);
  });

  it('strictly withholds prose and skips cache on BLAKE3 hash mismatch', async () => {
    const loader = new DocumentLoader();
    const expectedHash = computeBlake3Hash(new TextEncoder().encode('original'));
    const tamperedBytes = new TextEncoder().encode('tampered prose MUST NOT render');

    const res = await loader.load('notes/article/inkling-ikv.md', {
      lookupByPath: async (p) => ok(fakeLookupResult(p, expectedHash)),
      presign: async (p) =>
        ok({
          path: p,
          url: `https://portal.example/corpus/${p}`,
          expires_at: '2026-12-06T00:05:00Z',
          ttl_seconds: 300,
          content_length: tamperedBytes.byteLength,
          etag: '"e"',
        }),
      fetch: async () => new Response(tamperedBytes, { status: 200 }),
    });

    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.value.verification.status).toBe('mismatch');
      expect(res.value.html).toBeNull();
      expect(res.value.frontmatter).toBeNull();
    }
    expect(loader.cacheSize()).toBe(0);
  });

  it('evicts oldest entry beyond READER_DOC_CACHE_ENTRIES_MAX', async () => {
    const loader = new DocumentLoader();
    const bytes = new TextEncoder().encode('# Doc');
    for (let i = 0; i < READER_DOC_CACHE_ENTRIES_MAX + 3; i += 1) {
      const p = `notes/papers/doc-${i}.md`;
      const res = await loader.load(p, {
        presign: async (cp) =>
          ok({
            path: cp,
            url: `https://portal.example/corpus/${cp}`,
            expires_at: '2026-12-06T00:05:00Z',
            ttl_seconds: 300,
            content_length: bytes.byteLength,
            etag: `"e-${i}"`,
          }),
        fetch: async () => new Response(bytes, { status: 200 }),
        renderMarkdown: (b) => ({ html: b, headings: [] }),
      });
      expect(res.ok).toBe(true);
    }
    expect(loader.cacheSize()).toBe(READER_DOC_CACHE_ENTRIES_MAX);
  });

  it('retrieves authoritative indexed_hash via searchMetadata fallback when lookup source_identities is empty', async () => {
    const loader = new DocumentLoader();
    const rawBytes = new TextEncoder().encode('# Verified via metadata search\n');
    const digest = computeBlake3Hash(rawBytes);

    const emptyIdentityLookup = fakeLookupResult('notes/article/inkling-ikv.md', digest);
    const lookupWithoutIdentities: LookupResult = {
      ...emptyIdentityLookup,
      context: {
        ...emptyIdentityLookup.context,
        source_identities: {},
      },
    };

    let metadataSearchCalls = 0;
    const res = await loader.load('notes/article/inkling-ikv.md', {
      lookupByPath: async () => ok(lookupWithoutIdentities),
      searchMetadata: async () => {
        metadataSearchCalls += 1;
        return ok({
          context: emptyIdentityLookup.context,
          items: emptyIdentityLookup.items,
          edges: [],
          total_matches: { kind: 'exact', value: 1 },
          truncations: [],
        });
      },
      presign: async (p, versionHint) => {
        expect(versionHint).toBe(digest.slice(7, 23));
        return ok({
          path: p,
          url: `https://portal.example/corpus/${p}?v=${versionHint}`,
          expires_at: '2026-12-06T00:05:00Z',
          ttl_seconds: 300,
          content_length: rawBytes.byteLength,
          etag: '"e-meta"',
        });
      },
      fetch: async () => new Response(rawBytes, { status: 200 }),
      renderMarkdown: (b) => ({ html: `<p>${b}</p>`, headings: [] }),
    });

    expect(metadataSearchCalls).toBe(1);
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.value.verification.status).toBe('verified');
      expect(res.value.verification.expected_hash).toBe(digest);
    }
  });
});

describe('Relation edge normalization and URL safety guards', () => {
  it('parses okf-search from_id/to_id/to_display edges across owned sections and filters hop-2 noise', () => {
    const baseCtx = fakeLookupResult(
      'notes/article/inkling-ikv.md',
      'blake3:' + 'a'.repeat(64),
    ).context;
    const result = {
      context: baseCtx,
      seed_id: 'con_seed',
      nodes: [
        {
          entity_id: 'con_seed',
          entity_kind: 'concept' as const,
          bundle_key: 'inkling',
          relative_path: 'notes/article/inkling-ikv.md',
          title: 'Seed Doc',
          tags: [],
          metadata_inherited: false,
          connected: true,
          excerpts: [],
          omitted_regions: 0,
        },
        {
          entity_id: 'sec_seed_1',
          entity_kind: 'section' as const,
          bundle_key: 'inkling',
          relative_path: 'notes/article/inkling-ikv.md',
          title: 'Seed Section',
          tags: [],
          metadata_inherited: true,
          connected: true,
          excerpts: [],
          omitted_regions: 0,
        },
        {
          entity_id: 'con_in',
          entity_kind: 'concept' as const,
          bundle_key: 'inkling',
          relative_path: 'notes/github/erisinky.md',
          title: 'erisinky',
          tags: [],
          metadata_inherited: false,
          connected: true,
          excerpts: [],
          omitted_regions: 0,
        },
        {
          entity_id: 'con_out',
          entity_kind: 'concept' as const,
          bundle_key: 'inkling',
          relative_path: 'notes/papers/mooncake.md',
          title: 'Mooncake',
          tags: [],
          metadata_inherited: false,
          connected: true,
          excerpts: [],
          omitted_regions: 0,
        },
      ],
      edges: [
        { from_id: 'con_seed', to_id: 'sec_seed_1', kind: 'contains', target_state: 'resolved' },
        { from_id: 'con_in', to_id: 'con_seed', kind: 'links_to', target_state: 'resolved' },
        { from_id: 'sec_seed_1', to_id: 'con_out', kind: 'cites', target_state: 'resolved' },
        {
          from_id: 'con_seed',
          kind: 'links_to',
          target_state: 'external',
          to_display: 'https://arxiv.org/abs/2510.12872',
        },
        // Unrelated hop-2 neighbor edge must be ignored.
        { from_id: 'con_in', to_id: 'con_out', kind: 'links_to', target_state: 'resolved' },
      ],
      occurrences: [],
      truncations: [],
    };

    const normalized = normalizeRelationEdges(result, 'con_seed', 'notes/article/inkling-ikv.md');
    expect(normalized.incoming).toHaveLength(1);
    expect(normalized.incoming[0]?.peerPath).toBe('notes/github/erisinky.md');
    expect(normalized.outgoing).toHaveLength(2);
    expect(normalized.outgoing.some((e) => e.peerPath === 'notes/papers/mooncake.md')).toBe(true);
    expect(
      normalized.outgoing.some((e) => e.externalUrl === 'https://arxiv.org/abs/2510.12872'),
    ).toBe(true);

    expect(isSafeHttpUrl('https://arxiv.org/abs/2510.12872')).toBe(true);
    expect(isSafeHttpUrl('http://localhost:5173')).toBe(true);
    expect(isSafeHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeHttpUrl('data:text/html,<script>alert(1)</script>')).toBe(false);
    expect(isSafeHttpUrl('//evil.example/phish')).toBe(false);
  });
});

describe('Approved L2a Sharp Dense ASCII mascot payloads', () => {
  it('matches exact 112x63 printable ASCII dimensions across Home (C2), Search (D), and Status (A) mascots', () => {
    const mascots = [
      { name: 'home-c2', asset: BANNER_L2A, alt: BANNER_L2A_ALT },
      { name: 'search-d', asset: MASCOT_VISOR_L2A, alt: MASCOT_VISOR_ALT },
      { name: 'status-a', asset: MASCOT_CALIBRATION_L2A, alt: MASCOT_CALIBRATION_ALT },
    ] as const;

    const fingerprints = new Set<string>();
    for (const { name, asset, alt } of mascots) {
      expect(asset.id, `${name} id`).toBe('l2a-sharp-ascii');
      expect(asset.cols, `${name} cols`).toBe(112);
      expect(asset.rows, `${name} rows`).toBe(63);
      expect(asset.data_rows, `${name} row length`).toHaveLength(63);
      expect(alt.length, `${name} alt`).toBeGreaterThan(20);

      let rowConcat = '';
      for (const row of asset.data_rows) {
        let colLen = 0;
        for (const [text] of row) {
          colLen += text.length;
          rowConcat += text;
          for (let i = 0; i < text.length; i += 1) {
            const code = text.charCodeAt(i);
            expect(code).toBeGreaterThanOrEqual(0x20);
            expect(code).toBeLessThanOrEqual(0x7e);
          }
        }
        expect(colLen, `${name} row width`).toBe(112);
      }
      fingerprints.add(rowConcat);
    }

    // Confirm all three pages ship distinct mascot artwork.
    expect(fingerprints.size).toBe(3);
  });
});
