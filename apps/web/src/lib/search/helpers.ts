/**
 * Pure formatting and route-encoding helpers shared by search, reader, and relations views.
 */

import type { CountPrecision, RelationsResult, SearchItem } from 'okf-search-wasm';
import { assertNever, invariant } from '#lib/assert.ts';

/** Normalized relation edge extracted from `okf-search-wasm` `RelationsResult.edges`. */
export interface NormalizedRelationEdge {
  readonly id: string;
  readonly kind: string;
  readonly direction: 'in' | 'out';
  readonly targetState: string;
  readonly peerEntityId: string | null;
  readonly peerPath: string | null;
  readonly peerTitle: string;
  readonly externalUrl: string | null;
  readonly fieldRole: string | null;
}

/** Curated collection shortcuts displayed on Home (`/`) and Search (`/search`). */
export interface CollectionShortcut {
  readonly id: string;
  readonly label: string;
  readonly pathGlob: string;
  readonly description: string;
}

/** Primary Tier 3/4 collections exposed as one-click filter shortcuts. */
export const COLLECTION_SHORTCUTS: readonly CollectionShortcut[] = [
  {
    id: 'papers',
    label: 'papers',
    pathGlob: 'notes/papers/**',
    description: 'Curated research paper notes',
  },
  {
    id: 'quantization',
    label: 'quantization',
    pathGlob: 'notes/quantization/**',
    description: 'Low-bit KV & weight quantization reviews',
  },
  {
    id: 'github',
    label: 'github',
    pathGlob: 'notes/github/**',
    description: 'Engine & repository technical reports',
  },
  {
    id: 'expanded',
    label: 'expanded',
    pathGlob: 'notes/expanded/**',
    description: 'Deep full-text literature reviews',
  },
  {
    id: 'web',
    label: 'web',
    pathGlob: 'notes/web/**',
    description: 'Crawled engineering articles & references',
  },
];

/** Default seed entry points featured on Home (`/`) and used when `/relations` has no path. */
export const SEED_DOCUMENTS = [
  {
    path: 'notes/article/inkling-ikv.md',
    title: 'Pre-processed KV cartridges & sparse paging',
    summary:
      'File-level KV cache reuse and Walsh-Hadamard sparse paging measurements for Inkling 2 Mini.',
    tag: 'article',
  },
  {
    path: 'notes/github/erisinky.md',
    title: 'erisinky — Rust & Metal inference engine',
    summary:
      'Memory-mapped GGUF weights, sparse KV tiering, and Apple silicon throughput benchmarks.',
    tag: 'github',
  },
  {
    path: 'notes/web/depth-first-path.md',
    title: 'Depth-first corpus path & research entry',
    summary: 'Reference trail connecting inference architecture notes across the citation graph.',
    tag: 'web',
  },
] as const;

/** Returns `true` strictly for `http://` and `https://` URLs (rejects `javascript:`, `data:`, etc.). */
export function isSafeHttpUrl(raw: string): boolean {
  const trimmed = raw.trim();
  return /^https?:\/\/\S+$/i.test(trimmed);
}

/** Encodes a POSIX corpus path into a clean URL path preserving `/` separators. */
export function encodeCorpusRoutePath(path: string): string {
  invariant(path.length > 0, 'corpus route path must be non-empty');
  return path
    .split('/')
    .map((segment) => encodeURIComponent(segment))
    .join('/');
}

/** Extracts a concise string summary from an opaque OKF `trust` or `lifecycle` record. */
export function extractRecordLabel(
  record: Record<string, unknown> | null | undefined,
  preferredKeys: readonly string[],
): string | null {
  if (record === null || record === undefined) {
    return null;
  }
  for (const key of preferredKeys) {
    const val = record[key];
    if (typeof val === 'string' && val.trim().length > 0) {
      return val.trim();
    }
  }
  return null;
}

/** Formats an `okf-search` `CountPrecision` union honestly without inflating unknown counts. */
export function formatCountPrecision(precision: CountPrecision, shownCount: number): string {
  switch (precision.kind) {
    case 'exact':
      return `${precision.value.toLocaleString()} exact match${precision.value === 1 ? '' : 'es'}`;
    case 'at_least':
      return `At least ${precision.value.toLocaleString()} matches (showing ${shownCount.toLocaleString()})`;
    case 'unknown':
      return `Showing ${shownCount.toLocaleString()} matches (exact total unknown)`;
    default:
      assertNever(precision);
  }
}

/**
 * Extracts normalized incoming and outgoing authored relation edges from `RelationsResult`.
 *
 * Includes edges attached to the seed concept or any section contained within the same document,
 * excludes structural `contains` and hop-2 neighbor-to-neighbor edges, and deduplicates by peer.
 */
export function normalizeRelationEdges(
  result: RelationsResult,
  seedEntityId: string,
  seedPath?: string,
): {
  readonly incoming: readonly NormalizedRelationEdge[];
  readonly outgoing: readonly NormalizedRelationEdge[];
} {
  invariant(seedEntityId.length > 0, 'seedEntityId must be non-empty');
  const entityById = new Map<string, SearchItem>();
  for (const node of result.nodes) {
    entityById.set(node.entity_id, node);
  }
  const seedEntityIds = collectSeedEntityIds(result, seedEntityId, seedPath, entityById);

  const incoming: NormalizedRelationEdge[] = [];
  const outgoing: NormalizedRelationEdge[] = [];
  const seenKeys = new Set<string>();

  for (let idx = 0; idx < result.edges.length; idx += 1) {
    const raw = result.edges[idx];
    if (raw === undefined) {
      continue;
    }
    const edge = parseRawEdge(raw, idx, seedEntityIds, entityById);
    if (edge === null) {
      continue;
    }
    const dedupKey = `${edge.direction}|${edge.kind}|${edge.peerPath ?? edge.externalUrl ?? edge.peerEntityId ?? edge.peerTitle}`;
    if (seenKeys.has(dedupKey)) {
      continue;
    }
    seenKeys.add(dedupKey);
    if (edge.direction === 'in') {
      incoming.push(edge);
    } else {
      outgoing.push(edge);
    }
  }

  return { incoming, outgoing };
}

function collectSeedEntityIds(
  result: RelationsResult,
  seedEntityId: string,
  seedPath: string | undefined,
  entityById: ReadonlyMap<string, SearchItem>,
): Set<string> {
  const ids = new Set<string>([seedEntityId]);
  const resolvedPath = seedPath ?? entityById.get(seedEntityId)?.relative_path;
  if (resolvedPath !== undefined) {
    for (const node of result.nodes) {
      if (node.relative_path === resolvedPath) {
        ids.add(node.entity_id);
      }
    }
  }
  // Walk up to 2 structural `contains` hops so nested sections authored inside the seed doc count as owned.
  for (let pass = 0; pass < 2; pass += 1) {
    for (const raw of result.edges) {
      if (readStringField(raw, 'kind') !== 'contains') {
        continue;
      }
      const fromId = readEdgeSourceId(raw);
      const toId = readEdgeTargetId(raw);
      if (fromId !== null && toId !== null && ids.has(fromId)) {
        ids.add(toId);
      }
    }
  }
  return ids;
}

function readStringField(record: Record<string, unknown>, key: string): string | null {
  const val = record[key];
  return typeof val === 'string' && val.length > 0 ? val : null;
}

function readEdgeSourceId(raw: Record<string, unknown>): string | null {
  return (
    readStringField(raw, 'from_id') ??
    readStringField(raw, 'source_id') ??
    readStringField(raw, 'from_entity_id')
  );
}

function readEdgeTargetId(raw: Record<string, unknown>): string | null {
  return (
    readStringField(raw, 'to_id') ??
    readStringField(raw, 'target_id') ??
    readStringField(raw, 'to_entity_id')
  );
}

function parseRawEdge(
  raw: Record<string, unknown>,
  index: number,
  seedEntityIds: ReadonlySet<string>,
  entityById: ReadonlyMap<string, SearchItem>,
): NormalizedRelationEdge | null {
  const kind = readStringField(raw, 'kind') ?? 'links_to';
  if (kind === 'contains') {
    return null;
  }
  const sourceId = readEdgeSourceId(raw);
  const targetId = readEdgeTargetId(raw);
  const fromInSeed = sourceId !== null && seedEntityIds.has(sourceId);
  const toInSeed = targetId !== null && seedEntityIds.has(targetId);

  // Exclude internal self-edges and unrelated hop-2 neighbor-to-neighbor edges.
  if (fromInSeed === toInSeed) {
    return null;
  }

  const targetState = readStringField(raw, 'target_state') ?? 'resolved';
  const rawTarget =
    readStringField(raw, 'to_display') ??
    readStringField(raw, 'raw_target') ??
    readStringField(raw, 'target_raw') ??
    readStringField(raw, 'target_display');
  const fieldRole = readStringField(raw, 'field_role');

  const direction: 'in' | 'out' = toInSeed ? 'in' : 'out';
  const peerEntityId = direction === 'in' ? sourceId : targetId;
  const peerItem = peerEntityId !== null ? entityById.get(peerEntityId) : undefined;
  const peerPath = peerItem?.relative_path ?? null;

  const externalUrl =
    direction === 'out' &&
    targetState === 'external' &&
    rawTarget !== null &&
    isSafeHttpUrl(rawTarget)
      ? rawTarget
      : null;
  const fallbackLabel = direction === 'out' ? rawTarget : null;
  const peerTitle =
    peerItem?.title ?? fallbackLabel ?? peerPath ?? peerEntityId ?? `Unresolved ${kind} target`;

  return {
    id: `${direction}:${kind}:${peerEntityId ?? rawTarget ?? index}:${index}`,
    kind,
    direction,
    targetState,
    peerEntityId,
    peerPath,
    peerTitle,
    externalUrl,
    fieldRole,
  };
}
