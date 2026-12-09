#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORPUS_DIR="${CORPUS_DIR:-$ROOT_DIR/../inkling-research-graph}"
cd "$ROOT_DIR"

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "Usage: CORPUS_DIR=/path/to/corpus $0 <s3-corpus-bucket-name> [--dry-run]" >&2
  exit 1
fi

BUCKET="$1"
if [[ -z "$BUCKET" || "$BUCKET" == -* ]]; then
  echo "error: first argument must be a non-empty S3 bucket name" >&2
  echo "Usage: CORPUS_DIR=/path/to/corpus $0 <s3-corpus-bucket-name> [--dry-run]" >&2
  exit 1
fi

DRY_RUN_FLAG=()
if [[ $# -eq 2 ]]; then
  if [[ "$2" == "--dry-run" ]]; then
    DRY_RUN_FLAG=(--dryrun)
  else
    echo "error: unknown option '$2' (expected --dry-run)" >&2
    exit 1
  fi
fi

if [[ ! -d "$CORPUS_DIR/notes" || ! -f "$CORPUS_DIR/README.md" ]]; then
  echo "error: corpus directory not found at $CORPUS_DIR (set CORPUS_DIR to inkling-research-graph checkout)" >&2
  exit 1
fi

if [[ ! -f "$ROOT_DIR/config/index-scope.json" ]]; then
  echo "error: config/index-scope.json not found" >&2
  exit 1
fi

echo "Syncing root README.md and archival index.md from $CORPUS_DIR -> s3://$BUCKET/corpus/"
aws s3 cp ${DRY_RUN_FLAG[@]+"${DRY_RUN_FLAG[@]}"} "$CORPUS_DIR/README.md" "s3://$BUCKET/corpus/README.md" \
  --content-type "text/markdown; charset=utf-8"
if [[ -f "$CORPUS_DIR/index.md" ]]; then
  aws s3 cp ${DRY_RUN_FLAG[@]+"${DRY_RUN_FLAG[@]}"} "$CORPUS_DIR/index.md" "s3://$BUCKET/corpus/index.md" \
    --content-type "text/markdown; charset=utf-8"
fi

# Ensure index-state/scope.json exists before bulk-uploading notes/ so SQS FIFO
# batches triggered mid-sync immediately fast-skip out-of-scope files cleanly.
if [[ ${#DRY_RUN_FLAG[@]} -eq 0 ]] && ! aws s3api head-object --bucket "$BUCKET" --key "index-state/scope.json" >/dev/null 2>&1; then
  echo "Bootstrapping initial index-state/scope.json prior to bulk notes sync ..."
  aws s3 cp "$ROOT_DIR/config/index-scope.json" "s3://$BUCKET/index-state/scope.json" \
    --content-type "application/json"
fi

echo "Syncing notes/**/*.md from $CORPUS_DIR/notes/ -> s3://$BUCKET/corpus/notes/ (strictly .md only)"
aws s3 sync ${DRY_RUN_FLAG[@]+"${DRY_RUN_FLAG[@]}"} "$CORPUS_DIR/notes/" "s3://$BUCKET/corpus/notes/" \
  --delete \
  --exclude "*" \
  --include "*.md" \
  --content-type "text/markdown; charset=utf-8"

echo "Uploading config/index-scope.json -> s3://$BUCKET/index-state/scope.json (triggers full scoped rebuild)"
aws s3 cp ${DRY_RUN_FLAG[@]+"${DRY_RUN_FLAG[@]}"} "$ROOT_DIR/config/index-scope.json" "s3://$BUCKET/index-state/scope.json" \
  --content-type "application/json"

echo "Corpus sync complete."
