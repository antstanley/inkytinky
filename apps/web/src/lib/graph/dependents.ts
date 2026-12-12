/**
 * Pure bounded document-level BFS and deterministic radial-ring layout engine
 * for the interactive dependents graph sidebar.
 */

import type { LookupResult, RelationsRequest, RelationsResult, SearchItem } from 'okf-search-wasm';
import { invariant } from '#lib/assert.ts';
import {
  GRAPH_BFS_EXPANSIONS_MAX,
  GRAPH_DEPTH_DEFAULT,
  GRAPH_DEPTH_MAX,
  GRAPH_DEPTH_MIN,
  GRAPH_EDGES_MAX,
  GRAPH_NODES_MAX,
} from '#lib/limits.ts';
import type { AppError, Result } from '#lib/schemas.ts';
import { normalizeRelationEdges } from '#lib/search/helpers.ts';

/** Traversal mode for the interactive graph sidebar. */
export type GraphDirection = 'dependents' | 'references' | 'both';

/** Primary collection category derived from a corpus-relative path. */
type CorpusCollection =
  | 'article'
  | 'papers'
  | 'quantization'
  | 'github'
  | 'expanded'
  | 'web'
  | 'root';

/** Document node inside a resolved dependency graph. */
interface DependencyGraphNode {
  readonly path: string;
  readonly entityId: string;
  readonly title: string;
  readonly collection: CorpusCollection;
  readonly depth: number;
  readonly inDegree: number;
  readonly outDegree: number;
}

/** Directed document-to-document citation/link edge (`sourcePath` cites/links to `targetPath`). */
interface DependencyGraphEdge {
  readonly id: string;
  readonly sourcePath: string;
  readonly targetPath: string;
  readonly kind: string;
  readonly count: number;
}

/** Direct upstream parent document of `rootPath` (for navigating back up the citation chain). */
interface GraphParentNode {
  readonly path: string;
  readonly entityId: string;
  readonly title: string;
  readonly collection: CorpusCollection;
  readonly kind: string;
}

/** Resolved bounded dependency graph centered on `rootPath`. */
export interface DependencyGraph {
  readonly rootPath: string;
  readonly direction: GraphDirection;
  readonly maxDepth: number;
  readonly maxObservedDepth: number;
  readonly nodes: readonly DependencyGraphNode[];
  readonly edges: readonly DependencyGraphEdge[];
  readonly rootParents: readonly GraphParentNode[];
  readonly rootIncomingCount: number;
  readonly rootOutgoingCount: number;
  readonly truncated: boolean;
}

/** Positioned SVG node ready for rendering and interaction. */
export interface LayoutNode extends DependencyGraphNode {
  readonly x: number;
  readonly y: number;
  readonly angle: number;
  readonly radius: number;
  readonly shortLabel: string;
}

/** Positioned SVG curved edge with arrowhead stopping cleanly at target boundary. */
interface LayoutEdge extends DependencyGraphEdge {
  readonly pathD: string;
  readonly sourceDepth: number;
  readonly targetDepth: number;
}

/** Concentric depth guide ring geometry for the SVG backdrop. */
interface DepthRingGuide {
  readonly depth: number;
  readonly radius: number;
  readonly nodeCount: number;
}

/** Complete deterministic SVG layout output. */
interface GraphLayout {
  readonly width: number;
  readonly height: number;
  readonly cx: number;
  readonly cy: number;
  readonly rings: readonly DepthRingGuide[];
  readonly nodes: readonly LayoutNode[];
  readonly edges: readonly LayoutEdge[];
}

/** Query callbacks injected into `buildDependencyGraph` for pure testability. */
interface GraphQueryDeps {
  readonly lookupByPath: (path: string) => Promise<Result<LookupResult, AppError>>;
  readonly getRelations: (request: RelationsRequest) => Promise<Result<RelationsResult, AppError>>;
}

/** Options controlling bounded graph construction. */
interface BuildGraphOptions {
  readonly depth?: number;
  readonly direction?: GraphDirection;
  readonly maxNodes?: number;
  readonly maxEdges?: number;
  readonly signal?: AbortSignal;
}

interface MutableNodeRecord {
  readonly path: string;
  entityId: string;
  title: string;
  readonly collection: CorpusCollection;
  depth: number;
  inDegree: number;
  outDegree: number;
}

interface MutableEdgeRecord {
  readonly sourcePath: string;
  readonly targetPath: string;
  kind: string;
  count: number;
}

const EDGE_KIND_PRIORITY: Readonly<Record<string, number>> = {
  cites: 3,
  field_ref: 2,
  links_to: 1,
};

/** Clamps an arbitrary depth number into the supported `GRAPH_DEPTH_MIN..=GRAPH_DEPTH_MAX` range. */
export function clampGraphDepth(raw: number | null | undefined): number {
  if (typeof raw !== 'number' || !Number.isFinite(raw)) {
    return GRAPH_DEPTH_DEFAULT;
  }
  const rounded = Math.round(raw);
  if (rounded < GRAPH_DEPTH_MIN) {
    return GRAPH_DEPTH_MIN;
  }
  if (rounded > GRAPH_DEPTH_MAX) {
    return GRAPH_DEPTH_MAX;
  }
  return rounded;
}

/** Parses an arbitrary query parameter into a valid `GraphDirection` (defaults to `'dependents'`). */
export function parseGraphDirection(raw: string | null | undefined): GraphDirection {
  if (raw === 'dependents' || raw === 'references' || raw === 'both') {
    return raw;
  }
  return 'dependents';
}

/** Derives a compact collection tag from a POSIX corpus-relative path. */
function deriveCollectionTag(path: string): CorpusCollection {
  if (path.startsWith('notes/article/')) {
    return 'article';
  }
  if (path.startsWith('notes/papers/')) {
    return 'papers';
  }
  if (path.startsWith('notes/quantization/')) {
    return 'quantization';
  }
  if (path.startsWith('notes/github/')) {
    return 'github';
  }
  if (path.startsWith('notes/expanded/')) {
    return 'expanded';
  }
  if (path.startsWith('notes/web/')) {
    return 'web';
  }
  return 'root';
}

/** Formats a short, readable node label suitable for compact SVG pills. */
function shortNodeLabel(title: string, path: string, maxChars = 24): string {
  const base = title.trim().length > 0 ? title.trim() : basenameWithoutExt(path);
  if (base.length <= maxChars) {
    return base;
  }
  return `${base.slice(0, Math.max(1, maxChars - 1)).trimEnd()}…`;
}

function basenameWithoutExt(path: string): string {
  const seg = path.split('/').pop() ?? path;
  return seg.endsWith('.md') ? seg.slice(0, -3) : seg;
}

function pickCanonicalItem(items: readonly SearchItem[], path: string): SearchItem | null {
  const matching = items.filter((item) => item.relative_path === path);
  if (matching.length === 0) {
    return null;
  }
  return (
    matching.find((item) => item.entity_kind === 'concept') ??
    matching.find((item) => item.entity_kind !== 'section') ??
    matching[0] ??
    null
  );
}

function pickHigherPriorityKind(current: string, candidate: string): string {
  const currentScore = EDGE_KIND_PRIORITY[current] ?? 0;
  const candidateScore = EDGE_KIND_PRIORITY[candidate] ?? 0;
  return candidateScore > currentScore ? candidate : current;
}

/**
 * Builds a bounded multi-hop document dependency graph starting at `rootPath`.
 *
 * Collapses section-level OKF edges onto their owning Markdown document concepts so depth `D`
 * always reflects true document-to-document hops (`1..=4`).
 */
export async function buildDependencyGraph(
  rootPath: string,
  options: BuildGraphOptions,
  deps: GraphQueryDeps,
): Promise<DependencyGraph | null> {
  invariant(rootPath.length > 0, 'rootPath must be non-empty');
  const maxDepth = clampGraphDepth(options.depth);
  const direction: GraphDirection = options.direction ?? 'dependents';
  const maxNodes = Math.max(2, Math.min(options.maxNodes ?? GRAPH_NODES_MAX, GRAPH_NODES_MAX));
  const maxEdges = Math.max(1, Math.min(options.maxEdges ?? GRAPH_EDGES_MAX, GRAPH_EDGES_MAX));

  if (options.signal?.aborted) {
    return null;
  }

  const rootLookup = await deps.lookupByPath(rootPath);
  if (options.signal?.aborted || !rootLookup.ok) {
    return null;
  }
  const rootItem = pickCanonicalItem(rootLookup.value.items, rootPath);
  if (rootItem === null) {
    return null;
  }

  const nodesByPath = new Map<string, MutableNodeRecord>();
  const edgesByKey = new Map<string, MutableEdgeRecord>();
  const conceptCache = new Map<string, { entityId: string; title: string }>();
  conceptCache.set(rootPath, {
    entityId: rootItem.entity_id,
    title: rootItem.title || basenameWithoutExt(rootPath),
  });

  nodesByPath.set(rootPath, {
    path: rootPath,
    entityId: rootItem.entity_id,
    title: rootItem.title || basenameWithoutExt(rootPath),
    collection: deriveCollectionTag(rootPath),
    depth: 0,
    inDegree: 0,
    outDegree: 0,
  });

  const queue: string[] = [rootPath];
  const expanded = new Set<string>();
  let expansions = 0;
  let truncated = false;
  let rootIncomingCount = 0;
  let rootOutgoingCount = 0;
  const rootParents: GraphParentNode[] = [];

  async function resolveDocumentConcept(
    targetPath: string,
    hintNodes: readonly SearchItem[],
    fallbackTitle: string,
    fallbackEntityId: string | null,
  ): Promise<{ entityId: string; title: string } | null> {
    const cached = conceptCache.get(targetPath);
    if (cached !== undefined) {
      return cached;
    }
    const hintConcept = hintNodes.find(
      (n) => n.relative_path === targetPath && n.entity_kind === 'concept',
    );
    if (hintConcept !== undefined) {
      const resolved = {
        entityId: hintConcept.entity_id,
        title: hintConcept.title || fallbackTitle || basenameWithoutExt(targetPath),
      };
      conceptCache.set(targetPath, resolved);
      return resolved;
    }
    if (options.signal?.aborted) {
      return null;
    }
    const lookupRes = await deps.lookupByPath(targetPath);
    if (lookupRes.ok) {
      const canonical = pickCanonicalItem(lookupRes.value.items, targetPath);
      if (canonical !== null) {
        const resolved = {
          entityId: canonical.entity_id,
          title: canonical.title || fallbackTitle || basenameWithoutExt(targetPath),
        };
        conceptCache.set(targetPath, resolved);
        return resolved;
      }
    }
    if (fallbackEntityId !== null) {
      const resolved = {
        entityId: fallbackEntityId,
        title: fallbackTitle || basenameWithoutExt(targetPath),
      };
      conceptCache.set(targetPath, resolved);
      return resolved;
    }
    return null;
  }

  while (queue.length > 0 && expansions < GRAPH_BFS_EXPANSIONS_MAX) {
    if (options.signal?.aborted) {
      return null;
    }
    const currentPath = queue.shift();
    if (currentPath === undefined || expanded.has(currentPath)) {
      continue;
    }
    const currentNode = nodesByPath.get(currentPath);
    if (currentNode === undefined || currentNode.depth >= maxDepth) {
      continue;
    }
    expanded.add(currentPath);
    expansions += 1;

    const relRes = await deps.getRelations({
      seed_id: currentNode.entityId,
      direction: 'both',
      depth: 2,
    });
    if (options.signal?.aborted) {
      return null;
    }
    if (!relRes.ok) {
      continue;
    }

    const normalized = normalizeRelationEdges(relRes.value, currentNode.entityId, currentPath);
    const resolvedIncoming = normalized.incoming.filter(
      (e) => e.peerPath !== null && e.peerPath !== currentPath,
    );
    const resolvedOutgoing = normalized.outgoing.filter(
      (e) => e.peerPath !== null && e.peerPath !== currentPath,
    );

    if (currentPath === rootPath) {
      rootIncomingCount = new Set(resolvedIncoming.map((e) => e.peerPath)).size;
      rootOutgoingCount = new Set(resolvedOutgoing.map((e) => e.peerPath)).size;

      // Resolve direct 1-hop upstream parent(s) opposite the active traversal direction.
      const parentSourceEdges = direction === 'references' ? resolvedIncoming : resolvedOutgoing;
      const seenParents = new Set<string>();
      const sortedParents = [...parentSourceEdges].sort((a, b) =>
        (a.peerPath ?? '').localeCompare(b.peerPath ?? ''),
      );
      for (const edge of sortedParents) {
        if (edge.peerPath === null || seenParents.has(edge.peerPath) || rootParents.length >= 4) {
          continue;
        }
        seenParents.add(edge.peerPath);
        const concept = await resolveDocumentConcept(
          edge.peerPath,
          relRes.value.nodes,
          edge.peerTitle,
          edge.peerEntityId,
        );
        if (concept !== null) {
          rootParents.push({
            path: edge.peerPath,
            entityId: concept.entityId,
            title: concept.title,
            collection: deriveCollectionTag(edge.peerPath),
            kind: edge.kind,
          });
        }
      }
    }

    const candidates: Array<{
      readonly sourcePath: string;
      readonly targetPath: string;
      readonly peerPath: string;
      readonly peerTitle: string;
      readonly peerEntityId: string | null;
      readonly kind: string;
    }> = [];

    if (direction === 'dependents' || direction === 'both') {
      for (const edge of resolvedIncoming) {
        if (edge.peerPath !== null) {
          candidates.push({
            sourcePath: edge.peerPath,
            targetPath: currentPath,
            peerPath: edge.peerPath,
            peerTitle: edge.peerTitle,
            peerEntityId: edge.peerEntityId,
            kind: edge.kind,
          });
        }
      }
    }

    if (direction === 'references' || direction === 'both') {
      for (const edge of resolvedOutgoing) {
        if (edge.peerPath !== null) {
          candidates.push({
            sourcePath: currentPath,
            targetPath: edge.peerPath,
            peerPath: edge.peerPath,
            peerTitle: edge.peerTitle,
            peerEntityId: edge.peerEntityId,
            kind: edge.kind,
          });
        }
      }
    }

    // Deterministic ordering so truncation always yields reproducible subgraphs.
    candidates.sort((a, b) => a.peerPath.localeCompare(b.peerPath));

    for (const cand of candidates) {
      if (options.signal?.aborted) {
        return null;
      }
      const nextDepth = currentNode.depth + 1;
      const existingPeer = nodesByPath.get(cand.peerPath);
      if (existingPeer === undefined) {
        if (nodesByPath.size >= maxNodes) {
          truncated = true;
          continue;
        }
        const concept = await resolveDocumentConcept(
          cand.peerPath,
          relRes.value.nodes,
          cand.peerTitle,
          cand.peerEntityId,
        );
        if (concept === null) {
          continue;
        }
        nodesByPath.set(cand.peerPath, {
          path: cand.peerPath,
          entityId: concept.entityId,
          title: concept.title,
          collection: deriveCollectionTag(cand.peerPath),
          depth: nextDepth,
          inDegree: 0,
          outDegree: 0,
        });
        if (nextDepth < maxDepth) {
          queue.push(cand.peerPath);
        }
      } else if (nextDepth < existingPeer.depth) {
        existingPeer.depth = nextDepth;
      }

      const edgeKey = `${cand.sourcePath}->${cand.targetPath}`;
      const existingEdge = edgesByKey.get(edgeKey);
      if (existingEdge !== undefined) {
        existingEdge.kind = pickHigherPriorityKind(existingEdge.kind, cand.kind);
        existingEdge.count += 1;
      } else if (edgesByKey.size < maxEdges) {
        edgesByKey.set(edgeKey, {
          sourcePath: cand.sourcePath,
          targetPath: cand.targetPath,
          kind: cand.kind,
          count: 1,
        });
      } else {
        truncated = true;
      }
    }
  }

  if (queue.length > 0) {
    truncated = true;
  }

  for (const edge of edgesByKey.values()) {
    const src = nodesByPath.get(edge.sourcePath);
    const dst = nodesByPath.get(edge.targetPath);
    if (src !== undefined && dst !== undefined) {
      src.outDegree += 1;
      dst.inDegree += 1;
    }
  }

  const nodes: DependencyGraphNode[] = [...nodesByPath.values()].sort((a, b) => {
    if (a.depth !== b.depth) {
      return a.depth - b.depth;
    }
    return a.path.localeCompare(b.path);
  });

  const edges: DependencyGraphEdge[] = [...edgesByKey.entries()]
    .map(([id, rec]) => ({
      id,
      sourcePath: rec.sourcePath,
      targetPath: rec.targetPath,
      kind: rec.kind,
      count: rec.count,
    }))
    .sort((a, b) => a.id.localeCompare(b.id));

  let maxObservedDepth = 0;
  for (const node of nodes) {
    if (node.depth > maxObservedDepth) {
      maxObservedDepth = node.depth;
    }
  }

  return {
    rootPath,
    direction,
    maxDepth,
    maxObservedDepth,
    nodes,
    edges,
    rootParents,
    rootIncomingCount,
    rootOutgoingCount,
    truncated,
  };
}

/**
 * Computes a deterministic radial-ring SVG layout with angular barycenter ordering
 * so child rings cluster outside their parents with minimal edge crossings.
 */
export function layoutDependencyGraph(
  graph: DependencyGraph,
  width = 640,
  height = 520,
): GraphLayout {
  invariant(width > 0 && height > 0, 'graph layout dimensions must be positive');
  const cx = width / 2;
  const cy = height / 2;
  const maxRadius = Math.min(width, height) * 0.43;

  const byDepth = new Map<number, DependencyGraphNode[]>();
  for (const node of graph.nodes) {
    const bucket = byDepth.get(node.depth);
    if (bucket !== undefined) {
      bucket.push(node);
    } else {
      byDepth.set(node.depth, [node]);
    }
  }

  const effectiveMaxDepth = Math.max(1, graph.maxObservedDepth);
  const ringRadii = computeRingRadii(effectiveMaxDepth, maxRadius);
  const positioned = new Map<string, LayoutNode>();

  // Parent adjacency for angular barycenter sorting on depth >= 2.
  const neighborPaths = new Map<string, string[]>();
  for (const edge of graph.edges) {
    const a = neighborPaths.get(edge.sourcePath) ?? [];
    a.push(edge.targetPath);
    neighborPaths.set(edge.sourcePath, a);
    const b = neighborPaths.get(edge.targetPath) ?? [];
    b.push(edge.sourcePath);
    neighborPaths.set(edge.targetPath, b);
  }

  // Place root at exact center.
  const rootNodes = byDepth.get(0) ?? [];
  for (const root of rootNodes) {
    positioned.set(root.path, {
      ...root,
      x: cx,
      y: cy,
      angle: -Math.PI / 2,
      radius: 13,
      shortLabel: shortNodeLabel(root.title, root.path, 26),
    });
  }

  const rings: DepthRingGuide[] = [];
  for (let d = 1; d <= graph.maxObservedDepth; d += 1) {
    const ringNodes = [...(byDepth.get(d) ?? [])];
    const baseRadius = ringRadii[d] ?? maxRadius;
    rings.push({ depth: d, radius: baseRadius, nodeCount: ringNodes.length });
    if (ringNodes.length === 0) {
      continue;
    }

    if (d === 1) {
      ringNodes.sort((a, b) => {
        if (a.collection !== b.collection) {
          return a.collection.localeCompare(b.collection);
        }
        return a.path.localeCompare(b.path);
      });
    } else {
      ringNodes.sort((a, b) => {
        const angleA = parentAverageAngle(a.path, d, neighborPaths, positioned);
        const angleB = parentAverageAngle(b.path, d, neighborPaths, positioned);
        if (Math.abs(angleA - angleB) > 1e-4) {
          return angleA - angleB;
        }
        return a.path.localeCompare(b.path);
      });
    }

    const count = ringNodes.length;
    const nodeRadius = d === 1 ? 9 : d === 2 ? 7.5 : 6.5;
    const staggerAmplitude = count > 16 ? 11 : count > 10 ? 6 : 0;

    for (let i = 0; i < count; i += 1) {
      const node = ringNodes[i];
      if (node === undefined) {
        continue;
      }
      const angle = -Math.PI / 2 + (2 * Math.PI * i) / count;
      const stagger =
        staggerAmplitude > 0 ? (i % 2 === 0 ? -staggerAmplitude : staggerAmplitude) : 0;
      const r = Math.max(36, baseRadius + stagger);
      positioned.set(node.path, {
        ...node,
        x: round2(cx + Math.cos(angle) * r),
        y: round2(cy + Math.sin(angle) * r),
        angle,
        radius: nodeRadius,
        shortLabel: shortNodeLabel(node.title, node.path, d === 1 ? 22 : 18),
      });
    }
  }

  const edgeLookup = new Set(graph.edges.map((e) => `${e.sourcePath}->${e.targetPath}`));
  const layoutEdges: LayoutEdge[] = [];
  for (const edge of graph.edges) {
    const src = positioned.get(edge.sourcePath);
    const dst = positioned.get(edge.targetPath);
    if (src === undefined || dst === undefined) {
      continue;
    }
    const hasReverse = edgeLookup.has(`${edge.targetPath}->${edge.sourcePath}`);
    const pathD = buildCurvedEdgePath(src, dst, hasReverse);
    layoutEdges.push({
      ...edge,
      pathD,
      sourceDepth: src.depth,
      targetDepth: dst.depth,
    });
  }

  return {
    width,
    height,
    cx,
    cy,
    rings,
    nodes: [...positioned.values()],
    edges: layoutEdges,
  };
}

function computeRingRadii(maxDepth: number, maxRadius: number): readonly number[] {
  const radii: number[] = [0];
  const minRing = maxDepth === 1 ? maxRadius * 0.78 : maxRadius * 0.36;
  for (let d = 1; d <= maxDepth; d += 1) {
    const t = maxDepth === 1 ? 1 : (d - 1) / (maxDepth - 1);
    radii.push(round2(minRing + (maxRadius - minRing) * t));
  }
  return radii;
}

function parentAverageAngle(
  path: string,
  depth: number,
  neighborPaths: ReadonlyMap<string, readonly string[]>,
  positioned: ReadonlyMap<string, LayoutNode>,
): number {
  const neighbors = neighborPaths.get(path) ?? [];
  let sumSin = 0;
  let sumCos = 0;
  let count = 0;
  for (const nb of neighbors) {
    const placed = positioned.get(nb);
    if (placed !== undefined && placed.depth < depth) {
      sumSin += Math.sin(placed.angle);
      sumCos += Math.cos(placed.angle);
      count += 1;
    }
  }
  if (count === 0) {
    return 0;
  }
  const raw = Math.atan2(sumSin / count, sumCos / count);
  return raw < -Math.PI / 2 ? raw + 2 * Math.PI : raw;
}

function buildCurvedEdgePath(src: LayoutNode, dst: LayoutNode, bidirectional: boolean): string {
  const dx = dst.x - src.x;
  const dy = dst.y - src.y;
  const dist = Math.hypot(dx, dy);
  if (dist < 1) {
    return `M ${src.x} ${src.y} L ${dst.x} ${dst.y}`;
  }
  const ux = dx / dist;
  const uy = dy / dist;
  const startOffset = src.radius + 2;
  const endOffset = dst.radius + 7;
  const sx = src.x + ux * startOffset;
  const sy = src.y + uy * startOffset;
  const ex = dst.x - ux * endOffset;
  const ey = dst.y - uy * endOffset;

  // Perpendicular bow: subtle curve for same-ring or bidirectional edges so arrows never collide.
  const sameDepth = src.depth === dst.depth;
  const bow = bidirectional ? 22 : sameDepth ? 18 : Math.min(16, dist * 0.08);
  const mx = (sx + ex) / 2 - uy * bow;
  const my = (sy + ey) / 2 + ux * bow;
  return `M ${round2(sx)} ${round2(sy)} Q ${round2(mx)} ${round2(my)} ${round2(ex)} ${round2(ey)}`;
}

function round2(val: number): number {
  return Math.round(val * 100) / 100;
}
