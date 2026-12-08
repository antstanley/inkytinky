# InkyTinky

Web portal, serverless Rust API & sharded search indexer, and AWS CDK infrastructure for the Inkling Research Knowledge Graph.

## Repository Layout

- `apps/web/` — SvelteKit 3 static SPA with `okf-search-wasm` Web Worker search and BLAKE3-verified Markdown reader
- `crates/` — Hexagonal Rust workspace (`portal-types`, `portal-core`, `portal-aws`, `api-lambda`, `indexer-lambda`, and local `portal-dev` CLI)
- `infra/` — AWS CDK stack (single CloudFront distribution, Route 53 + ACM custom domain, S3 OAC buckets, API Gateway HTTP API v2, arm64 Rust Lambdas, EventBridge → SQS FIFO indexing pipeline)
- `config/` — Scoped search index manifest (`index-scope.json`)
- `scripts/` — Local dev, AWS bootstrap, static web deploy, corpus sync, and live smoke verification scripts
- `.specs/` — Canonical architecture, domain, API, infrastructure, and design specifications

## Local Development

Point `CORPUS_DIR` at a local checkout of the Markdown research corpus (defaults to `../inkling-research-graph`):

```bash
pnpm install
CORPUS_DIR=../inkling-research-graph ./scripts/dev-local.sh
```

Run the full local verification suite:

```bash
./scripts/check-all.sh
```

## CI/CD & Environment Configuration

All deployment parameters are supplied via GitHub Environment secrets and variables (`staging` and `production`) — no AWS account IDs, role ARNs, regions, hosted zone IDs, or domains are hardcoded in source.

- **Staging:** Automatically deploys on push to `main` (`.github/workflows/staging.yml`).
- **Production:** Managed via Changesets (`.github/workflows/release.yml` & `.github/workflows/production.yml`). Run `pnpm changeset` to queue a release, then merge the generated `chore(release): version packages` PR to tag, create a GitHub Release, and deploy production.
- **Action Pinning:** Workflow actions are pinned into `.github/workflows/actions.lock` using [`gh actions-lock`](https://github.com/github/gh-actions-lock).

### Required GitHub Environment Configuration

Bootstrap AWS IAM OIDC roles, Secrets Manager keys, and GitHub Environment secrets/variables with:

```bash
AWS_PROFILE=<profile> \
AWS_REGION=us-east-1 \
GITHUB_REPO=antstanley/inkytinky \
HOSTED_ZONE_NAME=<root-domain> \
./scripts/bootstrap-aws-ci.sh
```

| Scope | Key | Kind | Description |
| --- | --- | --- | --- |
| Environment | `AWS_ACCOUNT_ID` | Secret | Target AWS account ID |
| Environment | `AWS_ROLE_ARN` | Secret | Environment-scoped GitHub OIDC IAM deploy role ARN |
| Environment | `SIGNING_KEY_SECRET_ARN` | Secret | Secrets Manager ARN for RSA-2048 `/corpus/*` signing private key |
| Environment | `ORIGIN_VERIFY_SECRET_ARN` | Secret | Secrets Manager ARN for CloudFront → API Gateway `X-Origin-Verify` secret |
| Environment | `HOSTED_ZONE_ID` | Secret | Route 53 hosted zone ID (optional; required with `SITE_DOMAIN`) |
| Environment | `AWS_REGION` | Variable | Target AWS region (`us-east-1` for CloudFront ACM certs) |
| Environment | `CDK_ENV_NAME` | Variable | CDK stack environment suffix (`staging` or `prod`) |
| Environment | `CLOUDFRONT_SIGNING_PUBLIC_KEY_PEM` | Variable | SPKI PEM public key registered in CloudFront Key Group |
| Environment | `SITE_DOMAIN` | Variable | Custom HTTPS hostname (optional; e.g. staging or apex domain) |
| Environment | `HOSTED_ZONE_NAME` | Variable | Root Route 53 DNS zone name (optional; required with `SITE_DOMAIN`) |
