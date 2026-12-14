#!/usr/bin/env bash
set -euo pipefail

# Uploads the packaged SvelteKit 3 SSR Lambda Web Function zip (`apps/web/dist-lambda.zip`)
# to the dedicated SSE-S3 (`AES256`) versioned artifacts bucket with a content-hashed S3 key.
#
# Usage:
#   ./scripts/upload-web-function.sh <artifacts-bucket> <env-name>
# Outputs the uploaded S3 key on stdout (last line) for wiring into `WEB_FUNCTION_S3_KEY`.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ZIP_PATH="${ZIP_PATH:-$ROOT_DIR/apps/web/dist-lambda.zip}"
META_PATH="${META_PATH:-$ROOT_DIR/apps/web/dist-lambda.json}"

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <artifacts-bucket> <env-name>" >&2
  exit 1
fi

ARTIFACTS_BUCKET="$1"
ENV_NAME="$2"

if [[ ! -f "$ZIP_PATH" || ! -f "$META_PATH" ]]; then
  echo "error: packaged SSR zip not found at $ZIP_PATH (run pnpm --filter web package:lambda first)" >&2
  exit 1
fi

SHORT_HASH="$(python3 - "$META_PATH" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    print(json.load(fh)["shortHash"])
PY
)"
S3_KEY="web-ssr/${ENV_NAME}/web-ssr-${SHORT_HASH}.zip"

if aws s3api head-object --bucket "$ARTIFACTS_BUCKET" --key "$S3_KEY" >/dev/null 2>&1; then
  echo "Artifact already present at s3://${ARTIFACTS_BUCKET}/${S3_KEY}" >&2
else
  echo "Uploading SSR Lambda Web Function bundle to s3://${ARTIFACTS_BUCKET}/${S3_KEY} ..." >&2
  aws s3 cp "$ZIP_PATH" "s3://${ARTIFACTS_BUCKET}/${S3_KEY}" \
    --sse AES256 \
    --only-show-errors >&2
fi

printf '%s\n' "$S3_KEY"
