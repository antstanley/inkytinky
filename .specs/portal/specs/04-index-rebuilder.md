# 04 — S3 Change-Driven Index Rebuilder

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

This page specifies the Rust Indexer Lambda (`crates/indexer-lambda`, orchestrated in `crates/portal-core::indexer`) that keeps the online `okf-search` sharded index (`index/manifest.osnm` and `index/*.osns`) synchronized automatically whenever Markdown files change under `s3://<corpus-bucket>/corpus/`. It builds directly on `okf-search`'s `MemoryIndex` and `OSNM`/`OSNS` sharded snapshot engine (inspected in `/Users/stan/code/okf-search`).

---

## Responsibilities

1. Consume serialized S3 `ObjectCreated` and `ObjectRemoved` change batches for `corpus/*.md` and `index-state/scope.json` from `inkling-corpus-changes.fifo` (EventBridge → SQS FIFO) and direct operator `ManualRebuildRequest` invocations.
2. Enforce `CorpusIndexScope` (`index-state/scope.json`) to maintain a single canonical `okf-search` bundle (`BundleKey = "inkling"`) covering the Tier 3/4 critical-path subset (~818 documents: curated `article`, `github`, `papers`, `quantization` directories, `README.md`, and critical-path `notes/expanded/` and `notes/web/` paths; explicitly excluding monolithic `index.md`).
3. Perform fast incremental updates via `okf-search`'s `MemoryIndex` and `apply_batch` when a compatible prior generation exists under `index-state/`, falling back automatically to a sub-second scoped full rebuild when `index-state/scope.json` changes or prior state is absent/incompatible.
4. Export deterministic compressed `OSNM`/`OSNS` shards (`compression: deflate`, `include_deps: true`, `include_source_text: false`), upload only changed `.osns` buckets, commit `index-state/manifest.osnm` and `index/manifest.osnm` atomically with S3 `If-Match` preconditions, and retire replaced shards safely for delayed 24-hour S3 Lifecycle expiration.

This service does **not** own: mutating `corpus/*` source documents, indexing out-of-scope archival crawl files outside `CorpusIndexScope`, embedding raw Markdown source text inside public browser shards (`include_source_text` is always `false`), or serving interactive search queries.

---

## Event ingestion, scope filtering, and deduplication

`indexer-lambda` loads `index-state/scope.json` (`CorpusIndexScope`, bounded by `INDEX_SCOPE_BYTES_MAX = 1 MiB`) at the start of every invocation and accepts two payload shapes:

1. **SQS FIFO event batch (`SqsEvent`):** Contains `1..=10` EventBridge S3 event envelopes:
   - If any record targets `index-state/scope.json`, flag `scope_changed = true` and promote the invocation to `RebuildMode::Full`.
   - Ignore non-`.md` keys or keys outside `corpus/` with a structured `warn` log (never fail the batch for an unexpected prefix).
   - Evaluate `CorpusIndexScope::admits(relative_path)` (`exclude_paths` overrides `include_prefixes` and `include_paths`). Out-of-scope archival files increment `events_skipped_out_of_scope` and are skipped cleanly; if an entire SQS batch contains only out-of-scope archival changes and `scope_changed == false`, emit a no-op `RebuildReport` and return without writing S3 manifests.
   - Map `Object Created` → `CorpusChangeKind::Upsert` and `Object Deleted` → `CorpusChangeKind::Remove`, coalescing duplicate paths to the latest `(event_time, sequence_id)`.
   - **Verify live S3 state on upsert:** Before parsing an `Upsert`, fetch live bytes from S3 `corpus/<path>`. If S3 returns `NoSuchKey` (deleted after the event was emitted), convert the operation cleanly into `Remove`.
2. **Manual invoke (`ManualRebuildRequest`):** Triggered by operators or `scripts/sync-corpus.sh` (`{ "mode": "full", "reason": "...", "prune_retired_shards": true }`).

---

## Incremental vs full rebuild flow

```
  Load `index-state/scope.json` (CorpusIndexScope)
         │
         ▼
  Filter & Deduplicate Batch (or ManualRebuildRequest)
         │  (zero in-scope changes & !scope_changed -> early return no-op)
         ▼
  Read `index-state/manifest.osnm` (+ capture ETag)
         │
         ├─ `scope.json` changed / Missing / Corrupt / `incompatible_index` /
         │  Manual `mode == "full"` / In-scope keys > FULL_REBUILD_THRESHOLD
         │  ─────────────────────────────────────────────────────────────► [SCOPED FULL REBUILD]
         │                                                                 1. Enumerate admitted keys:
         │                                                                    ListObjectsV2 per include_prefix
         │                                                                    + explicit include_paths
         │                                                                    - exclude_paths (assert <= INDEX_SCOPE_DOCS_MAX)
         │                                                                 2. Bounded parallel GetObject (32)
         │                                                                 3. Fresh MemoryIndex + replace_bundle
         │
         └─ Prior manifest compatible & in-scope batch <= FULL_REBUILD_THRESHOLD
            ─────────────────────────────────────────────────────────────► [INCREMENTAL UPDATE]
                                                                           1. Hydrate MemoryIndex from:
                                                                              - index-state/manifest.osnm
                                                                              - index/{meta,regions}-*.osns
                                                                              - index-state/deps-*.osns
                                                                           2. Fetch live S3 bytes for Upserts
                                                                           3. Build MutationOp batch
                                                                              (UpsertDocument / RemoveDocument)
                                                                           4. index.apply_batch(ops)
                                        │
                                        ▼
                       Export Sharded Snapshot (`okf-search`)
                       compression: Deflate, target_shard_raw_bytes: 2 MiB,
                       include_deps: true, include_source_text: false
                       (Tier 3/4 empirical: 26.69 MiB raw / 256 MiB cap, 2 buckets)
                                        │
                                        ▼
                       Project Public vs Private Manifests
                       · Public:  meta + regions -> index/manifest.osnm (~1.7 KiB)
                       · Private: meta + regions + deps -> index-state/manifest.osnm
                                        │
                                        ▼
                       Diff Shards Against Previous Manifest
                       (skip S3 PutObject when `descriptor.file` + `blake3` unchanged)
                                        │
                                        ▼
                 1. Upload ONLY new `index/{meta,regions}-*.osns`
                    (Cache-Control: public, max-age=31536000, immutable)
                 2. Upload ONLY new `index-state/deps-*.osns`
                 3. Conditional PutObject `index-state/manifest.osnm`
                    (If-Match: prior_etag | If-None-Match: "*")
                 4. Conditional PutObject `index/manifest.osnm`
                    (Cache-Control: no-cache, must-revalidate;
                     If-Match: prior_public_etag | If-None-Match: "*")
                 5. Trigger CloudFront invalidation for `/index/manifest.osnm`
                 6. Tag replaced `.osns` shards with `retired=true` (24h S3 Lifecycle expiry)
                 7. Emit structured `RebuildReport`
```

### Key invariants and correctness guarantees

- **Zero raw source exposure in public shards:** `ShardedSnapshotOptions.include_source_text` is unconditionally `false`. Public `index/*.osns` shards contain only parsed OKF metadata, relation edges, and tokenized `SourceRegion` windows — never full raw Markdown documents.
- **Deterministic hash-bucket reuse:** Because `okf-search` partitions documents by `BLAKE3(bundle_key || 0x00 || relative_path) % shard_count`, editing one Markdown file mutates exactly **one** `meta` shard, **one** `regions` shard, and **one** `deps` shard (unless `shard_count` crosses a power-of-two threshold). All untouched shards keep identical BLAKE3 filenames and are skipped during S3 upload.
- **Upload-before-pointer atomicity:** Every new `.osns` shard referenced by the new manifest is durably written to S3 *before* `index/manifest.osnm` is updated. No browser fetching `index/manifest.osnm` can ever observe a dangling shard reference.
- **Optimistic write serialization (paired assertion):** In addition to SQS FIFO's single `MessageGroupId = "corpus-index"`, committing `index-state/manifest.osnm` and `index/manifest.osnm` attaches S3 `If-Match: <prior_etag>` (or `If-None-Match: *` when initializing from empty). If an out-of-band writer updated the manifest concurrently, S3 rejects the commit with `412 Precondition Failed`, `indexer-lambda` returns `CoreError::Conflict`, and SQS retries the batch cleanly against the newer manifest.
- **Public manifest derivation:** `index/manifest.osnm` is derived from the exported `ShardManifest` by filtering `shards` to `role == Meta || role == Regions` and re-serializing JSON, guaranteeing `shard_count`, `counts`, `coverage`, `versions`, and every `meta`/`regions` BLAKE3 descriptor match `index-state/manifest.osnm` identically.
- **Non-blocking CloudFront invalidation:** After `index/manifest.osnm` commits, `indexer-lambda` requests a single-path CloudFront invalidation for `/index/manifest.osnm`. Because `/index/manifest.osnm` also carries `Cache-Control: no-cache, must-revalidate` and a 10s default CDN TTL, an invalidation throttle logs a warning without rolling back the committed generation.
- **Safe delayed shard GC:** Replaced `.osns` shards (present in the prior manifest but absent from the new manifest) are tagged `retired=true` via S3 `PutObjectTagging`. S3 Lifecycle expires tagged shards after 24 hours so browsers already hydrating the prior manifest never encounter mid-download 404s. If a previously retired shard hash reappears (for example, after reverting a file edit), uploading/checking removes the `retired` tag before committing the manifest.

---

## Admission rules and failure handling

- **Admitted files:** Regular UTF-8 `.md` files under `corpus/` matching `CorpusIndexScope` with byte length `<= CORPUS_DOCUMENT_BYTES_MAX` (4 MiB), up to `INDEX_SCOPE_DOCS_MAX` (`2,500`) admitted documents per generation.
- **Direct scoped enumeration:** On a scoped full rebuild, `indexer-lambda` enumerates `ListObjectsV2` only under each prefix in `include_prefixes` plus direct `GetObject` on `include_paths` (skipping missing optional paths with a warning) rather than scanning all 23,813 S3 archive keys.
- **Invalid UTF-8 or oversized files:** Files exceeding 4 MiB or failing UTF-8 validation emit a structured error diagnostic, are excluded from the `MemoryIndex` batch (removed if previously indexed), and do **not** poison the SQS FIFO queue indefinitely.
- **Transient AWS failures and DLQ:** S3 throttling, 5xx errors, or `412 Precondition Failed` conflicts return an error from `indexer-lambda` so SQS FIFO retries the message up to `SQS_MAX_RECEIVE_COUNT` (5 attempts) before moving poisoned batches to `inkling-corpus-changes-dlq.fifo` and firing a CloudWatch alarm.
- **Partial batch reporting:** For SQS FIFO, returning the first failed message ID in `batchItemFailures` preserves strict FIFO ordering for all subsequent messages in the batch.

---

## Configuration (environment variables)

| Variable | Required | Notes |
|---|---|---|
| `CORPUS_BUCKET_NAME` | Yes | Private `CorpusDataBucket` name |
| `CLOUDFRONT_DISTRIBUTION_ID` | Yes | Distribution ID for `/index/manifest.osnm` invalidation |
| `BUNDLE_KEY` | No | Default `"inkling"` |
| `FULL_REBUILD_BATCH_THRESHOLD` | No | Default `200` coalesced keys; validated `1..=1000` |
| `S3_FETCH_CONCURRENCY` | No | Default `32`; validated `1..=64` |
| `S3_UPLOAD_CONCURRENCY` | No | Default `16`; validated `1..=32` |
| `RUST_LOG` | No | Default `info,portal_core=info,indexer_lambda=info` |

---

## Implementation layout

```
crates/portal-core/src/
├── scope.rs             CorpusIndexScope loader, admission predicate, and bounds assertions
├── indexer.rs           RebuildOrchestrator: incremental hydrate, scoped full rebuild, coalescing
├── manifest_diff.rs     ShardDescriptor BLAKE3 diffing, public manifest projection, retired list
└── event_decode.rs      EventBridge S3 event normalization and CorpusPath filtering

crates/indexer-lambda/src/
├── main.rs              Bootstrap, env validation, lambda_runtime dispatch
├── handler.rs           Discriminates SqsEvent vs ManualRebuildRequest, builds partial failure response
└── config.rs            Typed IndexerConfig validated at cold start
```

---

## Assumptions and open questions

**Assumptions**

- `okf-search` (`default-features = false`) compiles cleanly for `aarch64-unknown-linux-gnu` with zero native C dependencies (`pulldown-cmark`, `blake3`, `miniz_oxide`).
- Observed empirical baseline on the Tier 3/4 critical-path corpus (`818` `.md` files = `2.44 MiB` raw Markdown: `README.md`, `1` article, `6` github, `20` papers, `7` quantization, `313` relevant `notes/expanded/`, `27` curated `notes/web/`, `443` relevant `notes/web/sol/`; excluding monolithic `index.md`):
  - `MemoryIndex::replace_bundle` completed in `0.19 s` (`817` concepts, `1,090` sections, `13,829` edges, `12,704` occurrences).
  - Public sharded export (`meta + regions`, `deflate`, `2` buckets): `19.07 MiB` raw JSON / `2.64 MiB` compressed (`meta` = `2.06 MiB`, `regions` = `0.58 MiB`, `manifest.osnm` = `1.7 KiB`).
  - Indexer state export (`meta + regions + deps`, `deflate`): `26.69 MiB` raw JSON / `3.33 MiB` compressed — roughly `10x` below `okf-search`'s `256.00 MiB` `SNAPSHOT_BYTES_MAX` ceiling with zero upstream `okf-search` changes required.
  - Provisioning `indexer-lambda` at `1,024 MiB` ARM64 RAM and `60 s` timeout covers both incremental and full scoped rebuilds with substantial headroom up to `INDEX_SCOPE_DOCS_MAX = 2,500`.

**Decisions**

- *Explicit `CorpusIndexScope` manifest (`index-state/scope.json`) for Tier 3/4 indexing.* **Drive index membership from a versioned JSON scope manifest (auto-admitting curated directories plus explicit Tier 3/4 paths and excluding monolithic `index.md`).** Lets S3 hold the full 23,813-document corpus for signed-URL reading while keeping browser shards at `2.64 MiB`, rebuilds at `0.19 s`, and `indexer-lambda` RAM at `1,024 MiB`.
- *Private `index-state/` prefix for `scope.json`, `deps-*.osns`, and indexer manifest.* **Store scope configuration, `deps` shards, and the full manifest under private `index-state/` while publishing only `meta` and `regions` under `index/`.** Keeps browser downloads lean and hides internal extraction-fact caches from public CDN paths while enabling single-bucket incremental updates in Lambda.
- *S3 `If-Match` conditional commits alongside SQS FIFO serialization.* **Enforce S3 ETag preconditions on every manifest write in addition to single-group FIFO ordering.** Provides defense-in-depth (Tiger Style paired assertions) against manual full-rebuild invocations overlapping an SQS batch.
- *Tag-based 24-hour shard retirement over synchronous deletion.* **Tag displaced `.osns` objects `retired=true` and let S3 Lifecycle expire them after 24 hours.** Prevents in-flight browser hydrations from failing with 404s during rolling index updates and simplifies retry idempotency.

**Open questions**

- *Deduplicating near-identical `notes/web/sol/` pages in `config/index-scope.json`.* The 818-doc Tier 3/4 RRF output includes 443 `notes/web/sol/` pages with several near-duplicate scrapes (such as six separate "KV Cache Offloading" pages) — should the generator script deduplicate identical titles or canonical URLs within `notes/web/sol/` when emitting `config/index-scope.json`?
