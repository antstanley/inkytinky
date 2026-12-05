# 06 — Development, Limits, and Verification

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

Read first: [global development guidelines](../../development-guidelines.md) and [global design guidelines](../../design-guidelines.md). This page defines only the portal-specific deltas: concrete declared limit constants across `crates/*`, `apps/web`, and `infra/`, security boundary test requirements, local development workflow without AWS dependencies, and package verification gates.

---

## Concrete limits and bounds

Per [development-guidelines.md §Limits and bounds](../../development-guidelines.md#limits-and-bounds), every bound below is declared as a named constant with units in `crates/portal-types/src/limits.rs` (Rust) and `apps/web/src/lib/limits.ts` (TypeScript) and verified with compile-time `DEFAULT <= MAX` assertions where paired.

### API and CloudFront signing limits

| Constant | Value | Units | Governs |
|---|---|---|---|
| `CORPUS_PATH_BYTES_MAX` | `1_024` | bytes | Maximum UTF-8 byte length of a `CorpusPath` |
| `API_REQUEST_BODY_BYTES_MAX` | `16_384` | bytes | Hard cap on `POST /api/v1/documents/presign` body size (16 KiB; returns `413`) |
| `PRESIGN_BATCH_ITEMS_MIN` | `1` | items | Minimum items in `BatchPresignRequest.items` |
| `PRESIGN_BATCH_ITEMS_MAX` | `20` | items | Maximum items in `BatchPresignRequest.items` |
| `PRESIGN_HEAD_CONCURRENCY_MAX` | `8` | requests | Maximum concurrent S3 `HeadObject` calls per batch presign request |
| `SIGNED_URL_TTL_SECONDS_MIN` | `30` | seconds | Minimum configurable CloudFront signed URL lifetime |
| `SIGNED_URL_TTL_SECONDS_DEFAULT` | `300` | seconds | Default CloudFront signed URL lifetime (5 minutes) |
| `SIGNED_URL_TTL_SECONDS_MAX` | `900` | seconds | Hard ceiling for CloudFront signed URL lifetime (15 minutes) |
| `SECRETS_CACHE_TTL_SECONDS` | `300` | seconds | Max in-memory cache lifetime for RSA private key and `X-Origin-Verify` secret in `api-lambda` |
| `INDEX_STATUS_CACHE_TTL_SECONDS` | `10` | seconds | Max in-memory cache lifetime for parsed `index/manifest.osnm` in `api-lambda` |

### Indexer and S3 pipeline limits

| Constant | Value | Units | Governs |
|---|---|---|---|
| `CORPUS_DOCUMENT_BYTES_MAX` | `4_194_304` | bytes | Maximum admitted `.md` document size (4 MiB; matches `okf-search` default) |
| `INDEX_SCOPE_BYTES_MAX` | `1_048_576` | bytes | Hard cap on `index-state/scope.json` (`CorpusIndexScope`) payload size (1 MiB) |
| `INDEX_SCOPE_DOCS_MAX` | `2_500` | documents | Hard cap on admitted documents in one browser index generation (keeps `+deps` raw JSON safely below `okf-search`'s `256 MiB` `SNAPSHOT_BYTES_MAX`) |
| `SQS_FIFO_BATCH_SIZE_MAX` | `10` | messages | Maximum messages per SQS FIFO Lambda Event Source Mapping invocation (AWS FIFO hard cap) |
| `SQS_MAX_RECEIVE_COUNT` | `5` | attempts | SQS FIFO delivery attempts before redriving to `inkling-corpus-changes-dlq.fifo` |
| `SQS_VISIBILITY_TIMEOUT_SECONDS` | `300` | seconds | Queue visibility timeout (`>= 5 * INDEXER_LAMBDA_TIMEOUT_SECONDS`) |
| `INDEXER_LAMBDA_TIMEOUT_SECONDS` | `60` | seconds | Hard Lambda execution timeout for `indexer-lambda` (Tier 3/4 rebuild executes in `~0.19 s` compute) |
| `INDEXER_LAMBDA_MEMORY_MIB` | `1_024` | MiB | Provisioned ARM64 Lambda memory for `indexer-lambda` (Tier 3/4 ~818-doc scope with headroom up to `2,500` docs) |
| `FULL_REBUILD_BATCH_THRESHOLD_DEFAULT` | `200` | keys | Coalesced in-scope key threshold above which `indexer-lambda` switches directly to full rebuild |
| `FULL_REBUILD_BATCH_THRESHOLD_MAX` | `1_000` | keys | Hard upper bound on configurable incremental threshold |
| `S3_FETCH_CONCURRENCY_DEFAULT` | `32` | requests | Default parallel S3 `GetObject` fan-out during rebuild/hydration |
| `S3_FETCH_CONCURRENCY_MAX` | `64` | requests | Hard ceiling on parallel S3 `GetObject` fan-out |
| `S3_UPLOAD_CONCURRENCY_DEFAULT` | `16` | requests | Default parallel S3 `PutObject` fan-out for changed `.osns` shards |
| `S3_UPLOAD_CONCURRENCY_MAX` | `32` | requests | Hard ceiling on parallel S3 `PutObject` fan-out |
| `SHARD_TARGET_RAW_BYTES` | `2_097_152` | bytes | Target uncompressed shard size passed to `okf-search` (2 MiB -> `2` buckets for Tier 3/4 corpus) |
| `SHARD_RETIRED_EXPIRY_DAYS` | `1` | days | S3 Lifecycle expiration window (24 hours) for `retired=true` `.osns` shards |

### Browser SPA and Worker limits

| Constant | Value | Units | Governs |
|---|---|---|---|
| `SHARD_FETCH_CONCURRENCY_DEFAULT` | `6` | requests | Parallel HTTP/2 `.osns` shard fetches passed to `loadShardedIndex` |
| `WORKER_RPC_TIMEOUT_MS_MAX` | `30_000` | ms | Hard timeout per UI-to-Worker query RPC call |
| `INDEX_HYDRATION_TIMEOUT_MS_MAX` | `120_000` | ms | Hard timeout for initial `manifest.osnm` + `meta` + `regions` hydration |
| `API_REQUEST_TIMEOUT_MS_MAX` | `10_000` | ms | Hard `AbortSignal.timeout` ceiling for `/api/v1/*` requests |
| `SIGNED_DOC_FETCH_TIMEOUT_MS_MAX` | `15_000` | ms | Hard timeout for downloading one signed Markdown document |
| `SIGNED_DOC_RETRY_ON_403_MAX` | `1` | attempts | Maximum automatic re-presign retries when a signed URL returns HTTP 403 |
| `SEARCH_DEBOUNCE_MS` | `150` | ms | Input debounce before dispatching live `search()` to the Web Worker |
| `SEARCH_PAGE_RESULTS_DEFAULT` | `20` | items | Default results requested per search query (`okf-search` ceiling: `500`) |
| `RELATIONS_PAGE_SIZE` | `25` | items | Incremental display page size in incoming/outgoing relation lists |

---

## Security boundary test matrix

Every boundary listed below requires automated positive-space and negative-space tests before shipping:

| Surface | Positive test | Mandatory negative-space tests |
|---|---|---|
| `CorpusPath` parser (`portal-types`, `apps/web`) | `index.md`, `notes/article/inkling-ikv.md`, `notes/web/sol/source-9098cc786d392c51.md` | Leading `/`, `../etc/passwd`, `notes/../secret.md`, `%2e%2e`, backslashes `\`, `//`, null/control bytes, `.txt`/`.osns` suffix, 1,025-byte path |
| `X-Origin-Verify` guard (`api-lambda`) | Exact secret header matches -> proceeds | Missing header, empty header, prefix-truncated header, wrong secret -> `403` `ErrorEnvelope` without leaking secret |
| `CloudFrontSigner` (`portal-core`) | Valid RSA-2048 signature verified against matching public key using SHA-256 + custom policy JSON | TTL `< 30` or `> 900`, unescaped `+`/`=`/`/` in query tokens, tampered `v=` parameter fails signature verification |
| `CorpusIndexScope` filter (`portal-core`) | Curated prefixes (`notes/papers/*.md`) and allowlisted Tier 3/4 paths admitted; `index-state/scope.json` change triggers `RebuildMode::Full` | Out-of-scope archival event skipped without manifest commit (`events_skipped_out_of_scope` incremented); `index.md` excluded even if matched; scope exceeding `INDEX_SCOPE_DOCS_MAX` rejected |
| `indexer-lambda` commit (`portal-core`) | Single-file in-scope edit uploads 1 `meta`, 1 `regions`, 1 `deps` shard + commits manifests | `If-Match` `412` conflict fails closed without deleting shards; non-`.md` or non-`corpus/` S3 key ignored; >4 MiB or invalid UTF-8 file excluded cleanly |
| Markdown reader (`apps/web`) | Valid OKF note renders headings, tables, footnotes, and internal `/doc/` links; matching BLAKE3 digest marks `verified` | `<script>`, `<img onerror=...>`, `javascript:` links stripped by DOMPurify; mismatched BLAKE3 bytes withhold prose and display mismatch banner; 403 signed URL retries at most once |
| CDK template (`infra`) | All 5 CloudFront behaviors present with expected precedence and policies | Distribution has zero global `CustomErrorResponses`; both S3 buckets set `BlockPublicAccess.BLOCK_ALL`; OAC policy excludes `index-state/*`; `/corpus/*` attaches Trusted Key Group |

---

## Local development workflow (zero AWS required)

All unit, integration, browser, and CDK synthesis tests run offline without AWS credentials:

1. **Generate a local sharded index from the Tier 3/4 scope:** Run `scripts/dev-index.sh` (or `portal-core` local CLI) reading `config/index-scope.json` to export the ~818 admitted `.md` files into gitignored `.dev-local/index/` (`manifest.osnm` + `meta-*.osns` + `regions-*.osns`, `--no-source`, ~`2.64 MiB`).
2. **Run local API dev mode (`api-lambda`):** An optional local binary or `cargo lambda watch` backed by an in-memory / local-filesystem `CorpusStore` + ephemeral test RSA-2048 key pair serving `/api/v1/*` and validating signed `/corpus/*` URLs against local `index.md` and `notes/`.
3. **Run SvelteKit 3 dev server (`apps/web`):** `vite.config.ts` dev proxy forwards `/api/*` → local Rust API, `/index/*` → `.dev-local/index/`, and `/corpus/*` → local signed-URL dev handler, reproducing single-origin CloudFront routing on `http://localhost:5173`.
4. **End-to-end AWS smoke verification:** Marked `#[ignore]` in Rust and gated behind an explicit `scripts/smoke-aws.sh <distribution-url>` invocation against a deployed dev stack.

---

## Verification gates

Planned local and CI commands (none wired into hooks or GitHub Actions on this branch yet):

| Scope | Command | Purpose |
|---|---|---|
| Rust format & lint | `cargo fmt --all --check && cargo clippy --workspace --all-targets --all-features -- -D warnings` | Formatting, pedantic + Tiger-style lints, `#![forbid(unsafe_code)]` |
| Rust tests | `cargo nextest run --workspace && cargo test --doc --workspace` | Unit, property (`proptest`), and in-memory adapter integration tests |
| Rust Lambda build | `cargo lambda build --release --arm64` | Verifies cross-compilation for `aarch64-unknown-linux-gnu` (`provided.al2023`) |
| Web check & dead code | `vp check && pnpm --filter web exec svelte-check && pnpm --filter web exec knip --strict` | Oxfmt, Oxlint, TypeScript, Svelte 5 runes, zero unused code |
| Web tests & build | `pnpm --filter web test && pnpm --filter web build` | Unit tests, Vitest Browser Mode (Playwright + real WASM), static SPA bundle |
| Infra check, test & synth | `pnpm --filter infra check && pnpm --filter infra exec knip --strict && pnpm --filter infra test && pnpm --filter infra exec cdk synth` | Lint/types, CDK template security assertions, CloudFormation synthesis |

---

## Assumptions and open questions

**Assumptions**

- Local developer machines have access to `okf-search` (for local corpus sharded index generation) alongside the Rust and Node 22.17+ toolchains listed in [development-guidelines.md](../../development-guidelines.md).
- Every limit constant table entry above is calibrated from empirical Tier 3/4 corpus measurements (`818` docs / `2.64 MiB` compressed) and bounded to scale safely up to `INDEX_SCOPE_DOCS_MAX = 2,500`.

**Decisions**

- *Same-origin Vite dev proxy mirroring CloudFront path behaviors.* **Proxy `/api/*`, `/index/*`, and `/corpus/*` in local dev through `vite.config.ts` rather than enabling CORS workarounds in `apps/web`.** Keeps client code 100% identical between local development and single-distribution CloudFront production.
- *Enforce `SIGNED_DOC_RETRY_ON_403_MAX = 1` on expired signed URLs.* **Allow at most one silent re-presign retry on HTTP 403 from `/corpus/*`.** Recovers gracefully if a user kept a stale tab open past the 5-minute signed URL TTL without risking infinite retry loops on a genuinely broken CloudFront Key Group.

**Open questions**

- *Local signed-URL dev stub.* Should local development verify the actual CloudFront RSA-SHA256 signature inside a tiny dev HTTP handler for `/corpus/*` (testing the real signing code path locally), or serve local files directly while verifying RSA signatures in unit/integration tests?
- *Initial corpus bootstrap script.* Should `scripts/sync-corpus.sh` upload `README.md` and `notes/**/*.md` via `aws s3 sync --delete --exclude "*" --include "*.md"` (excluding `.tsv`/`.json` files under `notes/expanded/`) and then upload `config/index-scope.json` to `index-state/scope.json` to trigger a clean initial scoped rebuild?
