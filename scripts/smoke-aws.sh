#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <distribution-base-url> [sample-corpus-path]" >&2
  exit 1
fi

BASE_URL="${1%/}"
SAMPLE_PATH="${2:-notes/article/inkling-ikv.md}"
ENCODED_SAMPLE_PATH="$(python3 - "$SAMPLE_PATH" <<'PY'
import sys
from urllib.parse import quote
print("/".join(quote(seg, safe="") for seg in sys.argv[1].split("/")))
PY
)"
ALLOW_UNPOPULATED_CORPUS="${ALLOW_UNPOPULATED_CORPUS:-false}"

wait_for_status() {
  local url="$1"
  local expected="$2"
  local max_attempts="${3:-12}"
  local attempt
  local code="000"
  for attempt in $(seq 1 "$max_attempts"); do
    code="$(curl -sS -o /dev/null -w '%{http_code}' "$url" 2>/dev/null || echo "000")"
    if [[ "$code" == "$expected" ]]; then
      echo "$code"
      return 0
    fi
    if [[ "$attempt" -lt "$max_attempts" ]]; then
      sleep 5
    fi
  done
  echo "$code"
  return 1
}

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

HOME_HTML_FILE="$(mktemp)"
STATUS_BODY_FILE="$(mktemp)"
DOC_OG_PNG_FILE="$(mktemp)"
trap 'rm -f "$HOME_HTML_FILE" "$STATUS_BODY_FILE" "$DOC_OG_PNG_FILE"' EXIT

echo "[1/7] Checking SSR routes GET $BASE_URL/ and GET $BASE_URL/projects ..."
HOME_STATUS="$(wait_for_status "$BASE_URL/" "200" 12 || true)"
PROJECTS_STATUS="$(wait_for_status "$BASE_URL/projects" "200" 6 || true)"
if [[ "$HOME_STATUS" != "200" || "$PROJECTS_STATUS" != "200" ]]; then
  echo "error: expected 200 for / ($HOME_STATUS) and /projects ($PROJECTS_STATUS)" >&2
  exit 1
fi
retry_curl "$BASE_URL/" > "$HOME_HTML_FILE"
if ! grep -q 'property="og:title"' "$HOME_HTML_FILE"; then
  echo "error: SSR response for / is missing Open Graph metadata" >&2
  exit 1
fi
if ! grep -Fq "property=\"og:url\" content=\"${BASE_URL}/\"" "$HOME_HTML_FILE"; then
  echo "error: SSR response for / has unexpected og:url (expected ${BASE_URL}/)" >&2
  exit 1
fi
echo "  OK: HTTP 200 on / and /projects with SSR Open Graph tags"

echo "[2/7] Verifying honest 404 on missing static asset and missing project slug ..."
MISSING_ASSET_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/_app/immutable/nonexistent.js" || echo "000")"
if [[ "$MISSING_ASSET_STATUS" != "404" && "$MISSING_ASSET_STATUS" != "403" ]]; then
  echo "error: expected honest 404/403 for missing static asset, got $MISSING_ASSET_STATUS" >&2
  exit 1
fi
MISSING_PROJECT_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/projects/github-nonexistent-smoke-check-404" || echo "000")"
if [[ "$MISSING_PROJECT_STATUS" != "404" ]]; then
  echo "error: expected honest 404 for unknown project slug, got $MISSING_PROJECT_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP $MISSING_ASSET_STATUS (static asset) and HTTP $MISSING_PROJECT_STATUS (unknown project)"

echo "[3/7] Checking GET $BASE_URL/api/v1/health ..."
HEALTH_JSON="$(retry_curl "$BASE_URL/api/v1/health")"
python3 - "$HEALTH_JSON" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
assert data.get("status") == "ok", f"unexpected health payload: {data}"
print("  OK:", data["service"], data["version"])
PY

echo "[4/7] Checking GET $BASE_URL/api/v1/index/status ..."
STATUS_CODE="000"
for attempt in 1 2 3 4 5 6; do
  STATUS_CODE="$(curl -sS -o "$STATUS_BODY_FILE" -w '%{http_code}' "$BASE_URL/api/v1/index/status" 2>/dev/null || echo "000")"
  if [[ "$STATUS_CODE" == "200" ]]; then
    break
  fi
  if [[ "$STATUS_CODE" == "503" && "$ALLOW_UNPOPULATED_CORPUS" == "true" ]]; then
    break
  fi
  if [[ "$attempt" -lt 6 ]]; then
    sleep 5
  fi
done

CORPUS_READY="true"
if [[ "$STATUS_CODE" == "200" ]]; then
  python3 - "$STATUS_BODY_FILE" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
assert data.get("manifest_url") == "/index/manifest.osnm", f"unexpected status: {data}"
assert data.get("document_count", 0) > 0, f"expected non-zero document_count: {data}"
print("  OK: generation", data["generation_id"], "docs=", data["document_count"])
PY
elif [[ "$STATUS_CODE" == "503" && "$ALLOW_UNPOPULATED_CORPUS" == "true" ]]; then
  python3 - "$STATUS_BODY_FILE" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
assert data.get("code") == "index_not_ready", f"unexpected 503 payload: {data}"
print("  INFO: index_not_ready (corpus sync not yet run for this environment)")
PY
  CORPUS_READY="false"
else
  echo "error: GET /api/v1/index/status returned HTTP $STATUS_CODE: $(cat "$STATUS_BODY_FILE")" >&2
  exit 1
fi

if [[ "$CORPUS_READY" == "true" ]]; then
  echo "[5/7] Checking GET $BASE_URL/index/manifest.osnm, SSR /doc/$SAMPLE_PATH, and dynamic OG PNG ..."
  MANIFEST_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/index/manifest.osnm" || echo "000")"
  DOC_STATUS="$(wait_for_status "$BASE_URL/doc/$ENCODED_SAMPLE_PATH" "200" 6 || true)"
  DOC_OG_STATUS="$(wait_for_status "$BASE_URL/og/doc/$ENCODED_SAMPLE_PATH.png" "200" 6 || true)"
  if [[ "$MANIFEST_STATUS" != "200" || "$DOC_STATUS" != "200" || "$DOC_OG_STATUS" != "200" ]]; then
    echo "error: expected 200 for /index/manifest.osnm ($MANIFEST_STATUS), /doc/$SAMPLE_PATH ($DOC_STATUS), and /og/doc/$SAMPLE_PATH.png ($DOC_OG_STATUS)" >&2
    exit 1
  fi
  DOC_OG_CONTENT_TYPE="$(curl -fsS -o "$DOC_OG_PNG_FILE" -w '%{content_type}' "$BASE_URL/og/doc/$ENCODED_SAMPLE_PATH.png")"
  if [[ "$DOC_OG_CONTENT_TYPE" != image/png* ]]; then
    echo "error: expected Content-Type image/png for /og/doc/$SAMPLE_PATH.png, got '$DOC_OG_CONTENT_TYPE'" >&2
    exit 1
  fi
  python3 - "$DOC_OG_PNG_FILE" <<'PY'
import struct, sys
with open(sys.argv[1], "rb") as fh:
    data = fh.read()
assert len(data) >= 24, f"OG PNG too small ({len(data)} bytes)"
assert data[:8] == b"\x89PNG\r\n\x1a\n", "OG response is not a valid PNG signature"
width, height = struct.unpack(">II", data[16:24])
assert (width, height) == (1200, 630), f"expected 1200x630 PNG, got {width}x{height}"
PY
  echo "  OK: HTTP 200 on manifest, SSR /doc/$SAMPLE_PATH, and dynamic /og/doc/$SAMPLE_PATH.png (1200x630 image/png)"
else
  echo "[5/7] Skipping /index/manifest.osnm and /doc/$SAMPLE_PATH check (corpus not yet synced)."
fi

echo "[6/7] Verifying unsigned GET $BASE_URL/corpus/$SAMPLE_PATH is denied (HTTP 403) ..."
UNSIGNED_STATUS="$(curl -sS -o /dev/null -w '%{http_code}' "$BASE_URL/corpus/$ENCODED_SAMPLE_PATH" || echo "000")"
if [[ "$UNSIGNED_STATUS" != "403" ]]; then
  echo "error: expected 403 for unsigned /corpus/*, got $UNSIGNED_STATUS" >&2
  exit 1
fi
echo "  OK: HTTP 403 (CloudFront Trusted Key Group enforced)"

if [[ "$CORPUS_READY" == "true" ]]; then
  echo "[7/7] Presigning and downloading $SAMPLE_PATH ..."
  PRESIGN_JSON="$(curl -fsS --get --data-urlencode "path=$SAMPLE_PATH" "$BASE_URL/api/v1/documents/presign")"
  SIGNED_URL="$(python3 - "$PRESIGN_JSON" "$BASE_URL" <<'PY'
import json, sys
data = json.loads(sys.argv[1])
base_url = sys.argv[2]
url = data["url"]
assert url.startswith(f"{base_url}/corpus/"), f"expected same-origin signed url under {base_url}/corpus/, got {url}"
print(url)
PY
  )"
  BODY_BYTES="$(curl -fsS "$SIGNED_URL" | wc -c | tr -d ' ')"
  if [[ "$BODY_BYTES" -le 0 ]]; then
    echo "error: signed document download returned empty body" >&2
    exit 1
  fi
  echo "  OK: downloaded $BODY_BYTES bytes via same-origin CloudFront signed URL"
else
  echo "[7/7] Skipping presigned corpus download check (corpus not yet synced)."
fi

echo "All AWS smoke checks passed."
