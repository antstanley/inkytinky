# Development Guidelines

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** Repo-wide

These are the rules of the road for everyone — humans and agents — writing code for the `inkling-research-graph` two-tier research portal. They codify the five pillars of the repository's engineering discipline: **Tiger Style** defensive coding, strict **Rust** and **TypeScript** language conventions, **jujutsu (`jj`)** version control, explicit resource limits, and rigorous verification.

The discipline on this page is adopted policy for the new Rust backend, SvelteKit 3 SPA, and AWS CDK infrastructure. Existing Python crawl, graph, and worker scripts (`crawl/`, `graph/`, `webcrawl/`, `workers/`, `swarm/`) remain outside the scope of these guidelines. Because no Rust crates, TypeScript packages, hooks, or CI workflows exist on this branch yet, unwired enforcement gates are tracked in [Assumptions and open questions](#assumptions-and-open-questions) rather than claimed as active checks.

---

## Toolchain

The table below records the adopted toolchain baseline and its current branch status.

| Tool | Version / channel | Branch status | Notes |
|---|---|---|---|
| Rust | stable, pinned (edition 2024, MSRV 1.88) | Adopted — not yet initialized | Pinned in `rust-toolchain.toml` with `rustfmt` and `clippy` |
| rustfmt | default channel | Adopted — not yet initialized | `rustfmt.toml` (`edition = "2024"`, `max_width = 100`) |
| clippy | default channel | Adopted — not yet initialized | `--workspace --all-targets --all-features -- -D warnings` with Tiger-style lints |
| Rust test runner | `cargo-nextest` (+ `cargo test --doc`) | Adopted — not yet initialized | Standard runner for Rust unit, integration, and `proptest` suites |
| Lambda builder | `cargo-lambda` | Adopted — not yet initialized | Cross-compiles `api-lambda` and `indexer-lambda` for `aarch64-unknown-linux-gnu` (`provided.al2023`) |
| Node.js | 22.17+ LTS | Adopted — not yet initialized | Required floor for SvelteKit 3, Vite 8, Vite+, and AWS CDK |
| TypeScript | 5.x (strict mode, pure ESM in `apps/web`) | Adopted — not yet initialized | `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes` |
| TS unified toolchain | Vite+ (`vp`: Oxlint, Oxfmt, Vitest, Rolldown) | Adopted — not yet initialized | Unified `vite.config.ts` (`vp check`, `vp test`, `vp build`) |
| Svelte typechecker | `svelte-check` | Adopted — not yet initialized | Checks Svelte 5 runes, component props, and SvelteKit 3 route types |
| TS dead-code analyzer | `knip` (`knip --strict`) | Adopted — not yet initialized | Enforces zero unused files, exports, or dependencies across `apps/web` and `infra` |
| TS schema validator | `valibot` | Adopted — not yet initialized | Runtime boundary validation matching `canonical-types.schema.json` |
| Browser test runner | Vitest Browser Mode (Playwright) | Adopted — not yet initialized | Exercises `okf-search-wasm`, Web Worker RPC, and SPA flows in headless Chromium |
| IaC CLI | AWS CDK v2 (`cdk synth`, `cdk diff`) | Adopted — not yet initialized | Synthesizes and verifies `infra/` stacks with CDK assertions tests |
| Version control | `jj` (jujutsu) | Active (colocated with `.git`) | Sole VCS front end over the colocated Git backend |
| Coding style | Tiger Style | Adopted policy | Safety > performance > developer experience |

---

## Tiger Style — the pervasive style

This project adopts **Tiger Style** as its pervasive coding style. This is not a recommendation; it is the default. Deviations require a written reason in the change description.

The short form: **be defensive and validate everything**. Assume any input you did not produce is wrong. Assume any invariant you did not assert can be violated. Make every limit explicit, every error handled, every assumption checked.

The design priorities — **safety, performance, developer experience, in that order** — apply throughout. When they conflict, safety wins.

Load-bearing principles:

- **Zero technical debt.** Do it right the first time. Shipping a sound foundation is the only sustainable rate of progress.
- **Simple, explicit control flow.** No unbounded recursion (use iteration with an explicit upper bound). No clever combinators that hide branches. Linear flow over chains that obscure non-trivial control structure.
- **Limits on everything.** Every loop, batch, queue, retry, cache, presign request, path length, and response payload has an explicit, declared upper bound. An unbounded loop is bounded by an assertion on an invariant in its body.
- **Assertions are first-class code.** They detect programmer errors. The only correct response to a violated assertion is to crash. Aim for an average of at least two assertions per non-trivial function — preconditions, postconditions, invariants.
- **Always say *why*.** Comments and commit descriptions explain the rationale, not the action. The action is in the code.

---

## Defensive coding and assertions

### Where to validate

Validate at every boundary where data crosses from a place you do not control into one you do.

| Boundary | What to validate | How |
|---|---|---|
| CloudFront → `api-lambda` | `X-Origin-Verify` secret header, HTTP method, query parameters, JSON body bytes and schema, `RelativePath` syntax | Constant-time origin-header verification; strict path normalization and schema deserialization against `canonical-types.schema.json` before invoking `portal-core` |
| S3 / EventBridge / SQS FIFO → `indexer-lambda` | Event schema, bucket name, `corpus/` prefix, `.md` suffix, batch cardinality, UTF-8 validity, document byte ceiling | Reject non-corpus or malformed event records cleanly with structured diagnostics; validate manual trigger payloads before running |
| Adapter → `portal-core` | Domain invariants, normalized paths, non-empty key IDs, valid TTL bounds, non-zero concurrency | Assert preconditions at the top of every core function |
| `portal-core` → adapter | Signed URL syntax, expiration ordering, S3 ETag preconditions, manifest descriptor consistency | Assert postconditions on every returned value and state transition |
| S3 manifest / shard read | `OSNM` manifest JSON, `VersionVector`, `OSNS` BLAKE3 trailers, `If-Match` ETags | Verify manifests and shards via `okf-search` before hydration; pair every write check with its read site |
| Browser → API / CloudFront / Web Worker | API response JSON, `ErrorEnvelope`, worker RPC payloads, Markdown BLAKE3 content hash against `DocumentRecord.source_hash`, HTML sanitization | Parse all API and worker payloads with `valibot`; verify fetched Markdown digests; sanitize rendered HTML with DOMPurify |

### Assertions in Rust

- Use `assert!`, `debug_assert!`, and `assert_eq!` liberally in `portal-core` and `portal-types`. Production builds keep `assert!` enabled — never hide invariant checks behind debug-only flags.
- **Average two or more assertions per non-trivial function** in `portal-core`: preconditions on entry, postconditions on exit, invariants in the middle. `assert!(true)` does not count.
- **Pair assertions.** Enforce every critical invariant across at least two independent paths — for example, validate `CorpusPath` when minting a CloudFront signed URL and enforce the `/corpus/*` prefix policy in CloudFront/S3 IAM, or serialize writes via SQS FIFO single `MessageGroupId` and enforce S3 `If-Match` ETags on manifest commit.
- **Assert positive and negative space** — what you expect and what you reject. The boundary between valid and invalid paths, TTLs, and batch sizes is where bugs hide.
- **Compile-time assertions** for limit ordering and layout invariants: `const { assert!(SIGNED_URL_TTL_SECONDS_DEFAULT <= SIGNED_URL_TTL_SECONDS_MAX) };`.
- **Split compound assertions.** `assert!(a); assert!(b);` over `assert!(a && b);` so a failure names the exact broken condition.
- **No `unwrap()` / `expect()` in production paths.** Enforced via workspace Clippy `deny`. Tests may use them via `clippy.toml`.
- **No `panic!` for control flow.** Panics signal programmer error only; untrusted HTTP input, missing S3 objects, or AWS failures always return `Result::Err`.

### Assertions in TypeScript

- Use a shared `invariant(condition, message)` helper in `apps/web/src/lib/assert.ts` that throws on a false condition, matching Rust `assert!`. A separate `assertNever(value: never)` enforces exhaustive `switch` over discriminated unions.
- Maintain assertion density in non-trivial client and CDK logic: check preconditions on entry and postconditions on decoded responses and state transitions.
- Validate all inbound HTTP responses, URL query parameters, and Web Worker RPC frames with `valibot` schemas matching `canonical-types.schema.json`. Never cast untrusted JSON with `as Foo`.

### Errors are data, not exceptions

- Every Rust error is a typed `Error` enum with a stable machine-readable reason. Boundary handlers map errors into canonical `ErrorEnvelope` codes (`canonical-types.schema.json`) that survive client upgrades.
- **Every error is handled or explicitly propagated.** Swallowing an error (`let _ = ...` on a fallible state transition) is a bug unless accompanied by a comment justifying best-effort cleanup.
- **Retry policies are explicit and bounded** — fixed maximum attempts, backoff schedule, and SQS DLQ `maxReceiveCount`.
- **Never log secrets or credentials.** Scrub `X-Origin-Verify` headers, Secrets Manager private keys, and CloudFront signed URL `Signature` query parameters from all logs and error details.

### Make invalid states unrepresentable

- Use tagged newtypes (`CorpusPath`, `S3ObjectKey`, `KeyPairId`, `OriginVerifySecret`, `ContentHash`) in Rust and branded types in TypeScript so wrong-kind strings fail at compile time.
- Model finite states with enums and discriminated unions (`HydrationStage`, `RebuildMode`, `DocumentLoadState`, `IntegrityStatus`), matched exhaustively with no wildcard fallthrough.
- Use non-empty collection types where at least one item is required (such as `BatchPresignRequest.paths`).

---

## Limits and bounds

Every limit is **declared as a named constant**, named with its units, and referenced everywhere it applies. No magic numbers.

The *existence* of limits is a repo-wide invariant; concrete defaults and ceilings are app concerns defined in the per-package specification. Every bound names the domain it limits — HTTP request body size, path byte length, batch presign count, signed URL TTL, Secrets Manager key cache TTL, S3 fetch concurrency, indexer batch threshold, Lambda timeout and memory, shard cache quota, and Web Worker RPC timeout.

Reaching a limit is an **observable event**: emit a structured log entry with the named limit and return a typed error (`payload_too_large`, `invalid_request`, `rate_limited`) or trigger an explicit fallback (such as full rebuild above the incremental batch threshold). Reaching a hard limit never silently drops files or produces inconsistent manifests.

---

## Version control: jujutsu

### Shared rules

- **Commits are small and well-described.** One coherent change per commit. Squash noise before pushing.
- **Empty commit descriptions are not accepted.** Describe the *why* before pushing.
- **Conventional Commits** for the subject line: `type(scope): subject`, types from the standard set (`feat`, `fix`, `docs`, `chore`, `refactor`, `test`, `build`, `ci`, `perf`, `style`).
- **Branch model.** `main` stays releasable. Feature work happens on named bookmarks; pull requests target `main`.
- **Do not rewrite published history** unless the change is yours and unmerged. Call out any required force-push explicitly.
- **Destructive operations need explicit confirmation** — history rewrites, bookmark deletion, abandoning work, force-fetches — even when they look like the cleanest path.

### Jujutsu workflow

- **`jj` is the sole version-control front end.** Do not run `git commit`, `git add`, or `git status` against a `jj` working copy.
- **Describe before pushing.** `jj describe` sets the *why*; never push an undescribed revision.
- **Feature work happens on named bookmarks** (`jj bookmark create feat/x`); push changes with `jj git push`.
- **Resolve conflicts in `jj`** (`jj resolve`), never by hand-editing conflict markers outside `jj`.
- **Destructive `jj` operations need explicit confirmation** — `jj abandon`, `jj op restore`, force-fetches, bookmark deletion.
- The `.jj/` directory is local and never committed.

---

## Rust conventions

Applies to `crates/portal-types`, `crates/portal-core`, `crates/portal-aws`, `crates/api-lambda`, and `crates/indexer-lambda`.

### Formatting and linting

- `cargo fmt --all --check` passes before commit.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes before commit.
- `clippy.toml` and `[workspace.lints]` enforce pedantic and Tiger-style lints; every `#[allow(...)]` carries an inline comment explaining why.

### Code style

- **Hard limit: 70 lines per function.** Split longer functions into pure helpers and keep control flow in the parent ("push `if`s up, push `for`s down").
- **Hard limit: 100 columns per line**, enforced by `rustfmt`.
- **Modules over large files.** Prefer focused modules; a 1,000-line `.rs` file is a split signal.
- **No business logic in `main.rs` or Lambda handlers.** `api-lambda` and `indexer-lambda` parse events, verify boundaries, invoke `portal-core`, and serialize responses.
- **No unbounded recursion.** Use explicit loops with declared bounds.
- **Explicit fixed-width integers** (`u32`, `u64`, `i64`) across all serialized DTOs, limits, and timestamps. Avoid `usize` in wire contracts.
- **Checked arithmetic.** `arithmetic_side_effects = "deny"` and `integer_division = "deny"` prevent overflow and divide-by-zero; use `checked_*` or `saturating_*` explicitly.
- **Errors are `Result`** with one `Error` enum per crate (`thiserror`); `portal-core` never sees `aws-sdk-*` or `lambda_http` error types.
- **No `unsafe`.** `#![forbid(unsafe_code)]` holds across every workspace crate.
- **`#[must_use]`** on `Result`-returning helpers, pure functions, and builders.
- **Simpler return types win:** `()` > `bool` > integer > `Option<T>` > `Result<T, E>`. Prefer explicit `match` over nested `.map().and_then().ok_or()` chains that obscure branching.
- **Pass structs larger than 16 bytes by reference** unless transferring ownership.
- **Calculate variables close to their use;** avoid dead bindings and state aliasing.
- **State invariants positively:** `if count <= limit` over `if count > limit` for the valid branch.
- **Comments explain *why*,** in full sentences.

### Naming

- `snake_case` for functions, variables, modules, and files; `CamelCase` for types and traits; `SCREAMING_SNAKE_CASE` for constants.
- **Acronyms in proper case** inside `CamelCase` identifiers: `CloudFrontSigner`, `HttpRouter`, `SqsBatch`, not `HTTP` or `SQS`.
- **Units last in identifiers**, descending significance: `signed_url_ttl_seconds`, `request_body_bytes_max`, `shard_fetch_concurrency_max`.
- **Same-length names for paired concepts:** `source` / `target`, `before` / `after`, `start` / `end`.
- **Helpers prefix with the parent name** where helpful to show call hierarchy.
- **No opaque abbreviations** beyond standard short names (`id`, `ctx`, `cfg`, loop counters).

### Testing

- Run all Rust suites with `cargo nextest run --workspace` plus `cargo test --doc --workspace`.
- **Test pyramid:**
  - In-module unit tests for path normalization, CloudFront policy construction and RSA-SHA256 signing, manifest diffing, and shard GC selection.
  - Integration tests in each crate's `tests/` exercising `portal-core` with in-memory `CorpusStore`, `IndexStorage`, `SigningKeyProvider`, and `Clock` fakes.
  - AWS integration smoke tests marked `#[ignore]` and invoked explicitly against a dev stack.
- **Positive and negative space.** Pair every valid case with adjacent invalid cases (path traversal `../`, percent-encoded `%2e%2e`, leading slashes, non-`.md` keys, oversized batch lists, invalid `X-Origin-Verify`, expired timestamps, conflicting S3 ETags).
- **Boundary testing.** Test limit minus one, at limit, and limit plus one for every named bound.
- **Property tests (`proptest`)** for `CorpusPath` normalization/rejection and CloudFront custom-policy URL encoding.
- **Determinism.** Inject `Clock` fakes and deterministic test RSA keys; never depend on wall-clock time or external AWS calls in unit/integration tests.

### Documentation

- Public items in library crates (`portal-types`, `portal-core`, `portal-aws`) carry doc comments (`missing_docs = "warn"`).
- Each crate's `lib.rs` documents its architectural role, ports, and public surface.
- No bare `// TODO` without an owner and tracking reference.

---

## TypeScript conventions

Applies to `apps/web` (SvelteKit 3 SPA) and `infra` (AWS CDK TypeScript stacks).

### Formatting, linting, and dead-code analysis

- Vite+ (`vp check`) owns formatting (`Oxfmt`, 100-column line width), linting (`Oxlint` with type-aware rules and warnings treated as errors), and TypeScript typechecking.
- `svelte-check` runs clean on `apps/web` before commit.
- `knip --strict` runs clean across `apps/web` and `infra` with zero unused files, exports, or dependencies.
- SvelteKit 3 configuration lives strictly in `apps/web/vite.config.ts` (no `svelte.config.js`); internal imports use `#lib/*` package subpath imports rather than legacy `$lib`.

### Code style

- **No `any`.** Use `unknown` with narrowing or `valibot` schema parsing. Never cast `JSON.parse(...) as Foo`.
- **Strict compiler settings:** `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`, `verbatimModuleSyntax`.
- **Errors are values across module boundaries.** API clients, worker RPC clients, and Markdown loaders return typed `Result<T, AppError>` discriminated unions rather than throwing raw exceptions; throw only on programmer errors via `invariant()`.
- **Hard limits:** 70 lines per function, 100 columns per line.
- **Single source of truth for wire types.** TypeScript interfaces and `valibot` schemas mirror `canonical-types.schema.json` directly using canonical `snake_case` wire fields with zero key translation.
- **Exhaustive unions.** Every `switch` over a discriminated union ends with `assertNever(value)`.
- **Explicit resource cleanup.** Web Worker `OkfIndex` handles call `dispose()` on reload or worker teardown; in-flight `fetch` calls use `AbortController` when routes or queries change.
- **Brace every block** unless it fits cleanly on one line; split compound conditions testing independent invariants.
- **Comments explain *why*,** in full sentences.

### Naming

- `camelCase` for functions, variables, and Svelte rune stores; `PascalCase` for types, classes, CDK constructs, and Svelte components (`DocumentReader.svelte`); `SCREAMING_SNAKE_CASE` for module-level constants.
- **Units last in identifiers:** `requestTimeoutMsMax`, `presignBatchPathsMax`, `cacheTtlSeconds`.
- **Same-length paired names:** `source` / `target`, `before` / `after`.
- **Wire field preservation:** Keep canonical `snake_case` property names on JSON DTOs crossing `/api/v1/*` and `okf-search-wasm` boundaries.

### Testing

- Run `apps/web` unit and browser integration tests via `vp test` (Vitest + Vitest Browser Mode on Playwright Chromium) exercising Web Worker `okf-search-wasm` loading, API `valibot` parsing, BLAKE3 integrity verification, Markdown sanitization, and keyboard navigation.
- Run `infra` CDK synthesis and template assertions (`aws-cdk-lib/assertions`) via `vp test` verifying CloudFront behaviors, OAC policies, Trusted Key Group enforcement on `/corpus/*`, `BlockPublicAccess.BLOCK_ALL`, SQS FIFO redrive policies, and least-privilege IAM.
- Test positive and negative space: valid presign responses vs malformed JSON, hash match vs hash mismatch withholding, XSS payloads inside untrusted Markdown, and missing/403 signed URL expiry recovery.
- Inject deterministic clocks and mock `fetch` adapters; zero wall-clock or live network dependence in automated tests.

### Documentation

- Public exports in `#lib/*` modules and CDK construct classes in `infra/lib/` carry JSDoc explaining contracts and invariants.
- No bare `// TODO` without an owner and tracking reference.

---

## Repository hygiene

- **`.specs/`** is the canonical home for specifications, JSON Schemas, architecture principles, development guidelines, and design guidelines.
- **Corpus isolation.** Existing corpus files (`index.md`, `notes/`) and legacy directories (`graph/`, `crawl/`, `webcrawl/`, `workers/`, `swarm/`) stay untouched by application build scripts; local build outputs (`target/`, `node_modules/`, `apps/web/build/`, `apps/web/.svelte-kit/`, `infra/cdk.out/`) remain gitignored.
- **Secrets and local overrides.** Local AWS profiles, private RSA test keys, and `.env.local` files remain untracked and gitignored; never commit PEM private keys or `X-Origin-Verify` values.
- **Verification scripts.** Checked-in pre-push and CI scripts run format checks, lints, type checks, CDK assertions, Rust tests, and TypeScript/browser tests once initialized.

---

## Guidelines for AI agents

These emphasize failure modes where agents commonly slip:

1. **Tiger Style applies to every edit.** Defensive validation, checked arithmetic, and explicit limits are mandatory even on small changes.
2. **Add assertions as you go.** Every non-trivial function touched leaves with at least two meaningful assertions.
3. **No silent error swallowing.** Handle or propagate every `Result` and discriminated error union; match every enum exhaustively.
4. **Stay inside the hexagon.** Never add `aws-sdk-*`, `lambda_http`, or `SystemTime::now()` to `portal-core`; define or call a port trait instead.
5. **Follow SvelteKit 3 conventions strictly.** Put SvelteKit configuration in `vite.config.ts` (never create `svelte.config.js`), use `#lib/*` imports (never `$lib`), and keep `export const ssr = false`.
6. **Never weaken CloudFront security boundaries.** Never add distribution-wide 404 → `index.html` error responses (use the default-behavior CloudFront Function instead), never expose `index-state/` or unsigned `/corpus/*`, and never log secrets or signed URL signatures.
7. **Do not invent wire fields** absent from `canonical-types.schema.json`. Update the spec and schema first (or via a change spec).
8. **Run tests before claiming complete.** Report exact commands and observed results; "compiles" is not "works".
9. **Test positive and negative space together.** Every validation rule and limit ships with tests below, at, and above the boundary.
10. **No comments paraphrasing code.** Explain *why* in full sentences.
11. **Do not run destructive `jj` operations without explicit confirmation.**
12. **Do not skip hooks or lint gates** once configured; fix the underlying issue.

---

## Definition of done

A change is done when:

- Behavior is exercised by automated tests covering positive and negative space, including boundary values for every new limit.
- Every new or touched non-trivial function carries at least two meaningful assertions and obeys the 70-line function bound.
- Every new bound is declared as a named constant with units in the relevant crate or module.
- Domain or API wire changes are reflected in `canonical-types.schema.json` and the affected spec pages.
- For Rust changes: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo nextest run --workspace`, and `cargo test --doc --workspace` pass locally.
- For TypeScript changes: `vp check`, `svelte-check` (for `apps/web`), `knip --strict`, `vp test` (including Vitest Browser Mode for `apps/web` and CDK template assertions for `infra`), and `cdk synth` (for `infra`) pass locally.
- For visual or interaction changes in `apps/web`: applicable acceptance requirements in [`design-guidelines.md`](design-guidelines.md) are checked and recorded honestly.
- The `jj` revision description states the *why* using Conventional Commits and notes any architectural impact.

---

## Assumptions and open questions

**Assumptions**

- Contributors have Rust stable (1.88+), `cargo-nextest`, `cargo-lambda`, `jj`, Node.js 22.17+ LTS, Vite+ (`vp`), Playwright browsers, and AWS CDK CLI installed locally.
- The repository uses `jj` colocated with a Git backend for remote hosting and CI triggers.

**Decisions**

- *Coding style.* **Tiger Style.** Chosen to match `okf-search` and prioritize safety, explicit bounds, cryptographic/path boundary validation, and honest failure reporting over permissive shortcuts.
- *Languages in scope.* **Rust (primary) and TypeScript (secondary); existing Python crawl/graph scripts excluded.** Keeps coding standards focused on the new two-tier application without imposing retroactive rewrites on existing corpus-harvesting scripts.
- *Version control.* **Jujutsu (`jj`) without duplicated git guidelines.** Colocated `.jj` + `.git` is already active in this workspace; keeping `jj` as the sole front end prevents working-copy/index mismatches.
- *Rust Lambda runtime toolchain.* **`cargo-lambda` targeting `aarch64-unknown-linux-gnu` (`provided.al2023`) and `cargo-nextest` for testing.** Graviton2/arm64 lowers Lambda cost and cold-start latency, and `cargo-nextest` provides fast process-isolated Rust test runs.
- *TypeScript unified toolchain.* **Vite+ (`vp`), `svelte-check`, `knip --strict`, and `valibot` across `apps/web` and `infra`.** Matches `okf-search-wasm`'s toolchain, consolidates linting/formatting/browser testing into `vite.config.ts`, and enforces zero dead code.

**Open questions**

- *Greenfield CI and pre-push hook bootstrap.* Neither `.github/workflows/ci.yml` nor `scripts/pre-push` exists on this branch yet — should both be created during initial workspace scaffolding alongside `Cargo.toml`, `apps/web/`, and `infra/`?
- *Package manager selection for Node/TypeScript workspace.* Should the TypeScript workspace (`apps/web` + `infra`) standardize on `pnpm` (matching Vite+ workspace conventions) or `npm`?
