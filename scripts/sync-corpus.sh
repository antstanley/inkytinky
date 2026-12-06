#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <s3-corpus-bucket-name> [--dry-run]" >&2
  exit 1
fi

BUCKET="$1"
DRY_RUN_FLAG=()
if [[ "${2:-}" == "--dry-run" ]]; then
  DRY_RUN_FLAG=(--dryrun)
fi

if [[ ! -f "$ROOT_DIR/config/index-scope.json" ]]; then
  echo "error: config/index-scope.json not found" >&2
  exit 1
fi

echo "Syncing root README.md and archival index.md -> s3://$BUCKET/corpus/"
aws s3 cp "${DRY_RUN_FLAG[@]}" "$ROOT_DIR/README.md" "s3://$BUCKET/corpus/README.md" \
  --content-type "text/markdown; charset=utf-8"
if [[ -f "$ROOT_DIR/index.md" ]]; then
  aws s3 cp "${DRY_RUN_FLAG[@]}" "$ROOT_DIR/index.md" "s3://$BUCKET/corpus/index.md" \
    --content-type "text/markdown; charset=utf-8"
fi

echo "Syncing notes/**/*.md -> s3://$BUCKET/corpus/notes/ (strictly .md only)"
aws s3 sync "${DRY_RUN_FLAG[@]}" "$ROOT_DIR/notes/" "s3://$BUCKET/corpus/notes/" \
  --delete \
  --exclude "*" \
  --include "*.md" \
  --content-type "text/markdown; charset=utf-8"

echo "Uploading config/index-scope.json -> s3://$BUCKET/index-state/scope.json (triggers full scoped rebuild)"
aws s3 cp "${DRY_RUN_FLAG[@]}" "$ROOT_DIR/config/index-scope.json" "s3://$BUCKET/index-state/scope.json" \
  --content-type "application/json"

echo "Corpus sync complete."
