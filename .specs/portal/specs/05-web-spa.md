# 05 — SvelteKit 3 Single Page Application

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

This page specifies the client-tier **SvelteKit 3 SPA** (`apps/web`) served from the Web Assets S3 bucket under the default `/*` CloudFront behavior ([02-cloud-topology-and-iac.md](02-cloud-topology-and-iac.md)). It runs full-text and faceted OKF search locally in the browser using `okf-search-wasm`, caches immutable `.osns` shards through a Service Worker, and renders source Markdown documents fetched from private S3 via CloudFront signed URLs minted by [03-api-service.md](03-api-service.md).

Repo-wide accessibility, motion, and UX-voice policy live in [design-guidelines.md](../../design-guidelines.md), while the portal's dark-mode palette, Nordwand Mono typography, contrast-verified CSS tokens, and approved `L2a` ASCII hero banner live in [07-design-guide.md](07-design-guide.md); this page owns routes, worker orchestration, caching, security sanitization, and component layout.

---

## Responsibilities

1. Build as a pure-ESM static SvelteKit 3 SPA (`ssr = false`, `@sveltejs/adapter-static` v3+ with `fallback: 'index.html'`, configured solely in `vite.config.ts`, using `#lib/*` imports).
2. Host `okf-search-wasm` off the main thread in a dedicated ES module Web Worker, hydrating `/index/manifest.osnm` + `meta-*.osns` + `regions-*.osns` (~`2.64 MiB` compressed across `2` buckets for the Tier 3/4 critical-path corpus; `source_mode: 'none'`, `load_deps: false`) with progressive Stage-1 and Stage-2 readiness.
3. Cache immutable `/index/*.osns` shards cache-first and `/index/manifest.osnm` network-first in a Service Worker Cache API bucket, pruning retired shards after generation updates without ever caching signed `/corpus/*` URLs or `/api/*` responses.
4. Retrieve raw Markdown on demand through `/api/v1/documents/presign`, verify BLAKE3 content digests against `DocumentRecord.source_hash`, parse OKF frontmatter and GFM footnotes, and sanitize all rendered HTML with DOMPurify.
5. Provide search, faceted filtering, document reading, and authored incoming/outgoing relation exploration over clean bookmarkable URLs.

This subsystem does **not** own: server-side rendering, storing AWS credentials or signing keys, executing `phrase`/`near`/`literal` raw-source scans (which require `source` shards omitted by design), or loading the legacy 50 MiB OpenAlex `graph/explorer-data.gz` archive.

---

## SvelteKit 3 SPA configuration

SvelteKit 3 eliminates `svelte.config.js` and consolidates framework and adapter configuration inside `apps/web/vite.config.ts` (requiring Node 22.17+, Vite 8, and Svelte 5.57.1+):

```ts
// apps/web/vite.config.ts (config shape)
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite-plus';

export default defineConfig({
  plugins: [
    sveltekit({
      adapter: adapter({
        pages: 'build',
        assets: 'build',
        fallback: 'index.html',
        precompress: false,
        strict: true,
      }),
    }),
  ],
});
```

- `apps/web/src/routes/+layout.ts` exports `export const ssr = false;` and `export const prerender = false;` so every route renders strictly client-side and matches the default-behavior CloudFront Function rewrite to `/index.html`.
- `apps/web/package.json` defines `"imports": { "#lib/*": "./src/lib/*" }` per SvelteKit 3's standard subpath import convention (legacy `$lib` is unused).
- `okf-search-wasm`'s `.wasm` binary resolves via `okf-search-wasm`'s browser entry (`new URL('../wasm/okf_search_wasm_bg.wasm', import.meta.url)`), bundled by Vite as an immutable hashed asset under `/_app/immutable/`.

---

## Routes and views

All state that defines a view (search query, facets, selected document path, relation filters) lives in the URL so reload, browser history, and shared links work deterministically.

| Route | View | Primary data sources | Purpose |
|---|---|---|---|
| `/` | Home & corpus entry | Worker `status()`, `lookup()` on seed docs | Research overview, seed entry points (`notes/article/inkling-ikv.md`, `notes/github/erisinky.md`), collection shortcuts (`papers`, `quantization`, `github`, `expanded`, `web`), primary search box |
| `/search` | Search & facet workspace | Worker `search()` (`auto` / `terms`), `lookup()` | Query input, concept-type/tag/trust/lifecycle/path-prefix filters, granularity toggle (`concept` vs `section`), ranked results with metadata summary, matched section headings, and honest `CountPrecision` / `Truncation` notices |
| `/doc/[...path]` | Document reader | Worker `lookup(path)` + `relations(seed_id)` + `/api/v1/documents/presign` + signed `/corpus/*` | OKF frontmatter provenance card, BLAKE3 digest verification status, sanitized GFM Markdown prose, interactive `[^label]` footnotes with source declarations, heading TOC, and contextual incoming/outgoing relations rail |
| `/relations/[...path]` | 3-pane relation explorer | Worker `lookup(path)` + `relations(seed_id, both, depth=1)` | Direct evolution of `graph/explorer.html`: Incoming references \| Selected document card \| Outgoing references, filterable by edge kind (`links_to`, `cites`, `field_ref`) and resolved vs external/unresolved target state |
| `/status` | Index & diagnostics | Worker `status()`, `diagnostics()`, `GET /api/v1/index/status` | Active generation ID, manifest ETag, `okf-search` version vector, hydrated shard progress, corpus diagnostics browser, and manual "Check for index updates" action |

### Search intent constraints with `source_mode: 'none'`

Because the online index intentionally omits `source` shards to avoid shipping 51.5 MiB of raw prose upfront, the search UI executes `auto`, `terms` (`ranking: auto | fusion | metadata | body`, `normalization: combined | bm25f`), and exact/prefix `lookup` over resident `meta` and `regions` shards. Intents that require raw-source byte verification across the entire corpus (`phrase`, `near`, `literal`) are not offered in the search toolbar, preventing guaranteed `source_unavailable` failures. Exact document excerpts and in-document text navigation happen inside `/doc/[...path]` once the document's signed Markdown loads.

---

## Web Worker and Service Worker architecture

```
  Svelte 5 UI Components & Rune Stores (Main Thread)
         │  WorkerRpcRequest (valibot-validated)
         ▼
  Dedicated ES Module Worker (`#lib/search/okf.worker.ts`)
    · initOkfSearch() -> okf_search_wasm_bg.wasm
    · loadShardedIndex('/index/manifest.osnm', {
        concurrency: 6, source_mode: 'none', load_deps: false,
        on_stage_ready: (stage) => postMessage({ kind: 'stage_update', ... })
      })
    · Handles: lookup | search | relations | status | diagnostics | reload_index | dispose
         │  fetch('/index/manifest.osnm') & fetch('/index/*.osns')
         ▼
  Service Worker (`src/service-worker.ts`)
    · `/index/manifest.osnm`  ──► Network-first (fallback to Cache API `okf-shards-v1`)
    · `/index/*.osns`         ──► Cache-first in `okf-shards-v1` (immutable BLAKE3 key)
    · On new manifest active  ──► Sweep cached `*.osns` not present in active manifest
    · `/api/*` & `/corpus/*`  ──► Pass-through strictly (NEVER cached in SW Cache API)
```

### Progressive hydration and hot reload

1. On app bootstrap, the singleton `SearchClient` (`#lib/search/client.svelte.ts`) starts the Web Worker and posts `{ op: 'init_index', payload: { manifest_url: '/index/manifest.osnm', concurrency: 6 } }`.
2. When Stage 1 (`meta`) finishes, the worker broadcasts `stage_update { stage: 'meta_ready' }`. Navigation, exact/prefix `lookup`, `relations`, metadata search, and `/doc/[...path]` reading become interactive immediately.
3. When Stage 2 (`regions`) finishes, the worker broadcasts `stage_update { stage: 'regions_ready' }`. Full ranked body search activates automatically and re-runs any active `/search` query if it ran during Stage 1.
4. Background freshness checks (`GET /api/v1/index/status` on focus or manual refresh on `/status`) compare `manifest_etag` against the loaded manifest. When a newer generation is available, the UI displays a non-disruptive banner ("New research index available — Reload index") that invokes `reload_index`, disposes the prior `OkfIndex` cleanly, and downloads only the changed `.osns` buckets thanks to the Service Worker cache.

---

## Signed Markdown retrieval, BLAKE3 verification, and sanitization

```
  /doc/<path> mounts
      │
      ├─ 1. Validate path against CorpusPath valibot schema (reject traversal client-side too)
      ├─ 2. Worker lookup({ by: 'path', value: path }) -> optional DocumentRecord + source_hash + metadata
      ├─ 3. GET /api/v1/documents/presign?path=<encoded>[&v=<source_hash[7..23]>]
      │     · Validate PresignResponse via valibot
      │     · 404 -> render honest "Document not found in corpus" state
      ├─ 4. fetch(presign.url, { signal }) -> raw UTF-8 Markdown bytes
      │     · 403 (expired signature / clock skew) -> retry presign ONCE, else show retry error
      ├─ 5. Verify integrity (when indexed in Tier 3/4):
      │     · Match (`blake3:<hex>` === `DocumentRecord.source_hash`) -> status = "verified"
      │     · Mismatch -> WITHHOLD prose; display hash-mismatch alert + "Reload index" button
      │     · Lookup miss (archival S3 document outside Tier 3/4 scope) -> render prose with
      │       explicit "Archival document (outside search index; digest unverified against index)" badge
      └─ 6. Parse YAML frontmatter + render GFM/footnotes -> DOMPurify.sanitize() -> mount prose
```

Security and rendering invariants:

- **Strict HTML sanitization:** DOMPurify strips `<script>`, `<iframe>`, `<object>`, inline `on*` event handlers, and non-allowlisted URI schemes (`javascript:`, `data:` except safe inline image rules if any); external links (`http://`, `https://`) open with `rel="noopener noreferrer"`.
- **Internal OKF link rewriting:** Relative `.md` Markdown links inside rendered documents (for example, `` `[full extracted-text review](../expanded/W4415273654.md)` ``) resolve relative to the current `CorpusPath` using pure POSIX path normalization and rewrite to SPA routes `/doc/<resolved-path>` (preserving `#fragment` anchors) so readers stay inside the portal.
- **No signed-URL leakage:** Signed URLs remain strictly in transient memory for the single `fetch()`; they are never written into `location.href`, `localStorage`, `sessionStorage`, or Service Worker caches.

---

## Implementation layout

```
apps/web/
├── package.json                 SvelteKit 3, Svelte 5.57+, adapter-static v3+, okf-search-wasm, valibot, @noble/hashes, DOMPurify, vite-plus, knip
├── vite.config.ts               Sole SvelteKit 3 + adapter-static + Vite+ (Oxlint, Oxfmt, Vitest Browser Mode) config
├── tsconfig.json                Strict TS config with `#lib/*` path mapping
├── knip.json                    Strict unused-code config
├── static/
│   └── fonts/                   Self-hosted Nordwand Mono v1.6.0 WOFF2 (Book, Regular, Medium, Bold)
├── src/
│   ├── app.html                 Minimal dark-mode HTML shell + Nordwand Mono font preloads
│   ├── service-worker.ts        Cache API shard caching + orphaned shard sweep
│   ├── routes/
│   │   ├── +layout.ts           `export const ssr = false; export const prerender = false;`
│   │   ├── +layout.svelte       Shell: skip link, sticky header, live status region, search bar
│   │   ├── +page.svelte         Home & corpus overview (L2a hero banner + primary search dock)
│   │   ├── search/+page.svelte  Full-text & faceted OKF search workspace
│   │   ├── doc/[...path]/+page.svelte        Document reader + provenance + footnotes + relations rail
│   │   ├── relations/[...path]/+page.svelte  3-pane incoming/selected/outgoing relation explorer
│   │   └── status/+page.svelte  Index generation, shards, version vector, diagnostics
│   └── lib/                     Imported via `#lib/*`
│       ├── assert.ts            Tiger-style `invariant()` and `assertNever()`
│       ├── schemas.ts           valibot schemas mirroring `canonical-types.schema.json`
│       ├── limits.ts            Client-side named constants with units
│       ├── banner/
│       │   ├── banner-l2a-data.json  Canonical 112×63 Nordwand Mono L2a ASCII art (10.5 KiB gz)
│       │   └── l2a.ts                Typed L2a banner asset accessor
│       ├── styles/
│       │   └── tokens.css       Dark-mode Deep Ink & Steel-Blue tokens (`07-design-guide.md`)
│       ├── api/
│       │   └── client.ts        Typed `/api/v1/*` client returning `Result<T, AppError>`
│       ├── search/
│       │   ├── okf.worker.ts    Dedicated ES module Web Worker hosting `okf-search-wasm`
│       │   └── client.svelte.ts Svelte 5 rune store wrapping Worker RPC + hydration state
│       ├── markdown/
│       │   ├── frontmatter.ts   Frontmatter splitter & OKF metadata extractor
│       │   ├── integrity.ts     Pure-JS BLAKE3 digest verification (`@noble/hashes/blake3`)
│       │   ├── render.ts        GFM + footnote renderer, relative `.md` link rewriter, DOMPurify
│       │   └── loader.ts        Presign -> signed fetch -> 403 once-retry -> BLAKE3 verify pipeline
│       └── components/          Header, InklingBanner, SearchBar, FacetPanel, ResultCard, ProvenanceCard, RelationRail
└── tests/
    ├── unit/                    Schemas, POSIX link resolver, BLAKE3 verifier, frontmatter parser
    └── browser/                 Vitest Browser Mode (Playwright): worker hydration, reader XSS/integrity, keyboard nav
```

---

## Assumptions and open questions

**Assumptions**

- Target browsers support WebAssembly, ES module Web Workers (`new Worker(url, { type: 'module' })`), Service Workers, Cache API, and `AbortController`.
- When Service Workers are unavailable (for example, certain private-browsing modes or non-HTTPS localhost setups), shard fetches fall back cleanly to ordinary browser HTTP caching without breaking search.

**Decisions**

- *Dedicated Web Worker with `source_mode: 'none'` over the Tier 3/4 critical-path index.* **Load `meta` and `regions` shards (~`2.64 MiB` compressed) into `okf-search-wasm` inside a Web Worker and fetch raw Markdown individually via signed URLs (including unindexed archival S3 notes).** Keeps UI frames responsive at 60 fps, hydrates in sub-second time inside 32-bit `wasm32` memory on both desktop and mobile browsers, and honors CloudFront Trusted Key Group access control for source Markdown.
- *Client-side BLAKE3 digest verification using `@noble/hashes/blake3`.* **Verify every signed Markdown download against `DocumentRecord.source_hash` before rendering.** Web Crypto `SubtleCrypto` lacks BLAKE3; using audited pure-JS `@noble/hashes/blake3` matches `okf-search`'s exact `blake3:<64-hex>` format without requiring an extra round trip into the Web Worker.
- *Never cache signed `/corpus/*` URLs in the Service Worker.* **Scope Service Worker Cache API strictly to `/index/manifest.osnm` and `/index/*.osns`.** Avoids storing credentialed query parameters in Cache Storage and relies instead on CloudFront's edge cache (keyed by `?v=<version_hint>`) and transient browser memory cache for the active session.
- *SvelteKit 3 pure-SPA setup in `vite.config.ts` with `#lib/*` imports.* **Adopt SvelteKit 3's unified `vite.config.ts` and `#lib/*` subpath convention from day one.** Eliminates legacy `svelte.config.js` and `$lib` migration churn.

**Open questions**

- *In-page search hit highlighting on `/doc/[...path]`.* When a user clicks a search result from `/search?q=...` into `/doc/<path>`, should the reader accept an optional `?highlight=<terms>` or `#section-slug` parameter to jump directly to the matched heading and mark matching terms safely after DOMPurify sanitization?
- *In-memory session cache for recently viewed Markdown documents.* Should `loader.ts` retain an in-memory bounded LRU cache (for example, `READER_DOC_CACHE_ENTRIES_MAX = 16`) of verified parsed Markdown documents within the active tab to make Back/Forward navigation between linked papers instantaneous without re-presigning?
