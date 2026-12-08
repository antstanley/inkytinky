import type { LookupResult, RelationsRequest, RelationsResult, SearchItem } from 'okf-search-wasm';
import { describe, expect, it } from 'vite-plus/test';
import {
  buildDependencyGraph,
  clampGraphDepth,
  layoutDependencyGraph,
  parseGraphDirection,
} from '#lib/graph/dependents.ts';
import { ok } from '#lib/schemas.ts';

function fakeItem(
  entityId: string,
  path: string,
  title: string,
  kind: 'concept' | 'section' = 'concept',
): SearchItem {
  return {
    entity_id: entityId,
    bundle_key: 'inkling',
    relative_path: path,
    entity_kind: kind,
    title,
    score: 1,
    highlights: [],
    tags: [],
    trust: null,
    lifecycle: null,
    source_hash: null,
  } as unknown as SearchItem;
}

function fakeContext(): RelationsResult['context'] {
  return {
    schema_version: 1,
    generation_id: 'g-test-1-1',
    as_of: '2026-12-08T00:00:00Z',
    freshness: 'metadata',
    versions: {
      okf_profile: '0.2',
      parser_extraction: 1,
      metadata_policy: 1,
      analyzer_chunker: 1,
      unicode: [18, 0, 0],
      store_format: 1,
      snapshot_format: 1,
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
    staleness: 'none',
    source_identities: {},
    sources_table: {},
  } as unknown as RelationsResult['context'];
}

/**
 * Synthetic citation graph:
 *   D (depth 3) --cites--> C (depth 2) --links_to (from section)--> B (depth 1) --cites--> A (root)
 *   A (root) --cites--> E (outgoing reference)
 *   E --links_to--> A (cycle back to A)
 */
function createGraphFixtureDeps() {
  const conceptsByPath: Record<string, SearchItem> = {
    'notes/article/root-a.md': fakeItem('con_a', 'notes/article/root-a.md', 'Root Article A'),
    'notes/github/dep-b.md': fakeItem('con_b', 'notes/github/dep-b.md', 'Dependent B'),
    'notes/papers/dep-c.md': fakeItem('con_c', 'notes/papers/dep-c.md', 'Dependent C'),
    'notes/web/dep-d.md': fakeItem('con_d', 'notes/web/dep-d.md', 'Dependent D'),
    'notes/quantization/ref-e.md': fakeItem('con_e', 'notes/quantization/ref-e.md', 'Reference E'),
  };
  const secC = fakeItem('sec_c1', 'notes/papers/dep-c.md', 'Section in C', 'section');

  const allNodes: SearchItem[] = [...Object.values(conceptsByPath), secC];

  const edgesBySeed: Record<string, Record<string, unknown>[]> = {
    con_a: [
      { kind: 'cites', from_id: 'con_b', to_id: 'con_a', target_state: 'resolved' },
      { kind: 'cites', from_id: 'con_a', to_id: 'con_e', target_state: 'resolved' },
      { kind: 'links_to', from_id: 'con_e', to_id: 'con_a', target_state: 'resolved' },
    ],
    con_b: [
      { kind: 'contains', from_id: 'con_c', to_id: 'sec_c1', target_state: 'resolved' },
      { kind: 'links_to', from_id: 'sec_c1', to_id: 'con_b', target_state: 'resolved' },
      { kind: 'cites', from_id: 'con_b', to_id: 'con_a', target_state: 'resolved' },
    ],
    con_c: [
      { kind: 'cites', from_id: 'con_d', to_id: 'con_c', target_state: 'resolved' },
      { kind: 'contains', from_id: 'con_c', to_id: 'sec_c1', target_state: 'resolved' },
      { kind: 'links_to', from_id: 'sec_c1', to_id: 'con_b', target_state: 'resolved' },
    ],
    con_d: [{ kind: 'cites', from_id: 'con_d', to_id: 'con_c', target_state: 'resolved' }],
    con_e: [
      { kind: 'cites', from_id: 'con_a', to_id: 'con_e', target_state: 'resolved' },
      { kind: 'links_to', from_id: 'con_e', to_id: 'con_a', target_state: 'resolved' },
    ],
  };

  return {
    lookupByPath: async (path: string) => {
      const found = conceptsByPath[path];
      const result: LookupResult = {
        context: fakeContext(),
        items: found ? [found] : [],
        total: { kind: 'exact', value: found ? 1 : 0 },
        truncation: { truncated: false, reason: null },
      } as unknown as LookupResult;
      return ok(result);
    },
    getRelations: async (req: RelationsRequest) => {
      const result: RelationsResult = {
        context: fakeContext(),
        nodes: allNodes,
        edges: edgesBySeed[req.seed_id] ?? [],
        truncation: { truncated: false, reason: null },
      } as unknown as RelationsResult;
      return ok(result);
    },
  };
}

describe('buildDependencyGraph multi-depth traversal and section collapsing', () => {
  it('traverses dependents strictly up to depth 1, 2, and 3 and collapses section edges to owning documents', async () => {
    const deps = createGraphFixtureDeps();

    const g1 = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 1, direction: 'dependents' },
      deps,
    );
    expect(g1).not.toBeNull();
    expect(g1?.nodes.map((n) => `${n.depth}:${n.path}`)).toEqual([
      '0:notes/article/root-a.md',
      '1:notes/github/dep-b.md',
      '1:notes/quantization/ref-e.md',
    ]);
    expect(g1?.maxObservedDepth).toBe(1);

    const g2 = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 2, direction: 'dependents' },
      deps,
    );
    expect(g2).not.toBeNull();
    // Section `sec_c1 -> con_b` must collapse cleanly onto document `notes/papers/dep-c.md` at depth 2.
    expect(g2?.nodes.map((n) => `${n.depth}:${n.path}`)).toEqual([
      '0:notes/article/root-a.md',
      '1:notes/github/dep-b.md',
      '1:notes/quantization/ref-e.md',
      '2:notes/papers/dep-c.md',
    ]);
    expect(
      g2?.edges.some(
        (e) => e.sourcePath === 'notes/papers/dep-c.md' && e.targetPath === 'notes/github/dep-b.md',
      ),
    ).toBe(true);

    const g3 = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 3, direction: 'dependents' },
      deps,
    );
    expect(g3?.nodes.map((n) => `${n.depth}:${n.path}`)).toEqual([
      '0:notes/article/root-a.md',
      '1:notes/github/dep-b.md',
      '1:notes/quantization/ref-e.md',
      '2:notes/papers/dep-c.md',
      '3:notes/web/dep-d.md',
    ]);
    expect(g3?.maxObservedDepth).toBe(3);
  });

  it('supports outgoing references mode, preserves cycle back-edges, and enforces maxNodes truncation', async () => {
    const deps = createGraphFixtureDeps();
    const refsDepth1 = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 1, direction: 'references' },
      deps,
    );
    expect(refsDepth1?.nodes.map((n) => n.path)).toEqual([
      'notes/article/root-a.md',
      'notes/quantization/ref-e.md',
    ]);
    expect(refsDepth1?.edges).toHaveLength(1);
    expect(refsDepth1?.edges[0]?.sourcePath).toBe('notes/article/root-a.md');
    expect(refsDepth1?.edges[0]?.targetPath).toBe('notes/quantization/ref-e.md');

    const refsDepth2 = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 2, direction: 'references' },
      deps,
    );
    expect(refsDepth2?.nodes).toHaveLength(2);
    expect(refsDepth2?.edges.map((e) => `${e.sourcePath}->${e.targetPath}`)).toEqual([
      'notes/article/root-a.md->notes/quantization/ref-e.md',
      'notes/quantization/ref-e.md->notes/article/root-a.md',
    ]);

    const capped = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 3, direction: 'dependents', maxNodes: 2 },
      deps,
    );
    expect(capped?.nodes).toHaveLength(2);
    expect(capped?.truncated).toBe(true);
  });

  it('computes deterministic radial layout with centered root, increasing ring radii, and curved paths', async () => {
    const deps = createGraphFixtureDeps();
    const graph = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 3, direction: 'dependents' },
      deps,
    );
    expect(graph).not.toBeNull();
    if (graph === null) {
      return;
    }

    const layout = layoutDependencyGraph(graph, 640, 520);
    const root = layout.nodes.find((n) => n.depth === 0);
    expect(root?.x).toBe(320);
    expect(root?.y).toBe(260);
    expect(layout.rings.map((r) => r.depth)).toEqual([1, 2, 3]);
    expect(layout.rings[0]!.radius).toBeLessThan(layout.rings[1]!.radius);
    expect(layout.rings[1]!.radius).toBeLessThan(layout.rings[2]!.radius);

    for (const node of layout.nodes) {
      expect(Number.isFinite(node.x)).toBe(true);
      expect(Number.isFinite(node.y)).toBe(true);
    }
    for (const edge of layout.edges) {
      expect(edge.pathD.startsWith('M ')).toBe(true);
      expect(edge.pathD).toContain(' Q ');
    }
  });

  it('clamps depths, parses directions, and classifies corpus collections on built nodes', async () => {
    expect(clampGraphDepth(0)).toBe(1);
    expect(clampGraphDepth(99)).toBe(4);
    expect(clampGraphDepth(undefined)).toBe(2);
    expect(parseGraphDirection('references')).toBe('references');
    expect(parseGraphDirection('invalid')).toBe('dependents');

    const g = await buildDependencyGraph(
      'notes/article/root-a.md',
      { depth: 3, direction: 'dependents' },
      createGraphFixtureDeps(),
    );
    const byPath = new Map(g?.nodes.map((n) => [n.path, n.collection]));
    expect(byPath.get('notes/article/root-a.md')).toBe('article');
    expect(byPath.get('notes/github/dep-b.md')).toBe('github');
    expect(byPath.get('notes/papers/dep-c.md')).toBe('papers');
    expect(byPath.get('notes/web/dep-d.md')).toBe('web');
    expect(byPath.get('notes/quantization/ref-e.md')).toBe('quantization');
  });
});
