#!/usr/bin/env bash
set -euo pipefail

# CI-aware corpus synchronization and full index rebuild helper.
# Syncs corpus + scope when:
#   - `index/manifest.osnm` does not yet exist (first environment bootstrap), OR
#   - `SYNC_CORPUS=true` is explicitly requested, OR
#   - git diff indicates changes under `notes/`, `README.md`, `index.md`, or `config/index-scope.json`.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <corpus-bucket> <indexer-function-name> [auto|true|false]" >&2
  exit 1
fi

CORPUS_BUCKET="$1"
INDEXER_FN="$2"
MODE="${3:-auto}"

SHOULD_SYNC="false"
MANIFEST_PRESENT="true"

if ! aws s3api head-object --bucket "$CORPUS_BUCKET" --key "index/manifest.osnm" >/dev/null 2>&1; then
  echo "index/manifest.osnm not yet present in s3://$CORPUS_BUCKET — initial bootstrap sync required."
  MANIFEST_PRESENT="false"
  SHOULD_SYNC="true"
elif [[ "$MODE" == "true" ]]; then
  echo "Explicit corpus sync requested (mode=true)."
  SHOULD_SYNC="true"
elif [[ "$MODE" == "auto" || "$MODE" == "release" ]]; then
  DIFF_BASE="HEAD~1"
  if [[ "$MODE" == "release" ]]; then
    PREV_TAG="$(git describe --tags --abbrev=0 --match 'web@*' HEAD~1 2>/dev/null || true)"
    if [[ -n "$PREV_TAG" ]]; then
      DIFF_BASE="$PREV_TAG"
    fi
  fi
  if git rev-parse --verify "$DIFF_BASE" >/dev/null 2>&1; then
    if git diff --name-only "$DIFF_BASE" HEAD -- notes/ README.md index.md config/index-scope.json | grep -q .; then
      echo "Detected corpus or index-scope changes since $DIFF_BASE — syncing corpus."
      SHOULD_SYNC="true"
    fi
  fi
fi

if [[ "$SHOULD_SYNC" != "true" ]]; then
  echo "Corpus and scope unchanged and index/manifest.osnm already published — skipping bulk corpus sync."
  exit 0
fi

# Tune AWS CLI S3 parallelism for small Markdown files on CI runners.
aws configure set default.s3.max_concurrent_requests 64

"$ROOT_DIR/scripts/sync-corpus.sh" "$CORPUS_BUCKET"

# Trigger an explicit synchronous full rebuild so index/manifest.osnm is guaranteed ready
# before post-deploy smoke verification runs (retries if an SQS batch commits concurrently).
PAYLOAD='{"mode":"full","reason":"ci-deploy","prune_retired_shards":true}'
OUT_FILE="$(mktemp)"
trap 'rm -f "$OUT_FILE"' EXIT

for attempt in 1 2 3 4 5; do
  echo "Invoking $INDEXER_FN (attempt $attempt/5) with full rebuild request ..."
  if aws lambda invoke \
    --cli-read-timeout 180 \
    --function-name "$INDEXER_FN" \
    --cli-binary-format raw-in-base64-out \
    --payload "$PAYLOAD" \
    "$OUT_FILE" >/dev/null; then
    if ! grep -q '"errorMessage"' "$OUT_FILE"; then
      echo "Indexer rebuild response: $(cat "$OUT_FILE")"
      break
    fi
    echo "Indexer returned error (likely concurrent SQS manifest commit): $(cat "$OUT_FILE")"
  fi
  if [[ "$attempt" -eq 5 ]]; then
    if [[ "$MANIFEST_PRESENT" == "false" ]] && ! aws s3api head-object --bucket "$CORPUS_BUCKET" --key "index/manifest.osnm" >/dev/null 2>&1; then
      echo "error: indexer rebuild failed and index/manifest.osnm is still absent" >&2
      exit 1
    fi
    echo "Manifest is present after concurrent update; continuing to smoke test."
  else
    sleep 5
  fi
done
