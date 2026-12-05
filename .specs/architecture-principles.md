# Architecture Principles

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** Repo-wide

This page defines how the `inkling-research-graph` two-tier research portal codebase is organised alongside the existing OKF v0.2 research corpus. It is the canonical reference for domain boundaries, hexagonal ports and adapters, monorepo layout, dependency direction, cross-cutting conventions, and the sanctioned technology stack across Rust and TypeScript.

The application code described here is greenfield policy (`Status: Draft`). Only the OKF v0.2 corpus (`index.md`, `notes/`), legacy citation-graph generator (`graph/`), and crawl/worker data scripts (`crawl/`, `webcrawl/`, `workers/`, `swarm/`) exist on this branch; no Rust workspace, SvelteKit 3 application, or AWS CDK stack is checked in yet.

---

## Two-tier hexagonal architecture

The research portal is a **two-tier cloud application behind a single Amazon CloudFront distribution**:

1. **Client tier (`apps/web`)** — a static SvelteKit 3 Single Page Application (SPA) executing full-text and faceted OKF search locally in the browser through `okf-search-wasm` over an online sharded index (`manifest.osnm` + `*.osns` shards), and rendering source Markdown documents retrieved from private S3 objects via short-lived CloudFront signed URLs.
2. **Backend tier (`crates/*`, `infra/`)** — a Rust HTTP API running on AWS Lambda (minting CloudFront signed URLs and exposing index status and health), an S3 change-driven Rust Indexer Lambda rebuilding the `okf-search` sharded index whenever corpus files in S3 change, and AWS CDK infrastructure provisioning the shared distribution, private S3 buckets, and event pipeline.

All Rust backend code follows **hexagonal architecture** (ports and adapters). Dependency edges point strictly inward toward `portal-core` and `portal-types`. Neither `portal-types` nor `portal-core` names AWS SDK types, HTTP frameworks, Lambda runtimes, or ambient clocks.

### What goes where

| Concern | Layer | Rules |
|---|---|---|
| Canonical value types, path/key newtypes, wire DTOs, error codes, limit constants | Leaf (`portal-types`) | Zero workspace or AWS dependencies; `serde`-serializable; explicit fixed-width integers |
| Path validation, CloudFront custom-policy URL signing, index reconciliation orchestration, shard diffing, GC selection, port traits | Core (`portal-core`) | Depends only on `portal-types`, `okf-search` (`default-features = false`), and pure-Rust crypto/serialization crates; zero direct AWS SDK, HTTP, or wall-clock calls |
| S3 corpus/index/state object I/O, Secrets Manager key retrieval, CloudFront invalidation, system clock | Driven adapter (`portal-aws`) | Implements `portal-core` port traits using official AWS SDK for Rust crates; translates all AWS errors into typed `CoreError` variants |
| Public read-only HTTP API Lambda (`GET /api/v1/*`, `POST /api/v1/*`) | Driving adapter (`api-lambda`) | Thin `lambda_http` handler; validates origin-verify header and inputs, invokes `portal-core`, serializes canonical JSON or `ErrorEnvelope` |
| S3/SQS-triggered index rebuilder Lambda and manual full-rebuild entry point | Driving adapter (`indexer-lambda`) | Thin `lambda_runtime` handler; filters S3 corpus events through `index-state/scope.json` (Tier 3/4 critical-path scope), decodes SQS FIFO batches or manual rebuild payloads, invokes `portal-core` sync/rebuild pipeline |
| SvelteKit 3 SPA, Web Worker `okf-search-wasm` host, Service Worker shard cache, Markdown reader, relation explorer | Client tier (`apps/web`) | Static SPA (`ssr = false`, `adapter-static` fallback); validates all API responses and worker messages with `valibot`; never embeds AWS credentials or signing keys |
| AWS CloudFront, S3 buckets, OAC, Key Group, API Gateway HTTP API, Lambdas, EventBridge, SQS FIFO, Secrets Manager | Infrastructure (`infra`) | AWS CDK (TypeScript) defining deterministic, least-privilege IAM policies and single-distribution routing |
| Research corpus (`index.md`, `notes/`), legacy offline viewer (`graph/`), crawl/worker scripts (`crawl/`, `webcrawl/`, `workers/`, `swarm/`) | Existing corpus & legacy tooling | Retained in-repo as the authoritative source corpus synced to S3 `corpus/`; excluded from the Rust/TypeScript application build graph |

Core logic never performs ambient I/O. Fetching S3 objects, reading signing keys from Secrets Manager, checking system time, and sending CloudFront invalidations happen exclusively inside driven adapters injected through `portal-core` traits.

---

## Repository layout

The new two-tier application coexists at the root of `inkling-research-graph` without moving or modifying the existing corpus directories.

```
inkling-research-graph/
├── .specs/                        Canonical specifications and JSON Schemas
│   ├── README.md
│   ├── architecture-principles.md
│   ├── development-guidelines.md
│   ├── design-guidelines.md
│   ├── canonical-types.schema.json
│   └── portal/                    Per-package specs for the two-tier web portal
├── Cargo.toml                     Rust workspace root (edition 2024, workspace lints)
├── rust-toolchain.toml            Pinned stable Rust toolchain
├── clippy.toml                    Shared pedantic and Tiger-style Clippy rules
├── rustfmt.toml                   Formatting config (edition 2024, 100 columns)
├── package.json                   Root TypeScript workspace scripts (apps/web, infra)
├── crates/
│   ├── portal-types/              Leaf DTOs, validated path types, error codes, limits
│   ├── portal-core/               Pure domain logic, ports, CloudFront signer, indexer engine
│   ├── portal-aws/                AWS SDK driven adapters (S3, Secrets Manager, CloudFront, Clock)
│   ├── api-lambda/                Rust AWS Lambda HTTP API binary (arm64, provided.al2023)
│   └── indexer-lambda/            Rust AWS Lambda S3-driven okf-search index rebuilder binary
├── apps/
│   └── web/                       SvelteKit 3 SPA + Web Worker + Service Worker + okf-search-wasm
├── config/
│   └── index-scope.json           Canonical Tier 3/4 critical-path index scope (synced to S3 index-state/scope.json)
├── infra/                         AWS CDK (TypeScript) cloud infrastructure stacks
├── scripts/                       Corpus S3 sync, local dev orchestration, and pre-push gates
├── index.md                       Existing OKF v0.2 root document index (synced to S3 corpus/)
├── notes/                         Existing OKF v0.2 corpus (23,811 .md files, synced to S3 corpus/)
├── graph/                         Existing offline explorer and citation build scripts
├── crawl/                         Existing OpenAlex crawl checkpoints
├── webcrawl/                      Existing web crawl queues and extractors
└── workers/                       Existing summary and bibliography workers
```

### Package roles

- **`crates/portal-types`** — Leaf value crate with zero internal workspace dependencies. Defines `CorpusPath`, `S3ObjectKey`, `PresignRequest`, `PresignResponse`, `BatchPresignRequest`, `BatchPresignResponse`, `IndexStatusResponse`, `HealthResponse`, `RebuildTrigger`, `RebuildReport`, `ErrorCode`, `ErrorEnvelope`, and declared limit constants.
- **`crates/portal-core`** — Pure domain engine. Defines driven port traits (`CorpusStore`, `IndexStorage`, `SigningKeyProvider`, `CacheInvalidator`, `Clock`), implements strict OKF corpus-path normalization, CloudFront custom-policy RSA-SHA256 URL signing, `okf-search` (`MemoryIndex`) incremental and full sharded index building, content-addressed shard diffing, and delayed retired-shard garbage collection.
- **`crates/portal-aws`** — Driven AWS adapter crate. Implements `CorpusStore` and `IndexStorage` over `aws-sdk-s3` (including S3 conditional `If-Match` / `If-None-Match` manifest commits), `SigningKeyProvider` over `aws-sdk-secretsmanager` with bounded in-memory caching, `CacheInvalidator` over `aws-sdk-cloudfront`, and `SystemClock`.
- **`crates/api-lambda`** — Driving HTTP adapter compiled via `cargo-lambda` for `aarch64-unknown-linux-gnu` (`provided.al2023`). Verifies the CloudFront `X-Origin-Verify` header, routes `/api/v1/*` requests through `portal-core`, and returns compact JSON responses or `ErrorEnvelope` errors.
- **`crates/indexer-lambda`** — Driving event adapter compiled via `cargo-lambda` for `aarch64-unknown-linux-gnu` (`provided.al2023`). Processes SQS FIFO batches of S3 `ObjectCreated` / `ObjectRemoved` events (plus direct manual full-rebuild payloads) through `portal-core`'s incremental and full `okf-search` rebuild pipeline.
- **`apps/web`** — SvelteKit 3 pure-ESM SPA configured exclusively in `vite.config.ts` with `@sveltejs/adapter-static` v3+ (`fallback: 'index.html'`, `ssr = false`). Hosts `okf-search-wasm` in a dedicated Web Worker, caches immutable `.osns` shards in a Service Worker Cache API bucket, and renders corpus Markdown fetched via API-minted CloudFront signed URLs.
- **`infra`** — AWS CDK TypeScript project provisioning the private web-assets and corpus-data S3 buckets, single CloudFront distribution with Origin Access Control (OAC) and Trusted Key Group, CloudFront Function for SPA navigation rewrites, API Gateway HTTP API v2, Rust Lambda functions, EventBridge S3 rules, SQS FIFO queue with DLQ, and Secrets Manager signing key references.

---

## Dependency graph

All Rust workspace dependencies point strictly inward. TypeScript packages communicate with Rust services solely across HTTP JSON and `okf-search` binary `OSNM`/`OSNS` contracts.

```
  Browser (SvelteKit 3 SPA + okf-search-wasm)             AWS CDK (infra/)
  [apps/web]                                              [infra]
       │ HTTPS (/api/*, /index/*, /corpus/*)                   │ provisions
       ▼                                                       ▼
  ┌─────────────────────────────────────────────────────────────────────┐
  │            Single Amazon CloudFront Distribution                    │
  └──────────────────────────┬───────────────────────────┬──────────────┘
                             │ /api/*                    │ S3 EventBridge -> SQS FIFO
                             ▼                           ▼
                 ┌────────────────────┐      ┌───────────────────────┐
                 │     api-lambda     │      │    indexer-lambda     │
                 │ (driving adapter)  │      │   (driving adapter)   │
                 └─────────┬──────────┘      └───────────┬───────────┘
                           │                             │
                           ├──────────────┬──────────────┤
                           ▼              ▼              │
                 ┌────────────────┐  ┌───────────────┐   │
                 │   portal-aws   │  │  portal-core  │◄──┘
                 │ (AWS adapters) │─►│ (ports, sign, │
                 └────────┬───────┘  │  okf-search)  │
                          │          └───────┬───────┘
                          │                  ▼
                          │          ┌───────────────┐
                          └─────────►│ portal-types  │
                                     └───────────────┘
```

Rules:

- `portal-types` has zero internal workspace dependencies and zero AWS or HTTP dependencies.
- `portal-core` depends only on `portal-types`, `okf-search` (`default-features = false`), and pure-Rust crates (`serde`, `serde_json`, `blake3`, `rsa`, `sha2`, `base64`, `thiserror`, `tracing`). It never imports `aws-sdk-*`, `lambda_http`, `lambda_runtime`, or `std::time::SystemTime`.
- `portal-aws` is the only crate permitted to depend on `aws-sdk-*` and `aws-config`.
- `api-lambda` and `indexer-lambda` are composition roots: each wires `portal-aws` adapters into `portal-core` services and contains zero domain or signing logic.
- `apps/web` never imports from `infra/` or directly embeds AWS endpoints; it talks exclusively to same-origin relative paths (`/api/v1/*`, `/index/*`) and server-minted CloudFront signed URLs under `/corpus/*`.

---

## Language configuration

### Rust workspace settings

- **Edition and MSRV:** Rust edition 2024, resolver 3, pinned stable toolchain in `rust-toolchain.toml` (`rust-version = "1.88"` matching `okf-search`), with `rustfmt` and `clippy` components.
- **Safety lint:** `unsafe_code = "forbid"` at the workspace level across all first-party crates.
- **Documentation and visibility:** `missing_docs = "warn"`, `unreachable_pub = "warn"`, `rust_2018_idioms = "warn"`.
- **Tiger-style Clippy lints:** `all` and `pedantic` denied; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`, `exit`, `arithmetic_side_effects`, `integer_division`, `print_stdout`, and `print_stderr` denied in production paths. `clippy.toml` permits `panic`/`unwrap`/`expect` in `#[cfg(test)]` modules only and sets `too-many-arguments-threshold = 6`.
- **Formatting:** `rustfmt.toml` fixes `edition = "2024"` and `max_width = 100`.
- **Lambda target:** Cross-compiled via `cargo-lambda` for `aarch64-unknown-linux-gnu` (`provided.al2023`, Graviton2/arm64) with LTO and symbol stripping in release builds.

### TypeScript workspace settings

- **Module format:** Pure ESM (`"type": "module"`) for `apps/web`; SvelteKit 3 uses Vite 8, Svelte 5.57.1+, Node 22.17+, `#lib` package subpath imports, and unified `vite.config.ts` configuration (no `svelte.config.js`).
- **Compiler strictness:** `strict: true`, `noUncheckedIndexedAccess: true`, `exactOptionalPropertyTypes: true`, `noImplicitOverride: true`, `isolatedModules: true`, `verbatimModuleSyntax: true`.
- **Toolchain:** Vite+ (`vp`: Oxlint, Oxfmt, Vitest + Vitest Browser Mode) paired with `svelte-check` for Svelte template/rune typechecking and `knip --strict` for unused files, exports, and dependencies.
- **Boundary validation:** Every API JSON response, worker RPC message, and URL search parameter is parsed through `valibot` schemas matching `canonical-types.schema.json`.

---

## Cross-cutting conventions

### Errors

- Every Rust crate exposes one `Error` enum derived with `thiserror`, translating inner errors via `From`. `portal-core` never exposes AWS SDK or HTTP error types.
- Every HTTP error response from `api-lambda` serializes the canonical `ErrorEnvelope` (`code`, `message`, optional `request_id`, optional `details`) defined in [`canonical-types.schema.json`](canonical-types.schema.json) with `Content-Type: application/json`.
- Missing corpus files return `404` (`not_found`), path-traversal or malformed inputs return `400` (`invalid_path` / `invalid_request`), and missing or invalid `X-Origin-Verify` headers return `403` (`forbidden`).

### Sync vs async execution

- Pure domain transforms inside `portal-core` (path validation, CloudFront policy construction and RSA-SHA256 signing, `okf-search` `MemoryIndex` parsing/mutation/sharded export, shard diffing) are synchronous and deterministic.
- S3, Secrets Manager, CloudFront invalidation, and Lambda event handling are asynchronous (`tokio` single-threaded or current-thread runtime inside Lambda to minimize cold-start memory and latency).
- In `apps/web`, `okf-search-wasm` runs off the UI thread inside a dedicated ES module Web Worker communicating via typed request-ID `postMessage` RPC so shard decompression and ranking never block rendering frames.

### IDs, paths, and content integrity

- Corpus documents are addressed canonically by `(bundle_key, relative_path)` where `bundle_key` defaults to `"inkling"` and `relative_path` matches the repository-relative POSIX path under S3 `corpus/` (for example, `notes/article/inkling-ikv.md`).
- Content digests use algorithm-qualified BLAKE3 (`blake3:<64-lowercase-hex>`) identical to `okf-search`'s `ContentHash`, enabling end-to-end integrity checks between the browser's `okf-search-wasm` index (`DocumentRecord.source_hash`) and Markdown bytes fetched over a CloudFront signed URL.
- Wire JSON fields use canonical `snake_case` everywhere across Rust APIs, `okf-search-wasm`, and TypeScript `valibot` schemas with zero casing translation.

### Time and determinism

- `portal-core` receives timestamps exclusively through the `Clock` port (`now_utc() -> Timestamp`). Signed URL expirations, index staleness evaluation, and retired-shard grace periods remain deterministic under test fakes.
- Shard manifests, batch presign responses, and rebuild reports use deterministic sorting by `(bundle_key, relative_path)`.

### Security and origin isolation

- All S3 buckets enforce `BlockPublicAccess.BLOCK_ALL` and TLS-only bucket policies. CloudFront reads S3 strictly via Origin Access Control (OAC).
- CloudFront `/corpus/*` enforces Trusted Key Groups (`RestrictViewerAccess`), rejecting unsigned viewer requests at the edge before S3 is contacted.
- CloudFront `/api/*` injects a secret `X-Origin-Verify` header verified in constant time by `api-lambda`, preventing direct internet bypass of CloudFront to API Gateway.
- Signing private keys never leave Secrets Manager and `api-lambda` memory; logs never emit private key material, `X-Origin-Verify` values, or full signed URL signatures.

### Logging and observability

- Rust Lambdas emit structured JSON logs via `tracing` and `tracing-subscriber` (`json` formatter) to CloudWatch Logs with correlation `request_id` and `generation_id`.
- CloudFront, API Gateway, SQS FIFO, and Lambda emit metrics for 4xx/5xx rates, presign latency, indexer batch size, incremental vs full rebuild counts, and SQS DLQ depth.

---

## Sanctioned stack

The baseline stack below is adopted as greenfield policy prior to code bootstrap; concrete versions are pinned in `Cargo.toml` and `package.json` when initializing the workspace.

| Area | Choice | Scope | Rationale |
|---|---|---|---|
| Backend language | Rust (edition 2024, MSRV 1.88) | `crates/*` | Memory safety, tiny Lambda cold starts, direct library sharing with `okf-search` |
| OKF search engine (backend) | `okf-search` (`default-features = false`) | `portal-core`, `indexer-lambda` | Shared pure-Rust OKF v0.2 parser, `MemoryIndex`, and `OSNM`/`OSNS` sharded exporter |
| AWS Lambda runtime & HTTP | `lambda_runtime`, `lambda_http`, `tokio` | `api-lambda`, `indexer-lambda` | First-party Rust Lambda runtimes with native API Gateway HTTP API v2 and SQS event parsing |
| AWS SDK | `aws-sdk-s3`, `aws-sdk-secretsmanager`, `aws-sdk-cloudfront`, `aws-config` | `portal-aws` | Official strongly typed async Rust AWS SDK |
| CloudFront URL signing | `rsa`, `sha2`, `base64` (pure Rust, RSA-2048 + SHA-256) | `portal-core` | Pure-Rust signing with `#![forbid(unsafe_code)]`, zero OpenSSL cross-compile friction |
| Serialization & errors | `serde`, `serde_json`, `thiserror`, `tracing` | `crates/*` | Canonical `snake_case` JSON envelopes, errors-as-data, structured JSON logs |
| Rust testing | `cargo-nextest`, `proptest` | Dev (`crates/*`) | Process-isolated parallel tests and property tests for path validation and signing |
| Frontend framework | SvelteKit 3 + Svelte 5.57.1+ + `@sveltejs/adapter-static` v3+ | `apps/web` | Pure-ESM static SPA configured in `vite.config.ts`, fine-grained reactivity, small runtime |
| Browser OKF search | `okf-search-wasm` (pure ESM + Web Worker) | `apps/web` | Client-side OKF v0.2 search and relations over parallel-loaded `OSNM`/`OSNS` shards |
| Markdown rendering | Pure-ESM GFM + footnote renderer + DOM sanitizer (e.g., `marked` / `markdown-it` + `DOMPurify`) | `apps/web` | Safe client-side rendering of S3 OKF Markdown with GFM tables and `[^label]` footnotes |
| TS toolchain & validation | Node 22.17+ LTS, Vite+ (`vp`), `svelte-check`, `valibot`, `knip` | `apps/web`, `infra` | Unified lint/format/test (including Vitest Browser Mode), minimal validation bundle, zero dead code |
| Infrastructure as Code | AWS CDK v2 (TypeScript) | `infra` | Typed L2/L3 constructs for CloudFront OAC, Key Groups, S3, API Gateway HTTP API, SQS FIFO, and Rust Lambdas |

---

## Per-package specs

Per-package specifications live under `.specs/<package>/specs/` as numbered markdown pages accompanied by a package `canonical-types.schema.json` that `$ref`s [`canonical-types.schema.json`](canonical-types.schema.json) for shared types. Per-package pages that refine a global concern open with a **Read first** pointer to the relevant global page and document only package-specific deltas.

---

## Assumptions and open questions

**Assumptions**

- The sibling `okf-search` repository (`/Users/stan/code/okf-search`, remote `https://github.com/antstanley/okf-search`) supplies both the Rust `okf-search` crate and the `okf-search-wasm` pure-ESM package directly from the latest version in the repo rather than from crates.io or npm.
- The existing OKF v0.2 corpus (`index.md` and `notes/**/*.md`, currently 23,818 files / 51.53 MiB raw) remains the canonical source synced into the S3 `corpus/` prefix.
- Existing Python scripts under `graph/`, `crawl/`, `webcrawl/`, `workers/`, and `swarm/` continue operating independently for corpus generation and are outside the new application's runtime and build graph.

**Decisions**

- *Single CloudFront distribution over separate API and static domains.* **Serve the SPA (`/*`), public sharded index (`/index/*`), signed corpus documents (`/corpus/*`), and Rust API (`/api/*`) from one CloudFront distribution.** Same-origin routing eliminates CORS preflight overhead, keeps signed URLs on the primary hostname, and centralizes TLS, HTTP/3, and caching policy.
- *API Gateway HTTP API v2 behind CloudFront over Lambda Function URL with OAC.* **Route `/api/*` through API Gateway HTTP API v2 guarded by a CloudFront-injected `X-Origin-Verify` header.** Lambda Function URL OAC requires `x-amz-content-sha256` signing on `POST` bodies (which browsers do not supply without Lambda@Edge), whereas HTTP API v2 supports both `GET` and batch `POST /api/v1/documents/presign` cleanly.
- *Separate private S3 buckets for web assets and corpus/index data.* **Provision one S3 bucket for SvelteKit SPA assets and a second S3 bucket for `corpus/`, `index/`, and `index-state/` prefixes.** Separation guarantees SPA asset deployments with pruning never touch corpus documents or index shards and isolates S3 EventBridge triggers cleanly to the corpus bucket.
- *Pure-Rust `portal-core` with `okf-search` (`default-features = false`).* **Keep all signing, path validation, and indexing logic inside a hexagonal core crate free of AWS SDK dependencies.** Unit and property tests run in milliseconds without AWS credentials or local emulators, and `default-features = false` avoids native `zstd`/`flock` dependencies in Lambda.
- *AWS CDK in TypeScript for infrastructure.* **Provision all AWS resources in `infra/` using AWS CDK v2.** Typed constructs unify CloudFront OAC, Key Groups, CloudFront Functions, SQS FIFO, and `provided.al2023` arm64 Lambdas in one synthesis and diff workflow.
- *Consuming `okf-search` and `okf-search-wasm` directly from the repository.* **Consume the latest revision of `okf-search` (Cargo Git/path dependency) and `okf-search-wasm` (local/repo package) directly from the `okf-search` repository rather than waiting on crates.io or npm publication.** Keeps the portal aligned with active `okf-search` development without blocking iteration on registry release cycles.
- *Critical-path browser index scope (Tier 3/4) over indexing the full 23,813-file crawl.* **Keep all 23,813 corpus `.md` files stored in S3 `corpus/` (readable via CloudFront signed URLs) while scoping the online `okf-search-wasm` index via `index-state/scope.json` to the Tier 3/4 critical-path subset (~818 documents).** Empirical measurements showed indexing all 23,813 files produces `394.83 MiB` raw JSON (`56.09 MiB` deflate) and exceeds `okf-search`'s `256 MiB` `SNAPSHOT_BYTES_MAX` ceiling, whereas the 818-document Tier 3/4 subset builds in `0.19 s`, transfers `2.64 MiB` compressed (`26.69 MiB` raw with `deps`), and hydrates cleanly inside 32-bit browser WebAssembly memory with zero upstream `okf-search` modifications.

**Open questions**

- *Exact client-side Markdown parser/sanitizer package.* Between `marked` + `marked-footnote` + `DOMPurify` and `markdown-it` + `markdown-it-footnote` + `DOMPurify`, which pairing best matches `okf-search-parser`'s `pulldown-cmark` GFM footnote and heading-anchor output?
