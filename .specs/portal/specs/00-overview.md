# Inkling Research Portal — Design Overview

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

The **Inkling Research Portal** (`crates/*`, `apps/web`, `config/`, `infra/`) is a two-tier web application for searching, reading, and navigating the `inkling-research-graph` OKF v0.2 research corpus. It stores the complete 23,813-document (`51.36 MiB` raw) Markdown archive in private S3 for on-demand signed retrieval, scopes its online browser-based `okf-search-wasm` index to the **Tier 3/4 critical-path research subset** (~818 documents / `2.44 MiB` raw Markdown -> `2.64 MiB` deflate-compressed shards), and serves a static **SvelteKit 3 SPA**, a **Rust AWS Lambda API**, and an **S3 change-driven Rust Indexer Lambda** behind a single **Amazon CloudFront distribution**.

This document is the entry point for the portal's design. It states the problem, goals, non-goals, system shape, detail-page index, and implementation status. Repo-wide architecture, coding rules, and visual/accessibility policy live in [architecture-principles.md](../../architecture-principles.md), [development-guidelines.md](../../development-guidelines.md), and [design-guidelines.md](../../design-guidelines.md).

---

## Problem

The existing web UI in [`graph/explorer.html`](../../../graph/explorer.html) is a single offline HTML file that downloads and decompresses a monolithic 50 MiB `explorer-data.gz` citation binary on load, performs substring title matching only, and links out to raw GitHub blob URLs instead of rendering the OKF research notes in place. Researchers cannot run full-text or faceted OKF queries (by concept type, tags, review scope, or trust/lifecycle metadata), inspect inline `[^label]` claim citations alongside the prose, or browse updated corpus notes without regenerating and redistributing the entire offline bundle.

Hosting a traditional full-text search server or database for a read-heavy corpus adds idle compute cost and search latency, while exposing raw S3 corpus buckets directly weakens access control and cache governance. Moving search into the browser via `okf-search-wasm`'s hash-bucketed `OSNM`/`OSNS` sharded index — rebuilt automatically in Rust Lambda whenever S3 corpus objects change — keeps search sub-10 ms and zero-compute per query while serving private S3 Markdown files safely through short-lived CloudFront signed URLs.

---

## Goals

1. **Sub-second browser search with `okf-search-wasm`.** Hydrate the ~`2.64 MiB` online `OSNM`/`OSNS` sharded index (`meta` then `regions`, omitting raw `source` shards) covering the Tier 3/4 critical-path research subset (~818 documents) inside a Web Worker with Service Worker Cache API reuse so exact lookup, ranked full-text search, faceted filtering, and authored relation traversal execute locally in browser memory.
2. **Secure on-demand Markdown retrieval via CloudFront signed URLs.** Store all 23,813 OKF corpus `.md` documents in a private S3 bucket and serve both indexed critical-path documents and linked archival documents through a restricted CloudFront `/corpus/*` behavior using short-lived RSA-SHA256 signed URLs minted by the Rust API Lambda, with client-side BLAKE3 digest verification against `DocumentRecord.source_hash` for indexed documents.
3. **Automatic S3-driven index maintenance.** Trigger a Rust Indexer Lambda via S3 EventBridge → SQS FIFO whenever corpus `.md` files or `index-state/scope.json` change in S3, filtering events through the critical-path scope manifest, incrementally mutating affected hash buckets (or executing a sub-second full rebuild when required), and publishing `index/manifest.osnm` atomically.
4. **Single-distribution two-tier cloud topology.** Serve the SvelteKit 3 SPA (`/*`), public sharded index (`/index/*`), signed corpus documents (`/corpus/*`), and Rust HTTP API (`/api/*`) from one Amazon CloudFront distribution provisioned with AWS CDK in TypeScript.
5. **Editorial reading and relation experience.** Evolve the calm warm-paper visual language of `graph/explorer.html` into an accessible (WCAG 2.2 Level AA target) Markdown reader, faceted search interface, and incoming/outgoing authored relation explorer.

## Non-goals

- Indexing the ~23,000 far-afield webcrawl and background archival documents (or the 2.40 MiB monolithic `index.md`) into the browser WASM search index; those files stay in S3 `corpus/` for direct signed-URL reading only.
- User authentication, accounts, personal annotations, or write/upload endpoints in the public Rust API (corpus updates happen via direct S3 writes from sync scripts or CI).
- Replacing or serving the 50 MiB OpenAlex `graph/explorer-data.gz` citation binary inside the new SPA; graph exploration uses OKF authored links and citations indexed by `okf-search`.
- Server-side rendering (SSR) of SvelteKit routes; `apps/web` is strictly a static client-side SPA (`ssr = false`).
- Vector embeddings, semantic/LLM chat, or server-side search query execution.
- Modifying or rewriting the existing Python crawl, OpenAlex checkpoint, or note-generation scripts (`crawl/`, `webcrawl/`, `workers/`, `graph/`, `swarm/`).

---

## System shape

```
  Browser (SvelteKit 3 SPA)
  ┌─────────────────────────────────────────────────────────────────────┐
  │ UI (Svelte 5 + #lib) ◄──► Web Worker (okf-search-wasm, meta+regions)│
  │         │                            ▲                              │
  │         │ Markdown + API             │ Service Worker Cache API     │
  └─────────┼────────────────────────────┼──────────────────────────────┘
            │ HTTPS (same origin)        │ (/index/*.osns cache-first)
            ▼                            ▼
  ┌─────────────────────────────────────────────────────────────────────┐
  │                 Single Amazon CloudFront Distribution               │
  │  /* (CF Function SPA rewrite) · /index/* · /corpus/* (Key Group)    │
  │  /api/* (X-Origin-Verify header -> API Gateway HTTP API v2)         │
  └───┬─────────────────┬────────────────────────┬──────────────────┬───┘
      │ OAC             │ OAC                    │ OAC + Signed URL │ HTTP API v2
      ▼                 ▼                        ▼                  ▼
  ┌────────────┐  ┌─────────────────────────────────────┐    ┌───────────────┐
  │ S3: Web    │  │ S3: Corpus & Index (private)        │    │ Rust API      │
  │ Assets     │  │  corpus/**/*.md (all 23,813 docs)   │◄───│ Lambda        │
  │ (SPA+WASM) │  │  index/{manifest.osnm, *.osns}      │    │ (HeadObject + │
  └────────────┘  │  index-state/{scope.json, manifest, │    │  CF Signer)   │
                  │               deps-*.osns}          │    └───────┬───────┘
                                     │ S3 ObjectCreated/Removed      │
                                     ▼ (EventBridge -> SQS FIFO)     ▼
                             ┌───────────────┐               ┌───────────────┐
                             │ Rust Indexer  │               │ AWS Secrets   │
                             │ Lambda        │               │ Manager       │
                             │ (okf-search)  │               │ (RSA Key +    │
                             └───────────────┘               │  Origin Token)│
                                                             └───────────────┘
```

- **CloudFront distribution** terminates TLS on one hostname and routes `/*` to the static SPA bucket (using a default-behavior CloudFront Function for SPA fallback), `/index/*` to the public sharded index prefix, `/corpus/*` (gated by a Trusted Key Group) to raw Markdown files, and `/api/*` to API Gateway HTTP API v2.
- **Rust API Lambda (`api-lambda`)** validates `X-Origin-Verify`, serves health and index status endpoints, verifies requested corpus paths against S3, and signs short-lived CloudFront URLs using the RSA-2048 private key from Secrets Manager.
- **Rust Indexer Lambda (`indexer-lambda`)** consumes serialized SQS FIFO batches of S3 corpus changes, updates the `okf-search` `MemoryIndex` incrementally (or executes a full rebuild), uploads only changed `.osns` shards, commits `index-state/manifest.osnm` and `index/manifest.osnm` with S3 `If-Match` preconditions, and schedules safe retired-shard cleanup.
- **SvelteKit 3 SPA (`apps/web`)** hydrates `okf-search-wasm` in a Web Worker without downloading raw `source` shards, executes search/lookup/relations locally, requests signed URLs from `/api/v1/documents/presign`, verifies fetched Markdown BLAKE3 hashes, and renders sanitized GFM with OKF frontmatter and footnotes.

---

## Detail pages

This specification set layers on top of the repo-wide globals in [`.specs/`](../../README.md): [architecture-principles.md](../../architecture-principles.md), [development-guidelines.md](../../development-guidelines.md), [design-guidelines.md](../../design-guidelines.md), and [canonical-types.schema.json](../../canonical-types.schema.json).

| Page | Topic |
|---|---|
| [01-domain-model.md](01-domain-model.md) | Path/key scheme, entities, relationships, sync/hydration lifecycles, query patterns |
| [02-cloud-topology-and-iac.md](02-cloud-topology-and-iac.md) | Single CloudFront distribution, S3 buckets, OAC, Key Group, SQS FIFO, AWS CDK stacks |
| [03-api-service.md](03-api-service.md) | Rust HTTP API routes, CloudFront RSA-SHA256 signing, origin verification, error mapping |
| [04-index-rebuilder.md](04-index-rebuilder.md) | S3 change-driven Rust `okf-search` incremental and full rebuild pipeline, shard GC |
| [05-web-spa.md](05-web-spa.md) | SvelteKit 3 SPA, Web Worker `okf-search-wasm` host, Service Worker cache, Markdown reader |
| [06-development.md](06-development.md) | Per-package concrete limits, security boundaries, local development, verification gates |
| [07-design-guide.md](07-design-guide.md) | Dark-mode visual design guide, Nordwand Mono typography, WCAG 2.2 AA tokens, approved `L2a` ASCII hero banner |
| [canonical-types.schema.json](canonical-types.schema.json) | Authoritative Draft 2020-12 JSON Schema for all portal API, indexer, and worker entities |

---

## Scope summary

The research corpus (`index.md`, `notes/`) and legacy offline viewer (`graph/explorer.html`) exist on this branch. The new two-tier portal is greenfield (`Status: Draft`); no Rust crates, SvelteKit 3 files, or CDK stacks exist on this branch yet.

| Area | Designed capability | Branch status |
|---|---|---|
| Research corpus | 23,813 OKF v0.2 `.md` files (`51.36 MiB` raw, incl. `README.md` + `index.md`); Tier 3/4 critical-path index scope targets ~818 core/relevant docs (`2.44 MiB` raw -> `2.64 MiB` compressed shards) | Source corpus present on branch; `config/index-scope.json` specified (unimplemented) |
| Legacy offline viewer | `graph/explorer.html` + `graph/explorer-data.gz` (50 MiB OpenAlex binary) | Present on branch (retained; superseded by SPA for OKF browsing) |
| Cloud topology & CDK (`infra/`) | Single CloudFront distribution, private S3 buckets, OAC, Key Group, API GW, SQS FIFO | Specified (unimplemented) |
| Rust API (`api-lambda`, `portal-core`, `portal-aws`) | `/api/v1/health`, `/api/v1/index/status`, single + batch CloudFront RSA-SHA256 signed URLs | Specified (unimplemented) |
| Rust Indexer (`indexer-lambda`) | S3 EventBridge → SQS FIFO incremental/full `okf-search` `OSNM`/`OSNS` builder + shard GC | Specified (unimplemented) |
| SvelteKit 3 SPA (`apps/web`) | Static SPA, Web Worker `okf-search-wasm`, SW shard cache, BLAKE3-verified Markdown reader, OKF relations | Specified (unimplemented) |

---

## Assumptions and open questions

**Assumptions**

- AWS credentials, a target AWS region, and a CloudFront signing RSA-2048 key pair (public key registered in CloudFront Key Group, private key stored in AWS Secrets Manager) will be provisioned per deployment environment.
- `okf-search` (`crates/okf-search`) and `okf-search-wasm` (`packages/okf-search-wasm`) remain API-compatible with the `0.1.0` contracts inspected in `/Users/stan/code/okf-search`.

**Decisions**

- *Omit `source` shards from the online browser index.* **Export `meta` and `regions` shards to `/index/*` with `include_source_text: false` and retrieve raw Markdown on demand through CloudFront signed URLs.** Keeps browser memory and CDN transfer small (`2.64 MiB` compressed for Tier 3/4) and funnels all raw document reads through CloudFront Trusted Key Group enforcement.
- *Tier 3/4 critical-path search scope over full 23,813-doc archive.* **Store all 23,813 `.md` files in S3 `corpus/` for signed-URL reading while scoping the online `okf-search-wasm` index via `index-state/scope.json` to the ~818-document Tier 3/4 critical path (curated `article`/`github`/`papers`/`quantization` + `README.md` + 12-facet `okf-search` relevant `notes/expanded/` and `notes/web/` documents, excluding monolithic `index.md`).** Reduces browser download from `56.09 MiB` to `2.64 MiB`, drops rebuild time from `69.67 s` to `0.19 s`, stays ~10x under `okf-search`'s `256 MiB` `SNAPSHOT_BYTES_MAX` ceiling with `deps` included (`26.69 MiB` raw), and keeps the search experience focused on the KV-cache research objective without upstream `okf-search` changes.
- *Public read-only API with direct S3 corpus writes.* **Expose unauthenticated read-only endpoints on `/api/v1/*` and accept corpus mutations solely via authenticated IAM writes to `s3://<corpus-bucket>/corpus/`.** Keeps the public portal frictionless for readers while ensuring only authorized CI/operator IAM principals can modify corpus files or trigger index rebuilds.
- *OKF authored relations over the 50 MiB OpenAlex binary.* **Drive incoming and outgoing relation views from `okf-search-wasm` `relations()` instead of loading `graph/explorer-data.gz`.** Cuts initial client payload dramatically and keeps relation edges strictly synchronized with live S3 Markdown changes.

**Open questions**

- *Custom domain and TLS certificate.* Will the single CloudFront distribution deploy behind a custom Route 53 domain with an ACM `us-east-1` certificate, or start with the default `*.cloudfront.net` domain?
- *Initial corpus sync trigger behavior.* When uploading `config/index-scope.json` and syncing corpus files into S3 `corpus/` for the first time, should `scripts/sync-corpus.sh` upload `corpus/` before uploading `index-state/scope.json` (which triggers one clean `0.19 s` full rebuild) and avoid enqueuing thousands of archival S3 events?
