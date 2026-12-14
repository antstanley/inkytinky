import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vite-plus/test';
import {
  type DiverseMascotId,
  loadDiverseMascot,
  pickDiverseMascotMeta,
} from '#lib/banner/pick.ts';
import { type OgCardKey, getOgPreset, resolveOpenGraphForPath } from '#lib/seo/og.ts';

const TEST_DIR = dirname(fileURLToPath(import.meta.url));
const STATIC_DIR = resolve(TEST_DIR, '..', '..', 'static');
const MASCOT_OG_PANELS_DIR = resolve(
  TEST_DIR,
  '..',
  '..',
  'src',
  'lib',
  'server',
  'og-assets',
  'mascots',
);

const ALL_ROUTE_KEYS: readonly OgCardKey[] = [
  'home',
  'projects',
  'project-detail',
  'projects-new',
  'search',
  'doc',
  'relations',
  'graph',
  'status',
];

const ALL_DIVERSE_MASCOT_IDS: readonly DiverseMascotId[] = [
  'tokyo',
  'lagos',
  'delhi',
  'rio',
  'london',
  'shanghai',
  'sydney',
  'cdmx',
  'nairobi',
  'istanbul',
];

describe('Open Graph metadata registry and diverse mascot assets', () => {
  it('ships valid 1200x630 PNG assets on disk for every registered route preset with unique mascots', () => {
    const mascotsSeen = new Set<string>();
    for (const key of ALL_ROUTE_KEYS) {
      const preset = getOgPreset(key);
      mascotsSeen.add(preset.mascot);
      const absPath = join(STATIC_DIR, preset.imagePath.replace(/^\/+/, ''));
      const buf = readFileSync(absPath);
      // PNG signature (8 bytes) + IHDR width (bytes 16..20) + height (bytes 20..24)
      expect(buf.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
      expect(buf.readUInt32BE(16)).toBe(1200);
      expect(buf.readUInt32BE(20)).toBe(630);
    }
    expect(mascotsSeen.size).toBe(ALL_ROUTE_KEYS.length);
  });

  it('resolves static routes, dynamic slugs, and corpus paths with absolute HTTPS URLs', () => {
    const home = resolveOpenGraphForPath('/', 'https://inkytinky.dev');
    expect(home.imageUrl).toBe('https://inkytinky.dev/og/home.png');
    expect(home.canonicalUrl).toBe('https://inkytinky.dev/');
    expect(home.ogType).toBe('website');

    const proj = resolveOpenGraphForPath(
      '/projects/github-eriskii-erisinky',
      'https://staging.inkytinky.dev',
    );
    expect(proj.key).toBe('project-detail');
    expect(proj.ogType).toBe('article');
    expect(proj.title).toBe('eriskii/erisinky — Projects — inkytinky');
    expect(proj.imageUrl).toBe(
      'https://staging.inkytinky.dev/og/projects/github-eriskii-erisinky.png',
    );

    const doc = resolveOpenGraphForPath(
      '/doc/notes/article/inkling-ikv.md',
      'https://inkytinky.dev',
    );
    expect(doc.key).toBe('doc');
    expect(doc.title).toBe('Inkling Ikv · inkytinky');
    expect(doc.imageUrl).toBe('https://inkytinky.dev/og/doc/notes/article/inkling-ikv.md.png');

    const status = resolveOpenGraphForPath('/status/', 'https://inkytinky.dev');
    expect(status.key).toBe('status');
    expect(status.mascot).toBe('calibration');
    expect(status.canonicalUrl).toBe('https://inkytinky.dev/status');
  });

  it('humanizes slugs and corpus paths and clamps long text cleanly', () => {
    const slugMeta = resolveOpenGraphForPath(
      '/projects/github-chrispatil-inkling-2-mini-metal-kernel-tuning',
      'https://inkytinky.dev',
    );
    expect(slugMeta.title).toBe(
      'chrispatil/inkling-2-mini-metal-kernel-tuning — Projects — inkytinky',
    );

    const docMeta = resolveOpenGraphForPath(
      '/doc/notes/quantization/kvquant.md',
      'https://inkytinky.dev',
    );
    expect(docMeta.title).toBe('Kvquant · inkytinky');

    const longTitleMeta = resolveOpenGraphForPath('/', 'https://inkytinky.dev', {
      title: 'word '.repeat(30),
    });
    expect(longTitleMeta.title.length).toBeLessThanOrEqual(90);
    expect(longTitleMeta.title.endsWith('…')).toBe(true);
  });

  it('deterministically assigns diverse mascots across project slugs and lazy-loads all 10 valid 112x63 grids', async () => {
    const slugs = [
      'github-eriskii-erisinky',
      'github-antstanley-inky-lambda',
      'github-robotgamedevelopers-inky',
      'github-godspede-inkling-llama-hive',
      'github-chrispatil-inkling-2-mini-metal-kernel-tuning',
      'github-alesha-pro-maya-inkling-mini',
      'github-tensorfish-squid5090',
    ];
    const assigned = slugs.map((s) => pickDiverseMascotMeta(s).id);
    expect(pickDiverseMascotMeta('GITHUB-ERISKII-ERISINKY').id).toBe(assigned[0]);
    expect(new Set(assigned).size).toBe(slugs.length);

    for (const id of ALL_DIVERSE_MASCOT_IDS) {
      const loaded = await loadDiverseMascot(id);
      expect(loaded.art.cols).toBe(112);
      expect(loaded.art.rows).toBe(63);
      expect(loaded.art.data_rows).toHaveLength(63);
      expect(loaded.alt.length).toBeGreaterThan(20);

      // Every diverse mascot also ships a pre-rendered 524x630 PNG panel for dynamic OG compositing.
      const panelBuf = readFileSync(join(MASCOT_OG_PANELS_DIR, `${id}.png`));
      expect(panelBuf.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a');
      expect(panelBuf.readUInt32BE(16)).toBe(524);
      expect(panelBuf.readUInt32BE(20)).toBe(630);
    }
  });
});
