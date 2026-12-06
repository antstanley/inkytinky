#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OKF_REPO="${1:-$ROOT_DIR/../okf-search}"
WASM_PKG_DIR="$OKF_REPO/packages/okf-search-wasm"

if [[ ! -d "$WASM_PKG_DIR" ]]; then
  echo "error: okf-search-wasm package directory not found at $WASM_PKG_DIR" >&2
  exit 1
fi

echo "Packing okf-search-wasm from $WASM_PKG_DIR ..."
mkdir -p "$ROOT_DIR/vendor"
(
  cd "$WASM_PKG_DIR"
  pnpm pack --pack-destination "$ROOT_DIR/vendor"
)
echo "Updated tarball under $ROOT_DIR/vendor/"
ls -lh "$ROOT_DIR"/vendor/okf-search-wasm-*.tgz
