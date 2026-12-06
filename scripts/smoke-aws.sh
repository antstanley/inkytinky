#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <distribution-base-url> [sample-corpus-path]" >&2
  exit 1
fi

BASE_URL="${1%/}"
SAMPLE_PATH="${2:-notes/article/inkling-ikv.md}"

echo "[1/5] Checking GET $BASE_URL/api/v1/health ..."
HEALTH_JSON="$(curl -fsS "$BASE_URL/api/v1/health")"
python3 - "$HEALTH_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
assert data.get("status") == "ok", f"unexpected health payload: {data}"
print("  OK:", data["service"], data["version"])
PY

echo "[2/5] Checking GET $BASE_URL/api/v1/index/status ..."
STATUS_JSON="$(curl -fsS "$BASE_URL/api/v1/index/status")"
python3 - "$STATUS_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
assert data.get("manifest_url") == "/index/manifest.osnm", f"unexpected status: {data}"
assert data.get("document_count", 0) > 0, f"expected non-zero document_count: {data}"
print("  OK: generation", data["generation_id"], "docs=", data["document_count"])
PY

echo "[3/5] Checking GET $BASE_URL/index/manifest.osnm ..."
MANIFEST_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/index/manifest.osnm")"
if [[ "$MANIFEST_STATUS" != "200" ]]; then
  echo "error: expected 200 for /index/manifest.osnm, got $MANIFEST_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP 200"

echo "[4/5] Verifying unsigned GET $BASE_URL/corpus/$SAMPLE_PATH is denied (HTTP 403) ..."
UNSIGNED_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/corpus/$SAMPLE_PATH")"
if [[ "$UNSIGNED_STATUS" != "403" ]]; then
  echo "error: expected 403 for unsigned /corpus/*, got $UNSIGNED_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP 403 (CloudFront Trusted Key Group enforced)"

echo "[5/5] Presigning and downloading $SAMPLE_PATH ..."
PRESIGN_JSON="$(curl -fsS --get --data-urlencode "path=$SAMPLE_PATH" "$BASE_URL/api/v1/documents/presign")"
SIGNED_URL="$(python3 - "$PRESIGN_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
url = data["url"]
assert url.startswith("https://"), f"expected https signed url, got {url}"
print(url)
PY
)"
BODY_BYTES="$(curl -fsS "$SIGNED_URL" | wc -c | tr -d ' ')"
if [[ "$BODY_BYTES" -le 0 ]]; then
  echo "error: signed document download returned empty body" >&2
  exit 1
fi
echo "  OK: downloaded $BODY_BYTES bytes via CloudFront signed URL"
echo "All AWS smoke checks passed."
