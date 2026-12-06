#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SCOPE_PATH="${SCOPE_PATH:-$ROOT_DIR/config/index-scope.json}"
DEV_STATE_DIR="${DEV_STATE_DIR:-$ROOT_DIR/.dev-local}"

if [[ "${1:-}" == "--rebuild-scope" ]]; then
  echo "Rebuilding Tier 3/4 scope manifest -> $SCOPE_PATH"
  cargo run --package api-lambda --features local-dev --bin portal-dev -- \
    build-scope "$ROOT_DIR" "$SCOPE_PATH"
fi

if [[ ! -f "$SCOPE_PATH" ]]; then
  echo "error: scope manifest not found at $SCOPE_PATH" >&2
  exit 1
fi

echo "Building local sharded okf-search index -> $DEV_STATE_DIR/index"
cargo run --package api-lambda --features local-dev --bin portal-dev -- \
  build-index "$ROOT_DIR" "$SCOPE_PATH" "$DEV_STATE_DIR"
