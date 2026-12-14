import { describe, expect, it } from 'vite-plus/test';
import type { ProjectDetailResponse } from '#lib/schemas.ts';
import {
  buildNoteOgImagePath,
  buildProjectOgImagePath,
  computeOgVersionToken,
  extractMarkdownOgExcerpt,
  formatProjectOgDescription,
  resolveNoteMascotSeed,
  resolveOpenGraphForPath,
} from '#lib/seo/og.ts';
import { serverGetProject, serverLoadDocument } from '#lib/server/backend.ts';
import { renderServerMarkdownDocument } from '#lib/server/markdown.ts';
import {
  buildDynamicOgSvg,
  buildNoteOgCardInput,
  buildProjectOgCardInput,
  renderDynamicOgPng,
} from '#lib/server/og-image.ts';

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

  it('extracts clean plain-text OG excerpts from Markdown prose while skipping multi-paragraph code fences, images, and raw HTML', () => {
    const md = [
      '# Title Heading',
      '',
      '```rust',
      'fn ignored() {}',
      '',
      'fn still_inside_fence_with_long_name_that_must_never_leak() {}',
      '```',
      '',
      '![Mascot](https://inkytinky.dev/og/home.png)',
      '',
      'See [KV Cartridges](../article/inkling-ikv.md) for **fast** <span>sparse</span> paging benchmarks[^f1].',
      '',
      '[^f1]: Citation.',
    ].join('\n');

    expect(extractMarkdownOgExcerpt(md)).toBe(
      'See KV Cartridges for fast sparse paging benchmarks.',
    );
    expect(resolveOpenGraphForPath('///', 'https://inkytinky.dev').canonicalUrl).toBe(
      'https://inkytinky.dev/',
    );
  });

  it('sanitizes hostile XSS payloads on Node.js via sanitize-html identically to browser DOMPurify', () => {
    const hostileMd = `
# Benchmark Report

<script>globalThis.__xss = 1;</script>
<iframe src="https://evil.example"></iframe>
<img src="x" onerror="alert(1)" alt="bad" />
<img src="mailto:bad@example.com" alt="bad-scheme" />
<a href="javascript:alert(1)">evil</a>
<a href="//evil.example/phish">proto-relative</a>

[Sibling](../github/erisinky.md#bench)
[External](https://arxiv.org/abs/2510.12872)

Claim with footnote.[^f1]

| Engine | Tok/s |
|---|---|
| erisinky | 63 |

[^f1]: Supporting citation.
`;

    const rendered = renderServerMarkdownDocument(hostileMd, 'notes/article/inkling-ikv.md');
    expect(rendered.html).not.toContain('<script');
    expect(rendered.html).not.toContain('<iframe');
    expect(rendered.html).not.toContain('onerror');
    expect(rendered.html).not.toContain('javascript:');
    expect(rendered.html).not.toContain('mailto:bad@example.com');
    expect(rendered.html).not.toContain('//evil.example');
    expect(rendered.html).toContain('href="/doc/notes/github/erisinky.md#bench"');
    expect(rendered.html).toContain('rel="noopener noreferrer"');
    expect(rendered.html).toContain('data-footnotes');
    expect(rendered.html).toContain('data-footnote-ref');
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

  it('returns typed upstream_error instead of throwing when signed corpus body read aborts', async () => {
    const abortingFetch: typeof globalThis.fetch = async (input) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
      if (url.includes('/api/v1/documents/presign')) {
        return new Response(
          JSON.stringify({
            path: 'notes/article/inkling-ikv.md',
            url: 'https://inkytinky.dev/corpus/notes/article/inkling-ikv.md?sig=abc',
            expires_at: '2026-12-14T12:00:00Z',
            ttl_seconds: 300,
            content_length: 96,
            etag: 'etag-xyz',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        );
      }
      const brokenStream = new ReadableStream<Uint8Array>({
        pull(controller) {
          controller.error(new DOMException('timed out', 'TimeoutError'));
        },
      });
      return new Response(brokenStream, { status: 200 });
    };

    const res = await serverLoadDocument('notes/article/inkling-ikv.md', {
      fetch: abortingFetch,
      apiOrigin: 'https://api.example.internal',
      originVerifyHeader: 'tok',
    });
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.error.code).toBe('upstream_error');
      expect(res.error.message).toContain('body read failed');
    }
  });
});

describe('dynamic 1200x630 Open Graph PNG renderer', () => {
  it('builds cache-busted project & note OG image paths and matches project/note mascot seeds', () => {
    const version = computeOgVersionToken(['ready', '2026-12-14T10:00:00Z', 'erisinky']);
    expect(version).toMatch(/^[0-9a-f]{8}$/);
    expect(buildProjectOgImagePath('github-eriskii-erisinky', version)).toBe(
      `/og/projects/github-eriskii-erisinky.png?v=${version}`,
    );
    expect(buildNoteOgImagePath('notes/article/inkling-ikv.md', 'abcdef1234')).toBe(
      '/og/doc/notes/article/inkling-ikv.md.png?v=abcdef1234',
    );
    expect(resolveNoteMascotSeed('notes/projects/github-eriskii-erisinky.md')).toBe(
      'github-eriskii-erisinky',
    );
    expect(resolveNoteMascotSeed('notes/article/inkling-ikv.md')).toBe(
      'notes/article/inkling-ikv.md',
    );
  });

  it('XML-escapes untrusted title/description/mascotHref and strips control/non-character/lone-surrogate code points', async () => {
    const svg = buildDynamicOgSvg(
      {
        mascotId: 'tokyo',
        kicker: 'PROJECT ASSESSMENT',
        routeChip: 'GitHub · 🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀',
        title: 'evil <script> & "quote"\u0000\uD800\uFFFE\uFFFF',
        description: 'Safe & <img src=x onerror=alert(1)> description',
        footerItems: ['Rust', 'MIT'],
      },
      'mascot.png?a=1&b="2"',
    );
    expect(svg).not.toContain('<script>');
    expect(svg).not.toContain('<img ');
    expect(svg).not.toContain('\u0000');
    expect(svg).not.toContain('\uD800');
    expect(svg).not.toContain('\uFFFE');
    expect(svg).not.toContain('\uFFFF');
    expect(svg).toContain('&lt;script&gt;');
    expect(svg).toContain('&amp;');
    expect(svg).toContain('href="mascot.png?a=1&amp;b=&quot;2&quot;"');
    // No dangling UTF-16 surrogates anywhere in the generated SVG.
    expect(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(svg)).toBe(
      false,
    );

    // Short title legitimately ending with `…` stays at 52px rather than falsely shrinking.
    const ellipsisTitleSvg = buildDynamicOgSvg({
      mascotId: 'tokyo',
      kicker: 'RESEARCH NOTE',
      routeChip: 'notes/article',
      title: 'Loading…',
      description: 'Short description.',
      footerItems: ['OKF v0.2'],
    });
    expect(ellipsisTitleSvg).toContain('font-size="52"');

    // Non-characters and lone surrogates still rasterize cleanly to a valid 1200x630 PNG.
    const png = Buffer.from(
      await renderDynamicOgPng({
        mascotId: 'tokyo',
        kicker: 'PROJECT ASSESSMENT',
        routeChip: 'GitHub · 🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀',
        title: 'Title \uD800 \uFFFE 🚀',
        description: 'Desc \uFFFF \uDC00 test.',
        footerItems: ['Rust 🚀'],
      }),
    );
    expect(png.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    expect(png.readUInt32BE(16)).toBe(1200);
    expect(png.readUInt32BE(20)).toBe(630);
  });

  it('guards empty, double-encoded, and invalid dynamic OG paths in og.ts helpers', () => {
    expect(buildProjectOgImagePath('')).toBe('/og/project-detail.png');
    expect(buildNoteOgImagePath('///')).toBe('/og/doc.png');

    // Already percent-encoded paths are never double-encoded.
    const encodedDoc = resolveOpenGraphForPath(
      '/doc/notes/article/my%20note.md',
      'https://inkytinky.dev',
    );
    expect(encodedDoc.imagePath).toBe('/og/doc/notes/article/my%20note.md.png');

    // Invalid multi-segment project URLs and non-.md doc URLs fall back to static presets.
    expect(resolveOpenGraphForPath('/projects/foo/bar', 'https://inkytinky.dev').imagePath).toBe(
      '/og/project-detail.png',
    );
    expect(resolveOpenGraphForPath('/doc/not-markdown', 'https://inkytinky.dev').imagePath).toBe(
      '/og/doc.png',
    );
    expect(resolveOpenGraphForPath('/graph', 'https://inkytinky.dev').imagePath).toBe(
      '/og/graph.png',
    );
    expect(resolveOpenGraphForPath('/relations', 'https://inkytinky.dev').imagePath).toBe(
      '/og/relations.png',
    );
  });

  it('returns honest 400/404 no-store responses from dynamic OG endpoints for malformed slugs and paths', async () => {
    const { GET: getProjectOg } =
      await import('../../src/routes/og/projects/[slug].png/+server.ts');
    const { GET: getDocOg } = await import('../../src/routes/og/doc/[...path]/+server.ts');

    const badSlugRes = await getProjectOg({
      params: { slug: 'INVALID_SLUG!' },
    } as Parameters<typeof getProjectOg>[0]);
    expect(badSlugRes.status).toBe(400);
    expect(badSlugRes.headers.get('cache-control')).toBe('no-store');

    const paddedSlugRes = await getProjectOg({
      params: { slug: ' github-eriskii-erisinky ' },
    } as Parameters<typeof getProjectOg>[0]);
    expect(paddedSlugRes.status).toBe(400);
    expect(paddedSlugRes.headers.get('cache-control')).toBe('no-store');

    const badDocPathRes = await getDocOg({
      params: { path: '../etc/passwd.md.png' },
    } as Parameters<typeof getDocOg>[0]);
    expect(badDocPathRes.status).toBe(400);
    expect(badDocPathRes.headers.get('cache-control')).toBe('no-store');

    const nonPngDocRes = await getDocOg({
      params: { path: 'notes/article/inkling-ikv.md' },
    } as Parameters<typeof getDocOg>[0]);
    expect(nonPngDocRes.status).toBe(404);
    expect(nonPngDocRes.headers.get('cache-control')).toBe('no-store');
  });

  it('renders valid 1200x630 PNG buffers for both project and note cards', async () => {
    const projectCard = buildProjectOgCardInput(sampleProject());
    const projPng = Buffer.from(await renderDynamicOgPng(projectCard));
    expect(projPng.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    expect(projPng.readUInt32BE(16)).toBe(1200);
    expect(projPng.readUInt32BE(20)).toBe(630);
    expect(projPng.length).toBeGreaterThan(100_000);

    const noteCard = buildNoteOgCardInput({
      path: 'notes/article/inkling-ikv.md',
      title: 'Pre-processed KV cartridges & sparse paging',
      description: "Eris's report on reusing file-level KV caches in Inkling 2 Mini.",
      frontmatterType: 'article',
      tags: ['kv-cache'],
    });
    const notePng = Buffer.from(await renderDynamicOgPng(noteCard));
    expect(notePng.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
    expect(notePng.readUInt32BE(16)).toBe(1200);
    expect(notePng.readUInt32BE(20)).toBe(630);
    expect(notePng.length).toBeGreaterThan(100_000);
  });
});
