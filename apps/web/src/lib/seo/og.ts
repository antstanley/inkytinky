/**
 * Canonical Open Graph & Twitter Card metadata registry and dynamic route resolver.
 *
 * Powers server-side rendered `<OpenGraphHead />` metadata and client-side navigation updates
 * with exact titles, descriptions, 1200×630 mascot preview assets, and image alt text.
 */

import { ARCHITECTURE_LABELS, FORGE_LABELS } from '#lib/projects/url.ts';
import type { ProjectDetailResponse } from '#lib/schemas.ts';
import { encodeCorpusRoutePath } from '#lib/search/helpers.ts';

const OG_SITE_NAME = 'inkytinky';
export const OG_DEFAULT_ORIGIN = 'https://inkytinky.dev';
const OG_IMAGE_WIDTH = 1200;
const OG_IMAGE_HEIGHT = 630;

type OgMascotId =
  | 'hero'
  | 'visor'
  | 'calibration'
  | 'tokyo'
  | 'lagos'
  | 'delhi'
  | 'rio'
  | 'london'
  | 'shanghai'
  | 'sydney'
  | 'cdmx'
  | 'nairobi'
  | 'istanbul';
export type OgType = 'website' | 'article';

export type OgCardKey =
  | 'home'
  | 'projects'
  | 'project-detail'
  | 'projects-new'
  | 'search'
  | 'doc'
  | 'relations'
  | 'graph'
  | 'status';

export type OgImagePath = `/og/${string}.png` | `/og/${string}.png?v=${string}`;

interface OgRoutePreset {
  readonly key: OgCardKey;
  readonly label: string;
  readonly samplePath: string;
  readonly routePattern: string;
  readonly mascot: OgMascotId;
  readonly mascotLabel: string;
  readonly accentHex: string;
  readonly ogType: OgType;
  readonly title: string;
  readonly description: string;
  readonly imagePath: `/og/${string}.png`;
  readonly imageAlt: string;
}

interface ResolvedOpenGraph {
  readonly key: OgCardKey;
  readonly siteName: string;
  readonly ogType: OgType;
  readonly title: string;
  readonly description: string;
  readonly canonicalUrl: string;
  readonly imagePath: OgImagePath;
  readonly imageUrl: string;
  readonly imageAlt: string;
  readonly imageWidth: number;
  readonly imageHeight: number;
  readonly twitterCard: 'summary_large_image';
  readonly mascot: OgMascotId;
  readonly mascotLabel: string;
}

interface OpenGraphOverrides {
  readonly title?: string | undefined;
  readonly description?: string | undefined;
  readonly ogType?: OgType | undefined;
  readonly imagePath?: OgImagePath | undefined;
  readonly imageAlt?: string | undefined;
}

const OG_ROUTE_PRESETS: readonly OgRoutePreset[] = [
  {
    key: 'home',
    label: 'Home',
    samplePath: '/',
    routePattern: '/',
    mascot: 'hero',
    mascotLabel: 'Hero (C2 · Memory Cartridge)',
    accentHex: '#72a8d0',
    ogType: 'website',
    title: 'inkytinky — OKF v0.2 Research Portal',
    description:
      'Citation-verified OKF v0.2 research corpus and ecosystem comparison matrix for Inkling 2 Mini inference engines, KV-cache cartridges, and sparse paging.',
    imagePath: '/og/home.png',
    imageAlt:
      'inkytinky research portal preview card featuring the half-human half-machine ASCII cyborg mascot swapping a glowing memory cartridge',
  },
  {
    key: 'projects',
    label: 'Projects Explorer',
    samplePath: '/projects',
    routePattern: '/projects',
    mascot: 'lagos',
    mascotLabel: 'Afropunk Lagos (Gold Fiber-Optic Locs)',
    accentHex: '#e0be72',
    ogType: 'website',
    title: 'Projects — inkytinky',
    description:
      'Explore community Inkling 2 Mini inference engines, Metal and CUDA kernels, KV-cache tools, and automated GPU-assessed OKF v0.2 project pages.',
    imagePath: '/og/projects.png',
    imageAlt:
      'inkytinky Projects Explorer preview card featuring the Afropunk Lagos cyberpunk ASCII mascot with gold fiber-optic locs and CUDA, Metal, and ROCm taxonomy badges',
  },
  {
    key: 'project-detail',
    label: 'Project Assessment',
    samplePath: '/projects/github-eriskii-erisinky',
    routePattern: '/projects/[slug]',
    mascot: 'tokyo',
    mascotLabel: 'Tokyo Nights (Non-Binary Neural Visor)',
    accentHex: '#e06ca8',
    ogType: 'article',
    title: 'Project Assessment — inkytinky',
    description:
      'Automated Inkling 2 Mini GPU project assessment with architecture breakdown, benchmarks, corpus research links, BLAKE3 provenance, and inference telemetry.',
    imagePath: '/og/project-detail.png',
    imageAlt:
      'inkytinky Project Report preview card featuring the Tokyo Nights non-binary cyberpunk ASCII mascot with BLAKE3 integrity and L40S inference telemetry badges',
  },
  {
    key: 'projects-new',
    label: 'Submit Project',
    samplePath: '/projects/new',
    routePattern: '/projects/new',
    mascot: 'rio',
    mascotLabel: 'Rio Latin Heat (GNC Waveform Visor)',
    accentHex: '#e26470',
    ogType: 'website',
    title: 'Add Project — inkytinky',
    description:
      'Submit a public GitHub, GitLab, Bitbucket, or Tangled repository for Git Smart HTTP verification and automated Inkling 2 Mini GPU assessment.',
    imagePath: '/og/projects-new.png',
    imageAlt:
      'inkytinky Submit Project preview card featuring the Rio Latin Heat gender-non-conforming cyberpunk ASCII mascot with turquoise waveform visor',
  },
  {
    key: 'search',
    label: 'Corpus Search',
    samplePath: '/search',
    routePattern: '/search',
    mascot: 'visor',
    mascotLabel: 'Visor (D · HUD Optic Visor)',
    accentHex: '#8bc0e8',
    ogType: 'website',
    title: 'Search · inkytinky',
    description:
      'Local-first off-thread okf-search-wasm hybrid BM25 and semantic search across Inkling KV-cache cartridges, sparse paging, and quantization notes.',
    imagePath: '/og/search.png',
    imageAlt:
      'inkytinky Corpus Search preview card featuring the optic-visor ASCII cyborg mascot and hybrid BM25 plus semantic WASM search tags',
  },
  {
    key: 'doc',
    label: 'Research Note',
    samplePath: '/doc/notes/article/inkling-ikv.md',
    routePattern: '/doc/[...path]',
    mascot: 'delhi',
    mascotLabel: 'Delhi Tech-Mystic (Third-Eye Ajna Tech)',
    accentHex: '#e8a848',
    ogType: 'article',
    title: 'Research Note · inkytinky',
    description:
      'Cryptographically BLAKE3-verified OKF v0.2 Markdown research note with YAML provenance, clickable corpus citations, and dependents rail.',
    imagePath: '/og/doc.png',
    imageAlt:
      'inkytinky Research Note preview card featuring the Delhi Tech-Mystic cyberpunk ASCII mascot with saffron third-eye lens and BLAKE3 provenance badges',
  },
  {
    key: 'relations',
    label: 'Citation Relations',
    samplePath: '/relations/notes/article/inkling-ikv.md',
    routePattern: '/relations/[...path]',
    mascot: 'cdmx',
    mascotLabel: 'CDMX Neon Calavera (Marigold & Filigree)',
    accentHex: '#f09a42',
    ogType: 'website',
    title: 'Relations · inkytinky',
    description:
      'Inspect bidirectional incoming dependents and outgoing research references up to 128 hops across the Inkling OKF v0.2 corpus.',
    imagePath: '/og/relations.png',
    imageAlt:
      'inkytinky Citation Relations preview card featuring the CDMX Neon Calavera cyberpunk ASCII mascot with marigold LEDs and 128-hop traversal badges',
  },
  {
    key: 'graph',
    label: 'Dependents Graph',
    samplePath: '/graph/notes/article/inkling-ikv.md',
    routePattern: '/graph/[...path]',
    mascot: 'shanghai',
    mascotLabel: 'Shanghai Jade Circuit (Jade Antennas)',
    accentHex: '#6cd6a8',
    ogType: 'website',
    title: 'Dependents Graph · inkytinky',
    description:
      'Interactive concentric citation graph paired side-by-side with citation-verified OKF v0.2 research articles.',
    imagePath: '/og/graph.png',
    imageAlt:
      'inkytinky Dependents Graph preview card featuring the Shanghai Jade Circuit cyberpunk ASCII mascot with holographic cube and concentric ring badges',
  },
  {
    key: 'status',
    label: 'Status & Diagnostics',
    samplePath: '/status',
    routePattern: '/status',
    mascot: 'calibration',
    mascotLabel: 'Calibration (A · Forearm Stylus)',
    accentHex: '#7ecfa4',
    ogType: 'website',
    title: 'Index Status & Diagnostics · inkytinky',
    description:
      'Live OSNM manifest generation, shard integrity, Web Worker hydration status, and OKF v0.2 corpus diagnostics for inkytinky.',
    imagePath: '/og/status.png',
    imageAlt:
      'inkytinky Portal Status preview card featuring the calibration ASCII cyborg mascot and OSNM manifest diagnostics badges',
  },
];

const PRESET_BY_KEY = new Map<OgCardKey, OgRoutePreset>(
  OG_ROUTE_PRESETS.map((preset) => [preset.key, preset]),
);

/** Returns a checked-in route preset by key. */
export function getOgPreset(key: OgCardKey): OgRoutePreset {
  const preset = PRESET_BY_KEY.get(key);
  if (preset !== undefined) {
    return preset;
  }
  return OG_ROUTE_PRESETS[0]!;
}

/** Normalizes an origin (`https://inkytinky.dev`) without trailing slash. */
function normalizeOrigin(origin: string | undefined): string {
  const trimmed = (origin ?? '').trim();
  if (trimmed.length === 0) {
    return OG_DEFAULT_ORIGIN;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      return OG_DEFAULT_ORIGIN;
    }
    return parsed.origin;
  } catch {
    return OG_DEFAULT_ORIGIN;
  }
}

/** Normalizes a pathname so it always starts with `/` and drops trailing slashes (except root). */
function normalizePathname(rawPath: string): string {
  const trimmed = rawPath.trim();
  if (trimmed.length === 0 || trimmed === '/') {
    return '/';
  }
  const withoutQuery = trimmed.split(/[?#]/, 1)[0] ?? '/';
  const withSlash = withoutQuery.startsWith('/') ? withoutQuery : `/${withoutQuery}`;
  const stripped = withSlash.replace(/\/+$/, '');
  return stripped.length > 0 ? stripped : '/';
}

/** Formats a repository slug (`github-eriskii-erisinky`) into a clean display label. */
function humanizeProjectSlug(rawSlug: string): string {
  let decoded = rawSlug;
  try {
    decoded = decodeURIComponent(rawSlug);
  } catch {
    decoded = rawSlug;
  }
  const stripped = decoded.replace(/^(github|gitlab|bitbucket|tangled)-/i, '');
  const parts = stripped.split('-').filter((p) => p.length > 0);
  if (parts.length <= 1) {
    return stripped || decoded;
  }
  const [owner, ...rest] = parts;
  return `${owner}/${rest.join('-')}`;
}

/** Formats a corpus path (`notes/article/inkling-ikv.md`) into a readable title. */
export function humanizeCorpusPath(rawPath: string): string {
  let decoded = rawPath;
  try {
    decoded = decodeURIComponent(rawPath);
  } catch {
    decoded = rawPath;
  }
  const clean = decoded.replace(/^\/+/, '').replace(/\.md$/i, '');
  const segments = clean.split('/').filter((s) => s.length > 0);
  const leaf = segments[segments.length - 1] ?? clean;
  if (leaf.length === 0) {
    return 'Research Note';
  }
  return leaf
    .split(/[-_]+/)
    .filter((w) => w.length > 0)
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(' ');
}

/** Truncates descriptions cleanly at word boundaries to stay crawler-friendly. */
function clampOgText(input: string, maxChars: number): string {
  const singleLine = input.replace(/\s+/g, ' ').trim();
  if (singleLine.length <= maxChars) {
    return singleLine;
  }
  const slice = singleLine.slice(0, Math.max(1, maxChars - 1));
  const lastSpace = slice.lastIndexOf(' ');
  const cut = lastSpace >= Math.floor(maxChars * 0.6) ? slice.slice(0, lastSpace) : slice;
  return `${cut.trimEnd()}…`;
}

/** Produces a short deterministic 8-hex version token for `?v=` OG image cache-busting. */
export function computeOgVersionToken(parts: readonly (string | undefined)[]): string {
  const joined = parts.map((p) => (p ?? '').trim()).join('|');
  let hash = 0x811c9dc5;
  for (let i = 0; i < joined.length; i += 1) {
    hash ^= joined.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

function sanitizeVersionParam(version: string | undefined): string | undefined {
  if (version === undefined) {
    return undefined;
  }
  const clean = version
    .trim()
    .replace(/[^a-zA-Z0-9._-]/g, '')
    .slice(0, 32);
  return clean.length > 0 ? clean : undefined;
}

function safeDecodeSegment(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

function safeDecodeRoutePath(rawPath: string): string {
  return rawPath.split('/').map(safeDecodeSegment).join('/');
}

/** Builds the dynamic OG PNG route path for a project slug, with optional `?v=` cache-buster. */
export function buildProjectOgImagePath(slug: string, version?: string): OgImagePath {
  const trimmed = slug.trim();
  if (trimmed.length === 0) {
    return getOgPreset('project-detail').imagePath;
  }
  const encodedSlug = encodeURIComponent(trimmed);
  const cleanVersion = sanitizeVersionParam(version);
  return cleanVersion !== undefined
    ? `/og/projects/${encodedSlug}.png?v=${cleanVersion}`
    : `/og/projects/${encodedSlug}.png`;
}

/** Computes the deterministic mascot seed for a corpus note path (aligning project notes with `/projects/[slug]`). */
export function resolveNoteMascotSeed(corpusPath: string): string {
  if (corpusPath.startsWith('notes/projects/') && corpusPath.endsWith('.md')) {
    return corpusPath.slice('notes/projects/'.length, -'.md'.length);
  }
  return corpusPath;
}

/** Builds the dynamic OG PNG route path for a corpus note path, with optional `?v=` cache-buster. */
export function buildNoteOgImagePath(corpusPath: string, version?: string): OgImagePath {
  const normalized = corpusPath.trim().replace(/^\/+/, '');
  if (normalized.length === 0) {
    return getOgPreset('doc').imagePath;
  }
  const encodedPath = encodeCorpusRoutePath(normalized);
  const cleanVersion = sanitizeVersionParam(version);
  return cleanVersion !== undefined
    ? `/og/doc/${encodedPath}.png?v=${cleanVersion}`
    : `/og/doc/${encodedPath}.png`;
}

/** Resolves complete Open Graph metadata for any route pathname + optional live page overrides. */
export function resolveOpenGraphForPath(
  rawPathname: string,
  origin?: string,
  overrides?: OpenGraphOverrides,
): ResolvedOpenGraph {
  const safeOrigin = normalizeOrigin(origin);
  const pathname = normalizePathname(rawPathname);

  let preset = getOgPreset('home');
  let derivedTitle: string | undefined;
  let derivedDescription: string | undefined;
  let derivedImagePath: OgImagePath | undefined;

  if (pathname === '/' || pathname === '/index.html') {
    preset = getOgPreset('home');
  } else if (pathname === '/projects') {
    preset = getOgPreset('projects');
  } else if (pathname === '/projects/new') {
    preset = getOgPreset('projects-new');
  } else if (pathname.startsWith('/projects/')) {
    preset = getOgPreset('project-detail');
    const rawSlug = pathname.slice('/projects/'.length);
    if (rawSlug.length > 0 && !rawSlug.includes('/')) {
      const decodedSlug = safeDecodeSegment(rawSlug);
      const label = humanizeProjectSlug(decodedSlug);
      derivedTitle = `${label} — Projects — inkytinky`;
      derivedDescription = `Automated Inkling 2 Mini GPU assessment for ${label}: architecture breakdown, benchmarks, corpus citations, and L40S inference telemetry.`;
      derivedImagePath = buildProjectOgImagePath(decodedSlug);
    }
  } else if (pathname === '/search') {
    preset = getOgPreset('search');
  } else if (pathname === '/status') {
    preset = getOgPreset('status');
  } else if (pathname === '/relations') {
    preset = getOgPreset('relations');
  } else if (pathname.startsWith('/relations/')) {
    preset = getOgPreset('relations');
    const rawDocPath = pathname.slice('/relations/'.length);
    if (rawDocPath.length > 0) {
      const docPath = safeDecodeRoutePath(rawDocPath);
      const label = humanizeCorpusPath(docPath);
      derivedTitle = `Relations: ${label} · inkytinky`;
      derivedDescription = `Explore incoming dependents and outgoing research citations for ${docPath} in the Inkling OKF v0.2 corpus.`;
      if (docPath.endsWith('.md')) {
        derivedImagePath = buildNoteOgImagePath(docPath);
      }
    }
  } else if (pathname === '/graph') {
    preset = getOgPreset('graph');
  } else if (pathname.startsWith('/graph/')) {
    preset = getOgPreset('graph');
    const rawDocPath = pathname.slice('/graph/'.length);
    if (rawDocPath.length > 0) {
      const docPath = safeDecodeRoutePath(rawDocPath);
      const label = humanizeCorpusPath(docPath);
      derivedTitle = `Graph: ${label} · inkytinky`;
      derivedDescription = `Interactive concentric citation topology around ${docPath} side-by-side with the verified OKF v0.2 note.`;
      if (docPath.endsWith('.md')) {
        derivedImagePath = buildNoteOgImagePath(docPath);
      }
    }
  } else if (pathname.startsWith('/doc/')) {
    preset = getOgPreset('doc');
    const rawDocPath = pathname.slice('/doc/'.length);
    if (rawDocPath.length > 0) {
      const docPath = safeDecodeRoutePath(rawDocPath);
      const label = humanizeCorpusPath(docPath);
      derivedTitle = `${label} · inkytinky`;
      derivedDescription = `Citation-verified OKF v0.2 research note (${docPath}) with BLAKE3 provenance and live corpus links.`;
      if (docPath.endsWith('.md')) {
        derivedImagePath = buildNoteOgImagePath(docPath);
      }
    }
  }

  const title = clampOgText(overrides?.title ?? derivedTitle ?? preset.title, 90);
  const description = clampOgText(
    overrides?.description ?? derivedDescription ?? preset.description,
    200,
  );
  const imagePath = overrides?.imagePath ?? derivedImagePath ?? preset.imagePath;
  const imageAlt = overrides?.imageAlt ?? preset.imageAlt;
  const ogType = overrides?.ogType ?? preset.ogType;
  const canonicalPath = pathname === '/index.html' ? '/' : pathname;

  return {
    key: preset.key,
    siteName: OG_SITE_NAME,
    ogType,
    title,
    description,
    canonicalUrl: `${safeOrigin}${canonicalPath}`,
    imagePath,
    imageUrl: `${safeOrigin}${imagePath}`,
    imageAlt,
    imageWidth: OG_IMAGE_WIDTH,
    imageHeight: OG_IMAGE_HEIGHT,
    twitterCard: 'summary_large_image',
    mascot: preset.mascot,
    mascotLabel: preset.mascotLabel,
  };
}

/**
 * Formats a concise, crawler-friendly Open Graph description from a live project record,
 * surfacing the real project summary, supported architectures, primary language, and status.
 */
export function formatProjectOgDescription(project: ProjectDetailResponse['project']): string {
  const archLabels = project.architectures.map((arch) => ARCHITECTURE_LABELS[arch]);
  const metaParts: string[] = [];
  if (archLabels.length > 0) {
    metaParts.push(archLabels.join(', '));
  }
  if (project.primary_language !== undefined && project.primary_language.trim().length > 0) {
    metaParts.push(project.primary_language.trim());
  }
  if (project.license !== undefined && project.license.trim().length > 0) {
    metaParts.push(project.license.trim());
  }
  const metaSuffix = metaParts.length > 0 ? ` (${metaParts.join(' · ')})` : '';

  const summary = project.summary?.trim();
  if (summary !== undefined && summary.length > 0) {
    const combined = `${summary}${metaSuffix}`;
    return clampOgText(combined.length <= 200 ? combined : summary, 200);
  }

  const forge = FORGE_LABELS[project.forge];
  if (project.status === 'ready') {
    return clampOgText(
      `${project.display_name} on ${forge}${metaSuffix} — assessed Inkling 2 Mini project page with benchmarks, techniques, and OKF v0.2 corpus citations.`,
      200,
    );
  }
  return clampOgText(
    `${project.display_name} on ${forge}${metaSuffix} — Inkling 2 Mini automated assessment status: ${project.status}.`,
    200,
  );
}

/**
 * Extracts a clean plain-text excerpt from Markdown prose when a corpus document lacks
 * an explicit frontmatter `description`.
 */
export function extractMarkdownOgExcerpt(markdownBody: string): string | undefined {
  // Strip fenced code blocks (including multi-paragraph blocks with blank lines) before chunking.
  const withoutFences: string[] = [];
  let activeFence: { readonly char: '`' | '~'; readonly len: number } | null = null;
  for (const line of markdownBody.split(/\r?\n/)) {
    const trimmedLine = line.trimStart();
    if (activeFence === null) {
      const open = trimmedLine.match(/^(`{3,}|~{3,})/);
      if (open !== null && open[1] !== undefined) {
        activeFence = {
          char: open[1][0] as '`' | '~',
          len: open[1].length,
        };
        continue;
      }
      withoutFences.push(line);
    } else {
      const close = trimmedLine.match(/^(`{3,}|~{3,})\s*$/);
      if (
        close !== null &&
        close[1] !== undefined &&
        close[1][0] === activeFence.char &&
        close[1].length >= activeFence.len
      ) {
        activeFence = null;
      }
    }
  }

  const blocks = withoutFences.join('\n').split(/\n\s*\n/);
  for (const rawBlock of blocks) {
    const trimmed = rawBlock.trim();
    if (
      trimmed.length === 0 ||
      trimmed.startsWith('#') ||
      trimmed.startsWith('|') ||
      trimmed.startsWith('>') ||
      trimmed.startsWith('---') ||
      trimmed.startsWith('[^')
    ) {
      continue;
    }
    const plain = trimmed
      .replace(/!\[([^\]]*)\]\([^)]+\)/g, '')
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
      .replace(/\[\^[^\]]+\]/g, '')
      .replace(/<[^>]+>/g, '')
      .replace(/[`*_~]/g, '')
      .replace(/\s+/g, ' ')
      .trim();
    if (plain.length >= 24) {
      return clampOgText(plain, 200);
    }
  }
  return undefined;
}
