#!/usr/bin/env bash
set -euo pipefail

# Two-phase zero-downtime static SPA deployment to WebAssetsBucket + CloudFront invalidation.
# Uploads hashed immutable assets first, then shell/service-worker with `no-cache`, then prunes.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${BUILD_DIR:-$ROOT_DIR/apps/web/build}"

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <web-assets-bucket> <cloudfront-distribution-id>" >&2
  exit 1
fi

WEB_BUCKET="$1"
DIST_ID="$2"

if [[ ! -f "$BUILD_DIR/index.html" ]]; then
  echo "error: SvelteKit build output not found at $BUILD_DIR/index.html" >&2
  exit 1
fi

echo "[1/4] Uploading immutable chunks & fonts to s3://$WEB_BUCKET/ ..."
if [[ -d "$BUILD_DIR/_app/immutable" ]]; then
  aws s3 sync "$BUILD_DIR/_app/immutable/" "s3://$WEB_BUCKET/_app/immutable/" \
    --cache-control "public, max-age=31536000, immutable"
fi
if [[ -d "$BUILD_DIR/fonts" ]]; then
  aws s3 sync "$BUILD_DIR/fonts/" "s3://$WEB_BUCKET/fonts/" \
    --cache-control "public, max-age=31536000, immutable"
fi
if [[ -d "$BUILD_DIR/og" ]]; then
  aws s3 sync "$BUILD_DIR/og/" "s3://$WEB_BUCKET/og/" \
    --cache-control "public, max-age=86400"
fi

echo "[2/4] Uploading SPA shell and service worker with Cache-Control: no-cache ..."
aws s3 sync "$BUILD_DIR/" "s3://$WEB_BUCKET/" \
  --exclude "_app/immutable/*" \
  --exclude "fonts/*" \
  --exclude "og/*" \
  --cache-control "no-cache"

echo "[3/4] Pruning retired web assets ..."
aws s3 sync "$BUILD_DIR/" "s3://$WEB_BUCKET/" \
  --delete \
  --size-only \
  --exclude "index.html" \
  --exclude "service-worker.js"

echo "[4/4] Invalidating CloudFront SPA entrypoints (/index.html, /service-worker.js, /og/*) ..."
aws cloudfront create-invalidation \
  --distribution-id "$DIST_ID" \
  --paths "/index.html" "/service-worker.js" "/og/*" >/dev/null

echo "Static web deployment complete."
