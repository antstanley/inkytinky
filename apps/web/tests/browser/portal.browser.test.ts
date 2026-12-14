import '#lib/styles/tokens.css';
import axe from 'axe-core';
import { mount, unmount } from 'svelte';
import { afterEach, describe, expect, it } from 'vite-plus/test';
import { page } from 'vite-plus/test/browser';
import { MASCOT_CALIBRATION_ALT, MASCOT_CALIBRATION_L2A } from '#lib/banner/calibration.ts';
import { MASCOT_VISOR_ALT, MASCOT_VISOR_L2A } from '#lib/banner/visor.ts';
import DependencyGraphSidebar from '#lib/components/DependencyGraphSidebar.svelte';
import InklingBanner from '#lib/components/InklingBanner.svelte';
import MascotArt from '#lib/components/MascotArt.svelte';
import ProjectCard from '#lib/components/ProjectCard.svelte';
import ProvenanceCard from '#lib/components/ProvenanceCard.svelte';
import type { DependencyGraph, GraphDirection } from '#lib/graph/dependents.ts';
import { renderMarkdownDocument } from '#lib/markdown/render.ts';
import { PortalSearchClient } from '#lib/search/client.svelte.ts';
import { normalizeRelationEdges } from '#lib/search/helpers.ts';

const mountedCleanups: (() => void)[] = [];

afterEach(() => {
  while (mountedCleanups.length > 0) {
    const fn = mountedCleanups.pop();
    fn?.();
  }
  document.body.innerHTML = '';
});

describe('Dedicated okf-search-wasm Web Worker hydration and queries', () => {
  it('hydrates real OSNM/OSNS shards off-thread through meta_ready -> regions_ready and runs lookup/search/relations', async () => {
    const client = new PortalSearchClient();
    const manifestUrl = new URL('../fixtures/sharded/manifest.osnm', import.meta.url).href;

    client.start(manifestUrl);
    const initRes = await client.initIndex(manifestUrl, false);
    expect(initRes.ok).toBe(true);
    expect(client.stage).toBe('regions_ready');

    const lookupRes = await client.lookup({
      by: 'path',
      value: 'notes/article/inkling-ikv.md',
    });
    expect(lookupRes.ok).toBe(true);
    if (lookupRes.ok) {
      expect(lookupRes.value.items.length).toBeGreaterThan(0);
      const seedId = lookupRes.value.items[0]?.entity_id;
      expect(seedId).toBeDefined();
      if (seedId !== undefined) {
        const relRes = await client.relations({
          seed_id: seedId,
          direction: 'both',
          depth: 2,
        });
        expect(relRes.ok).toBe(true);
        if (relRes.ok) {
          expect(relRes.value.edges.length).toBeGreaterThan(0);
          const normalized = normalizeRelationEdges(
            relRes.value,
            seedId,
            'notes/article/inkling-ikv.md',
          );
          expect(normalized.incoming.length).toBeGreaterThan(0);
          expect(normalized.incoming.every((e) => e.peerPath !== null)).toBe(true);
        }
      }
    }

    const searchRes = await client.search({
      query: 'Walsh-Hadamard',
      intent: 'auto',
      options: { ranking: 'fusion' },
      limits: { limit: 10 },
    });
    expect(searchRes.ok).toBe(true);
    if (searchRes.ok) {
      expect(
        searchRes.value.items.some((i) => i.relative_path === 'notes/article/inkling-ikv.md'),
      ).toBe(true);
    }

    const diagRes = await client.diagnostics({ limit: 50 });
    expect(diagRes.ok).toBe(true);

    client.dispose();
  });
});

describe('Browser DOMPurify XSS sanitization and Markdown rendering', () => {
  it('strips malicious script/iframe/onerror/javascript: vectors and preserves tables, footnotes, and internal links', () => {
    const hostileMd = `
# Benchmark Report

<script>window.__xss = 1;</script>
<iframe src="https://evil.example"></iframe>
<img src="x" onerror="window.__xss = 2" alt="bad" />
<a href="javascript:alert(1)">raw-evil</a>
<a href="//evil.example/phish">proto-relative</a>
<a href="https://example.com/raw" target="_blank">raw-external</a>

[Evil](javascript:alert(1))
[Sibling](../github/erisinky.md#bench)
[External](https://arxiv.org/abs/2510.12872)

Claim with footnote.[^f1]

| Engine | Tok/s |
|---|---|
| erisinky | 63 |

[^f1]: Supporting citation.
`;

    const rendered = renderMarkdownDocument(hostileMd, 'notes/article/inkling-ikv.md');
    expect(rendered.html).not.toContain('<script');
    expect(rendered.html).not.toContain('<iframe');
    expect(rendered.html).not.toContain('onerror');
    expect(rendered.html).not.toContain('javascript:');
    expect(rendered.html).not.toContain('//evil.example');
    expect(rendered.html).toContain('href="/doc/notes/github/erisinky.md#bench"');
    expect(rendered.html).toContain('rel="noopener noreferrer"');
    expect(rendered.html).toContain('<div class="table-wrap" tabindex="0">');
    expect(rendered.headings.some((h) => h.id === 'benchmark-report')).toBe(true);

    const parsedDom = document.createElement('div');
    parsedDom.innerHTML = rendered.html;
    const rawExt = parsedDom.querySelector('a[href="https://example.com/raw"]');
    expect(rawExt).not.toBeNull();
    expect(rawExt?.getAttribute('rel')).toBe('noopener noreferrer');
  });

  it('refuses to render javascript: frontmatter resource as an anchor inside ProvenanceCard', () => {
    const container = document.createElement('div');
    document.body.appendChild(container);
    const instance = mount(ProvenanceCard, {
      target: container,
      props: {
        path: 'notes/article/inkling-ikv.md',
        frontmatter: {
          title: 'Malicious Resource Test',
          resource: 'javascript:alert(document.domain)',
          tags: [],
          sources: [],
        },
        verification: {
          status: 'verified',
          computed_hash: `blake3:${'a'.repeat(64)}`,
          expected_hash: `blake3:${'a'.repeat(64)}`,
        },
        contentLength: 100,
        etag: 'e1',
      },
    });
    mountedCleanups.push(() => {
      void unmount(instance);
    });

    const jsLinks = container.querySelectorAll('a[href^="javascript:"]');
    expect(jsLinks).toHaveLength(0);
    expect(container.textContent).toContain('javascript:alert(document.domain)');
  });
});

describe('Approved L2a Sharp Dense ASCII hero banner visual, font, responsive & WCAG 2.2 AA guards', () => {
  it('loads Nordwand Mono, locks ASCII ligatures off, has zero overflow across 320/768/1360px, and passes axe-core WCAG 2.2 AA', async () => {
    document.documentElement.dataset['theme'] = 'dark';
    const main = document.createElement('main');
    document.body.appendChild(main);

    const instance = mount(InklingBanner, { target: main });
    mountedCleanups.push(() => {
      void unmount(instance);
    });

    await document.fonts.load("500 12px 'Nordwand Mono'");
    await document.fonts.ready;
    expect(document.fonts.check("500 12px 'Nordwand Mono'")).toBe(true);

    const ascii = main.querySelector<HTMLElement>('pre.ascii-art');
    expect(ascii).not.toBeNull();
    if (ascii !== null) {
      expect(ascii.getAttribute('role')).toBe('img');
      expect((ascii.getAttribute('aria-label') ?? '').length).toBeGreaterThan(10);
      const computed = getComputedStyle(ascii);
      expect(computed.fontVariantLigatures).toBe('none');
    }

    for (const width of [320, 768, 1360]) {
      await page.viewport(width, 900);
      // Allow browser layout reflow to settle.
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
      expect(
        document.documentElement.scrollWidth,
        `expected zero horizontal overflow at ${width}px`,
      ).toBeLessThanOrEqual(window.innerWidth);
    }

    await page.viewport(1360, 900);
    const axeResults = await axe.run(
      {
        include: [document.body],
        // Decorative ASCII pixel glyphs inside `role="img"` are graphical art, not prose text.
        exclude: ['pre.ascii-art[role="img"] .ascii-glyphs'],
      },
      {
        runOnly: {
          type: 'tag',
          values: ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'],
        },
      },
    );
    expect(
      axeResults.violations,
      `axe-core WCAG 2.2 AA violations: ${JSON.stringify(axeResults.violations, null, 2)}`,
    ).toEqual([]);
  });

  it('renders compact Search (D) and Status (A) MascotArt stages with ligatures locked, zero overflow, and WCAG 2.2 AA compliance', async () => {
    document.documentElement.dataset['theme'] = 'dark';
    const main = document.createElement('main');
    main.innerHTML = '<h1>Mascot compact host</h1>';
    const host = document.createElement('div');
    host.style.display = 'grid';
    host.style.gap = '16px';
    main.appendChild(host);
    document.body.appendChild(main);

    const visorCard = document.createElement('div');
    visorCard.style.backgroundColor = 'var(--surface-banner)';
    host.appendChild(visorCard);
    const visorInst = mount(MascotArt, {
      target: visorCard,
      props: {
        art: MASCOT_VISOR_L2A,
        alt: MASCOT_VISOR_ALT,
        variant: 'compact',
      },
    });
    mountedCleanups.push(() => {
      void unmount(visorInst);
    });

    const calCard = document.createElement('div');
    calCard.style.backgroundColor = 'var(--surface-banner)';
    host.appendChild(calCard);
    const calInst = mount(MascotArt, {
      target: calCard,
      props: {
        art: MASCOT_CALIBRATION_L2A,
        alt: MASCOT_CALIBRATION_ALT,
        variant: 'compact',
      },
    });
    mountedCleanups.push(() => {
      void unmount(calInst);
    });

    await document.fonts.load("500 12px 'Nordwand Mono'");
    await document.fonts.ready;

    const asciiNodes = main.querySelectorAll<HTMLElement>('pre.ascii-art');
    expect(asciiNodes).toHaveLength(2);
    for (const node of asciiNodes) {
      expect(node.getAttribute('role')).toBe('img');
      expect((node.getAttribute('aria-label') ?? '').length).toBeGreaterThan(20);
      expect(getComputedStyle(node).fontVariantLigatures).toBe('none');
    }

    for (const width of [320, 768, 1360]) {
      await page.viewport(width, 900);
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
      expect(
        document.documentElement.scrollWidth,
        `expected zero horizontal overflow at ${width}px`,
      ).toBeLessThanOrEqual(window.innerWidth);
    }

    await page.viewport(1360, 900);
    const axeResults = await axe.run(
      {
        include: [document.body],
        // Decorative ASCII pixel glyphs inside `role="img"` are graphical art, not prose text.
        exclude: ['pre.ascii-art[role="img"] .ascii-glyphs'],
      },
      {
        runOnly: {
          type: 'tag',
          values: ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'],
        },
      },
    );
    expect(
      axeResults.violations,
      `axe-core WCAG 2.2 AA violations: ${JSON.stringify(axeResults.violations, null, 2)}`,
    ).toEqual([]);
  });
});

describe('Interactive Dependents Graph sidebar visualization, interactions & WCAG 2.2 AA guards', () => {
  it('renders interactive SVG graph nodes, dispatches clicks and depth/direction changes, has zero overflow, and passes axe-core', async () => {
    document.documentElement.dataset['theme'] = 'dark';
    const main = document.createElement('main');
    main.innerHTML = '<h1>Test Host</h1>';
    const host = document.createElement('div');
    main.appendChild(host);
    document.body.appendChild(main);

    const sampleGraph: DependencyGraph = {
      rootPath: 'notes/article/inkling-ikv.md',
      direction: 'dependents',
      maxDepth: 2,
      maxObservedDepth: 2,
      rootParents: [],
      rootIncomingCount: 1,
      rootOutgoingCount: 1,
      truncated: false,
      nodes: [
        {
          path: 'notes/article/inkling-ikv.md',
          entityId: 'con_root',
          title: 'Pre-processed KV Cartridges',
          collection: 'article',
          depth: 0,
          inDegree: 1,
          outDegree: 0,
        },
        {
          path: 'notes/github/erisinky.md',
          entityId: 'con_d1',
          title: 'erisinky Engine',
          collection: 'github',
          depth: 1,
          inDegree: 1,
          outDegree: 1,
        },
        {
          path: 'notes/papers/mooncake.md',
          entityId: 'con_d2',
          title: 'Mooncake KV Pool',
          collection: 'papers',
          depth: 2,
          inDegree: 0,
          outDegree: 1,
        },
      ],
      edges: [
        {
          id: 'notes/github/erisinky.md->notes/article/inkling-ikv.md',
          sourcePath: 'notes/github/erisinky.md',
          targetPath: 'notes/article/inkling-ikv.md',
          kind: 'cites',
          count: 1,
        },
        {
          id: 'notes/papers/mooncake.md->notes/github/erisinky.md',
          sourcePath: 'notes/papers/mooncake.md',
          targetPath: 'notes/github/erisinky.md',
          kind: 'links_to',
          count: 1,
        },
      ],
    };

    const selectedPaths: string[] = [];
    const selectedDepths: number[] = [];
    const selectedDirections: GraphDirection[] = [];

    const instance = mount(DependencyGraphSidebar, {
      target: host,
      props: {
        rootPath: sampleGraph.rootPath,
        graph: sampleGraph,
        depth: 2,
        direction: 'dependents',
        loading: false,
        hydrated: true,
        errorMessage: null,
        onSelectArticle: (p: string) => selectedPaths.push(p),
        onDepthChange: (d: number) => selectedDepths.push(d),
        onDirectionChange: (dir: GraphDirection) => selectedDirections.push(dir),
      },
    });
    mountedCleanups.push(() => {
      void unmount(instance);
    });

    const svgNodes = host.querySelectorAll<SVGGElement>('g.graph-node');
    expect(svgNodes).toHaveLength(3);
    expect(host.querySelectorAll('path.graph-edge')).toHaveLength(2);

    const depthOneNode = [...svgNodes].find((el) =>
      (el.getAttribute('aria-label') ?? '').includes('erisinky Engine'),
    );
    expect(depthOneNode).toBeDefined();
    depthOneNode?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(selectedPaths).toContain('notes/github/erisinky.md');

    const depthThreeBtn = [...host.querySelectorAll<HTMLButtonElement>('.seg-btn')].find(
      (btn) => btn.textContent?.trim() === '3',
    );
    expect(depthThreeBtn).toBeDefined();
    depthThreeBtn?.click();
    expect(selectedDepths).toEqual([3]);

    const refsBtn = [...host.querySelectorAll<HTMLButtonElement>('.seg-btn')].find(
      (btn) => btn.textContent?.trim() === 'Refs',
    );
    expect(refsBtn).toBeDefined();
    refsBtn?.click();
    expect(selectedDirections).toEqual(['references']);

    for (const width of [320, 768, 1360]) {
      await page.viewport(width, 900);
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
      expect(
        document.documentElement.scrollWidth,
        `expected zero horizontal overflow at ${width}px`,
      ).toBeLessThanOrEqual(window.innerWidth);
    }

    await page.viewport(1360, 900);
    const axeResults = await axe.run(document.body, {
      runOnly: {
        type: 'tag',
        values: ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'],
      },
    });
    expect(
      axeResults.violations,
      `axe-core WCAG 2.2 AA violations: ${JSON.stringify(axeResults.violations, null, 2)}`,
    ).toEqual([]);
  });

  it('mounts ProjectCard without each_key_duplicate when techniques and methods share taxonomy keys', () => {
    const host = document.createElement('div');
    document.body.append(host);

    const instance = mount(ProjectCard, {
      target: host,
      props: {
        project: {
          slug: 'github-chrispatil-inkling-2-mini-metal-kernel-tuning',
          display_name: 'Inkling 2 Mini Metal Kernel Tuning',
          summary: 'Automated Metal kernel tuning suite.',
          forge: 'github',
          canonical_repo_url: 'https://github.com/chrispatil/inkling-2-mini-metal-kernel-tuning',
          corpus_path: 'notes/projects/github-chrispatil-inkling-2-mini-metal-kernel-tuning.md',
          status: 'ready',
          architectures: ['metal'],
          techniques: [
            'correctness-gated-tuning',
            'fused-metal-kernels',
            'hybrid-swa-nope',
            'weight-quantization',
          ],
          features: ['multi-lane-parallelism', 'unified-memory-local'],
          methods: ['correctness-gated-tuning', 'looped-moe-routing'],
          research_refs: ['notes/web/inkling-model-card.md'],
          primary_language: 'Metal Shading Language',
          last_assessed_commit: 'a46d3521cba96d344989284008209f5f932eebe2',
          last_assessed_at: '2026-12-12T22:30:43Z',
          updated_at: '2026-12-13T03:12:54Z',
        },
      },
    });
    mountedCleanups.push(() => {
      void unmount(instance);
    });

    const pills = [...host.querySelectorAll('.tech-pill')].map((el) => el.textContent?.trim());
    expect(pills).toHaveLength(5);
    expect(new Set(pills).size).toBe(5);
    expect(pills).toContain('Looped Moe Routing');
  });
});
