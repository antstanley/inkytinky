# web

## 0.2.1

### Patch Changes

- a59e3ef: Fix unpopulated-bucket `502` on `GET /api/v1/index/status` by scoping `api-lambda`'s `s3:ListBucket` policy to `corpus/*` and `index/*` (returning honest `503 index_not_ready` on missing `index/manifest.osnm`), sanitize public API upstream/internal error envelopes while logging full S3 diagnostics to CloudWatch, distinguish `NoSuchKey` from `NoSuchBucket` in `portal-aws`, and harden `scripts/sync-corpus.sh` for Bash 3.2 and strict CLI argument validation.

## 0.2.0

### Minor Changes

- b2df57f: Initial release of the Inkling Research Portal (Rust hexagonal API & Indexer Lambdas, SvelteKit 3 `okf-search-wasm` SPA with approved L2a ASCII hero banner, and single-CloudFront AWS CDK stack).
- 8eb1794: Rebrand the portal to InkyTinky, add an interactive dependents graph sidebar with a 1/3–2/3 article split view, and introduce three half-human/half-machine cyborg ASCII mascots across Home, Search, and Status.
