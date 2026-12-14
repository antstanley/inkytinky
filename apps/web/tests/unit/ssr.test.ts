import { describe, expect, it } from 'vite-plus/test';
import type { ProjectDetailResponse } from '#lib/schemas.ts';
import { extractMarkdownOgExcerpt, formatProjectOgDescription } from '#lib/seo/og.ts';
import { serverGetProject, serverLoadDocument } from '#lib/server/backend.ts';
import { renderServerMarkdownDocument } from '#lib/server/markdown.ts';

function sampleProject(
  overrides: Partial<ProjectDetailResponse['project']> = {},
): ProjectDetailResponse['project'] {
  return {
    slug: 'github-eriskii-erisinky',
    display_name: 'eriskii/erisinky',
    summary:
      'High-speed Metal and CUDA inference engine for Inkling 2 Mini with paged KV cartridges.',
    forge: 'github',
    canonical_repo_url: 'https://github.com/eriskii/erisinky',
    clone_url: 'https://github.com/eriskii/erisinky.git',
    corpus_path: 'notes/projects/github-eriskii-erisinky.md',
    status: 'ready',
    architectures: ['metal', 'cuda'],
    techniques: ['kv-cartridges'],
    features: ['streaming'],
    methods: ['sparse-paging'],
    research_refs: ['notes/article/inkling-ikv.md'],
    primary_language: 'Rust',
    license: 'MIT',
    submitted_at: '2026-12-10T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    assessment_count: 2,
    ...overrides,
  };
}

describe('SSR Open Graph metadata helpers and server-side Markdown sanitization', () => {
  it('formats live project OG descriptions with real summary, architectures, language, and license', () => {
    const desc = formatProjectOgDescription(sampleProject());
    expect(desc).toBe(
      'High-speed Metal and CUDA inference engine for Inkling 2 Mini with paged KV cartridges. (Metal, CUDA · Rust · MIT)',
    );

    const pending = formatProjectOgDescription(
      sampleProject({ summary: undefined, status: 'assessing', architectures: ['metal'] }),
    );
    expect(pending).toContain('eriskii/erisinky on GitHub');
    expect(pending).toContain('Metal');
    expect(pending).toContain('assessing');
  });

  it('extracts clean plain-text OG excerpts from Markdown prose while skipping headings and code fences', () => {
    const md = [
      '# Title Heading',
      '',
      '```rust',
      'fn ignored() {}',
      '```',
      '',
      'See [KV Cartridges](../article/inkling-ikv.md) for **fast** sparse paging benchmarks[^f1].',
      '',
      '[^f1]: Citation.',
    ].join('\n');

    expect(extractMarkdownOgExcerpt(md)).toBe(
      'See KV Cartridges for fast sparse paging benchmarks.',
    );
  });

  it('sanitizes hostile XSS payloads on Node.js via sanitize-html identically to browser DOMPurify', () => {
    const hostileMd = `
# Benchmark Report

<script>globalThis.__xss = 1;</script>
<iframe src="https://evil.example"></iframe>
<img src="x" onerror="alert(1)" alt="bad" />
<a href="javascript:alert(1)">evil</a>

[Sibling](../github/erisinky.md#bench)
[External](https://arxiv.org/abs/2510.12872)

| Engine | Tok/s |
|---|---|
| erisinky | 63 |
`;

    const rendered = renderServerMarkdownDocument(hostileMd, 'notes/article/inkling-ikv.md');
    expect(rendered.html).not.toContain('<script');
    expect(rendered.html).not.toContain('<iframe');
    expect(rendered.html).not.toContain('onerror');
    expect(rendered.html).not.toContain('javascript:');
    expect(rendered.html).toContain('href="/doc/notes/github/erisinky.md#bench"');
    expect(rendered.html).toContain('rel="noopener noreferrer"');
    expect(rendered.html).toContain('<div class="table-wrap" tabindex="0">');
    expect(rendered.headings).toEqual([
      { id: 'benchmark-report', level: 1, text: 'Benchmark Report' },
    ]);
  });

  it('fetches project detail and corpus Markdown over the server API with X-Origin-Verify and honest 404s', async () => {
    const seenHeaders: Record<string, string | null> = {};
    const mockFetch: typeof globalThis.fetch = async (input, init) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
      const headers = new Headers(init?.headers);
      if (url.endsWith('/api/v1/projects/github-eriskii-erisinky')) {
        seenHeaders['project'] = headers.get('x-origin-verify');
        return new Response(JSON.stringify({ project: sampleProject(), recent_runs: [] }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        });
      }
      if (url.startsWith('http://127.0.0.1:8787/api/v1/documents/presign')) {
        seenHeaders['presign'] = headers.get('x-origin-verify');
        return new Response(
          JSON.stringify({
            path: 'notes/projects/github-eriskii-erisinky.md',
            url: 'https://localhost:5173/corpus/notes/projects/github-eriskii-erisinky.md?sig=abc',
            expires_at: '2026-12-14T12:00:00Z',
            ttl_seconds: 300,
            content_length: 96,
            etag: 'etag-xyz',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        );
      }
      if (
        url === 'http://127.0.0.1:8787/corpus/notes/projects/github-eriskii-erisinky.md?sig=abc'
      ) {
        return new Response(
          '---\ntitle: erisinky Report\ndescription: Real frontmatter summary.\n---\n# Overview\n\nFast engine.\n',
          { status: 200 },
        );
      }
      return new Response(JSON.stringify({ code: 'not_found', message: 'Not found' }), {
        status: 404,
        headers: { 'content-type': 'application/json' },
      });
    };

    const opts = {
      fetch: mockFetch,
      apiOrigin: 'http://127.0.0.1:8787',
      originVerifyHeader: 'test-secret-token',
    };

    const projectRes = await serverGetProject('github-eriskii-erisinky', opts);
    expect(projectRes.ok).toBe(true);
    expect(seenHeaders['project']).toBe('test-secret-token');

    const docRes = await serverLoadDocument('notes/projects/github-eriskii-erisinky.md', opts);
    expect(docRes.ok).toBe(true);
    expect(seenHeaders['presign']).toBe('test-secret-token');
    if (docRes.ok) {
      expect(docRes.value.frontmatter?.title).toBe('erisinky Report');
      expect(docRes.value.ogExcerpt).toBe('Real frontmatter summary.');
      expect(docRes.value.html).toContain('Fast engine.');
      expect(docRes.value.verification.status).toBe('archival_unindexed');
      expect(docRes.value.verification.computed_hash).toMatch(/^blake3:[0-9a-f]{64}$/);
    }

    const missingRes = await serverGetProject('github-does-not-exist', opts);
    expect(missingRes.ok).toBe(false);
    if (!missingRes.ok) {
      expect(missingRes.error.code).toBe('not_found');
    }
  });
});
