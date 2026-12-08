#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORPUS_DIR="${CORPUS_DIR:-$ROOT_DIR/../inkling-research-graph}"
cd "$ROOT_DIR"

if [[ ! -d "$CORPUS_DIR/notes" || ! -f "$CORPUS_DIR/README.md" ]]; then
  echo "error: corpus directory not found at $CORPUS_DIR (set CORPUS_DIR to inkling-research-graph checkout)" >&2
  exit 1
fi

PORT="${PORTAL_DEV_PORT:-8787}"
PUBLIC_HOST="${PORTAL_PUBLIC_HOST:-localhost:5173}"
DEV_STATE_DIR="${DEV_STATE_DIR:-$ROOT_DIR/.dev-local}"

if [[ ! -f "$DEV_STATE_DIR/index/manifest.osnm" ]]; then
  CORPUS_DIR="$CORPUS_DIR" DEV_STATE_DIR="$DEV_STATE_DIR" "$ROOT_DIR/scripts/dev-index.sh"
fi

echo "Starting local portal-dev API/index/signed-corpus server on 127.0.0.1:$PORT ..."
cargo run --package api-lambda --features local-dev --bin portal-dev -- \
  serve "$CORPUS_DIR" "$DEV_STATE_DIR" "$PORT" "$PUBLIC_HOST" &
API_PID=$!

cleanup() {
  if kill -0 "$API_PID" 2>/dev/null; then
    kill "$API_PID" 2>/dev/null || true
    wait "$API_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

for _ in $(seq 1 40); do
  if curl -fsS "http://127.0.0.1:$PORT/api/v1/health" >/dev/null 2>&1; then
    break
  fi
  sleep 0.25
done

echo "Starting SvelteKit 3 dev server on http://$PUBLIC_HOST (proxying to 127.0.0.1:$PORT) ..."
PORTAL_DEV_BACKEND="http://127.0.0.1:$PORT" pnpm --filter web dev
