# 02 — Cloud Topology and Infrastructure as Code

**Status:** Draft · **Date:** 2026-12-05 · **Owner:** Ant Stanley · **Scope:** portal

This page specifies the AWS cloud topology, single-distribution Amazon CloudFront routing, S3 bucket isolation, event-driven indexing pipeline, IAM least-privilege boundaries, and AWS CDK (TypeScript) layout under `infra/`. It realizes the system shape introduced in [00-overview.md](00-overview.md) and the cross-cutting security rules in [architecture-principles.md](../../architecture-principles.md).

---

## Responsibilities

1. Provision one Amazon CloudFront distribution unifying static SPA delivery (`/*`), public sharded `okf-search` index delivery (`/index/*`), signed-URL-only corpus Markdown delivery (`/corpus/*`), and the Rust HTTP API (`/api/*`).
2. Enforce strict private S3 buckets (`BlockPublicAccess.BLOCK_ALL`, TLS-only policies, SSE-S3 encryption) reachable exclusively via CloudFront Origin Access Control (OAC) or narrow Lambda IAM roles.
3. Route S3 `corpus/*.md` mutations deterministically through Amazon EventBridge into an Amazon SQS FIFO queue (plus Dead-Letter Queue) feeding `indexer-lambda`.
4. Manage the CloudFront Trusted Key Group public key, Secrets Manager references for the signing RSA-2048 private key and `X-Origin-Verify` token, and least-privilege IAM policies.

This subsystem does **not** own: generating or committing RSA private keys inside Git/CDK code (private keys are provisioned out-of-band into Secrets Manager), corpus authoring, or custom WAF bot-management rules unless explicitly enabled.

---

## Single CloudFront distribution routing

All viewer traffic enters one HTTPS-only CloudFront distribution (`HTTP/2` and `HTTP/3` enabled, `TLSv1.2_2021` minimum). Path-pattern precedence routes each tier to its dedicated origin without CORS overhead.

| Precedence | Path pattern | Origin | Viewer access | Cache policy | Edge function / notes |
|---|---|---|---|---|---|
| 1 | `/api/*` | API Gateway HTTP API v2 (`api-lambda`) | Public HTTPS (`GET`, `HEAD`, `OPTIONS`, `POST`) | Caching disabled (`Managed-CachingDisabled`); forward all query strings and `Content-Type` | Injects custom origin header `X-Origin-Verify`; `OriginRequestPolicy` excludes `Host` overwrite |
| 2 | `/index/manifest.osnm` | Corpus S3 bucket (OAC) | Public HTTPS (`GET`, `HEAD`) | Short TTL (`min 0s`, `default 10s`, `max 60s`), honor origin `Cache-Control` | Enables rapid discovery of new index generations; optionally invalidated by `indexer-lambda` |
| 3 | `/index/*.osns` | Corpus S3 bucket (OAC) | Public HTTPS (`GET`, `HEAD`) | Long TTL (`min 86400s`, `default 31536000s`, `max 31536000s`) | Content-addressed BLAKE3 shard filenames; immutable caching (`Compression: disabled` since `.osns` is already deflated) |
| 4 | `/corpus/*` | Corpus S3 bucket (OAC) | **Trusted Key Group required** (`GET`, `HEAD`) | Custom policy: cache key includes query parameter `v` only; CloudFront strips `Policy`/`Signature`/`Key-Pair-Id`/`Hash-Algorithm` automatically (`default 86400s`, `max 31536000s`, gzip/brotli enabled) | Unsigned or expired requests rejected at edge with HTTP `403` before reaching S3 |
| 5 (default) | `/*` | Web Assets S3 bucket (OAC) | Public HTTPS (`GET`, `HEAD`) | Managed caching (`/_app/immutable/*` long-lived immutable; `index.html` and `sw.js` `no-cache`) | Viewer-request **CloudFront Function** rewrites extensionless SPA routes to `/index.html` |

### Default-behavior SPA rewrite function (no global 404 masking)

Distribution-wide `CustomErrorResponses` (`404 → /index.html` HTTP 200) are **forbidden** because they intercept genuine 404/403 responses from `/api/*`, `/index/*`, and `/corpus/*`. Instead, a CloudFront Function (`viewer-request`, JavaScript runtime 2.0) attaches exclusively to the default (`/*`) SPA behavior:

```
  Incoming URI on default behavior (*)
        │
        ├─ URI starts with "/_app/" or ends with a static asset extension
        │  (.js, .css, .wasm, .svg, .png, .ico, .json, .webmanifest, .txt, .map)
        │  ──► pass through unchanged (missing assets return honest S3 404)
        │
        ├─ URI starts with "/doc/" (e.g. /doc/notes/article/inkling-ikv.md)
        │  ──► rewrite uri to "/index.html" (SPA route containing ".md" segment!)
        │
        └─ Any other extensionless path (/, /search, /relations, /about)
           ──► rewrite uri to "/index.html"
```

Note the explicit `/doc/` rule: because corpus paths end in `.md`, a naive "rewrite only if no dot in last segment" function would fail on deep links like `/doc/notes/article/inkling-ikv.md`. Explicitly rewriting `/doc/*` to `/index.html` keeps deep document URLs clean and bookmarkable while preserving honest 404s for missing static JS/CSS/WASM assets.

### Security response headers policy

All behaviors attach a CloudFront `ResponseHeadersPolicy` setting:

- `Strict-Transport-Security: max-age=63072000; includeSubDomains`
- `X-Content-Type-Options: nosniff`
- `Referrer-Policy: strict-origin-when-cross-origin`
- `X-Frame-Options: DENY`
- `Content-Security-Policy` on SPA `/*` permitting `'self'`, `'wasm-unsafe-eval'` (required for WebAssembly instantiation in strict browsers), `worker-src 'self'`, `connect-src 'self'`, `img-src 'self' data:`, and `style-src 'self' 'unsafe-inline'` (or strict nonce/hash if SvelteKit builds without inline styles).

---

## S3 bucket layout and lifecycle

Two private S3 buckets isolate static SPA deployments from corpus and index data.

| Bucket | Logical ID | Prefixes | Versioning & lifecycle |
|---|---|---|---|
| Web Assets | `WebAssetsBucket` | `index.html`, `sw.js`, `_app/immutable/*`, `favicon.*` | Versioning disabled (rebuilt deterministically from source); deployed with `Cache-Control: no-cache` on `index.html`/`sw.js` and `public, max-age=31536000, immutable` on `_app/immutable/*` |
| Corpus & Index | `CorpusDataBucket` | `corpus/**/*.md`, `index/manifest.osnm`, `index/*.osns`, `index-state/scope.json`, `index-state/manifest.osnm`, `index-state/deps-*.osns` | S3 Versioning enabled on `corpus/` (protects against accidental deletes); EventBridge notifications enabled; S3 Lifecycle rule expires objects under `index/` and `index-state/` tagged `retired=true` after 1 day (24 hours) |

Access guarantees:

- `index-state/*` has **no** CloudFront behavior and is explicitly denied in the CloudFront OAC bucket policy statement (`Condition` or scoped `Resource` limited strictly to `arn:aws:s3:::<corpus-bucket>/index/*` and `arn:aws:s3:::<corpus-bucket>/corpus/*`).
- The OAC bucket policy grants CloudFront `s3:GetObject` only with `AWS:SourceArn` matching the exact CloudFront distribution ARN.

---

## Event-driven indexing topology

```
  S3 CorpusDataBucket (EventBridge enabled)
         │
         │ EventBridge Rule:
         │   source: "aws.s3"
         │   detail-type: ["Object Created", "Object Deleted"]
         │   detail.bucket.name == CorpusDataBucket
         │   (detail.object.key prefix "corpus/" AND suffix ".md")
         │     OR (detail.object.key == "index-state/scope.json")
         ▼
  SQS FIFO Queue: inkling-corpus-changes.fifo
         │   MessageGroupId: "corpus-index" (static, single writer serialization)
         │   ContentBasedDeduplication: true
         │   VisibilityTimeout: 300s (>= Lambda timeout 60s * 5)
         │   RedrivePolicy: maxReceiveCount = 5 -> inkling-corpus-changes-dlq.fifo
         ▼
  Event Source Mapping (batchSize: 10, reportBatchItemFailures: true)
         ▼
  Rust Indexer Lambda (provided.al2023, arm64, 1024 MiB RAM, 60s timeout)
```

Because every EventBridge rule target sets the single constant `MessageGroupId = "corpus-index"`, SQS FIFO guarantees strictly one active Lambda consumer batch at a time without consuming account-wide Lambda reserved concurrency. AWS Lambda SQS FIFO Event Source Mappings cap `BatchSize` at `10` messages and do not support `MaximumBatchingWindowInSeconds > 0`, so CDK pins `batchSize = 10` and `indexer-lambda` processes small incremental updates sequentially in seconds while bulk uploads invoke `ManualRebuildRequest { mode: "full" }` directly.

---

## Least-privilege IAM matrix

| Principal | Allowed AWS actions & exact resources | Explicitly withheld |
|---|---|---|
| CloudFront OAC (Web) | `s3:GetObject` on `WebAssetsBucket/*` (`SourceArn` pinned) | `s3:ListBucket`, any write action |
| CloudFront OAC (Corpus) | `s3:GetObject` on `CorpusDataBucket/index/*` and `CorpusDataBucket/corpus/*` (`SourceArn` pinned) | `CorpusDataBucket/index-state/*`, `s3:ListBucket`, any write action |
| `api-lambda` role | `s3:GetObject` on `CorpusDataBucket/index/manifest.osnm`; `s3:HeadObject` (`s3:GetObject` on `corpus/*` required by AWS IAM for `HeadObject` 404 vs 403 semantics, plus `s3:ListBucket` scoped to `corpus/*` and `index/*` prefixes so missing `corpus/*` objects and unpopulated `index/manifest.osnm` return honest 404s); `secretsmanager:GetSecretValue` on the signing RSA key secret and `X-Origin-Verify` secret | Any `s3:PutObject`, `s3:DeleteObject`, `index-state/*`, or SQS access |
| `indexer-lambda` role | `s3:ListBucket` on `CorpusDataBucket` (`StringLikeIfExists` conditions: `corpus/*`, `index/*`, `index-state/*`); `s3:GetObject` on `corpus/*`, `index/*`, `index-state/*`; `s3:PutObject`, `s3:PutObjectTagging`, and `s3:DeleteObjectTagging` on `index/*` and `index-state/*`; `sqs:ReceiveMessage`, `sqs:DeleteMessage`, `sqs:GetQueueAttributes` on `inkling-corpus-changes.fifo`; `cloudfront:CreateInvalidation` on the distribution ARN | Any write or delete on `corpus/*` or `WebAssetsBucket/*`, any Secrets Manager access |

---

## Implementation layout

```
infra/
├── package.json                 AWS CDK v2, aws-cdk-lib, constructs, valibot, vite-plus
├── tsconfig.json                Strict TypeScript config
├── cdk.json                     CDK app entry (`npx tsx bin/portal.ts`) and feature flags
├── bin/
│   └── portal.ts                CDK app entrypoint loading typed environment context
├── lib/
│   ├── config.ts                valibot-validated stack config (env, domain, secret ARNs, limits)
│   ├── portal-stack.ts          Root stack composing storage, compute, events, and CDN constructs
│   ├── storage-construct.ts     WebAssetsBucket + CorpusDataBucket + OAC + S3 Lifecycle rules
│   ├── compute-construct.ts     api-lambda + indexer-lambda (arm64 provided.al2023) + API GW v2
│   ├── indexing-construct.ts    EventBridge S3 rule + SQS FIFO + DLQ + ESM (batchSize 10)
│   ├── cdn-construct.ts         Single CloudFront distribution, Key Group, cache policies, SPA CF Function
│   └── spa-rewrite.js           CloudFront Function source (viewer-request, runtime 2.0)
└── tests/
    └── portal-stack.test.ts     CDK Template assertions verifying routing, OAC, Key Group, IAM, SQS FIFO
```

---

## Assumptions and open questions

**Assumptions**

- Deployment accounts have AWS CDK v2 bootstrapped (`cdk bootstrap`) in the target region (and `us-east-1` if a custom domain ACM certificate is later attached).
- CloudFront Trusted Key Group public key PEM and corresponding Secrets Manager private key secret are provisioned prior to first `cdk deploy` (or via a dedicated secrets bootstrap script) so private key material never enters CloudFormation templates or CDK state.
- `api-lambda` and `indexer-lambda` bootstrap binaries are built via `cargo lambda build --release --arm64` prior to `cdk synth` / `cdk deploy`.

**Decisions**

- *CloudFront Function on default behavior instead of global `CustomErrorResponses`.* **Rewrite SPA navigation paths and `/doc/*` in a default-behavior viewer-request CloudFront Function.** Preserves honest 403/404 status codes on `/api/*`, `/index/*`, and `/corpus/*` while supporting clean deep links including `/doc/notes/.../*.md`.
- *EventBridge → SQS FIFO (`MessageGroupId = "corpus-index"`, `batchSize = 10`).* **Use SQS FIFO with a single message group for S3 corpus events.** Prevents concurrent `indexer-lambda` runs from racing on `manifest.osnm` without consuming account-level Lambda reserved concurrency, while keeping `BatchSize` strictly within AWS's FIFO ESM maximum of 10.
- *Explicit OAC prefix restriction excluding `index-state/`.* **Grant CloudFront OAC `s3:GetObject` only on `index/*` and `corpus/*`.** Prevents internal `deps-*.osns` and private indexer manifests under `index-state/` from ever becoming web-accessible even if a cache behavior were misconfigured.
- *24-hour S3 Lifecycle expiration on `retired=true` shards.* **Retire replaced `.osns` shards by object tagging and let S3 Lifecycle expire them after 24 hours rather than deleting synchronously during commit.** Eliminates mid-hydration 404 failures for browsers loading the immediately preceding `manifest.osnm`.

**Open questions**

- *AWS WAF rate limiting on `/api/*`.* Because `/api/v1/documents/presign` is public read-only, should CDK attach an AWS WAFv2 IP rate-based rule to the CloudFront distribution (or rely initially on API Gateway HTTP API throttling limits)?
- *Coalescing bulk S3 uploads (>10 files).* Because SQS FIFO ESM caps `BatchSize` at 10 messages per invocation, should bulk syncs (`scripts/sync-corpus.sh`) invoke `indexer-lambda` directly in `"full"` mode after pausing or draining EventBridge/SQS, or should we evaluate a standard SQS queue with `MaximumBatchingWindowInSeconds = 10` paired with a DynamoDB/S3 lease lock?
