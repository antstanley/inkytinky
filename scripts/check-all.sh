#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "=== [1/3] Rust workspace checks ==="
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo nextest run --workspace
cargo test --doc --workspace

echo "=== [2/3] Web SSR checks, tests, build, and Lambda Web Function package ==="
pnpm --filter web exec svelte-kit sync
pnpm --filter web check
pnpm --filter web typecheck
pnpm --filter web knip
pnpm --filter web test
pnpm --filter web build
pnpm --filter web package:lambda

echo "=== [3/3] AWS CDK infra checks, tests, and synth ==="
pnpm --filter infra check
pnpm --filter infra knip
pnpm --filter infra test
pnpm --filter infra synth

echo "All Rust, Web, and Infra verification gates passed."
