# 03 — Rust HTTP API Service

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

This page specifies the Rust HTTP API service (`crates/api-lambda`, backed by `crates/portal-core` and `crates/portal-aws`) served under `/api/*` behind the single CloudFront distribution ([02-cloud-topology-and-iac.md](02-cloud-topology-and-iac.md)). All request, response, and error wire payloads follow [`canonical-types.schema.json`](canonical-types.schema.json) and [global `canonical-types.schema.json`](../../canonical-types.schema.json).

---

## Responsibilities

1. Verify every inbound request carries the CloudFront-injected `X-Origin-Verify` header using constant-time byte comparison, rejecting direct API Gateway bypass requests with HTTP `403`.
2. Serve liveness (`GET /api/v1/health`) and live published `okf-search` index metadata (`GET /api/v1/index/status`).
3. Validate requested `CorpusPath` values, verify object existence and metadata in S3 `corpus/<path>` across the entire 23,813-document archive (both Tier 3/4 indexed documents and unindexed archival documents), and mint short-lived RSA-2048 SHA-256 CloudFront signed URLs for single (`GET /api/v1/documents/presign`) and batch (`POST /api/v1/documents/presign`) document retrieval.
4. Translate all domain, validation, and upstream AWS errors into deterministic HTTP status codes and canonical `ErrorEnvelope` JSON responses without leaking internal secrets or stack traces.

This service does **not** own: executing search queries (search runs client-side in `okf-search-wasm`), proxying raw Markdown bytes through Lambda (clients fetch directly from CloudFront `/corpus/*`), mutating S3 corpus files, or issuing user authentication tokens.

---

## HTTP API contract

All routes live under `/api/v1/` and return `Content-Type: application/json; charset=utf-8` and `Cache-Control: no-store`.

### Routes

| Method | Path | Request input | Success response | Purpose |
|---|---|---|---|---|
| `GET` | `/api/v1/health` | None | `200` `HealthResponse` | Liveness check returning service name, build version, and UTC timestamp |
| `GET` | `/api/v1/index/status` | None | `200` `IndexStatusResponse` (or `503` `index_not_ready`) | Summarizes active `index/manifest.osnm` ETag, generation ID, counts, shard counts, and `okf-search` version vector |
| `GET` | `/api/v1/documents/presign` | Query: `path` (`CorpusPath`, required), `v` (`VersionHint`, optional 16-hex prefix) | `200` `PresignResponse` | Verifies S3 `corpus/<path>` via `HeadObject` and returns a short-lived CloudFront signed URL |
| `POST` | `/api/v1/documents/presign` | JSON body: `BatchPresignRequest` (`1..=20` items, max `16 KiB` body) | `200` `BatchPresignResponse` | Verifies and signs up to 20 corpus documents concurrently with bounded S3 fan-out (`<= 8` in-flight) |

Unknown routes under `/api/*` return `404` (`not_found`); unsupported HTTP methods on defined routes return `405` (`method_not_allowed`).

### CloudFront custom-policy RSA-SHA256 URL signing

`portal-core::signer::CloudFrontSigner` constructs CloudFront custom-policy signed URLs purely in Rust (`rsa` + `sha2` + `base64`, `#![forbid(unsafe_code)]`) using the RSA-2048 private key associated with the distribution's Trusted Key Group:

1. Validate `CorpusPath` (normalized POSIX relative path ending in `.md`, zero traversal segments, length `<= 1024`).
2. Percent-encode each path segment per RFC 3986 (preserving `/` separators) to build the base resource URL:
   - Without `version_hint`: `https://<distribution_host>/corpus/<encoded_path>`
   - With `version_hint`: `https://<distribution_host>/corpus/<encoded_path>?v=<version_hint>`
3. Compute `expires_unix = now_utc + SIGNED_URL_TTL_SECONDS_DEFAULT` (default `300s`, hard ceiling `900s`) using the injected `Clock` port.
4. Build the compact JSON CloudFront custom policy statement with zero extraneous whitespace:
   ```json
   {"Statement":[{"Resource":"<resource_url>","Condition":{"DateLessThan":{"AWS:EpochTime":<expires_unix>}}}]}
   ```
5. Compute `Policy = cf_base64(policy_json_bytes)`.
6. Sign `policy_json_bytes` with RSASSA-PKCS1-v1_5 + SHA-256 (`rsa::pkcs1v15::SigningKey::<Sha256>`) and compute `Signature = cf_base64(signature_bytes)`.
7. CloudFront URL-safe base64 (`cf_base64`) encodes standard base64 then replaces `+` → `-`, `=` → `_`, `/` → `~`.
8. Append query parameters (`?` if no `v` param, `&` if `?v=` is present):
   ```
   Policy=<Policy>&Signature=<Signature>&Key-Pair-Id=<key_pair_id>&Hash-Algorithm=SHA256
   ```

Invariant assertions inside `CloudFrontSigner`:

- Preconditions assert `ttl_seconds` is within `SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX`, `distribution_host` is non-empty HTTPS hostname without scheme or path, and `key_pair_id` is non-empty.
- Postconditions assert the emitted URL starts with `https://<distribution_host>/corpus/`, contains `Hash-Algorithm=SHA256`, and contains zero unescaped `+`, `=`, or `/` inside `Policy` or `Signature`.

### Error status mapping

| `ErrorCode` | HTTP status | When returned |
|---|---|---|
| `invalid_path` | `400` | `path` fails `CorpusPath` validation (traversal, leading `/`, non-`.md`, control bytes, >1024 B) |
| `invalid_request` | `400` | Malformed JSON body, invalid `version_hint`, empty or >20 batch items, unknown fields |
| `forbidden` | `403` | Missing or mismatched `X-Origin-Verify` header |
| `not_found` | `404` | S3 `HeadObject` reports object absent under `corpus/<path>`, or unknown `/api/*` route |
| `method_not_allowed` | `405` | Unsupported HTTP verb on an existing `/api/v1/*` route |
| `payload_too_large` | `413` | `POST` request body exceeds `API_REQUEST_BODY_BYTES_MAX` (16 KiB) |
| `rate_limited` | `429` | Upstream throttle or configured API rate bound exceeded |
| `index_not_ready` | `503` | `index/manifest.osnm` does not exist yet in S3 |
| `upstream_error` | `502` | S3 or Secrets Manager returned an unexpected transient failure |
| `internal_error` | `500` | Unexpected unrecoverable runtime error |

On `POST /api/v1/documents/presign`, per-item `not_found` or `invalid_path` outcomes populate `BatchPresignItem { status, error }` inside a `200` `BatchPresignResponse` so one missing link in a batch does not discard valid signed URLs for sibling documents. Structural envelope errors (malformed JSON, `items.len() == 0`, `items.len() > 20`, body > 16 KiB) fail the whole request with `400` or `413`.

---

## Request flow and caching

```
  CloudFront (/api/*) + X-Origin-Verify header
         │
         ▼
  API Gateway HTTP API v2 (Payload v2)
         │
         ▼
  api-lambda::handler
    1. Constant-time verify X-Origin-Verify (403 on mismatch)
    2. Enforce body byte cap (413 if > 16 KiB)
    3. Route match (/api/v1/health | /index/status | /documents/presign)
    4. Deserialize & validate DTOs (portal-types)
    5. Call portal-core service:
         - index/status -> cached S3 manifest summary (10s TTL in Lambda RAM)
         - presign      -> S3 HeadObject(corpus/<path>)
                           -> cached RSA key from Secrets Manager (300s TTL)
                           -> CloudFrontSigner::sign_url()
    6. Serialize compact JSON or ErrorEnvelope (scrubbing Signature/secrets from logs)
```

In-memory Lambda execution-environment caches (strictly bounded TTLs via `Clock`):

- **Signing key & origin-verify cache (`SECRETS_CACHE_TTL_SECONDS = 300`):** Fetched from AWS Secrets Manager on cold start and refreshed after 5 minutes so key rotations take effect promptly without incurring per-request Secrets Manager API latency.
- **Manifest status cache (`INDEX_STATUS_CACHE_TTL_SECONDS = 10`):** Caches the parsed `IndexStatusResponse` from `index/manifest.osnm` for 10 seconds to match CloudFront's short manifest TTL while protecting S3 from redundant `GetObject` calls on `/api/v1/index/status`.

---

## Configuration (environment variables)

| Variable | Required | Notes |
|---|---|---|
| `CORPUS_BUCKET_NAME` | Yes | Private `CorpusDataBucket` name |
| `CLOUDFRONT_DOMAIN` | Yes | Public distribution hostname used in signed URLs (no scheme) |
| `CLOUDFRONT_KEY_PAIR_ID` | Yes | CloudFront public key ID inside the Trusted Key Group |
| `SIGNING_KEY_SECRET_ARN` | Yes | Secrets Manager ARN holding the PKCS#8 PEM RSA-2048 private key |
| `ORIGIN_VERIFY_SECRET_ARN` | Yes | Secrets Manager ARN holding the `X-Origin-Verify` shared secret |
| `SIGNED_URL_TTL_SECONDS` | No | Default `300`; validated at startup within `30..=900` |
| `RUST_LOG` | No | Default `info,portal_core=info,api_lambda=info` |

Startup fails fast with a clear diagnostic log if any required variable is missing or outside declared bounds.

---

## Implementation layout

```
crates/portal-types/src/
├── lib.rs               Public re-exports and compile-time limit assertions
├── path.rs              CorpusPath, S3ObjectKey, VersionHint validated newtypes
├── api.rs               HealthResponse, IndexStatusResponse, Presign*, BatchPresign*
├── indexer.rs           CorpusChangeEvent, RebuildMode, ManualRebuildRequest, RebuildReport
├── error.rs             ErrorCode, ErrorEnvelope
└── limits.rs            Declared named constants with units

crates/portal-core/src/
├── lib.rs               CoreError and public service exports
├── ports.rs             CorpusStore, IndexStorage, SigningKeyProvider, CacheInvalidator, Clock
├── signer.rs            CloudFrontSigner (custom policy JSON, RSA-SHA256, cf_base64)
├── presign_service.rs   Single & batch HeadObject + signing orchestration
└── status_service.rs    index/manifest.osnm parsing into IndexStatusResponse

crates/portal-aws/src/
├── lib.rs               AwsError -> CoreError conversions and adapter exports
├── s3_store.rs          S3CorpusStore and S3IndexStorage (conditional If-Match support)
├── secrets.rs           CachedSecretsProvider (RSA private key + X-Origin-Verify)
├── cloudfront.rs        CloudFrontInvalidator
└── clock.rs             SystemClock

crates/api-lambda/src/
├── main.rs              Bootstrap, env validation, lambda_http service startup
├── router.rs            HTTP method/path dispatch, origin-verify check, error mapping
└── config.rs            Typed ApiConfig validated at cold start
```

---

## Assumptions and open questions

**Assumptions**

- CloudFront's Trusted Key Group verifies `Hash-Algorithm=SHA256` custom-policy signed URLs generated with 2048-bit RSA keys and RSASSA-PKCS1-v1_5 padding.
- S3 `HeadObject` latency within the same AWS region is under 15 ms p95, keeping single and batch presign endpoints responsive under 50 ms warm.

**Decisions**

- *Verify existence via S3 `HeadObject` before minting signed URLs.* **Check S3 `corpus/<path>` before signing rather than blindly signing arbitrary paths.** Returns honest `404` (`not_found`) JSON errors and authoritative `content_length`/`etag` metadata instead of handing the browser a valid signature for a nonexistent S3 object.
- *Custom policy with RSA-2048 + SHA-256 (`Hash-Algorithm=SHA256`) over legacy RSA-SHA1 canned policy.* **Sign every `/corpus/*` URL with SHA-256 and a custom policy statement.** Avoids deprecated SHA-1 signatures while staying 100% pure Rust (`rsa` + `sha2`) under `#![forbid(unsafe_code)]`.
- *Batch presign endpoint (`POST /api/v1/documents/presign`) with partial-success items.* **Support signing up to 20 paths per request returning per-item statuses.** Lets the SPA prefetch metadata-adjacent documents or render multi-document excerpts cleanly without N sequential round trips or all-or-nothing batch failures.
- *Optional `?v=<version_hint>` query token included in signed policy and CloudFront cache key.* **Allow clients to pass the 16-hex BLAKE3 prefix from `okf-search-wasm` when requesting a signed URL.** Guarantees immediate cache invalidation at CloudFront edge whenever an S3 file changes and a new index publishes, while keeping unchanged files cached at edge across all users.

**Open questions**

- *Anonymous endpoint abuse protection.* Beyond CloudFront `X-Origin-Verify` and API Gateway default throttling, what sustained requests-per-second throttle ceiling should `infra/` configure on `/api/v1/documents/presign`?
