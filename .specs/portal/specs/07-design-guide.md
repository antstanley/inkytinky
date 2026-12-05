# 07 — Dark-Mode Visual Design Guide & L2a Hero Banner

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

Read first: [global design guidelines](../../design-guidelines.md) and [05 — SvelteKit 3 SPA](05-web-spa.md). This page defines the adopted **dark-first visual system**, **Nordwand Mono typography**, **contrast-verified CSS token set**, **L2a Sharp Dense ASCII hero banner specification**, and **route-level UI design guidance** for the Inkling Research Portal (`apps/web`).

It resolves the dark-mode open question in [`.specs/design-guidelines.md`](../../design-guidelines.md#assumptions-and-open-questions) for `apps/web` by establishing a **Deep Ink & Steel-Blue Slate** dark theme harmonized with the Inkling mascot, while retaining all repo-wide WCAG 2.2 Level AA, reading-first measure, honest provenance, keyboard-native navigation, and static-first motion rules.

---

## Visual direction and rationale

The portal serves ML systems engineers and researchers exploring the OKF v0.2 corpus behind the **erisinky** custom Rust & Metal inference engine for **Inkling 2 Mini**. Its dark-mode aesthetic follows three commitments:

1. **Deep ink, not neon void.** Surfaces step gently across deep midnight-ink slates (`#090d14` → `#0d131d` → `#131c2b` → `#192438`) rather than stark `#000000` black or saturated purple/cyan gradients. Flat `1px` hairlines and `2px`–`3px` steel-blue accent rules carry structural hierarchy without drop-shadow clutter.
2. **Mascot-derived color restraint.** Every accent color is sampled directly from the Inkling mascot illustration and tuned for dark-canvas WCAG 2.2 AA contrast: cerulean hair (`#72a8d0`), sky-blue specular (`#a2d0f2`), warm crown parchment (`#e6d6bc`), gold crest (`#e0be72`), and plaid-bow crimson (`#cc5561` decorative / `#e27680` accessible error ink).
3. **Swiss-mono precision meets calm prose reading.** [Nordwand Mono](https://github.com/tywr/Nordwand-Mono) (v1.6.0) anchors brand display type, navigation, search controls, OKF provenance badges, code/hashes, box-drawing accents, and the L2a ASCII hero portrait, while sustained long-form Markdown prose on `/doc/[...path]` stays effortlessly readable at `68ch`–`72ch`.

---

## Approved hero banner (`L2a · Sharp Dense ASCII`)

![Approved L2a Sharp Dense ASCII hero banner](../assets/banner-l2a-sharp-ascii.png)

**L2a (`Sharp Dense ASCII`)** is the selected Home-page (`/`) hero banner treatment. It renders the Inkling mascot—holding her blue-tipped feather quill and crown-and-quill parchment—as **100% native printable Nordwand Mono ASCII** (`112 × 63` = `7,056` glyphs) paired with Swiss neo-grotesk Nordwand Mono display typography and a restrained citation-graph background motif.

### Checked-in reference assets and target SPA paths

| Artifact | Spec location | Planned `apps/web` destination | Size |
|---|---|---|---|
| Clean 2× Retina reference PNG (`2720×880`) | [`assets/banner-l2a-sharp-ascii.png`](../assets/banner-l2a-sharp-ascii.png) | Visual regression golden / OpenGraph basis | `806 KiB` |
| Self-contained WOFF2-embedded SVG (`1360×440`) | [`assets/banner-l2a-sharp-ascii.svg`](../assets/banner-l2a-sharp-ascii.svg) | Static fallback / README & docs embed | `353 KiB` |
| Canonical run-length-encoded L2a grid data | [`assets/banner-l2a-data.json`](../assets/banner-l2a-data.json) | `apps/web/src/lib/banner/banner-l2a-data.json` | `73.6 KiB` raw / `10.5 KiB` gzip |

### L2a engineering specification

| Property | Adopted value | Rationale / invariant |
|---|---|---|
| Logical canvas | `1360 × 440` CSS px (`max-width: 1360px`) | Wide Home-page hero with generous breathing room for `112 × 63` crisp glyphs |
| Desktop grid split | `grid-template-columns: minmax(0, 1fr) 480px; grid-template-rows: 100%` | Fixed `100%` row track prevents tall `<pre>` content from stretching the copy column or clipping the bottom telemetry strip |
| Artwork grid | `112 cols × 63 rows` (`7,056` native ASCII cells) | 100% printable ASCII (`U+0020..U+007E`) rendered strictly in `Nordwand Mono` weight `500` (zero fallback fonts) |
| Artwork metrics | `font-size: 5.8px; line-height: 6.2px; letter-spacing: 0` | Exact `3.48px × 6.2px` cell geometry (`0.600em` Nordwand advance width), rendering at `389.8 × 390.6` px inside the `480 × 440` stage with `~24px` vertical margin |
| Ligature lock | `font-variant-ligatures: none; font-feature-settings: "liga" 0, "dlig" 0, "calt" 0;` | **Mandatory** on `.ascii-art` so Nordwand Mono's `->`, `=>`, `===`, `---`, and `###` joining forms never break fixed-column alignment |
| Data encoding | `data_rows: [text, fgHex \| null, bgHex \| null][][]` | Adjacent characters sharing foreground color merge into single `<span>` runs, keeping DOM nodes low and gzip payload to `10.5 KiB` |
| Mascot generation method | Bust-to-waist hero crop (`84,66..856,845`), 2-scale unsharp mask (`r=2`, `r=6`), **6-zone (`2×3`) Chrome-calibrated Nordwand Mono glyph shape matching**, ink-weighted RGB color sampling | Matches sub-cell stroke orientation (`/`, `\`, `^`, `_`, `T`, `L`, `d`, `b`, `|`) rather than brightness alone, preserving eyes, bow, crest, quill, and parchment crown sketch cleanly |
| Surface finishing | Top `2px` steel-blue rule (`#72a8d0` → `#365275`), `32px` microgrid (`#1e2d44`, `0.45` opacity), faint directed citation arcs (`0.13` opacity), native box-drawing corner ticks (`┌ ┐ └ ┘` in `#2e4566`), bottom `28px` fade to `#0d131d` | Grounded technical frame that echoes `graph/overview.svg` without competing with typography or search |

### Banner copy, telemetry, and accessibility rules

- **Route placement:** Display the full L2a hero banner **only on `/` (Home)**. Secondary routes (`/search`, `/doc/[...path]`, `/relations/[...path]`, `/status`) use a compact `56px` sticky header bar so search inputs, prose, and relation panes stay immediately above the fold.
- **Honest live telemetry:** The bottom telemetry strip (`notes`, `citation hops`, `okf-search-wasm`, `Inkling 2 Mini`) should bind its live indexed-note count from the Web Worker's `status()` once Stage 1 (`meta`) hydrates, clearly distinguishing the browser-indexed corpus subset from the full repository snapshot (`23,818` OKF v0.2 files on disk) when they differ.
- **Accessibility:**
  - The banner `<section>` uses `aria-labelledby` pointing to its `<h1>` (`Inkling Research Graph`).
  - The `<pre class="ascii-art">` carries `role="img"` and a concise `aria-label` describing the mascot portrait (preventing screen readers from reading 7,056 raw punctuation characters aloud).
  - The background `<svg>`, corner registration marks (`┌ ┐ └ ┘`), `├─` eyebrow rule, trailing `_` accent cursor, and `◆` marker carry `aria-hidden="true"`.
  - Below `960px`, `.inkling-banner` collapses cleanly to a single column (`grid-template-columns: 1fr; height: auto`) with the ASCII portrait centered and scaled smoothly via CSS so zero horizontal viewport overflow occurs down to `320px` (WCAG 2.2 SC 1.4.10).

---

## Color system and WCAG 2.2 AA verified tokens

All colors in `apps/web` must be consumed exclusively through semantic CSS custom properties defined in `apps/web/src/lib/styles/tokens.css`. Never hardcode raw hex values inside Svelte component stylesheets (except inside the pre-computed `banner-l2a-data.json` art payload).

### Canonical dark-mode token stylesheet (`apps/web/src/lib/styles/tokens.css`)

```css
:root,
:root[data-theme='dark'] {
  color-scheme: dark;

  /* Surfaces: stepped midnight-ink slates */
  --surface-canvas: #090d14;
  --surface-banner: #0d131d;
  --surface-panel: #131c2b;
  --surface-elevated: #192438;
  --surface-accent-subtle: rgba(114, 168, 208, 0.10);
  --surface-hover: #1b283d;

  /* Ink & typography (all >= 4.5:1 WCAG AA across every surface) */
  --ink-primary: #e9eff8;
  --ink-secondary: #9eb3cc;
  --ink-muted: #7e95b3;

  /* Borders & focus rings */
  --border-subtle: #223149;  /* Decorative hairlines & card dividers */
  --border-strong: #5276a4;  /* Interactive input/button/chip boundaries (>= 3:1 SC 1.4.11) */
  --focus-ring: #8bc0e8;     /* 2px :focus-visible outline, 2px offset */

  /* Mascot-derived brand & link accents */
  --accent-primary: #72a8d0;   /* Inkling cerulean hair */
  --accent-bright: #a2d0f2;    /* Specular highlight */
  --link-default: #8bc0e8;     /* Hyperlinks & citation jump targets */
  --accent-parchment: #e6d6bc; /* Engine / citation-claim highlights */
  --accent-crimson: #cc5561;   /* Decorative non-text micro-marker only (e.g. ◆) */
  --accent-gold: #e0be72;      /* Crown crest / subtle warm callout */

  /* Semantic status (always paired with explicit text labels + icons) */
  --status-verified: #7ecfa4;
  --status-warning: #e0be72;
  --status-danger: #e27680;

  /* Typography */
  --font-mono: 'Nordwand Mono', ui-monospace, SFMono-Regular, Menlo, monospace;
  --font-prose: system-ui, -apple-system, 'Segoe UI', sans-serif;

  /* Layout & shape */
  --radius-sm: 3px;
  --radius-md: 4px;
  --measure-prose: 70ch;
  --max-width-portal: 1360px;
}
```

### Computed WCAG 2.2 AA contrast verification matrix

Exact relative-luminance contrast ratios computed against all four dark surfaces:

| Token | Hex | On `--surface-canvas` (`#090d14`) | On `--surface-banner` (`#0d131d`) | On `--surface-panel` (`#131c2b`) | On `--surface-elevated` (`#192438`) | WCAG 2.2 AA role |
|---|---|---|---|---|---|---|
| `--ink-primary` | `#e9eff8` | `16.83:1` | `16.11:1` | `14.79:1` | `13.45:1` | Primary prose, headings, values (`>= 4.5:1` pass) |
| `--ink-secondary` | `#9eb3cc` | `9.06:1` | `8.66:1` | `7.95:1` | `7.24:1` | Subtitles, card snippets, secondary labels (`>= 4.5:1` pass) |
| `--ink-muted` | `#7e95b3` | `6.33:1` | `6.06:1` | `5.56:1` | `5.06:1` | Metadata labels, paths, timestamps (`>= 4.5:1` pass) |
| `--accent-primary` | `#72a8d0` | `7.62:1` | `7.29:1` | `6.70:1` | `6.09:1` | Eyebrows, active chips, accent rules (`>= 4.5:1` pass) |
| `--link-default` | `#8bc0e8` | `10.01:1` | `9.58:1` | `8.79:1` | `8.00:1` | Inline links, footnote refs, focus ring (`>= 4.5:1` pass) |
| `--accent-parchment` | `#e6d6bc` | `13.63:1` | `13.04:1` | `11.97:1` | `10.89:1` | Highlighted terms, matched section pills (`>= 4.5:1` pass) |
| `--status-verified` | `#7ecfa4` | `10.51:1` | `10.06:1` | `9.24:1` | `8.40:1` | BLAKE3 verified digest & Stage-2 ready (`>= 4.5:1` pass) |
| `--status-warning` | `#e0be72` | `10.91:1` | `10.44:1` | `9.59:1` | `8.72:1` | Unverified / truncated search / Stage-1 (`>= 4.5:1` pass) |
| `--status-danger` | `#e27680` | `6.61:1` | `6.33:1` | `5.81:1` | `5.28:1` | Hash mismatch, 404, API/presign error (`>= 4.5:1` pass) |
| `--border-strong` | `#5276a4` | `4.16:1` | `3.98:1` | `3.65:1` | `3.32:1` | Inputs, buttons, checkboxes, active tabs (`>= 3.0:1` SC 1.4.11 pass) |
| `--focus-ring` | `#8bc0e8` | `10.01:1` | `9.58:1` | `8.79:1` | `8.00:1` | `2px solid` `:focus-visible` ring (`>= 3.0:1` pass) |
| `--border-subtle` | `#223149` | `1.49:1` | `1.42:1` | `1.31:1` | `1.19:1` | Decorative hairlines & section dividers only (never sole boundary of an interactive control) |

> [!IMPORTANT]
> Notice the distinction between `--border-subtle` (`#223149`) and `--border-strong` (`#5276a4`): use `--border-subtle` only for decorative layout dividers and card outlines that already rely on surface contrast, and use `--border-strong` for interactive form controls (`<input type="search">`, `<select>`, `<button>`, filter chips) so WCAG 2.2 SC 1.4.11 (`3:1` non-text contrast) holds across all surfaces.

---

## Typography and Nordwand Mono hosting

### Font pairing strategy

| Role | Family | Weights | Usage |
|---|---|---|---|
| **Identity, UI & Technical** | `'Nordwand Mono'` (v1.6.0, self-hosted WOFF2) | `350` Book, `400` Regular, `500` Medium, `700` Bold | Hero banner (display heading, subtitle, telemetry, L2a ASCII art), page & document headings (`h1`–`h3`), top nav, search input, filter facets, OKF metadata chips, corpus paths, arXiv/DOI/OpenAlex IDs, BLAKE3 hashes, code fences, and box-drawing rules |
| **Long-form Reading Prose** | `system-ui, -apple-system, 'Segoe UI', sans-serif` | `400` Regular, `600` SemiBold | Body paragraphs, bullet lists, blockquotes, and footnote prose inside `/doc/[...path]` (`16px` / `1.65` line-height, `68ch`–`72ch` max measure) |

Keeping **Nordwand Mono** across all navigation, headings, metadata, and search surfaces while letting long-form academic prose read in clean system sans-serif delivers strong Swiss-technical character without causing monospace fatigue during 5,000-word paper reviews.

### Self-hosting and performance rules

- Vendor **only the four required WOFF2 weights** from `tywr/Nordwand-Mono` release `1.6.0` into `apps/web/static/fonts/` (~`210 KiB` total across all four weights):
  - `NordwandMono-Book.woff2` (`350`, `53 KiB`)
  - `NordwandMono-Regular.woff2` (`400`, `53 KiB`)
  - `NordwandMono-Medium.woff2` (`500`, `52 KiB` — required for L2a ASCII art)
  - `NordwandMono-Bold.woff2` (`700`, `52 KiB` — required for display headings)
- Preload `NordwandMono-Medium.woff2` and `NordwandMono-Bold.woff2` in `apps/web/src/app.html` (`<link rel="preload" href="/fonts/NordwandMono-Medium.woff2" as="font" type="font/woff2" crossorigin>`) with `font-display: swap` so the L2a banner paints crisp on first frame without layout shift.
- Set `font-variant-ligatures: none; font-feature-settings: "liga" 0, "dlig" 0, "calt" 0;` on all ASCII art, corpus paths, and hash displays. Keep Nordwand Mono's default clean neo-grotesque stylistic set (do not enable `ss01` classic serifs on UI chrome).

### Type scale

| Token / Element | Family | Size | Weight | Line-height | Tracking |
|---|---|---|---|---|---|
| Hero Display `h1` (`/`) | Nordwand Mono | `clamp(1.85rem, 3.6vw, 2.875rem)` (`46px` max) | `700` | `1.08` | `-0.028em` |
| View / Document `h1` | Nordwand Mono | `clamp(1.5rem, 2.5vw, 2.125rem)` | `700` | `1.18` | `-0.022em` |
| Section `h2` | Nordwand Mono | `1.25rem` (`20px`) | `600` | `1.3` | `-0.015em` |
| Card / Sub-section `h3` | Nordwand Mono | `0.95rem` (`15px`) | `600` | `1.35` | `-0.01em` |
| Document Body Prose | Sans-serif (`--font-prose`) | `1rem` (`16px`) | `400` | `1.65` | `0` |
| Search & UI Controls | Nordwand Mono | `0.875rem` (`14px`) | `400` | `1.5` | `0` |
| Metadata, Badges, Footnote IDs | Nordwand Mono | `0.75rem` (`12px`) | `400` / `500` | `1.4` | `0.02em` |
| Eyebrow Labels | Nordwand Mono | `0.72rem` (`11.5px`) | `500` | `1.2` | `0.11em` (uppercase) |
| L2a Hero ASCII Grid | Nordwand Mono | `5.8px` (scales responsively `< 960px`) | `500` | `6.2px` | `0` |

---

## Route-level surface and component guidance

Every route aligns with [`05-web-spa.md §Routes and views`](05-web-spa.md#routes-and-views) and enforces static-first motion (`100ms`–`150ms` ease-out hover/focus shifts only; zero ambient animations; `0.01ms` under `prefers-reduced-motion: reduce`).

### 1. Persistent shell (`+layout.svelte`)
- **Skip link:** First Tab stop (`Skip to main content`), visible on `:focus-visible` with `--surface-elevated` background and `2px solid --focus-ring`.
- **Sticky header (`56px` height):** `--surface-banner` background with `1px solid --border-subtle` bottom border. Contains compact `INKLING_` wordmark link (`/`), primary nav links (`Search`, `Relations`, `Status`) with `aria-current="page"` indicator (`2px solid --accent-primary` bottom rule), compact header search input (omitted on `/` where the primary search sits directly below the hero), and the polite index-hydration status pill (`aria-live="polite"`).

### 2. Home (`/`)
- **Top band:** Full-width **L2a Sharp Dense ASCII** hero banner (`max-width: 1360px`).
- **Immediate search dock:** Positioned `16px` directly below the hero inside a `--surface-banner` card (`--border-subtle` frame, `--border-strong` search `<input type="search">` at `44px` minimum height, shortcut hint `/` that ignores focused inputs).
- **Hydration & collection strip:** Inline status pill (`Stage 1: meta ready` in `--status-warning` → `Stage 2: regions ready` in `--status-verified`, always with explicit text!) beside collection filter shortcuts (`papers`, `quantization`, `github`, `expanded`, `web`).
- **Seed entry cards:** 2–3 flat cards on `--surface-panel` with `2px solid --accent-primary` top accent rule for [`notes/article/inkling-ikv.md`](../../../notes/article/inkling-ikv.md), [`notes/github/erisinky.md`](../../../notes/github/erisinky.md), and [`notes/web/depth-first-path.md`](../../../notes/web/depth-first-path.md).

### 3. Search & facet workspace (`/search`)
- **2-column layout (`>= 1024px`):** `260px` left facet rail (`--surface-panel`) + `1fr` result list (`max-width: 820px`). Collapses `< 768px` into a single column with a `Filters` button opening a focus-trapped drawer (Escape closes and restores trigger focus).
- **Result cards:** `--surface-banner` fill, `1px solid --border-subtle` border, `3px solid --accent-primary` left rule on `:hover` / active selection. Displays `CorpusPath` in `--accent-primary` (`12px`), document title in `--ink-primary` (`16px` Nordwand Mono SemiBold), matched section heading chips in `--accent-parchment` on `--surface-elevated`, and OKF metadata badges (`type`, `trust`, `review_scope`).
- **Honest counts & truncation:** Explicitly distinguish `Exact(n)` vs. `Unknown` / truncated search results in a polite status banner above the result list, with a one-click `Reset filters` button on zero hits.

### 4. Document reader (`/doc/[...path]`)
- **2-column layout (`>= 1080px`):** Primary reading column (`max-width: 70ch`, generous vertical rhythm) + `300px` sticky right rail (`--surface-panel`) housing the OKF frontmatter provenance card, BLAKE3 verification status, heading TOC, and incoming/outgoing relation summary.
- **Provenance & BLAKE3 digest banner:** Always pairs color, icon, and plain text:
  - Verified (`--status-verified #7ecfa4`): `✓ Verified · blake3:<16-hex>…`
  - Unverified (`--status-warning #e0be72`): `▲ Unverified · index metadata absent`
  - Mismatch (`--status-danger #e27680` with `3px` left rule): `✕ Digest mismatch · prose withheld` + `Reload index` button
- **Markdown rendering details:**
  - Inline code and fenced code blocks sit on `--surface-panel` with `1px solid --border-subtle` in Nordwand Mono (`13.5px`), wrapping long hashes/URLs via `overflow-wrap: anywhere`.
  - GFM tables render inside `<div class="table-wrap" tabindex="0">` (`overflow-x: auto`) with `--surface-panel` sticky headers and `--border-subtle` row rules so wide benchmark tables never widen the viewport.
  - Footnote references (`[^label]`) render as `24×24` minimum tap-target links in `--link-default` with `scroll-margin-top: 76px` and explicit return anchors (`↩`).

### 5. 3-pane relation explorer (`/relations/[...path]`)
- Direct dark-mode evolution of [`graph/explorer.template`](../../../graph/explorer.template): `minmax(0, 1fr)` × 3 columns (`← Referenced by` | `Selected document` | `References →`), collapsing to a stacked column `< 768px` with the selected document card ordered first (`order: -1`).
- The center focused card uses `--surface-panel` with a `3px solid --accent-primary` top accent rule; incoming and outgoing relation buttons use `--surface-banner` with `--border-strong` focus rings and native Nordwand Mono directional markers (`←`, `→`, `↗` for external links, `○` for unresolved citations).

### 6. Index & diagnostics (`/status`)
- Structured Nordwand Mono key-value telemetry tables on `--surface-panel` showing active `generation_id`, `manifest_etag`, `okf-search` `VersionVector`, Stage-1/Stage-2 shard counts, and a high-contrast `Check for index updates` action button.

---

## SvelteKit 3 implementation pattern

Once `apps/web` is scaffolded per [`05-web-spa.md`](05-web-spa.md), wire the L2a banner with Svelte 5 runes and SvelteKit 3 `#lib/*` subpath imports:

```ts
// apps/web/src/lib/banner/l2a.ts
import rawL2a from '#lib/banner/banner-l2a-data.json';

export type BannerSpanRun = [string, string | null, string | null];

export interface BannerArtAsset {
  id: 'l2a-sharp-ascii';
  banner_w: number;
  banner_h: number;
  art_col_w: number;
  cols: number;
  rows: number;
  font_size_px: number;
  line_height_px: number;
  font_weight: number;
  data_rows: BannerSpanRun[][];
}

export const BANNER_L2A: BannerArtAsset = rawL2a as BannerArtAsset;
```

Key implementation guards:
- Import only `banner-l2a-data.json` (not multi-level preview bundles) so production ships only `10.5 KiB` gzip for the mascot art.
- Render each row via Svelte 5 `{#each}` without `{@html}` (zero XSS surface, zero DOMPurify overhead on trusted static JSON).
- Add a Vitest Browser Mode (Playwright) visual & accessibility check asserting:
  1. `document.fonts.check("500 12px 'Nordwand Mono'")` resolves true.
  2. `<pre class="ascii-art">` computes `font-variant-ligatures: none` and `role="img"`.
  3. Zero horizontal overflow (`document.documentElement.scrollWidth <= window.innerWidth`) at `320px`, `768px`, and `1360px`.
  4. `@axe-core/playwright` reports zero WCAG 2.2 AA contrast or landmark violations on `/` in dark mode.

---

## Assumptions and open questions

**Decisions**

- *Dark-first visual system for `apps/web`.* **Adopt Deep Ink & Steel-Blue Slate (`#090d14` / `#0d131d`) with Nordwand Mono v1.6.0 as the primary portal theme.** Resolves the dark-mode open question in [`.specs/design-guidelines.md`](../../design-guidelines.md) for the SvelteKit 3 portal while retaining all WCAG 2.2 AA contrast, reading-measure, and provenance rules.
- *Hero banner selection.* **Lock `L2a · Sharp Dense ASCII` (`1360×440`, `112×63` glyphs, `10.5 KiB` gzip) as the canonical Home-page banner.** Balances sharp mascot recognition (eyes, bow, crest, feather quill, parchment crown) with clearly legible individual Nordwand Mono glyphs and small static SPA bundle cost.
- *Dedicated portal design guide.* **Add `07-design-guide.md` and `assets/` under `.specs/portal/` rather than overwriting the legacy warm-paper baseline in global `design-guidelines.md`.** Preserves clear historical lineage from `graph/explorer.template` while giving `apps/web` implementers a concrete dark-mode token and banner specification.

**Open questions**

- *Optional light-theme toggle.* Should `apps/web` ship strictly dark-only (`data-theme="dark"`) for v1, or also expose a warm-paper light-theme toggle (using the `graph/explorer.template` palette) in the header? If a light toggle is added later, the L2a ASCII art will need a companion light-canvas tone curve so bright skin/parchment strokes retain contrast against `#faf9f4`.
- *Banner telemetry scope on `/`:* Should the banner footer display the live browser-indexed note count from `okf-search-wasm` (for example, `~818 indexed · 23,818 corpus notes`) or keep the concise corpus-wide count (`23,818 OKF v0.2 notes`) and surface the Tier 3/4 indexed subset inside the hydration pill below?
