#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <distribution-base-url> [sample-corpus-path]" >&2
  exit 1
fi

BASE_URL="${1%/}"
SAMPLE_PATH="${2:-notes/article/inkling-ikv.md}"

retry_curl() {
  local url="$1"
  local attempt
  for attempt in 1 2 3 4 5 6; do
    if curl -fsS "$url"; then
      return 0
    fi
    if [[ "$attempt" -lt 6 ]]; then
      sleep 5
    fi
  done
  return 1
}

echo "[1/7] Checking SPA shell GET $BASE_URL/ and deep-link /doc/$SAMPLE_PATH ..."
HOME_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/")"
DEEP_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/doc/$SAMPLE_PATH")"
if [[ "$HOME_STATUS" != "200" || "$DEEP_STATUS" != "200" ]]; then
  echo "error: expected 200 for / ($HOME_STATUS) and /doc/... ($DEEP_STATUS)" >&2
  exit 1
fi
echo "  OK: HTTP 200 on / and /doc/$SAMPLE_PATH"

echo "[2/7] Verifying honest 404 on missing static asset /_app/nonexistent.js ..."
MISSING_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/_app/nonexistent.js")"
if [[ "$MISSING_STATUS" != "404" && "$MISSING_STATUS" != "403" ]]; then
  echo "error: expected honest 404/403 for missing static asset, got $MISSING_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP $MISSING_STATUS (no global 404-to-200 masking)"

echo "[3/7] Checking GET $BASE_URL/api/v1/health ..."
HEALTH_JSON="$(retry_curl "$BASE_URL/api/v1/health")"
python3 - "$HEALTH_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
assert data.get("status") == "ok", f"unexpected health payload: {data}"
print("  OK:", data["service"], data["version"])
PY

echo "[4/7] Checking GET $BASE_URL/api/v1/index/status ..."
STATUS_JSON="$(retry_curl "$BASE_URL/api/v1/index/status")"
python3 - "$STATUS_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
assert data.get("manifest_url") == "/index/manifest.osnm", f"unexpected status: {data}"
assert data.get("document_count", 0) > 0, f"expected non-zero document_count: {data}"
print("  OK: generation", data["generation_id"], "docs=", data["document_count"])
PY

echo "[5/7] Checking GET $BASE_URL/index/manifest.osnm ..."
MANIFEST_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/index/manifest.osnm")"
if [[ "$MANIFEST_STATUS" != "200" ]]; then
  echo "error: expected 200 for /index/manifest.osnm, got $MANIFEST_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP 200"

echo "[6/7] Verifying unsigned GET $BASE_URL/corpus/$SAMPLE_PATH is denied (HTTP 403) ..."
UNSIGNED_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/corpus/$SAMPLE_PATH")"
if [[ "$UNSIGNED_STATUS" != "403" ]]; then
  echo "error: expected 403 for unsigned /corpus/*, got $UNSIGNED_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP 403 (CloudFront Trusted Key Group enforced)"

echo "[7/7] Presigning and downloading $SAMPLE_PATH ..."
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
