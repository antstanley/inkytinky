# Design Guidelines

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** Repo-wide

This page defines the adopted visual, interaction, accessibility, motion, and UX-voice discipline for human-facing web surfaces in `inkling-research-graph`, primarily the SvelteKit 3 research portal SPA (`apps/web`). It evolves the visual identity established by the existing offline citation viewer (`graph/explorer.template` / `graph/explorer.html`) into a formal design policy for search, Markdown reading, and authored relation exploration.

All rules below distinguish three types of statement: **observed implementation** inspected in `graph/explorer.template`, **adopted policy** committed for the new SPA, and **existing enforcement** verified on this branch. Because `apps/web` is greenfield and not yet checked in, no SPA token stylesheet, component library, rendered screenshot, or automated design/accessibility gate exists yet.

---

## Context and authority

The primary audience consists of researchers, ML systems engineers, and technical readers investigating KV-cache reuse, sparse attention, quantization, and related literature across the `inkling-research-graph` OKF v0.2 corpus (a ~818-document Tier 3/4 critical-path search index backed by the full 23,813-document archival corpus in S3). Core tasks are: discovering relevant documents via full-text and faceted search, reading source Markdown summaries with inline footnote citations and provenance metadata, and traversing incoming and outgoing authored links and citations. Screen-specific routes, layouts, and feature state flows live in each package's feature specification rather than on this global policy page.

| Source | Authority | Evidence scope |
|---|---|---|
| [`graph/explorer.template`](../graph/explorer.template) | Incumbent palette, typography pairing, and 3-pane relation reference | Source-inspected on current branch (inline CSS lines 3–8, markup lines 9–14); rendered appearance not captured in browser |
| [W3C WCAG 2.2 Recommendation](https://www.w3.org/TR/WCAG22/) and [Understanding WCAG 2.2](https://www.w3.org/WAI/WCAG22/Understanding/) | Normative accessibility standard for the adopted Level AA target | External authoritative specification |
| `apps/web` design tokens stylesheet *(planned)* | Authoritative CSS custom property source once created | Not yet implemented on this branch |

No `DESIGN.md` exists in this repository.

---

## Design principles

| Adopted principle | Consequence for design |
|---|---|
| Reading-first editorial calm | Preserve a warm paper canvas, generous reading measure (65–72 ch), clear typographic hierarchy, and zero decorative chrome competing with research prose and citations |
| Honest provenance and index state | Surface OKF trust tier, lifecycle status, review scope, source SHA-256/BLAKE3 verification status, and progressive index hydration (`meta` vs `regions`) visibly without hiding uncertainty |
| Keyboard-native research speed | Support rapid keyboard-driven search, result navigation, document reading, and relation traversal with persistent visible focus rings and predictable shortcuts that do not hijack browser defaults |
| Stable, low-friction layouts | Keep pane widths, heading anchors, and result lists structurally stable as search results and signed Markdown documents load so text does not jump beneath the reader |
| Evolved continuity from `explorer.html` | Carry forward the paper, deep spruce, forest green, sage tint, and slate-blue link DNA of `graph/explorer.template` while formalizing semantic tokens, contrast checks, and responsive layout rules |

---

## Visual foundations

Observed values from [`graph/explorer.template`](../graph/explorer.template) serve as the starting seed for the adopted semantic palette and typography. Concrete CSS custom properties will live in a single authoritative stylesheet under `apps/web/src/lib/styles/tokens.css` once `apps/web` is scaffolded; none exist on this branch yet.

| Foundation | Adopted usage | Source or implementation evidence |
|---|---|---|
| Semantic color and themes | **Adopted policy:** Light-first warm editorial theme defined exclusively by semantic CSS custom properties (`--surface-canvas`, `--surface-elevated`, `--surface-panel`, `--surface-accent-subtle`, `--ink-primary`, `--ink-secondary`, `--border-subtle`, `--border-strong`, `--accent-primary`, `--link-default`, `--status-verified`, `--status-warning`, `--status-danger`). Every text/surface pair must meet WCAG 2.2 AA contrast (4.5:1 normal text, 3:1 large text and UI boundaries). Never convey trust tier, staleness, or verification state by color alone — pair color with explicit text labels and icons. | **Observed in `graph/explorer.template`:** Canvas `#faf9f4`, primary ink `#20352c`, muted ink `#526355`, selected panel `#e4edde`, accent border `#456341`, hover `#e1efe5`, links `#234f68`, hairlines `#bbc7bd` / `#a8b7a6`. **SPA tokens:** Unimplemented; exact adjusted hex values to be verified against AA contrast ratios during token authoring. |
| Typography | **Adopted policy:** Three-role system: editorial serif (`Georgia`, `Iowan Old Style`, `Cambria`, `serif`) for page titles and Markdown document headings (`h1`–`h3`); crisp sans-serif (`system-ui`, `-apple-system`, `sans-serif`) for search UI, filter facets, metadata badges, and dense relation lists; monospace (`ui-monospace`, `SFMono-Regular`, `Menlo`, `monospace`) for code fences, arXiv/DOI/OpenAlex identifiers, relative paths, and BLAKE3/SHA-256 hashes. Base body size `16px` (`1rem`), prose line-height `1.6`, long-form document measure capped at `68ch`–`72ch`. Allow long URLs, DOIs, and hashes to wrap cleanly (`overflow-wrap: anywhere`) without breaking layout grids. | **Observed in `graph/explorer.template`:** `16px/1.45 system-ui, sans-serif` body; `Georgia, serif` headings (`h1` `clamp(2.5rem, 5vw, 4rem)`, `h2` `overflow-wrap: anywhere`). **SPA stylesheet:** Unimplemented. |
| Layout and density | **Adopted policy:** Calm editorial reading density with compact, scannable search and relation lists. Desktop (`>= 1024px`) supports a persistent search header, faceted sidebar or drawer, primary reading/results column, and contextual relation/metadata rail. Narrow viewports (`< 768px`) collapse gracefully into a single-column reading-first stack with the selected document or search results first and collapsible filters/relations, avoiding horizontal scroll. | **Observed in `graph/explorer.template`:** `max-width: 90rem`, responsive padding `clamp(1rem, 4vw, 4rem)`, 3-column grid collapsing to flex column at `750px` with `#focus` ordered first. **SPA layouts:** Unimplemented. |
| Shape and elevation | **Adopted policy:** Flat, print-inspired hierarchy using 1px hairline borders, subtle background surface stepping (`--surface-canvas` → `--surface-panel` → `--surface-elevated`), a 3px–4px accent top or left rule on active/selected cards, and small restrained border radii (`3px`–`6px`). Avoid heavy drop shadows except for transient modal/drawer overlays. | **Observed in `graph/explorer.template`:** `3px` button radius, `1px` borders, `4px solid #456341` top accent rule on `#focus`, zero drop shadows. **SPA components:** Unimplemented. |
| Imagery, diagrams, and iconography | **Adopted policy:** Minimal functional SVG icons (16px–20px, stroke aligned with text ink) paired with visible labels or `aria-label`; decorative icons carry `aria-hidden="true"`. Embedded SVG diagrams (such as corpus relationship views) and Markdown figures scale within container bounds and include meaningful alt text or captions. | **Observed in repo:** `graph/overview.svg` uses Graphviz SVG; `graph/explorer.template` uses Unicode arrows (`→`) without icons. **SPA icons:** Unimplemented. |

---

## Interaction conventions

All interactive flows use native HTML semantics (`<header>`, `<nav>`, `<main>`, `<aside>`, `<button>`, `<a href>`, `<input type="search">`, `<details>`) before custom ARIA widgets. Clicking a document result, citation, or relation neighbor updates the URL route cleanly so browser Back/Forward, bookmarking, and direct link sharing work deterministically.

| State or pattern | Expected behavior | Applicable surfaces |
|---|---|---|
| Progressive index hydration | Display a polite status region (`aria-live="polite"`) showing Stage 1 (`meta`: titles, lookups, relations ready) and Stage 2 (`regions`: full-text body search ready). Do not block browsing or exact/metadata search while `regions` shards finish hydrating. | Search header, Home, Search view |
| Loading (document / presign) | Show a lightweight structural placeholder preserving the reading column height and announce loading state politely; abort superseded fetches when the user navigates away. | Document reader, Relation inspector |
| Empty (zero hits / zero relations) | State clearly whether zero results reflect an exact empty match (`CountPrecision::Exact(0)`) or an incomplete/truncated search (`CountPrecision::Unknown` / unloaded `regions`), and offer one-click filter reset. | Search results, Incoming/Outgoing relations |
| Error (404 / expired signed URL / network / hash mismatch) | Present plain-language recovery guidance with a retry action. If a fetched Markdown file fails BLAKE3 verification against `DocumentRecord.source_hash`, withhold the body and explain that the index and S3 object are out of sync rather than displaying mismatched prose. | Document reader, Search, Index loader |
| Selected / active item | Indicate the currently focused document or active filter chip with border, background step, and `aria-current="page"` / `aria-pressed="true"` (never color alone). | Search results, Relation lists, Filter facets |
| Keyboard focus | Every interactive element displays a high-contrast `2px` `:focus-visible` outline with `2px` offset. Focus never disappears behind sticky headers (`scroll-margin-top` applied to headings and footnote targets). | All surfaces |
| Footnotes and citations | Clicking an inline `[^label]` reference jumps cleanly to the footnote/source entry (or reveals a keyboard-accessible source preview) and provides a return anchor back to the referencing claim. | Document reader |

---

## Adaptation and accessibility

**Adopted standard target:** [W3C WCAG 2.2 Level AA](https://www.w3.org/TR/WCAG22/) across all public user journeys in `apps/web` (index hydration and search, faceted filtering, Markdown document reading with citations/footnotes, and authored relation exploration). Naming this target states adopted policy, not verified conformance. All applicable Level A and Level AA criteria in the declared scope govern complete pages and end-to-end journeys; the items below summarize priority requirements rather than replacing the full standard.

### Standard WCAG 2.2 AA requirements applied to this product

- **Keyboard and focus** (SC 2.1.1 Keyboard, 2.1.2 No Keyboard Trap, 2.4.1 Bypass Blocks, 2.4.3 Focus Order, 2.4.7 Focus Visible, 2.4.11 Focus Not Obscured Minimum): Provide a visible-on-focus "Skip to main content" link as the first tab stop; ensure every search control, facet filter, result item, citation link, and relation button operates fully by keyboard; ensure sticky search headers never fully obscure focused items; manage focus entry, containment, Escape dismissal, and trigger restoration in any mobile filter drawer or dialog.
- **Semantics and structure** (SC 1.3.1 Info and Relationships, 2.4.2 Page Titled, 2.4.6 Headings and Labels, 4.1.2 Name, Role, Value, 4.1.3 Status Messages): Update `<title>` on SPA route transitions; maintain one `<h1>` per view and well-ordered headings inside rendered Markdown; associate labels with every search/filter input; use `aria-live="polite"` for index hydration, result count updates, and error alerts.
- **Visual adaptation and reflow** (SC 1.4.3 Contrast Minimum, 1.4.4 Resize Text, 1.4.10 Reflow, 1.4.11 Non-text Contrast, 1.4.12 Text Spacing, 1.4.1 Color Usage): Meet contrast ratios for all prose, badges, links, focus outlines, and borders; reflow cleanly down to `320px` CSS width (equivalent to 400% zoom at 1280px) without horizontal scrolling for prose or controls; preserve readability under user text-spacing overrides.
- **Target size and pointer alternatives** (SC 2.5.8 Target Size Minimum): Interactive controls meet at least `24x24` CSS px (or spacing exception); no interaction requires dragging, hover-only disclosure, or path-based gestures.

### Stronger project policies (beyond WCAG 2.2 AA minima)

- **Enhanced touch/click target comfort:** Primary navigation buttons, filter chips, pagination controls, and relation items target at least `40px`–`44px` height on touch/narrow viewports (adopting WCAG 2.2 AAA SC 2.5.5 Target Size Enhanced as a stronger project policy where layout permits, without mislabeling it as an AA mandate).
- **Content extremes:** Long corpus titles (such as scraped web titles exceeding 120 characters), 200+ incoming citation lists, wide GFM Markdown tables, and 64-character SHA-256/BLAKE3 hashes wrap or scroll within bounded horizontal table containers (`overflow-x: auto` scoped strictly to `<div class="table-wrap">` with keyboard focusability) rather than widening the viewport.
- **Observed baseline gaps in legacy `graph/explorer.template`:** Source inspection shows `explorer.template` lacks a skip navigation link, relies on `:focus` background fill rather than a dedicated `:focus-visible` outline on buttons/inputs/selects, sets `:focus-visible` only on `#data-file`, and has zero automated accessibility tests. These gaps apply to the legacy offline file and must not be carried into `apps/web`.

---

## Motion

**Adopted policy:** Static-first, restrained motion. The portal is a reading and research surface, not a kinetic showcase.

- **Permitted motion:** Brief state-change transitions (`100ms`–`150ms` ease-out) for hover/active color shifts, focus rings, and drawer open/close transitions.
- **Excluded motion:** Zero ambient animations, zero parallax, zero pulsing/shimmer skeletons when reduced motion is active, and zero smooth-scroll overrides that fight user scrolling.
- **Reduced-motion policy (stronger project commitment alongside WCAG 2.2 SC 2.3.3):** Under `@media (prefers-reduced-motion: reduce)`, disable all transitions and animations (`transition-duration: 0.01ms`, `animation-duration: 0.01ms`) and use instant focus/anchor jumps.

---

## Content and UX voice

- **Tone:** Concise, scholarly, neutral, and direct — matching the factual tone of the Inkling research corpus (`README.md`, `index.md`, and OKF notes). Avoid marketing adjectives, exclamation points, or conversational filler.
- **Honest terminology:** Distinguish **reviewed summary** (`notes/**/*.md`) from **external primary source** (`resource` URL), distinguish **indexed critical-path document** from **archival S3 document** (readable via direct link even when outside the browser search index), distinguish **verified digest** from **unverified** or **hash mismatch**, and surface OKF metadata (`type`, `review_scope`, `tags`, `trust`, `lifecycle`) using exact labels.
- **Actionable errors:** State what failed and what the user can do next (for example, "Document signature expired. Reload document to request a fresh link." or "Content digest mismatch between search index and S3 document. Try refreshing the index.").

---

## Design definition of done

Because `apps/web` is not yet implemented, all items below represent adopted acceptance requirements; observed results for every SPA journey are currently `not tested`. When recording task or release evidence, use the reusable evidence labels (`verified`, `failed`, `not tested`, `not applicable` with rationale) and record revision, route/state, browser/platform, assistive technology when used, viewport/zoom, theme, and motion preference.

| Requirement | Scope and expected result | Evidence | Existing enforcement |
|---|---|---|---|
| Semantic token compliance and visual hierarchy | Representative views (Home/Search, Document Reader, Relation Explorer) use defined semantic tokens from `tokens.css`, warm editorial palette, `68ch`–`72ch` reading measure, and stable layouts | Source inspection of token usage + rendered screenshot review at `1280px` and `375px` | Manual review (no token lint or SPA stylesheets exist yet) |
| Keyboard-only journey & focus visibility (WCAG 2.2 SC 2.1.1, 2.4.1, 2.4.3, 2.4.7, 2.4.11) | Complete search → filter → open document → jump to footnote → traverse outgoing relation using keyboard only; skip link works on first Tab; focus ring remains visible and unobscured | Manual keyboard walkthrough + Playwright focus assertions in Vitest Browser Mode | Manual review (automated Playwright checks not wired yet) |
| Reflow & content extremes (WCAG 2.2 SC 1.4.10, 1.4.12) | `320px` and `1280px` viewports tested with long web note titles (`notes/web/sol/*`), wide GFM tables, 13-footnote academic reviews (`notes/expanded/*`), and 64-char hashes; zero viewport horizontal overflow or clipped controls | Rendered inspection at `320px`, `768px`, and `1280px` with real corpus fixtures | Manual review (not wired yet) |
| Contrast & non-color state encoding (WCAG 2.2 SC 1.4.1, 1.4.3, 1.4.11) | All prose, muted secondary labels, links, badges, borders, and focus rings meet AA ratios; trust/staleness/verification badges carry text labels alongside color | Automated axe-core scan + manual contrast check of token palette | Manual review (axe-core not wired yet) |
| Honest async & error states (WCAG 2.2 SC 4.1.3) | Stage-1 (`meta`) vs Stage-2 (`regions`) hydration, zero-hit vs truncated search, expired signed URL retry, 404, and BLAKE3 mismatch states render cleanly and announce via polite live region | Vitest Browser Mode state tests + manual assistive-technology spot check | Manual review (not wired yet) |
| Reduced motion (`prefers-reduced-motion: reduce`) | No transitions or animations execute when reduced motion is enabled; all disclosures and focus jumps remain usable | Rendered check with browser reduced-motion emulation enabled | Manual review (not wired yet) |

---

## Assumptions and open questions

**Assumptions**

- The SPA targets modern evergreen desktop and mobile browsers (Chromium, Firefox, Safari) supporting CSS custom properties, `:focus-visible`, CSS Grid/Flexbox, WebAssembly, Web Workers, and Service Workers.
- Screen-reader verification will use at least one platform pairing (such as VoiceOver on macOS Safari or NVDA on Firefox/Chrome) during release acceptance once `apps/web` is built.

**Decisions**

- *Visual identity treatment.* **Evolve `graph/explorer.template`'s warm editorial paper/spruce/sage identity rather than replacing it with a generic dark dashboard.** Preserves recognizable continuity with the existing research graph while fitting long-form academic Markdown reading better than high-glare or decorative UI styles.
- *Accessibility target.* **Adopt W3C WCAG 2.2 Level AA across all SPA journeys, plus explicit stronger project policies for reduced motion and touch-target height.** Provides a clear, testable public-web accessibility baseline without conflating stronger preferences with AA minima.
- *Global design guidelines without a separate package delta.* **Keep shared design discipline in `.specs/design-guidelines.md` and screen-specific layouts in the per-package SPA specification.** Because the repository has one human-facing web surface, duplicating a thin per-package design delta adds indirection without scoped differences.

**Open questions**

- *Dark mode support.* **Resolved for `portal`:** `apps/web` adopts a dark-first Deep Ink & Steel-Blue Slate palette with Nordwand Mono v1.6.0 and the `L2a` Sharp Dense ASCII hero banner — see [`.specs/portal/specs/07-design-guide.md`](portal/specs/07-design-guide.md) for the contrast-verified dark-mode tokens and route guidance (an optional warm-paper light toggle remains deferred).
- *Exact contrast-verified token values.* `graph/explorer.template`'s `#526355` muted text on `#faf9f4` and `#bbc7bd` hairline borders must be verified against WCAG 2.2 AA contrast ratios (`4.5:1` for text, `3:1` for UI boundaries) when authoring `apps/web/src/lib/styles/tokens.css` — which exact adjusted shade steps should be locked in?
- *Automated accessibility CI gate.* Should `@axe-core/playwright` (or `vitest-axe`) be wired into `apps/web`'s Vitest Browser Mode suite during initial SPA scaffolding to provide automated baseline coverage alongside manual keyboard and screen-reader checks?
- *Legacy `graph/explorer.html` retirement.* Once `apps/web` ships, will `graph/explorer.html` remain in-repo as an offline archival fallback or be deprecated?
