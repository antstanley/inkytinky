#!/usr/bin/env bash
set -euo pipefail

# Idempotently seeds initial Inkling 2 Mini ecosystem projects from config/seed-projects.json
# into the DynamoDB ProjectsTable (and optionally enqueues Stage-1 verification checks).
#
# Usage:
#   ./scripts/seed-projects.sh <projects-table-name> [verify-queue-url] [corpus-bucket-name]

TABLE_NAME="${1:?Usage: $0 <projects-table-name> [verify-queue-url] [corpus-bucket-name]}"
VERIFY_QUEUE_URL="${2:-}"
CORPUS_BUCKET_NAME="${3:-}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SEED_FILE="${SCRIPT_DIR}/../config/seed-projects.json"
SEED_PAGES_DIR="${SCRIPT_DIR}/../config/seed-project-pages"

if [[ -n "$CORPUS_BUCKET_NAME" && -d "$SEED_PAGES_DIR" ]]; then
  echo "Uploading curated seed OKF v0.2 project pages -> s3://${CORPUS_BUCKET_NAME}/corpus/notes/projects/"
  aws s3 sync "$SEED_PAGES_DIR" "s3://${CORPUS_BUCKET_NAME}/corpus/notes/projects/" \
    --exclude "*" --include "*.md" --content-type "text/markdown; charset=utf-8"
fi

python3 - "$TABLE_NAME" "$SEED_FILE" "$VERIFY_QUEUE_URL" <<'PY'
import datetime
import json
import re
import subprocess
import sys

table_name, seed_file, verify_queue_url = sys.argv[1], sys.argv[2], sys.argv[3]
now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
manifest = json.loads(open(seed_file, encoding="utf-8").read())


def canonicalize_github(url: str) -> tuple[str, str, str]:
    clean = url.strip().rstrip("/")
    if clean.endswith(".git"):
        clean = clean[:-4]
    m = re.match(r"^https://github\.com/([^/]+)/([^/]+)$", clean, re.I)
    if not m:
        raise ValueError(f"Unsupported seed URL: {url}")
    owner, repo = m.group(1).lower(), m.group(2)
    canonical = f"https://github.com/{owner}/{repo}"
    slug = re.sub(r"[^a-z0-9]+", "-", f"github-{owner}-{repo.lower()}").strip("-")
    return canonical, f"{canonical}.git", slug


for entry in manifest["projects"]:
    canonical_url, clone_url, slug = canonicalize_github(entry["repo_url"])
    record = {
        "slug": slug,
        "display_name": entry["display_name"],
        "summary": entry["summary"],
        "forge": "github",
        "canonical_repo_url": canonical_url,
        "clone_url": clone_url,
        "default_branch": "main",
        "status": "ready",
        "architectures": entry["architectures"],
        "techniques": entry["techniques"],
        "features": entry["features"],
        "methods": entry["methods"],
        "research_refs": entry["research_refs"],
        "submitted_at": now,
        "last_checked_at": now,
        "last_assessed_at": now,
        "updated_at": now,
        "assessment_count": 1,
    }
    if entry.get("primary_language"):
        record["primary_language"] = entry["primary_language"]
    if entry.get("corpus_path"):
        record["corpus_path"] = entry["corpus_path"]

    project_item = {
        "pk": {"S": f"PROJECT#{slug}"},
        "sk": {"S": "METADATA"},
        "gsi1_pk": {"S": "PROJECTS"},
        "gsi1_sk": {"S": f"{now}#{slug}"},
        "gsi2_pk": {"S": "STATUS#ready"},
        "gsi2_sk": {"S": f"{now}#{slug}"},
        "status": {"S": "ready"},
        "payload_json": {"S": json.dumps(record, separators=(",", ":"))},
    }
    lock_item = {
        "pk": {"S": f"REPO#{canonical_url.lower()}"},
        "sk": {"S": "UNIQUE"},
        "slug": {"S": slug},
        "created_at": {"S": now},
    }

    for label, item in (("project", project_item), ("repo-lock", lock_item)):
        res = subprocess.run(
            [
                "aws", "dynamodb", "put-item",
                "--table-name", table_name,
                "--item", json.dumps(item),
                "--condition-expression", "attribute_not_exists(pk)",
            ],
            check=False,
            capture_output=True,
            text=True,
        )
        if res.returncode != 0 and "ConditionalCheckFailedException" not in res.stderr:
            raise RuntimeError(
                f"Failed seeding {label} item for {slug}: {res.stderr.strip()}"
            )
    print(f"Seeded {slug} ({canonical_url})")

    if verify_queue_url:
        msg = {
            "run_id": f"seed-{slug}",
            "slug": slug,
            "canonical_repo_url": canonical_url,
            "clone_url": clone_url,
            "forge": "github",
            "trigger": "manual",
            "enqueued_at": now,
        }
        subprocess.run(
            [
                "aws", "sqs", "send-message",
                "--queue-url", verify_queue_url,
                "--message-body", json.dumps(msg),
            ],
            check=True,
            capture_output=True,
        )
        print(f"  Enqueued verification check for {slug}")
PY
