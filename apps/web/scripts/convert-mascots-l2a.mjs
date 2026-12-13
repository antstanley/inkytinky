#!/usr/bin/env node
/**
 * Converts high-contrast dark-background cyberpunk mascot portraits into canonical
 * L2a Sharp Dense ASCII (`112x63` 6-zone shape-matched Nordwand Mono Medium) JSON files
 * matching `BannerArtAssetSchema` in `apps/web/src/lib/banner/schema.ts`.
 *
 * Usage:
 *   NODE_PATH=./apps/web/node_modules node apps/web/scripts/convert-mascots-l2a.mjs <input-dir>
 */

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const WEB_DIR = resolve(SCRIPT_DIR, '..');
const FONTS_DIR = join(WEB_DIR, 'static', 'fonts');
const BANNER_DIR = join(WEB_DIR, 'src', 'lib', 'banner');

const COLS = 112;
const ROWS = 63;

const MASCOT_SPECS = [
  { id: 'tokyo', pattern: 'tokyo_' },
  { id: 'lagos', pattern: 'lagos_' },
  { id: 'delhi', pattern: 'delhi_' },
  { id: 'rio', pattern: 'rio_' },
  { id: 'london', pattern: 'london_' },
  { id: 'shanghai', pattern: 'shanghai_' },
  { id: 'sydney', pattern: 'sydney_' },
  { id: 'cdmx', pattern: 'cdmx_neon_calavera_' },
  { id: 'nairobi', pattern: 'nairobi_' },
  { id: 'istanbul', pattern: 'istanbul_v2_' },
];

const inputDir = process.argv[2];
const previewOutPath = process.argv[3];
if (!inputDir) {
  console.error('Usage: node convert-mascots-l2a.mjs <artifact-dir-with-jpgs> [preview-sheet.png]');
  process.exit(1);
}

import { readdirSync } from 'node:fs';

const files = readdirSync(inputDir);
const resolvedInputs = MASCOT_SPECS.map((spec) => {
  const match = files.find((f) => f.startsWith(spec.pattern) && /\.(jpe?g|png)$/i.test(f));
  if (!match) {
    throw new Error(`Missing source image matching ${spec.pattern}* in ${inputDir}`);
  }
  const fullPath = join(inputDir, match);
  const ext = match.toLowerCase().endsWith('.png') ? 'image/png' : 'image/jpeg';
  const dataUri = `data:${ext};base64,${readFileSync(fullPath).toString('base64')}`;
  return { ...spec, fullPath, dataUri };
});

const fontBuf = readFileSync(join(FONTS_DIR, 'NordwandMono-Medium.woff2'));
const fontDataUri = `data:font/woff2;base64,${fontBuf.toString('base64')}`;

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });

  await page.setContent(`<!doctype html>
<html><head><style>
  @font-face {
    font-family: 'Nordwand Mono';
    src: url('${fontDataUri}') format('woff2');
    font-weight: 500;
    font-style: normal;
  }
  body { margin: 0; background: #090d14; }
</style></head><body></body></html>`);
  await page.evaluate(() => document.fonts.ready);

  // 1. Precompute 6-zone shape vectors for printable ASCII glyphs in Nordwand Mono 500
  const results = await page.evaluate(
    async ({ inputs, cols, rows }) => {
      const glyphW = 18;
      const glyphH = 30;
      const gCanvas = document.createElement('canvas');
      gCanvas.width = glyphW;
      gCanvas.height = glyphH;
      const gCtx = gCanvas.getContext('2d', { willReadFrequently: true });

      // Printable ASCII U+0021..U+007E (excluding space which is handled via bg mask)
      const chars = [];
      for (let cp = 33; cp <= 126; cp += 1) {
        chars.push(String.fromCharCode(cp));
      }

      const glyphTable = [];
      let maxZone = 0.0001;

      for (const ch of chars) {
        gCtx.fillStyle = '#000000';
        gCtx.fillRect(0, 0, glyphW, glyphH);
        gCtx.fillStyle = '#ffffff';
        gCtx.font = '500 24px "Nordwand Mono"';
        gCtx.textBaseline = 'middle';
        gCtx.textAlign = 'center';
        gCtx.fillText(ch, glyphW / 2, glyphH / 2 + 1);

        const img = gCtx.getImageData(0, 0, glyphW, glyphH).data;
        const zones = [0, 0, 0, 0, 0, 0];
        const zw = glyphW / 2;
        const zh = glyphH / 3;
        for (let y = 0; y < glyphH; y += 1) {
          const zr = Math.min(2, Math.floor(y / zh));
          for (let x = 0; x < glyphW; x += 1) {
            const zc = Math.min(1, Math.floor(x / zw));
            const v = img[(y * glyphW + x) * 4] / 255;
            zones[zr * 2 + zc] += v;
          }
        }
        const cellPixels = zw * zh;
        for (let z = 0; z < 6; z += 1) {
          zones[z] /= cellPixels;
          if (zones[z] > maxZone) maxZone = zones[z];
        }
        glyphTable.push({ ch, zones });
      }

      // Normalize glyph zone vectors so brightest glyphs reach ~1.0
      const normScale = 1 / Math.max(0.45, maxZone * 0.92);
      for (const g of glyphTable) {
        for (let z = 0; z < 6; z += 1) {
          g.zones[z] = Math.min(1, g.zones[z] * normScale);
        }
      }

      function quantizeHex(r, g, b) {
        // Gentle boost to keep ASCII glowing legibly on #090d14 dark slate
        const qr = Math.min(255, Math.round(r / 12) * 12);
        const qg = Math.min(255, Math.round(g / 12) * 12);
        const qb = Math.min(255, Math.round(b / 12) * 12);
        return (
          '#' +
          qr.toString(16).padStart(2, '0') +
          qg.toString(16).padStart(2, '0') +
          qb.toString(16).padStart(2, '0')
        );
      }

      function loadImage(src) {
        return new Promise((resolveImg, rejectImg) => {
          const img = new Image();
          img.onload = () => resolveImg(img);
          img.onerror = rejectImg;
          img.src = src;
        });
      }

      const out = [];
      const sampleW = cols * 4; // 2x2 per sub-zone horizontally -> 448px
      const sampleH = rows * 6; // 2x2 per sub-zone vertically -> 378px
      const sCanvas = document.createElement('canvas');
      sCanvas.width = sampleW;
      sCanvas.height = sampleH;
      const sCtx = sCanvas.getContext('2d', { willReadFrequently: true });

      for (const item of inputs) {
        const img = await loadImage(item.dataUri);
        // Sample background color from the four corners of the source image
        sCtx.fillStyle = '#090d14';
        sCtx.fillRect(0, 0, sampleW, sampleH);

        // Fit 1:1 image centered inside the 112x63 (cell aspect 0.6 => logical ~67.2 x 63) frame
        // Target pixel aspect of sample grid: physical width = cols * 0.6, physical height = rows * 1.0
        const physW = cols * 0.6;
        const physH = rows;
        const scale = Math.min(physW / img.width, physH / img.height) * 0.98;
        const drawPhysW = img.width * scale;
        const drawPhysH = img.height * scale;
        const drawPxW = (drawPhysW / physW) * sampleW;
        const drawPxH = (drawPhysH / physH) * sampleH;
        const dx = (sampleW - drawPxW) / 2;
        const dy = (sampleH - drawPxH) / 2;

        sCtx.drawImage(img, dx, dy, drawPxW, drawPxH);
        const pixels = sCtx.getImageData(0, 0, sampleW, sampleH).data;

        // Measure corner background average
        const bgSampleCoords = [
          [2, 2],
          [sampleW - 3, 2],
          [2, sampleH - 3],
          [sampleW - 3, sampleH - 3],
        ];
        let bgR = 9;
        let bgG = 13;
        let bgB = 20;
        {
          let sr = 0;
          let sg = 0;
          let sb = 0;
          for (const [cx, cy] of bgSampleCoords) {
            const idx = (cy * sampleW + cx) * 4;
            sr += pixels[idx];
            sg += pixels[idx + 1];
            sb += pixels[idx + 2];
          }
          bgR = sr / 4;
          bgG = sg / 4;
          bgB = sb / 4;
        }

        const dataRows = [];
        for (let r = 0; r < rows; r += 1) {
          const runs = [];
          let curText = '';
          let curColor = null;

          for (let c = 0; c < cols; c += 1) {
            const zones = [0, 0, 0, 0, 0, 0];
            let sumR = 0;
            let sumG = 0;
            let sumB = 0;
            let maxLum = 0;
            let maxBgDist = 0;
            let weightSum = 0;

            for (let sy = 0; sy < 6; sy += 1) {
              const py = r * 6 + sy;
              const zr = Math.floor(sy / 2);
              for (let sx = 0; sx < 4; sx += 1) {
                const px = c * 4 + sx;
                const zc = Math.floor(sx / 2);
                const idx = (py * sampleW + px) * 4;
                const pr = pixels[idx];
                const pg = pixels[idx + 1];
                const pb = pixels[idx + 2];

                const dist = Math.hypot(pr - bgR, pg - bgG, pb - bgB);
                if (dist > maxBgDist) maxBgDist = dist;

                // Perceptual luminance
                const lum = (0.2126 * pr + 0.7152 * pg + 0.0722 * pb) / 255;
                if (lum > maxLum) maxLum = lum;

                // Soft background subtraction per pixel with dark-tone lift for rich portraits
                const fgWeight = Math.max(0, Math.min(1, (dist - 10) / 22));
                const adjLum = Math.pow(lum, 0.78) * fgWeight;
                zones[zr * 2 + zc] += adjLum;

                const colorW = fgWeight * (0.25 + lum);
                sumR += pr * colorW;
                sumG += pg * colorW;
                sumB += pb * colorW;
                weightSum += colorW;
              }
            }

            let ch = ' ';
            let fg = null;

            if (maxBgDist > 16 && weightSum > 0.08) {
              for (let z = 0; z < 6; z += 1) {
                zones[z] = Math.min(1, (zones[z] / 4) * 1.15);
              }
              const avgZ = (zones[0] + zones[1] + zones[2] + zones[3] + zones[4] + zones[5]) / 6;

              if (avgZ > 0.035) {
                // Local contrast enhancement inside the 6-zone vector for sharper outlines
                const zMin = Math.min(...zones);
                const zMax = Math.max(...zones);
                const spread = zMax - zMin;
                const shaped = zones.map((v) =>
                  spread > 0.08 ? Math.min(1, Math.max(0, v + (v - avgZ) * 0.45)) : v,
                );

                let bestCh = '.';
                let bestDist = Infinity;
                for (let gi = 0; gi < glyphTable.length; gi += 1) {
                  const g = glyphTable[gi];
                  let d = 0;
                  for (let z = 0; z < 6; z += 1) {
                    const diff = shaped[z] - g.zones[z];
                    d += diff * diff;
                  }
                  if (d < bestDist) {
                    bestDist = d;
                    bestCh = g.ch;
                  }
                }
                ch = bestCh;

                // Color gently lifted so darker skin tones and obsidian cybernetics stay crisp on #090d14
                const mr = Math.min(255, (sumR / weightSum) * 1.14 + 18);
                const mg = Math.min(255, (sumG / weightSum) * 1.14 + 18);
                const mb = Math.min(255, (sumB / weightSum) * 1.14 + 20);
                fg = quantizeHex(mr, mg, mb);
              }
            }

            if (fg === curColor && curText.length > 0) {
              curText += ch;
            } else {
              if (curText.length > 0) {
                runs.push([curText, curColor, null]);
              }
              curText = ch;
              curColor = fg;
            }
          }
          if (curText.length > 0) {
            runs.push([curText, curColor, null]);
          }
          dataRows.push(runs);
        }

        out.push({ id: item.id, dataRows });
      }
      return out;
    },
    { inputs: resolvedInputs, cols: COLS, rows: ROWS },
  );

  for (const r of results) {
    const payload = {
      id: 'l2a-sharp-ascii',
      code: 'L2a',
      name: 'Sharp Dense ASCII',
      chip: 'L2a · SHARP DENSE ASCII · 112×63',
      subtitle: '6-zone Nordwand shape matching · 112×63 crisp glyphs on 1360×440',
      glyph_set: '6-Zone Shape-Matched Printable ASCII (100% native Nordwand Mono)',
      native_nordwand: true,
      banner_w: 1360,
      banner_h: 440,
      art_col_w: 480,
      cols: COLS,
      rows: ROWS,
      effective_res: '112×63 chars (7,056 glyphs)',
      font_size_px: 5.8,
      line_height_px: 6.2,
      line_height: 1.06897,
      font_weight: 500,
      cell_w_ratio: 0.6,
      cell_bg_tint: 0,
      data_rows: r.dataRows,
    };
    const outPath = join(BANNER_DIR, `mascot-${r.id}-l2a-data.json`);
    const json = JSON.stringify(payload);
    writeFileSync(outPath, json, 'utf8');
    console.log(`wrote mascot-${r.id}-l2a-data.json (${(json.length / 1024).toFixed(1)} KiB raw)`);
  }

  // Optional: render a 5x2 contact sheet PNG of all 10 L2a ASCII renders for visual inspection!
  if (previewOutPath) {
    mkdirSync(dirname(previewOutPath), { recursive: true });
    const escapeHtml = (s) =>
      s.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
    const cardsHtml = results
      .map((r) => {
        const pre = r.dataRows
          .map((row) =>
            row
              .map(([t, fg]) =>
                fg ? `<span style="color:${fg}">${escapeHtml(t)}</span>` : escapeHtml(t),
              )
              .join(''),
          )
          .join('\n');
        return `<div class="cell"><div class="lbl">${r.id.toUpperCase()}</div><pre>${pre}</pre></div>`;
      })
      .join('');

    await page.setViewportSize({ width: 2200, height: 960 });
    await page.setContent(`<!doctype html><html><head><style>
      @font-face { font-family: 'Nordwand Mono'; src: url('${fontDataUri}') format('woff2'); font-weight: 500; }
      body { margin: 0; padding: 20px; background: #090d14; color: #e9eff8; font-family: 'Nordwand Mono', monospace; }
      .grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 16px; }
      .cell { background: #0d131d; border: 1px solid #223149; border-radius: 4px; padding: 10px; display: flex; flex-direction: column; align-items: center; }
      .lbl { font-size: 13px; color: #72a8d0; margin-bottom: 6px; letter-spacing: 0.1em; }
      pre { margin: 0; font-family: 'Nordwand Mono', monospace; font-size: 6px; line-height: 6.6px; font-weight: 500; font-variant-ligatures: none; font-feature-settings: "liga" 0, "calt" 0; white-space: pre; }
    </style></head><body><div class="grid">${cardsHtml}</div></body></html>`);
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: previewOutPath, fullPage: true });
    console.log(`wrote ASCII contact sheet to ${previewOutPath}`);
  }
} finally {
  await browser.close();
}
