# web

## 0.7.0

### Minor Changes

- 4cb4a2f: Add on-demand 1200×630 custom Open Graph PNG generation for every project (`/og/projects/[slug].png`) and corpus note (`/og/doc/[...path].png`) using `@resvg/resvg-wasm` on the SSR Lambda Web Function behind CloudFront `?v=`-keyed caching, featuring each page's deterministic cyberpunk L2a ASCII mascot, title, short description, and metadata badges.

## 0.6.0

### Minor Changes

- 271aeec: Convert the SvelteKit 3 web portal to full server-side rendering (SSR) with client-side hydration served via AWS Lambda Web Functions (`nodejs24.x`) behind CloudFront SigV4 Origin Access Control, emitting dynamic project- and document-specific Open Graph and Twitter metadata on every route (including `/projects/[slug]` and `/doc/[...path]`), full sanitized SSR Markdown prose, hash-locked CSP, honest `404` responses, and zero-downtime immutable asset and revision rollouts.

## 0.5.2

### Patch Changes

- 48fd2bb: Render all portal mascots directly on transparent backgrounds without boxes, borders, corner brackets, or top accents, and add a silhouette-following CSS dark drop-shadow.

## 0.5.1

### Patch Changes

- Remove visible text labels and caption badges from all portal mascots and regenerated `1200×630` Open Graph preview cards for a cleaner visual presentation.

## 0.5.0

### Minor Changes

- Add 10 globally diverse cyberpunk L2a Sharp Dense ASCII mascots (Tokyo, Lagos, Delhi, Rio, London, Shanghai, Sydney, Mexico City, Nairobi, Istanbul) lazily code-split and deterministically assigned across projects, project detail heroes, submission/relations views, and document/graph headers while keeping the Home hero unchanged; add per-page Open Graph and Twitter `summary_large_image` support across every route with 9 unique `1200×630` mascot preview cards and crawler-aware CloudFront edge metadata responses.

## 0.4.0

### Minor Changes

- Add AWS Lambda Managed GPU inference with Inkling 2 Mini and corpus `.ikv` cartridges (split VPC/IAM network stack + EC2/LMI GPU stack, egress-only IPv6 logging, single-group FIFO serialization), migrate Stage-2 project assessment from Python to the Rust `project-assessor-lambda` crate with streaming loopback proxy and 128K GPU context budget, capture and display full assessment telemetry (`tok/s`, mounted cartridge/prompt/completion context, active inference vs. overall duration, estimated cost, UTC completion timestamp, AWS LMI platform details, and routed cartridges) in OKF v0.2 frontmatter and DynamoDB alongside every project document, refine the portal UI (scroll-dissipating twinkling hero, collapsible search filters, graph parent navigation), and fix duplicate taxonomy tag keys in `ProjectCard`.

## 0.3.0

### Minor Changes

- 6271e43: Add the Inkling 2 Mini Projects Explorer (`/projects`, `/projects/new`, `/projects/[slug]`), Home ecosystem comparison matrix dashboard with equal-width wrapping project columns, architecture filters, and compact top search, DynamoDB single-table project index with transactional URL deduplication and rate limiting, two-stage event-driven assessment pipeline (no-LLM Git Smart HTTP verifier Lambda + arm64 `nanus` `v0.1.0` container microVM assessor supporting Claude and custom `openai-chat-completions` / `inkling-2-mini` endpoints), daily refresh watcher Lambda, canonical OKF v0.2 project page template with curated taxonomy links and 5 seeded project reports, and unboxed home hero header.

## 0.2.1

### Patch Changes

- a59e3ef: Fix unpopulated-bucket `502` on `GET /api/v1/index/status` by scoping `api-lambda`'s `s3:ListBucket` policy to `corpus/*` and `index/*` (returning honest `503 index_not_ready` on missing `index/manifest.osnm`), sanitize public API upstream/internal error envelopes while logging full S3 diagnostics to CloudWatch, distinguish `NoSuchKey` from `NoSuchBucket` in `portal-aws`, and harden `scripts/sync-corpus.sh` for Bash 3.2 and strict CLI argument validation.

## 0.2.0

### Minor Changes

- b2df57f: Initial release of the Inkling Research Portal (Rust hexagonal API & Indexer Lambdas, SvelteKit 3 `okf-search-wasm` SPA with approved L2a ASCII hero banner, and single-CloudFront AWS CDK stack).
- 8eb1794: Rebrand the portal to InkyTinky, add an interactive dependents graph sidebar with a 1/3–2/3 article split view, and introduce three half-human/half-machine cyborg ASCII mascots across Home, Search, and Status.
