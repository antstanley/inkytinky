#!/usr/bin/env node
/**
 * Deterministic 1200x630 Open Graph PNG generator for inkytinky.
 *
 * Renders all 9 route-level OG cards using the canonical L2a Sharp Dense ASCII
 * mascot glyph grids (`banner-l2a-data.json`, `mascot-visor-l2a-data.json`,
 * `mascot-calibration-l2a-data.json`) and self-hosted Nordwand Mono WOFF2 fonts
 * via headless Chromium.
 *
 * Usage:
 *   node apps/web/scripts/generate-og-images.mjs
 */

import { mkdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const WEB_DIR = resolve(SCRIPT_DIR, '..');
const BANNER_DIR = join(WEB_DIR, 'src', 'lib', 'banner');
const FONTS_DIR = join(WEB_DIR, 'static', 'fonts');
const OUT_DIR = join(WEB_DIR, 'static', 'og');
const MASCOT_PANELS_DIR = join(WEB_DIR, 'src', 'lib', 'server', 'og-assets', 'mascots');

/** Diverse mascot panel accents matching `src/lib/banner/pick.ts` for runtime OG compositing. */
const DIVERSE_MASCOT_PANELS = [
  { id: 'tokyo', glow: 'rgba(224, 108, 168, 0.22)' },
  { id: 'lagos', glow: 'rgba(224, 190, 114, 0.20)' },
  { id: 'delhi', glow: 'rgba(232, 168, 72, 0.20)' },
  { id: 'rio', glow: 'rgba(226, 100, 112, 0.22)' },
  { id: 'london', glow: 'rgba(126, 207, 164, 0.20)' },
  { id: 'shanghai', glow: 'rgba(108, 214, 168, 0.22)' },
  { id: 'sydney', glow: 'rgba(92, 156, 230, 0.22)' },
  { id: 'cdmx', glow: 'rgba(240, 154, 66, 0.20)' },
  { id: 'nairobi', glow: 'rgba(168, 132, 240, 0.22)' },
  { id: 'istanbul', glow: 'rgba(230, 164, 152, 0.20)' },
];

function loadFontDataUri(filename) {
  const buf = readFileSync(join(FONTS_DIR, filename));
  return `data:font/woff2;base64,${buf.toString('base64')}`;
}

const FONT_MEDIUM = loadFontDataUri('NordwandMono-Medium.woff2');
const FONT_BOLD = loadFontDataUri('NordwandMono-Bold.woff2');
const FONT_REGULAR = loadFontDataUri('NordwandMono-Regular.woff2');

const MASCOTS = {
  hero: {
    badge: 'MASCOT // C2·CARTRIDGE',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'banner-l2a-data.json'), 'utf8')),
  },
  visor: {
    badge: 'MASCOT // D·OPTIC-VISOR',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-visor-l2a-data.json'), 'utf8')),
  },
  calibration: {
    badge: 'MASCOT // A·CALIBRATION',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-calibration-l2a-data.json'), 'utf8')),
  },
  tokyo: {
    badge: 'MASCOT // TKY·NEON-JACK',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-tokyo-l2a-data.json'), 'utf8')),
  },
  lagos: {
    badge: 'MASCOT // LOS·AFROPUNK',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-lagos-l2a-data.json'), 'utf8')),
  },
  delhi: {
    badge: 'MASCOT // DEL·AJNA-TECH',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-delhi-l2a-data.json'), 'utf8')),
  },
  rio: {
    badge: 'MASCOT // RIO·SOLAR-HEAT',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-rio-l2a-data.json'), 'utf8')),
  },
  london: {
    badge: 'MASCOT // LDN·RAIN-PUNK',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-london-l2a-data.json'), 'utf8')),
  },
  shanghai: {
    badge: 'MASCOT // SHA·JADE-GRID',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-shanghai-l2a-data.json'), 'utf8')),
  },
  sydney: {
    badge: 'MASCOT // SYD·SONAR-FIN',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-sydney-l2a-data.json'), 'utf8')),
  },
  cdmx: {
    badge: 'MASCOT // MEX·CALAVERA',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-cdmx-l2a-data.json'), 'utf8')),
  },
  nairobi: {
    badge: 'MASCOT // NBO·SOLAR-SYNTH',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-nairobi-l2a-data.json'), 'utf8')),
  },
  istanbul: {
    badge: 'MASCOT // IST·PRISM-NOMAD',
    data: JSON.parse(readFileSync(join(BANNER_DIR, 'mascot-istanbul-l2a-data.json'), 'utf8')),
  },
};

/** Canonical 9 Open Graph preview cards covering every page in inkytinky (each with its own cyberpunk mascot). */
const CARDS = [
  {
    file: 'home.png',
    mascot: 'hero',
    routeChip: 'inkytinky.dev',
    kicker: 'INKLING 2 MINI · TINKY WITH INKY',
    title: 'inkytinky',
    subtitleHtml:
      'Citation-verified <span class="hl">OKF v0.2</span> research corpus &amp; ecosystem comparison matrix for <span class="hl-accent">Inkling 2 Mini</span> inference engines.',
    accent: '#72a8d0',
    glow: 'rgba(114, 168, 208, 0.22)',
    diamond: '#cc5561',
    footer: ['OKF v0.2 notes', '128-hop graph', 'okf-search-wasm', 'Inkling 2 Mini'],
  },
  {
    file: 'projects.png',
    mascot: 'lagos',
    routeChip: '/projects',
    kicker: 'INKLING 2 MINI · ECOSYSTEM DIRECTORY',
    title: 'Projects Explorer',
    subtitleHtml:
      'Compare community <span class="hl">CUDA, Metal, ROCm &amp; MLX</span> engines, KV-cache kernels, and automated <span class="hl-accent">OKF v0.2</span> project assessments.',
    accent: '#e0be72',
    glow: 'rgba(224, 190, 114, 0.20)',
    diamond: '#72d0e8',
    footer: ['CUDA · Metal · ROCm', 'Normalized Taxonomy', 'GPU Assessed'],
  },
  {
    file: 'project-detail.png',
    mascot: 'tokyo',
    routeChip: '/projects/[slug]',
    kicker: 'AUTOMATED GPU ASSESSMENT · OKF v0.2',
    title: 'Project Report',
    subtitleHtml:
      'Architecture breakdown, <span class="hl">benchmarks</span>, corpus citations, BLAKE3 provenance, and live <span class="hl-accent">L40S inference telemetry</span>.',
    accent: '#e06ca8',
    glow: 'rgba(224, 108, 168, 0.22)',
    diamond: '#72a8d0',
    footer: ['BLAKE3 Verified', 'tok/s Telemetry', '.ikv Cartridges', 'Inkling 2 Mini'],
  },
  {
    file: 'projects-new.png',
    mascot: 'rio',
    routeChip: '/projects/new',
    kicker: 'TWO-STAGE ASSESSMENT PIPELINE',
    title: 'Submit Project',
    subtitleHtml:
      'Register any public <span class="hl">GitHub, GitLab, Bitbucket, or Tangled</span> repository for Git Smart HTTP verification &amp; GPU code analysis.',
    accent: '#e26470',
    glow: 'rgba(226, 100, 112, 0.22)',
    diamond: '#f0c45a',
    footer: ['Git Smart HTTP', 'Rust Assessor', 'Scale-to-Zero L40S'],
  },
  {
    file: 'search.png',
    mascot: 'visor',
    routeChip: '/search',
    kicker: 'LOCAL-FIRST WASM SEARCH',
    title: 'Corpus Search',
    subtitleHtml:
      'Off-thread <span class="hl">okf-search-wasm</span> hybrid BM25 + semantic search across KV-cache cartridges, sparse paging, and quantization notes.',
    accent: '#8bc0e8',
    glow: 'rgba(139, 192, 232, 0.24)',
    diamond: '#8bc0e8',
    footer: ['BM25 + Semantic', 'Faceted Filters', 'OSNM Shards'],
  },
  {
    file: 'doc.png',
    mascot: 'delhi',
    routeChip: '/doc/[...path]',
    kicker: 'CITATION-VERIFIED DOCUMENT · OKF v0.2',
    title: 'Research Note',
    subtitleHtml:
      'Cryptographically <span class="hl">BLAKE3-verified</span> Markdown note with YAML provenance, clickable citations, and <span class="hl-accent">dependents graph</span>.',
    accent: '#e8a848',
    glow: 'rgba(232, 168, 72, 0.20)',
    diamond: '#58c4b8',
    footer: ['BLAKE3 Integrity', 'OKF v0.2 Provenance', 'Citation Rail'],
  },
  {
    file: 'relations.png',
    mascot: 'cdmx',
    routeChip: '/relations',
    kicker: 'BIDIRECTIONAL CITATION LEDGER',
    title: 'Citation Relations',
    subtitleHtml:
      'Trace <span class="hl">incoming dependents</span> and <span class="hl-accent">outgoing references</span> up to 128 hops across the Inkling research corpus.',
    accent: '#f09a42',
    glow: 'rgba(240, 154, 66, 0.20)',
    diamond: '#72c8e8',
    footer: ['Incoming & Outgoing', '128-Hop Traversal', 'Typed Edges'],
  },
  {
    file: 'graph.png',
    mascot: 'shanghai',
    routeChip: '/graph',
    kicker: 'INTERACTIVE TOPOLOGY · SPLIT VIEW',
    title: 'Dependents Graph',
    subtitleHtml:
      'Navigate <span class="hl">concentric citation rings</span> side-by-side with full citation-verified OKF research articles.',
    accent: '#6cd6a8',
    glow: 'rgba(108, 214, 168, 0.22)',
    diamond: '#a2d0f2',
    footer: ['Concentric Rings', '1–3 Hop Depth', 'Article Split View'],
  },
  {
    file: 'status.png',
    mascot: 'calibration',
    routeChip: '/status',
    kicker: 'RUNTIME TELEMETRY & DIAGNOSTICS',
    title: 'Portal Status',
    subtitleHtml:
      'Inspect live <span class="hl">OSNM manifest generation</span>, shard integrity, Web Worker hydration, and corpus diagnostics.',
    accent: '#7ecfa4',
    glow: 'rgba(126, 207, 164, 0.20)',
    diamond: '#e0be72',
    footer: ['Manifest ETag', 'Shard Integrity', 'WASM Worker'],
  },
];

function escapeHtml(text) {
  return text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function renderAsciiHtml(art) {
  return art.data_rows
    .map((row) =>
      row
        .map(([text, fg]) => {
          const escaped = escapeHtml(text);
          return fg ? `<span style="color:${fg}">${escaped}</span>` : escaped;
        })
        .join(''),
    )
    .join('\n');
}

function buildCardHtml(card) {
  const mascot = MASCOTS[card.mascot];
  const asciiHtml = renderAsciiHtml(mascot.data);
  const footerHtml = card.footer
    .map((item, idx) => {
      const prefix =
        idx === card.footer.length - 1
          ? `<span class="diamond" style="color:${card.diamond}">◆</span> `
          : '';
      return `<span class="foot-item">${prefix}${escapeHtml(item)}</span>`;
    })
    .join('<span class="foot-pipe">│</span>');

  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
  @font-face {
    font-family: 'Nordwand Mono';
    src: url('${FONT_REGULAR}') format('woff2');
    font-weight: 400;
    font-style: normal;
  }
  @font-face {
    font-family: 'Nordwand Mono';
    src: url('${FONT_MEDIUM}') format('woff2');
    font-weight: 500;
    font-style: normal;
  }
  @font-face {
    font-family: 'Nordwand Mono';
    src: url('${FONT_BOLD}') format('woff2');
    font-weight: 700;
    font-style: normal;
  }

  * { box-sizing: border-box; }
  html, body {
    margin: 0;
    padding: 0;
    width: 1200px;
    height: 630px;
    overflow: hidden;
    background: #090d14;
    color: #e9eff8;
    font-family: system-ui, -apple-system, 'Segoe UI', sans-serif;
  }

  .card {
    position: relative;
    width: 1200px;
    height: 630px;
    display: grid;
    grid-template-columns: 676px 524px;
    background-color: #090d14;
    background-image:
      linear-gradient(to right, rgba(30, 45, 68, 0.36) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(30, 45, 68, 0.36) 1px, transparent 1px);
    background-size: 40px 40px;
  }

  .frame {
    position: absolute;
    inset: 14px;
    border: 1px solid #1e2d44;
    pointer-events: none;
    z-index: 4;
  }

  .bracket {
    position: absolute;
    width: 16px;
    height: 16px;
    border-color: #3a567c;
    border-style: solid;
    z-index: 5;
  }
  .b-tl { top: 14px; left: 14px; border-width: 2px 0 0 2px; }
  .b-tr { top: 14px; right: 14px; border-width: 2px 2px 0 0; }
  .b-bl { bottom: 14px; left: 14px; border-width: 0 0 2px 2px; }
  .b-br { bottom: 14px; right: 14px; border-width: 0 2px 2px 0; }

  .constellation {
    position: absolute;
    inset: 0;
    width: 1200px;
    height: 630px;
    pointer-events: none;
    z-index: 1;
  }

  .copy-col {
    position: relative;
    z-index: 2;
    padding: 52px 44px 48px 54px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
  }

  .top-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }

  .kicker {
    margin: 0;
    font-family: 'Nordwand Mono', monospace;
    font-size: 13.5px;
    font-weight: 500;
    letter-spacing: 0.11em;
    text-transform: uppercase;
    color: ${card.accent};
  }

  .route-chip {
    font-family: 'Nordwand Mono', monospace;
    font-size: 12.5px;
    font-weight: 500;
    color: #9eb3cc;
    background: #131c2b;
    border: 1px solid #2c3f5c;
    border-radius: 3px;
    padding: 4px 10px;
    white-space: nowrap;
  }

  .hero-block {
    display: flex;
    flex-direction: column;
    gap: 22px;
    margin-top: 8px;
  }

  .brand-line {
    display: flex;
    align-items: center;
    gap: 10px;
    font-family: 'Nordwand Mono', monospace;
    font-size: 15px;
    color: #7e95b3;
    letter-spacing: 0.04em;
  }

  .brand-dot {
    width: 8px;
    height: 8px;
    border-radius: 999px;
    background: ${card.accent};
    box-shadow: 0 0 12px ${card.accent};
  }

  h1 {
    margin: 0;
    font-family: 'Nordwand Mono', monospace;
    font-size: 56px;
    font-weight: 700;
    line-height: 1.06;
    letter-spacing: -0.025em;
    color: #e9eff8;
  }

  .cursor {
    color: ${card.accent};
  }

  .subtitle {
    margin: 0;
    font-size: 22.5px;
    line-height: 1.48;
    color: #9eb3cc;
    max-width: 560px;
    font-weight: 400;
  }

  .hl {
    color: #e6d6bc;
    font-weight: 500;
  }

  .hl-accent {
    color: ${card.accent};
    font-weight: 500;
  }

  .footer-wrap {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .rule {
    height: 1px;
    width: 100%;
    background: linear-gradient(90deg, ${card.accent} 0%, #2c3f5c 55%, rgba(44, 63, 92, 0.1) 100%);
  }

  .footer-strip {
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: 11px;
    font-family: 'Nordwand Mono', monospace;
    font-size: 13px;
    color: #c5d4e6;
    white-space: nowrap;
  }

  .foot-pipe {
    color: #2e4566;
  }

  .art-col {
    position: relative;
    z-index: 2;
    border-left: 1px solid #1e2d44;
    background:
      radial-gradient(circle at 52% 48%, ${card.glow} 0%, rgba(13, 19, 29, 0.72) 56%, rgba(9, 13, 20, 0.94) 100%);
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }

  .art-inner-bracket {
    position: absolute;
    width: 12px;
    height: 12px;
    border-color: #2e4566;
    border-style: solid;
    z-index: 3;
  }
  .ab-tl { top: 28px; left: 24px; border-width: 1px 0 0 1px; }
  .ab-tr { top: 28px; right: 28px; border-width: 1px 1px 0 0; }
  .ab-bl { bottom: 28px; left: 24px; border-width: 0 0 1px 1px; }
  .ab-br { bottom: 28px; right: 28px; border-width: 0 1px 1px 0; }

  .ascii-art {
    margin: 0;
    padding: 0;
    font-family: 'Nordwand Mono', monospace;
    font-size: 7.45px;
    line-height: 8.65px;
    font-weight: 500;
    letter-spacing: 0;
    font-variant-ligatures: none;
    font-feature-settings: "liga" 0, "calt" 0, "dlig" 0;
    white-space: pre;
    color: #9eb3cc;
    text-shadow: 0 0 18px rgba(9, 13, 20, 0.85);
  }
</style>
</head>
<body>
  <div class="card">
    <div class="frame"></div>
    <div class="bracket b-tl"></div>
    <div class="bracket b-tr"></div>
    <div class="bracket b-bl"></div>
    <div class="bracket b-br"></div>

    <svg class="constellation" viewBox="0 0 1200 630" xmlns="http://www.w3.org/2000/svg">
      <line x1="150" y1="140" x2="610" y2="235" stroke="#223149" stroke-width="1" opacity="0.65" />
      <line x1="60" y1="455" x2="640" y2="175" stroke="#223149" stroke-width="1" opacity="0.55" />
      <line x1="190" y1="490" x2="620" y2="415" stroke="#223149" stroke-width="1" opacity="0.5" />
      <circle cx="150" cy="140" r="3.5" fill="#2e4566" />
      <circle cx="610" cy="235" r="3.5" fill="#2e4566" />
      <circle cx="60" cy="455" r="3.5" fill="#2e4566" />
      <circle cx="640" cy="175" r="3.5" fill="${card.accent}" opacity="0.5" />
      <circle cx="190" cy="490" r="3" fill="#2e4566" />
    </svg>

    <div class="copy-col">
      <div class="top-row">
        <p class="kicker">├─ ${escapeHtml(card.kicker)}</p>
        <span class="route-chip">${escapeHtml(card.routeChip)}</span>
      </div>

      <div class="hero-block">
        ${
          card.file === 'home.png'
            ? ''
            : `<div class="brand-line"><span class="brand-dot"></span><span>inkytinky.dev</span></div>`
        }
        <h1>${escapeHtml(card.title)}<span class="cursor">_</span></h1>
        <p class="subtitle">${card.subtitleHtml}</p>
      </div>

      <div class="footer-wrap">
        <div class="rule"></div>
        <div class="footer-strip">${footerHtml}</div>
      </div>
    </div>

    <div class="art-col">
      <div class="art-inner-bracket ab-tl"></div>
      <div class="art-inner-bracket ab-tr"></div>
      <div class="art-inner-bracket ab-bl"></div>
      <div class="art-inner-bracket ab-br"></div>
      <pre class="ascii-art">${asciiHtml}</pre>
    </div>
  </div>
</body>
</html>`;
}

function buildMascotPanelHtml(panel) {
  const mascot = MASCOTS[panel.id];
  const asciiHtml = renderAsciiHtml(mascot.data);
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
  @font-face {
    font-family: 'Nordwand Mono';
    src: url('${FONT_MEDIUM}') format('woff2');
    font-weight: 500;
    font-style: normal;
  }
  * { box-sizing: border-box; }
  html, body {
    margin: 0;
    padding: 0;
    width: 524px;
    height: 630px;
    overflow: hidden;
    background: #090d14;
  }
  .art-col {
    position: relative;
    width: 524px;
    height: 630px;
    background-color: #090d14;
    background-image:
      radial-gradient(circle at 52% 48%, ${panel.glow} 0%, rgba(13, 19, 29, 0.72) 56%, rgba(9, 13, 20, 0.94) 100%),
      linear-gradient(to right, rgba(30, 45, 68, 0.36) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(30, 45, 68, 0.36) 1px, transparent 1px);
    background-size: 100% 100%, 40px 40px, 40px 40px;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }
  .art-inner-bracket {
    position: absolute;
    width: 12px;
    height: 12px;
    border-color: #2e4566;
    border-style: solid;
    z-index: 3;
  }
  .ab-tl { top: 28px; left: 24px; border-width: 1px 0 0 1px; }
  .ab-tr { top: 28px; right: 28px; border-width: 1px 1px 0 0; }
  .ab-bl { bottom: 28px; left: 24px; border-width: 0 0 1px 1px; }
  .ab-br { bottom: 28px; right: 28px; border-width: 0 1px 1px 0; }
  .ascii-art {
    margin: 0;
    padding: 0;
    font-family: 'Nordwand Mono', monospace;
    font-size: 7.45px;
    line-height: 8.65px;
    font-weight: 500;
    letter-spacing: 0;
    font-variant-ligatures: none;
    font-feature-settings: "liga" 0, "calt" 0, "dlig" 0;
    white-space: pre;
    color: #9eb3cc;
    text-shadow: 0 0 18px rgba(9, 13, 20, 0.85);
  }
</style>
</head>
<body>
  <div class="art-col">
    <div class="art-inner-bracket ab-tl"></div>
    <div class="art-inner-bracket ab-tr"></div>
    <div class="art-inner-bracket ab-bl"></div>
    <div class="art-inner-bracket ab-br"></div>
    <pre class="ascii-art">${asciiHtml}</pre>
  </div>
</body>
</html>`;
}

async function main() {
  const mascotsOnly = process.argv.includes('--mascots-only');
  mkdirSync(OUT_DIR, { recursive: true });
  mkdirSync(MASCOT_PANELS_DIR, { recursive: true });
  const browser = await chromium.launch();
  try {
    if (!mascotsOnly) {
      const context = await browser.newContext({
        viewport: { width: 1200, height: 630 },
        deviceScaleFactor: 1,
      });
      const page = await context.newPage();

      for (const card of CARDS) {
        const html = buildCardHtml(card);
        await page.setContent(html, { waitUntil: 'load' });
        await page.evaluate(() => document.fonts.ready);
        const outPath = join(OUT_DIR, card.file);
        await page.screenshot({ path: outPath, type: 'png' });
        const sizeKb = (statSync(outPath).size / 1024).toFixed(1);
        console.log(`generated static/og/${card.file} (${sizeKb} KiB, mascot=${card.mascot})`);
      }
      await context.close();
    }

    const panelContext = await browser.newContext({
      viewport: { width: 524, height: 630 },
      deviceScaleFactor: 1,
    });
    const panelPage = await panelContext.newPage();

    for (const panel of DIVERSE_MASCOT_PANELS) {
      const html = buildMascotPanelHtml(panel);
      await panelPage.setContent(html, { waitUntil: 'load' });
      await panelPage.evaluate(() => document.fonts.ready);
      const outPath = join(MASCOT_PANELS_DIR, `${panel.id}.png`);
      await panelPage.screenshot({ path: outPath, type: 'png' });
      const sizeKb = (statSync(outPath).size / 1024).toFixed(1);
      console.log(`generated src/lib/server/og-assets/mascots/${panel.id}.png (${sizeKb} KiB)`);
    }
    await panelContext.close();
  } finally {
    await browser.close();
  }
}

await main();
