# 01 — Domain Model

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

This page defines the canonical domain entities, path and key addressing scheme, relationships, operational lifecycles, and required query patterns for the Inkling Research Portal across its Rust backend (`api-lambda`, `indexer-lambda`) and SvelteKit 3 SPA (`apps/web`). The authoritative wire and storage shapes live in [`canonical-types.schema.json`](canonical-types.schema.json), which `$ref`s shared primitives in [global `canonical-types.schema.json`](../../canonical-types.schema.json).

OKF document, concept, section, source citation, and search envelope types (`SearchRequest`, `SearchResult`, `LookupResult`, `RelationsResult`, `ShardManifest`) are owned by `okf-search` and consumed unchanged rather than redefined here.

---

## Path and key scheme

The portal uses deterministic path-based identifiers aligned directly with `okf-search` and S3 object keys rather than synthetic random UUIDs for corpus files.

```
Canonical BundleKey:   "inkling"
Canonical CorpusPath:  <relative_path>          e.g. notes/article/inkling-ikv.md
S3 Corpus Key:         corpus/<relative_path>   e.g. corpus/notes/article/inkling-ikv.md
CloudFront Signed URL: https://<host>/corpus/<percent-encoded-path>?v=<hash16>&Policy=...&Signature=...&Key-Pair-Id=...&Hash-Algorithm=SHA256
S3 Public Index Key:   index/<file>             e.g. index/manifest.osnm, index/meta-00-<hash16>.osns
S3 Private State Key:  index-state/<file>       e.g. index-state/scope.json, index-state/manifest.osnm, index-state/deps-00-<hash16>.osns
```

Validation invariants enforced at every boundary (`portal-types`, `api-lambda`, `indexer-lambda`, `apps/web`):

- `CorpusPath` must match global `RelativePath` (no leading `/`, no `\`, no `//`, no `.` or `..` segments, no ASCII control bytes, length `1..=1024` bytes) and must end with `.md` (case-sensitive lowercase).
- S3 keys outside `corpus/` or without `.md` suffix are never admitted as corpus documents and never presigned by `api-lambda`.
- Request and trace correlation IDs use AWS Lambda `request_id` strings; index generations use `okf-search` `GenerationId` strings (`g-<epoch>-<pid>-<seq>` or deterministic indexer generation IDs).

---

## Entities

### `CorpusPath`

A validated POSIX relative path to one OKF v0.2 Markdown document inside the `"inkling"` bundle (for example, `index.md` or `notes/papers/kvcomm.md`). Rejects traversal, backslashes, leading slashes, and non-`.md` extensions at deserialization time.

### `S3ObjectKey`

A canonical S3 object key scoped strictly to one of the three managed prefixes inside the corpus-data bucket: `corpus/<CorpusPath>`, `index/<filename>`, or `index-state/<filename>`.

### `VersionHint`

A 16-character lowercase hexadecimal prefix derived from `okf-search`'s `DocumentRecord.source_hash` (`blake3:<64-hex>`). Passed optionally as `?v=<VersionHint>` on presign requests and included in CloudFront's `/corpus/*` cache key and custom policy to prevent stale edge reads after corpus edits.

### `CorpusDocumentMeta`

Metadata observed by the backend from S3 `HeadObject` or `ListObjectsV2` for one corpus Markdown object.

Carries:

- `bundle_key` — `BundleKey` (always `"inkling"` in single-bundle mode)
- `relative_path` — `CorpusPath`
- `s3_key` — `S3ObjectKey` under `corpus/`
- `etag` — non-empty S3 entity tag string (quotes normalized)
- `byte_len` — `Bytes` (bounded by `CORPUS_DOCUMENT_BYTES_MAX`)
- `last_modified` — `Timestamp` (RFC 3339 UTC)
- `source_hash` — optional `ContentHash` (`blake3:<64-hex>`) when computed or read from object metadata

### `IndexVersionSummary`

Compact mirror of `okf-search`'s `VersionVector` fields surfaced in public index status responses so clients can diagnose compatibility before fetching shards.

Carries:

- `okf_profile` — non-empty string (`"0.2"`)
- `parser_extraction` — unsigned integer
- `metadata_policy` — unsigned integer
- `analyzer_chunker` — unsigned integer
- `snapshot_format` — unsigned integer
- `wire_schema` — unsigned integer

### `IndexStatusResponse`

Public summary returned by `GET /api/v1/index/status`, derived from `index/manifest.osnm` in S3.

Carries:

- `manifest_url` — relative same-origin path (`"/index/manifest.osnm"`)
- `manifest_etag` — S3 ETag of the active `index/manifest.osnm`
- `generation_id` — non-empty generation identifier recorded in S3 object metadata or manifest digest
- `published_at` — `Timestamp` (`LastModified` of `index/manifest.osnm`)
- `shard_count` — power-of-two bucket count (`1..=256`)
- `meta_shards` — unsigned integer count of `meta` shards in the public manifest
- `regions_shards` — unsigned integer count of `regions` shards in the public manifest
- `document_count` — total indexed OKF documents reported by `ShardManifest.counts`
- `concept_count` — total indexed concepts reported by `ShardManifest.counts`
- `versions` — `IndexVersionSummary`

### `HealthResponse`

Liveness response returned by `GET /api/v1/health`.

Carries:

- `status` — literal `"ok"`
- `service` — non-empty service identifier (`"inkling-portal-api"`)
- `version` — non-empty crate build version string
- `checked_at` — `Timestamp`

### `PresignRequest`

Request to mint a short-lived CloudFront signed URL for one corpus document. Used as query parameters on `GET /api/v1/documents/presign` and as an element inside `BatchPresignRequest.items`.

Carries:

- `path` — `CorpusPath`
- `version_hint` — optional 16-character lowercase hex string (prefix of `DocumentRecord.source_hash` from `okf-search-wasm`) appended as `?v=<version_hint>` for immutable edge cache busting

### `PresignResponse`

Minted CloudFront signed URL and S3 metadata for one verified corpus document.

Carries:

- `path` — `CorpusPath`
- `url` — `Url` pointing to `https://<distribution-host>/corpus/<percent-encoded-path>?...` with CloudFront custom-policy signature parameters (`Policy`, `Signature`, `Key-Pair-Id`, `Hash-Algorithm=SHA256`)
- `expires_at` — `Timestamp` when the CloudFront signature expires
- `ttl_seconds` — `Seconds` lifetime granted (`<= SIGNED_URL_TTL_SECONDS_MAX`)
- `content_length` — `Bytes` reported by S3 `HeadObject`
- `etag` — S3 ETag string of the verified object
- `version_hint` — optional 16-character lowercase hex string echoed when supplied

### `BatchPresignRequest`

Request body for `POST /api/v1/documents/presign` minting signed URLs for multiple documents in one HTTP round trip (for example, preloading top search results or linked notes).

Carries:

- `items` — non-empty array of `PresignRequest` (`1..=PRESIGN_BATCH_ITEMS_MAX`)

### `BatchPresignItem`

Per-document result inside `BatchPresignResponse`.

Carries:

- `path` — `CorpusPath`
- `status` — enum: `"ok"` | `"not_found"` | `"invalid_path"`
- `signed` — optional `PresignResponse` (present iff `status == "ok"`)
- `error` — optional `ErrorEnvelope` (present iff `status != "ok"`)

### `BatchPresignResponse`

Response payload for `POST /api/v1/documents/presign`.

Carries:

- `items` — ordered array of `BatchPresignItem` matching request order
- `issued_at` — `Timestamp`

### `CorpusIndexScope`

Versioned admission manifest stored in-repo at `config/index-scope.json` and synced to S3 `index-state/scope.json`, defining which documents under S3 `corpus/` are indexed into the online Tier 3/4 browser `okf-search` shards while leaving the full 23,813-document corpus readable via signed URLs.

Carries:

- `schema_version` — literal `1`
- `bundle_key` — `BundleKey` (`"inkling"`)
- `include_prefixes` — ordered array of normalized directory prefixes whose `.md` files are automatically admitted (for example, `["notes/article/", "notes/github/", "notes/papers/", "notes/quantization/"]`)
- `include_paths` — ordered array of explicit `CorpusPath` values admitted outside `include_prefixes` (for example, `README.md` plus the Tier 3/4 critical-path `notes/expanded/` and `notes/web/` paths)
- `exclude_paths` — ordered array of explicit `CorpusPath` values excluded even if matched above (always including `index.md`)
- `generated_at` — `Timestamp`
- `selection_method` — `NonEmptyString` describing how the allowlist was produced (for example, `"okf-search 12-facet RRF + seed relation traversal (Tier 3/4)"`)

Admission precedence is deterministic: `exclude_paths` overrides `include_prefixes` and `include_paths`.

### `CorpusChangeKind` and `CorpusChangeEvent`

Normalized representation of one S3 corpus mutation extracted from EventBridge → SQS FIFO messages by `indexer-lambda`.

`CorpusChangeKind` is an enum: `"upsert"` | `"remove"`.

`CorpusChangeEvent` carries:

- `kind` — `CorpusChangeKind`
- `s3_key` — `S3ObjectKey` under `corpus/`
- `relative_path` — `CorpusPath`
- `etag` — optional S3 ETag string (present on `"upsert"`, absent on `"remove"`)
- `event_time` — `Timestamp`
- `sequence_id` — non-empty EventBridge event ID or SQS message ID for traceability

### `RebuildMode`, `ManualRebuildRequest`, and `RebuildReport`

Control and observability types for `indexer-lambda`.

`RebuildMode` is an enum: `"incremental"` | `"full"`.

`ManualRebuildRequest` carries:

- `mode` — `RebuildMode` (typically `"full"`)
- `reason` — `NonEmptyString` explaining why the operator triggered the rebuild
- `prune_retired_shards` — boolean controlling whether eligible expired retired shards are swept after commit

`RebuildReport` carries:

- `mode` — `RebuildMode`
- `generation_id` — non-empty string identifying the newly committed manifest generation
- `previous_manifest_etag` — optional S3 ETag of the replaced `index-state/manifest.osnm`
- `new_manifest_etag` — S3 ETag of the committed `index/manifest.osnm`
- `events_received` — unsigned integer count of raw SQS records processed
- `events_skipped_out_of_scope` — unsigned integer count of corpus events ignored because their `CorpusPath` is outside `CorpusIndexScope`
- `documents_upserted` — unsigned integer count of `.md` files parsed and upserted
- `documents_removed` — unsigned integer count of `.md` files removed
- `shards_written` — unsigned integer count of new `.osns` shards uploaded
- `shards_reused` — unsigned integer count of unchanged `.osns` shards skipped
- `shards_retired` — unsigned integer count of replaced shards marked for delayed GC
- `document_count` — total documents in the published generation
- `duration_ms` — unsigned integer execution wall duration
- `completed_at` — `Timestamp`

### `HydrationStage`, `WorkerRpcRequest`, and `WorkerRpcResponse`

Browser-internal RPC contract between the SvelteKit 3 UI thread and the dedicated `okf-search-wasm` Web Worker.

`HydrationStage` is an enum: `"idle"` | `"loading_manifest"` | `"meta_ready"` | `"regions_ready"` | `"error"`.

`WorkerRpcRequest` carries:

- `id` — monotonic unsigned integer request correlation ID
- `op` — enum: `"init_index"` | `"reload_index"` | `"lookup"` | `"search"` | `"relations"` | `"status"` | `"diagnostics"` | `"dispose"`
- `payload` — operation-specific object matching `okf-search-wasm` request types or `{ manifest_url, concurrency }`

`WorkerRpcResponse` carries:

- `kind` — enum: `"stage_update"` | `"ok"` | `"error"`
- `id` — optional unsigned integer matching `WorkerRpcRequest.id` (absent on unsolicited `stage_update` broadcasts)
- `stage` — optional `HydrationStage` (present on `"stage_update"`)
- `loaded_shards` / `total_shards` — optional unsigned integers for progress reporting
- `data` — optional operation result payload (present on `"ok"`)
- `error` — optional `ErrorEnvelope` (present on `"error"`)

---

## Relationships

```
  S3 Corpus Object (corpus/<CorpusPath>)
         │ 1
         │ indexed into (1 bucket by BLAKE3(bundle_key, path) % shard_count)
         ▼ 1
  okf-search DocumentRecord  ───────────►  IndexStatusResponse (manifest.osnm)
    (meta-*.osns + regions-*.osns)                │ 1
         │ 1                                      │ describes
         │ verified via source_hash               ▼ *
         │                                  OSNS Shards (immutable by BLAKE3)
         ▼ 0..*
  PresignRequest ──► api-lambda (HeadObject + CF Sign) ──► PresignResponse
                                                                  │
                                                                  │ GET /corpus/*
                                                                  ▼
                                                     Browser Markdown Reader
```

---

## Lifecycles and state machines

### Corpus mutation to published online index

```
  [S3 corpus/*.md or index-state/scope.json Put/Delete]
               │
               ▼
  [EventBridge Rule] ──► [SQS FIFO (MessageGroupId: "corpus-index")]
                                    │
                                    ▼
                     [indexer-lambda: Load index-state/scope.json
                      & Filter/Deduplicate In-Scope Keys]
                                    │
                  ┌─────────────────┴─────────────────┐
                  │ in-scope <= threshold &           │ scope.json changed / missing /
                  │ compatible prior state            │ incompatible / > threshold / manual full
                  ▼                                   ▼
          [Incremental Hydrate]                [Full Scoped S3 Fetch]
       (meta + regions + deps)                 (ListObjectsV2 + Scope Filter)
                  │                                   │
                  ▼                                   ▼
       [okf-search apply_batch]               [okf-search fresh build]
                  └─────────────────┬─────────────────┘
                                    ▼
                 [Export OSNM + meta/regions/deps OSNS]
                                    │
                                    ▼
              [Upload Only Changed Shards (diff by BLAKE3)]
                                    │
                                    ▼
        [Atomic Commit: index-state/manifest.osnm (If-Match),
         then index/manifest.osnm (If-Match)]
                                    │
                                    ▼
           [Tag Replaced Shards retired=true (24h S3 GC)]
```

### Browser hydration and document retrieval

```
  [idle] ──► [loading_manifest] ──► [meta_ready] ──► [regions_ready]
                    │                     │                  │
                    └────── (fatal) ──────┴─────► [error] ◄──┘

  Document View:
  [route /doc/<path>] ──► [Worker lookup(path) -> metadata + optional source_hash]
                                  │
                                  ▼
                   [GET /api/v1/documents/presign?path=...&v=<optional hash16>]
                                  │
                                  ▼
                   [GET CloudFront Signed URL -> raw UTF-8 Markdown]
                                  │
                     ┌────────────┴────────────────┐
              (indexed: has source_hash)     (archival: lookup miss)
                     │                             │
                     ▼                             ▼
        [Verify BLAKE3 == source_hash]     [Parse GFM + DOMPurify +
             ┌───────┴───────┐              "Archival document" banner]
        (match)         (mismatch)
             ▼               ▼
     [Render verified]  [Withhold body +
                         reload prompt]
```

---

## Required query patterns

| Query | Owner | Access pattern |
|---|---|---|
| Full-text / metadata / faceted OKF search | Browser (`okf-search-wasm`) | In-Worker `search()` over resident `meta` + `regions` shards |
| Exact path, title, concept key, or resource lookup | Browser (`okf-search-wasm`) | In-Worker `lookup()` over `meta` shards (interactive at Stage 1) |
| Incoming and outgoing authored links/citations | Browser (`okf-search-wasm`) | In-Worker `relations()` over `meta` shards (`depth = 1..=2`) |
| Published index health and generation metadata | `api-lambda` | `S3 GetObject` on `index/manifest.osnm` (cached briefly in Lambda memory) |
| Verify existence and mint signed URL for 1..20 docs | `api-lambda` | `S3 HeadObject` on `corpus/<path>` + in-memory RSA-SHA256 CloudFront signing |
| Hydrate prior index generation for incremental update | `indexer-lambda` | `S3 GetObject` on `index-state/manifest.osnm` + parallel `GetObject` on shards |
| Full corpus enumeration on clean rebuild | `indexer-lambda` | Paginated `S3 ListObjectsV2` on `corpus/` + bounded parallel `GetObject` |

---

## Assumptions and open questions

**Assumptions**

- All indexed corpus Markdown files belong to a single canonical `okf-search` bundle key (`"inkling"`) matching the repository root (`README.md` and admitted `notes/**/*.md` files under `CorpusIndexScope`), while all 23,813 `.md` files remain stored under S3 `corpus/`.
- S3 object ETags change on every overwrite of `index/manifest.osnm` and `index-state/manifest.osnm`, making S3 conditional `If-Match` reliable for optimistic write protection.

**Decisions**

- *Path-based document identity over synthetic UUIDs.* **Identify corpus documents by normalized `CorpusPath` (`notes/article/inkling-ikv.md`) rather than minting a parallel UUID table.** Keeps SPA routes human-readable and bookmarkable, matches `okf-search`'s `(bundle_key, relative_path)` key directly, and avoids introducing a database tier (DynamoDB/RDS) solely for ID mapping.
- *Single canonical bundle key (`"inkling"`).* **Register all S3 `corpus/**/*.md` documents under `BundleKey = "inkling"`.** Reflects the single-corpus structure of `inkling-research-graph` while keeping `bundle_key` explicit in wire types so additional bundles can join later without schema breaks.
- *Client-side BLAKE3 verification via `source_hash`.* **Cross-check Markdown bytes downloaded from CloudFront signed URLs against `DocumentRecord.source_hash` from `okf-search-wasm`.** Detects momentary index/S3 skew during an in-progress rebuild and prevents rendering prose that contradicts the indexed citations or frontmatter.

**Open questions**

- *Optional `source_hash` S3 user metadata.* Should corpus upload scripts attach `x-amz-meta-blake3` to S3 `corpus/` objects so `api-lambda` can return `source_hash` from `HeadObject` without reading the body, or is browser verification against `okf-search-wasm`'s `DocumentRecord.source_hash` sufficient?
