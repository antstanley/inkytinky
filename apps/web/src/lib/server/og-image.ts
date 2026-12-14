/**
 * Server-side 1200×630 Open Graph PNG renderer for dynamic project and note pages.
 *
 * Uses `@resvg/resvg-wasm` (pure WebAssembly, identical across macOS/Linux/arm64/x86_64)
 * with bundled Nordwand Mono + Inter TTF fonts and pre-rendered L2a Sharp Dense ASCII
 * mascot panels so every project and corpus note gets a crisp, deterministic preview card.
 */

import { existsSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { Resvg, initWasm } from '@resvg/resvg-wasm';

import {
  type DiverseMascotId,
  getDiverseMascotMeta,
  pickDiverseMascotMeta,
} from '#lib/banner/pick.ts';
import { ARCHITECTURE_LABELS, FORGE_LABELS } from '#lib/projects/url.ts';
import type { ProjectDetailResponse } from '#lib/schemas.ts';
import { formatProjectOgDescription, resolveNoteMascotSeed } from '#lib/seo/og.ts';

const OG_WIDTH = 1200;
const OG_HEIGHT = 630;
const LEFT_COL_WIDTH = 676;
const RIGHT_COL_WIDTH = OG_WIDTH - LEFT_COL_WIDTH;
const COPY_X = 54;
const COPY_RIGHT_X = 632;
const COPY_WIDTH = COPY_RIGHT_X - COPY_X;

const DIAMOND_ACCENT_BY_MASCOT: Readonly<Record<DiverseMascotId, string>> = {
  tokyo: '#72a8d0',
  lagos: '#72d0e8',
  delhi: '#58c4b8',
  rio: '#f0c45a',
  london: '#8bc0e8',
  shanghai: '#a2d0f2',
  sydney: '#7ecfa4',
  cdmx: '#72c8e8',
  nairobi: '#72d0e8',
  istanbul: '#72a8d0',
};

const FONT_FILENAMES = [
  'NordwandMono-Bold.ttf',
  'NordwandMono-Medium.ttf',
  'NordwandMono-Regular.ttf',
  'Inter-Regular.ttf',
  'Inter-Medium.ttf',
] as const;

/** Input specification for rendering a custom 1200×630 Open Graph card. */
export interface DynamicOgCardInput {
  /** Deterministic seed or explicit mascot ID matching the page's displayed cyberpunk mascot. */
  readonly mascotId: DiverseMascotId;
  /** Short uppercase eyebrow label (e.g. `PROJECT ASSESSMENT · OKF v0.2`). */
  readonly kicker: string;
  /** Compact pill shown top-right of the copy column (e.g. `github/eriskii` or `notes/article`). */
  readonly routeChip: string;
  /** Page headline rendered in Nordwand Mono Bold with trailing accent cursor. */
  readonly title: string;
  /** Concise summary rendered in Inter Regular below the headline. */
  readonly description: string;
  /** Compact metadata badges rendered along the bottom strip (last item gets the diamond glyph). */
  readonly footerItems: readonly string[];
}

const requireFromHere = createRequire(import.meta.url);
const MODULE_DIR = dirname(fileURLToPath(import.meta.url));

let wasmReadyPromise: Promise<void> | null = null;
let cachedAssetsDir: string | null = null;
let cachedFontBuffers: Uint8Array[] | null = null;
const cachedMascotDataUris = new Map<DiverseMascotId, string>();

function resolveOgAssetsDir(): string {
  if (cachedAssetsDir !== null) {
    return cachedAssetsDir;
  }

  const candidates = [
    process.env['OG_ASSETS_DIR']?.trim(),
    join(MODULE_DIR, 'og-assets'),
    join(process.cwd(), 'og-assets'),
    join(process.cwd(), 'src', 'lib', 'server', 'og-assets'),
    join(MODULE_DIR, '..', 'og-assets'),
    join(MODULE_DIR, '..', '..', 'og-assets'),
    join(MODULE_DIR, '..', '..', '..', 'og-assets'),
    join(MODULE_DIR, '..', '..', '..', '..', 'og-assets'),
  ].filter((candidate): candidate is string => candidate !== undefined && candidate.length > 0);

  for (const dir of candidates) {
    if (existsSync(join(dir, 'fonts', FONT_FILENAMES[0]))) {
      cachedAssetsDir = dir;
      return dir;
    }
  }

  throw new Error(`Unable to locate OG rendering assets (searched: ${candidates.join(', ')})`);
}

async function ensureWasmReady(): Promise<void> {
  if (wasmReadyPromise === null) {
    wasmReadyPromise = (async () => {
      const wasmPath = requireFromHere.resolve('@resvg/resvg-wasm/index_bg.wasm');
      const wasmBytes = readFileSync(wasmPath);
      try {
        await initWasm(wasmBytes);
      } catch (err: unknown) {
        // Under Vite SSR HMR, this module can re-evaluate while `@resvg/resvg-wasm` stays initialized.
        if (!(err instanceof Error && err.message.includes('Already initialized'))) {
          throw err;
        }
      }
    })().catch((err: unknown) => {
      wasmReadyPromise = null;
      throw err;
    });
  }
  await wasmReadyPromise;
}

function loadFontBuffers(): Uint8Array[] {
  if (cachedFontBuffers !== null) {
    return cachedFontBuffers;
  }
  const assetsDir = resolveOgAssetsDir();
  cachedFontBuffers = FONT_FILENAMES.map(
    (name) => new Uint8Array(readFileSync(join(assetsDir, 'fonts', name))),
  );
  return cachedFontBuffers;
}

function loadMascotPanelDataUri(mascotId: DiverseMascotId): string {
  const existing = cachedMascotDataUris.get(mascotId);
  if (existing !== undefined) {
    return existing;
  }
  const assetsDir = resolveOgAssetsDir();
  const base64 = readFileSync(join(assetsDir, 'mascots', `${mascotId}.png`)).toString('base64');
  const uri = `data:image/png;base64,${base64}`;
  cachedMascotDataUris.set(mascotId, uri);
  return uri;
}

function sanitizeText(raw: string): string {
  // Strip C0/C1 control characters, lone UTF-16 surrogates, and XML 1.0 non-characters.
  let out = '';
  for (const ch of raw) {
    const code = ch.codePointAt(0) ?? 0;
    if (code === 0x09 || code === 0x0a || code === 0x0d) {
      out += ' ';
    } else if (
      code >= 0x20 &&
      code !== 0x7f &&
      (code < 0x80 || code > 0x9f) &&
      (code < 0xd800 || code > 0xdfff) &&
      code !== 0xfffe &&
      code !== 0xffff
    ) {
      out += ch;
    }
  }
  return out.replace(/\s+/g, ' ').trim();
}

function escapeXml(text: string): string {
  return text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&apos;');
}

function clampSingleLine(text: string, maxChars: number): string {
  const clean = sanitizeText(text);
  const chars = Array.from(clean);
  if (chars.length <= maxChars) {
    return clean;
  }
  return `${chars
    .slice(0, Math.max(1, maxChars - 1))
    .join('')
    .trimEnd()}…`;
}

function isWideGlyph(code: number): boolean {
  return (
    code >= 0x1f000 ||
    (code >= 0x2e80 && code <= 0x9fff) ||
    (code >= 0xac00 && code <= 0xd7af) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xff01 && code <= 0xff60)
  );
}

/** Estimates relative visual width in average character units for Inter proportional text. */
function charWidthWeight(ch: string, isMono: boolean): number {
  const code = ch.codePointAt(0) ?? 0;
  if (isWideGlyph(code)) {
    return 1.6;
  }
  if (isMono) {
    return 1;
  }
  if (ch === ' ') {
    return 0.48;
  }
  if ('ilIjtfr1.,;:\'"!|()[]'.includes(ch)) {
    return 0.56;
  }
  if ('mwMW@%#&—'.includes(ch)) {
    return 1.48;
  }
  if (ch >= 'A' && ch <= 'Z') {
    return 1.18;
  }
  return 0.98;
}

function measureUnits(text: string, isMono: boolean): number {
  let total = 0;
  for (const ch of text) {
    total += charWidthWeight(ch, isMono);
  }
  return total;
}

function truncateToUnits(text: string, maxUnits: number, isMono: boolean): string {
  const ellipsisUnits = isMono ? 1 : 1.4;
  const limit = Math.max(1, maxUnits - ellipsisUnits);
  let acc = '';
  let units = 0;
  for (const ch of text) {
    const w = charWidthWeight(ch, isMono);
    if (acc.length > 0 && units + w > limit) {
      break;
    }
    acc += ch;
    units += w;
  }
  return `${acc.trimEnd()}…`;
}

interface WrappedTextResult {
  readonly lines: readonly string[];
  readonly truncated: boolean;
}

/** Word-wraps text cleanly to `maxLines` within `maxUnits` per line, truncating overflow with `…`. */
function wrapText(
  raw: string,
  maxUnits: number,
  maxLines: number,
  isMono: boolean,
): WrappedTextResult {
  const clean = sanitizeText(raw);
  if (clean.length === 0) {
    return { lines: [], truncated: false };
  }

  const words = clean.split(' ');
  const lines: string[] = [];
  let current = '';
  let currentUnits = 0;
  const spaceUnits = charWidthWeight(' ', isMono);

  for (let i = 0; i < words.length; i += 1) {
    const word = words[i] ?? '';
    if (word.length === 0) {
      continue;
    }
    const wordUnits = measureUnits(word, isMono);

    if (current.length === 0) {
      if (wordUnits <= maxUnits) {
        current = word;
        currentUnits = wordUnits;
      } else {
        // Long unbreakable token (e.g. repo slug or path): split cleanly across lines.
        let rest = word;
        while (rest.length > 0) {
          if (lines.length === maxLines - 1) {
            lines.push(truncateToUnits(rest, maxUnits, isMono));
            return { lines, truncated: true };
          }
          let chunk = '';
          let chunkUnits = 0;
          let idx = 0;
          for (const ch of rest) {
            const w = charWidthWeight(ch, isMono);
            if (chunk.length > 0 && chunkUnits + w > maxUnits) {
              break;
            }
            chunk += ch;
            chunkUnits += w;
            idx += ch.length;
          }
          rest = rest.slice(idx);
          if (rest.length > 0) {
            lines.push(chunk);
          } else {
            current = chunk;
            currentUnits = chunkUnits;
          }
        }
      }
      continue;
    }

    if (currentUnits + spaceUnits + wordUnits <= maxUnits) {
      current = `${current} ${word}`;
      currentUnits += spaceUnits + wordUnits;
    } else {
      if (lines.length === maxLines - 1) {
        const remaining = [current, ...words.slice(i)].join(' ');
        lines.push(truncateToUnits(remaining, maxUnits, isMono));
        return { lines, truncated: true };
      }
      lines.push(current);
      if (wordUnits <= maxUnits) {
        current = word;
        currentUnits = wordUnits;
      } else {
        current = '';
        currentUnits = 0;
        i -= 1;
      }
    }
  }

  if (current.length > 0) {
    lines.push(current);
  }
  return { lines, truncated: false };
}

interface TitleLayout {
  readonly fontSize: number;
  readonly lineHeight: number;
  readonly lines: readonly string[];
}

function layoutTitle(rawTitle: string): TitleLayout {
  const clean = sanitizeText(rawTitle) || 'inkytinky';
  // Leave room for the trailing `_` accent cursor on the final line.
  const singleLine52 = wrapText(clean, 15, 1, true);
  if (singleLine52.lines.length === 1 && !singleLine52.truncated) {
    return { fontSize: 52, lineHeight: 58, lines: singleLine52.lines };
  }

  const twoLines38 = wrapText(clean, 23, 2, true);
  if (twoLines38.lines.length <= 2 && !twoLines38.truncated) {
    return { fontSize: 38, lineHeight: 46, lines: twoLines38.lines };
  }

  const threeLines31 = wrapText(clean, 28, 3, true);
  return { fontSize: 31, lineHeight: 38, lines: threeLines31.lines };
}

function fitFooterItems(rawItems: readonly string[]): readonly string[] {
  const cleaned = rawItems
    .map((item) => clampSingleLine(item, 24))
    .filter((item) => item.length > 0);
  const maxTotalUnits = 60;
  const selected: string[] = [];
  let usedUnits = 0;

  for (const item of cleaned) {
    const itemUnits = measureUnits(item, true);
    const separatorCost = selected.length > 0 ? 4 : 0;
    const diamondAllowance = 2;
    if (selected.length >= 4) {
      break;
    }
    if (usedUnits + separatorCost + itemUnits + diamondAllowance > maxTotalUnits) {
      if (selected.length === 0) {
        selected.push(truncateToUnits(item, maxTotalUnits - diamondAllowance, true));
      }
      break;
    }
    selected.push(item);
    usedUnits += separatorCost + itemUnits;
  }

  return selected.length > 0 ? selected : ['OKF v0.2', 'Inkling 2 Mini'];
}

/**
 * Builds the deterministic 1200×630 SVG source for a dynamic OG card.
 * @public
 */
export function buildDynamicOgSvg(input: DynamicOgCardInput, mascotHref = 'mascot.png'): string {
  const mascot = getDiverseMascotMeta(input.mascotId);
  const accent = mascot.accentHex;
  const diamond = DIAMOND_ACCENT_BY_MASCOT[mascot.id];

  const kicker = clampSingleLine(input.kicker, 34).toUpperCase();
  const routeChip = clampSingleLine(input.routeChip, 22);
  const chipCharWidth = 7.6;
  const chipWidth = Math.min(
    220,
    Math.max(78, Math.round(measureUnits(routeChip, true) * chipCharWidth + 22)),
  );
  const chipX = COPY_RIGHT_X - chipWidth;

  const titleLayout = layoutTitle(input.title);
  const maxDescLines = titleLayout.lines.length >= 3 ? 3 : 4;
  const descLines = wrapText(input.description, 49, maxDescLines, false).lines;

  const brandHeight = 20;
  const gapBrandTitle = 22;
  const titleHeight = titleLayout.lines.length * titleLayout.lineHeight;
  const gapTitleDesc = descLines.length > 0 ? 22 : 0;
  const descLineHeight = 31;
  const descHeight = descLines.length * descLineHeight;
  const totalHeroHeight = brandHeight + gapBrandTitle + titleHeight + gapTitleDesc + descHeight;

  const heroBandTop = 108;
  const heroBandBottom = 504;
  const heroStartY = Math.max(
    heroBandTop,
    Math.round(heroBandTop + (heroBandBottom - heroBandTop - totalHeroHeight) / 2),
  );

  const brandBaselineY = heroStartY + 14;
  const titleFirstBaselineY =
    heroStartY + brandHeight + gapBrandTitle + Math.round(titleLayout.fontSize * 0.84);
  const descFirstBaselineY =
    heroStartY + brandHeight + gapBrandTitle + titleHeight + gapTitleDesc + 19;

  const titleSvg = titleLayout.lines
    .map((line, index) => {
      const y = titleFirstBaselineY + index * titleLayout.lineHeight;
      const isLast = index === titleLayout.lines.length - 1;
      const cursor = isLast ? `<tspan fill="${accent}">_</tspan>` : '';
      return `<text x="${COPY_X}" y="${y}" font-family="Nordwand Mono" font-size="${titleLayout.fontSize}" font-weight="700" fill="#e9eff8">${escapeXml(line)}${cursor}</text>`;
    })
    .join('\n  ');

  const descSvg = descLines
    .map((line, index) => {
      const y = descFirstBaselineY + index * descLineHeight;
      return `<text x="${COPY_X}" y="${y}" font-family="Inter" font-size="21" font-weight="400" fill="#9eb3cc">${escapeXml(line)}</text>`;
    })
    .join('\n  ');

  const footerItems = fitFooterItems(input.footerItems);
  const footerTspans = footerItems
    .map((item, idx) => {
      const sep = idx > 0 ? `<tspan fill="#2e4566">  │  </tspan>` : '';
      return `${sep}<tspan fill="#c5d4e6">${escapeXml(item)}</tspan>`;
    })
    .join('');

  return `<svg xmlns="http://www.w3.org/2000/svg" width="${OG_WIDTH}" height="${OG_HEIGHT}" viewBox="0 0 ${OG_WIDTH} ${OG_HEIGHT}">
  <defs>
    <pattern id="grid" width="40" height="40" patternUnits="userSpaceOnUse">
      <path d="M 40 0 L 0 0 0 40" fill="none" stroke="#1e2d44" stroke-opacity="0.36" stroke-width="1" />
    </pattern>
    <linearGradient id="rule-grad" x1="0%" y1="0%" x2="100%" y2="0%">
      <stop offset="0%" stop-color="${accent}" stop-opacity="1" />
      <stop offset="55%" stop-color="#2c3f5c" stop-opacity="1" />
      <stop offset="100%" stop-color="#2c3f5c" stop-opacity="0.1" />
    </linearGradient>
    <radialGradient id="dot-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="${accent}" stop-opacity="0.55" />
      <stop offset="100%" stop-color="${accent}" stop-opacity="0" />
    </radialGradient>
  </defs>

  <rect width="${OG_WIDTH}" height="${OG_HEIGHT}" fill="#090d14" />
  <rect x="0" y="0" width="${LEFT_COL_WIDTH}" height="${OG_HEIGHT}" fill="url(#grid)" />

  <g opacity="0.65">
    <line x1="150" y1="140" x2="610" y2="235" stroke="#223149" stroke-width="1" />
    <line x1="60" y1="455" x2="640" y2="175" stroke="#223149" stroke-width="1" opacity="0.85" />
    <line x1="190" y1="490" x2="620" y2="415" stroke="#223149" stroke-width="1" opacity="0.75" />
    <circle cx="150" cy="140" r="3.5" fill="#2e4566" />
    <circle cx="610" cy="235" r="3.5" fill="#2e4566" />
    <circle cx="60" cy="455" r="3.5" fill="#2e4566" />
    <circle cx="640" cy="175" r="3.5" fill="${accent}" opacity="0.5" />
    <circle cx="190" cy="490" r="3" fill="#2e4566" />
  </g>

  <image x="${LEFT_COL_WIDTH}" y="0" width="${RIGHT_COL_WIDTH}" height="${OG_HEIGHT}" href="${escapeXml(mascotHref)}" />
  <line x1="${LEFT_COL_WIDTH}" y1="0" x2="${LEFT_COL_WIDTH}" y2="${OG_HEIGHT}" stroke="#1e2d44" stroke-width="1" />

  <text x="${COPY_X}" y="68" font-family="Nordwand Mono" font-size="13.5" font-weight="500" letter-spacing="1.2" fill="${accent}">├─ ${escapeXml(kicker)}</text>

  <rect x="${chipX}" y="49" width="${chipWidth}" height="28" rx="3" fill="#131c2b" stroke="#2c3f5c" stroke-width="1" />
  <text x="${chipX + chipWidth / 2}" y="67.5" text-anchor="middle" font-family="Nordwand Mono" font-size="12.5" font-weight="500" fill="#9eb3cc">${escapeXml(routeChip)}</text>

  <circle cx="${COPY_X + 4}" cy="${brandBaselineY - 5}" r="11" fill="url(#dot-glow)" />
  <circle cx="${COPY_X + 4}" cy="${brandBaselineY - 5}" r="4" fill="${accent}" />
  <text x="${COPY_X + 18}" y="${brandBaselineY}" font-family="Nordwand Mono" font-size="15" font-weight="400" letter-spacing="0.5" fill="#7e95b3">inkytinky.dev</text>

  ${titleSvg}
  ${descSvg}

  <rect x="${COPY_X}" y="534" width="${COPY_WIDTH}" height="1" fill="url(#rule-grad)" />
  <polygon points="${COPY_X + 4},556 ${COPY_X + 8.5},561 ${COPY_X + 4},566 ${COPY_X - 0.5},561" fill="${diamond}" />
  <text x="${COPY_X + 18}" y="566" font-family="Nordwand Mono" font-size="13" font-weight="400">${footerTspans}</text>

  <rect x="14" y="14" width="${OG_WIDTH - 28}" height="${OG_HEIGHT - 28}" fill="none" stroke="#1e2d44" stroke-width="1" />
  <path d="M 14 30 L 14 14 L 30 14" fill="none" stroke="#3a567c" stroke-width="2" />
  <path d="M ${OG_WIDTH - 30} 14 L ${OG_WIDTH - 14} 14 L ${OG_WIDTH - 14} 30" fill="none" stroke="#3a567c" stroke-width="2" />
  <path d="M 14 ${OG_HEIGHT - 30} L 14 ${OG_HEIGHT - 14} L 30 ${OG_HEIGHT - 14}" fill="none" stroke="#3a567c" stroke-width="2" />
  <path d="M ${OG_WIDTH - 30} ${OG_HEIGHT - 14} L ${OG_WIDTH - 14} ${OG_HEIGHT - 14} L ${OG_WIDTH - 14} ${OG_HEIGHT - 30}" fill="none" stroke="#3a567c" stroke-width="2" />
</svg>`;
}

/** Rasterizes a `DynamicOgCardInput` into a lossless 1200×630 PNG buffer. */
export async function renderDynamicOgPng(input: DynamicOgCardInput): Promise<Uint8Array> {
  await ensureWasmReady();
  const fontBuffers = loadFontBuffers();
  const mascotDataUri = loadMascotPanelDataUri(input.mascotId);
  const svg = buildDynamicOgSvg(input, mascotDataUri);

  const resvg = new Resvg(svg, {
    fitTo: { mode: 'width', value: OG_WIDTH },
    font: {
      fontBuffers,
      defaultFontFamily: 'Inter',
      sansSerifFamily: 'Inter',
      monospaceFamily: 'Nordwand Mono',
    },
  });
  try {
    const rendered = resvg.render();
    try {
      return rendered.asPng();
    } finally {
      rendered.free();
    }
  } finally {
    resvg.free();
  }
}

function extractRepoOwner(canonicalRepoUrl: string): string | undefined {
  try {
    const segments = new URL(canonicalRepoUrl).pathname.split('/').filter((s) => s.length > 0);
    return segments[0];
  } catch {
    return undefined;
  }
}

/** Builds a dynamic OG card payload from a live project detail record. */
export function buildProjectOgCardInput(
  project: ProjectDetailResponse['project'],
): DynamicOgCardInput {
  const mascot = pickDiverseMascotMeta(project.slug);
  const forgeLabel = FORGE_LABELS[project.forge];
  const archLabels = project.architectures.slice(0, 2).map((arch) => ARCHITECTURE_LABELS[arch]);

  const footerItems: string[] = [];
  if (archLabels.length > 0) {
    footerItems.push(archLabels.join(' · '));
  }
  if (project.primary_language !== undefined && project.primary_language.trim().length > 0) {
    footerItems.push(project.primary_language.trim());
  }
  if (project.license !== undefined && project.license.trim().length > 0) {
    footerItems.push(project.license.trim());
  }
  footerItems.push(project.status === 'ready' ? 'Inkling 2 Mini' : `Status: ${project.status}`);

  const owner = extractRepoOwner(project.canonical_repo_url);
  const routeChip = owner !== undefined ? `${forgeLabel} · ${owner}` : forgeLabel;
  const description =
    project.summary !== undefined && project.summary.trim().length > 0
      ? project.summary.trim()
      : formatProjectOgDescription(project);

  return {
    mascotId: mascot.id,
    kicker: 'PROJECT ASSESSMENT · OKF v0.2',
    routeChip,
    title: project.display_name,
    description,
    footerItems,
  };
}

/** Formats a corpus directory (`notes/article/foo.md`) into a concise pill label (`notes/article`). */
function formatNoteRouteChip(corpusPath: string): string {
  const parts = corpusPath.split('/').filter((s) => s.length > 0);
  if (parts.length <= 1) {
    return 'corpus note';
  }
  return parts.slice(0, -1).join('/');
}

/** Formats a corpus note's top-level folder or frontmatter type into a readable badge. */
function formatNoteKindBadge(corpusPath: string, frontmatterType?: string): string {
  if (frontmatterType !== undefined && frontmatterType.trim().length > 0) {
    const clean = frontmatterType.trim();
    return clean.charAt(0).toUpperCase() + clean.slice(1);
  }
  const parts = corpusPath.split('/').filter((s) => s.length > 0);
  const folder = parts.length >= 2 ? parts[parts.length - 2] : 'note';
  const label = folder ?? 'note';
  return label.charAt(0).toUpperCase() + label.slice(1);
}

/** Builds a dynamic OG card payload from a loaded OKF v0.2 corpus note. */
export function buildNoteOgCardInput(params: {
  readonly path: string;
  readonly title: string;
  readonly description: string;
  readonly frontmatterType?: string | undefined;
  readonly tags?: readonly string[] | undefined;
}): DynamicOgCardInput {
  const mascot = pickDiverseMascotMeta(resolveNoteMascotSeed(params.path));
  const kindBadge = formatNoteKindBadge(params.path, params.frontmatterType);
  const footerItems: string[] = [kindBadge, 'BLAKE3 Verified'];
  const firstTag = params.tags?.find((t) => t.trim().length > 0);
  if (firstTag !== undefined) {
    footerItems.push(`#${firstTag.trim()}`);
  }
  footerItems.push('OKF v0.2');

  return {
    mascotId: mascot.id,
    kicker: 'RESEARCH NOTE · OKF v0.2',
    routeChip: formatNoteRouteChip(params.path),
    title: params.title,
    description: params.description,
    footerItems,
  };
}
