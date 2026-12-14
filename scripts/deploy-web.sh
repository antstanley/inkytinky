#!/usr/bin/env bash
set -euo pipefail

# Zero-downtime static client asset deployment for the SvelteKit 3 SSR build.
# Uploads immutable chunks/fonts/OG cards from `apps/web/build/client/` to WebAssetsBucket,
# refreshes `service-worker.js` with `no-cache`, prunes retired assets, and invalidates CloudFront.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLIENT_DIR="${CLIENT_DIR:-$ROOT_DIR/apps/web/build/client}"

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <web-assets-bucket> <cloudfront-distribution-id>" >&2
  exit 1
fi

WEB_BUCKET="$1"
DIST_ID="$2"

if [[ ! -d "$CLIENT_DIR/_app/immutable" ]]; then
  echo "error: SvelteKit client build output not found at $CLIENT_DIR/_app/immutable" >&2
  exit 1
fi

echo "[1/4] Uploading immutable chunks, fonts, and OG PNGs to s3://$WEB_BUCKET/ ..."
aws s3 sync "$CLIENT_DIR/_app/immutable/" "s3://$WEB_BUCKET/_app/immutable/" \
  --cache-control "public, max-age=31536000, immutable"
if [[ -d "$CLIENT_DIR/fonts" ]]; then
  aws s3 sync "$CLIENT_DIR/fonts/" "s3://$WEB_BUCKET/fonts/" \
    --cache-control "public, max-age=31536000, immutable"
fi
if [[ -d "$CLIENT_DIR/og" ]]; then
  aws s3 sync "$CLIENT_DIR/og/" "s3://$WEB_BUCKET/og/" \
    --cache-control "public, max-age=86400"
fi

echo "[2/4] Uploading service worker with Cache-Control: no-cache ..."
if [[ -f "$CLIENT_DIR/service-worker.js" ]]; then
  aws s3 cp "$CLIENT_DIR/service-worker.js" "s3://$WEB_BUCKET/service-worker.js" \
    --cache-control "no-cache" \
    --content-type "application/javascript; charset=utf-8"
fi

echo "[3/4] Invalidating CloudFront service worker, OG cards, and cached SSR routes ..."
aws cloudfront create-invalidation \
  --distribution-id "$DIST_ID" \
  --paths \
    "/service-worker.js" \
    "/og/*" \
    "/" \
    "/projects" \
    "/projects/*" \
    "/doc/*" \
    "/graph" \
    "/graph/*" \
    "/relations" \
    "/relations/*" \
    "/search" \
    "/status" >/dev/null

echo "[4/4] Pruning retired OG cards (keeping content-hashed _app/immutable/ chunks additive) ..."
if [[ -d "$CLIENT_DIR/og" ]]; then
  aws s3 sync "$CLIENT_DIR/og/" "s3://$WEB_BUCKET/og/" \
    --delete \
    --size-only \
    --cache-control "public, max-age=86400"
fi

echo "Static client asset deployment complete."
