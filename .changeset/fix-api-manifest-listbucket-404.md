---
"web": patch
---

Fix unpopulated-bucket `502` on `GET /api/v1/index/status` by scoping `api-lambda`'s `s3:ListBucket` policy to `corpus/*` and `index/*` (returning honest `503 index_not_ready` on missing `index/manifest.osnm`), sanitize public API upstream/internal error envelopes while logging full S3 diagnostics to CloudWatch, distinguish `NoSuchKey` from `NoSuchBucket` in `portal-aws`, and harden `scripts/sync-corpus.sh` for Bash 3.2 and strict CLI argument validation.
