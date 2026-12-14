#!/usr/bin/env bash
set -euo pipefail

# Idempotent one-time AWS + GitHub CI/CD bootstrap for staging and production deployments.
#
# All account, region, repository, and domain parameters are supplied via environment variables
# (nothing is hardcoded in source):
#   AWS_REGION        Required. Target AWS region (must be us-east-1 for CloudFront ACM certs).
#   AWS_PROFILE       Optional. AWS CLI profile name (uses default credential chain if unset).
#   GITHUB_REPO       Optional. owner/repo (defaults to current repo via `gh repo view`).
#   HOSTED_ZONE_NAME  Optional. Root Route 53 DNS zone name (e.g. example.dev).
#   HOSTED_ZONE_ID    Optional. Route 53 hosted zone ID (auto-discovered from HOSTED_ZONE_NAME).
#   STAGING_DOMAIN    Optional. Custom staging hostname (defaults to staging.<HOSTED_ZONE_NAME>).
#   PROD_DOMAIN       Optional. Custom production hostname (defaults to <HOSTED_ZONE_NAME>).
#
# Provisions:
#   1. IAM GitHub OIDC provider (https://token.actions.githubusercontent.com)
#   2. Per-environment Secrets Manager RSA-2048 PKCS#8 private key + X-Origin-Verify token
#   3. Per-environment OIDC IAM deploy roles scoped strictly to GitHub Environment subjects
#   4. GitHub Environments (`staging`, `production`) secrets & non-secret configuration variables

if [[ -z "${AWS_REGION:-}" ]]; then
  echo "error: AWS_REGION must be set (e.g. AWS_REGION=us-east-1)" >&2
  exit 1
fi

AWS_ARGS=(--region "$AWS_REGION")
if [[ -n "${AWS_PROFILE:-}" ]]; then
  AWS_ARGS=(--profile "$AWS_PROFILE" --region "$AWS_REGION")
fi

GITHUB_REPO="${GITHUB_REPO:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
ACCOUNT_ID="$(aws "${AWS_ARGS[@]}" sts get-caller-identity --query Account --output text)"
OIDC_SUB_PREFIX="$(gh api "repos/${GITHUB_REPO}/actions/oidc/customization/sub" --jq '.sub_claim_prefix // empty')"
if [[ -z "$OIDC_SUB_PREFIX" ]]; then
  OIDC_SUB_PREFIX="repo:${GITHUB_REPO}"
fi

HOSTED_ZONE_NAME="${HOSTED_ZONE_NAME:-}"
HOSTED_ZONE_ID="${HOSTED_ZONE_ID:-}"
STAGING_DOMAIN="${STAGING_DOMAIN:-}"
PROD_DOMAIN="${PROD_DOMAIN:-}"

if [[ -n "$HOSTED_ZONE_NAME" ]]; then
  HOSTED_ZONE_NAME="${HOSTED_ZONE_NAME%.}"
  if [[ -z "$HOSTED_ZONE_ID" ]]; then
    RAW_ZONE_ID="$(aws "${AWS_ARGS[@]}" route53 list-hosted-zones-by-name \
      --dns-name "${HOSTED_ZONE_NAME}." \
      --query "HostedZones[?Name=='${HOSTED_ZONE_NAME}.'].Id | [0]" \
      --output text)"
    if [[ -z "$RAW_ZONE_ID" || "$RAW_ZONE_ID" == "None" ]]; then
      echo "error: could not find Route 53 hosted zone for ${HOSTED_ZONE_NAME}" >&2
      exit 1
    fi
    HOSTED_ZONE_ID="${RAW_ZONE_ID#/hostedzone/}"
  fi
  STAGING_DOMAIN="${STAGING_DOMAIN:-staging.${HOSTED_ZONE_NAME}}"
  PROD_DOMAIN="${PROD_DOMAIN:-${HOSTED_ZONE_NAME}}"
fi

echo "Bootstrapping InkyTinky CI/CD in region ${AWS_REGION} for ${GITHUB_REPO}"
echo "Using GitHub OIDC subject prefix: ${OIDC_SUB_PREFIX}"

# 1. Ensure GitHub OIDC identity provider exists.
OIDC_ARN="arn:aws:iam::${ACCOUNT_ID}:oidc-provider/token.actions.githubusercontent.com"
if ! aws "${AWS_ARGS[@]}" iam get-open-id-connect-provider --open-id-connect-provider-arn "$OIDC_ARN" >/dev/null 2>&1; then
  echo "Creating GitHub OIDC provider in IAM ..."
  aws "${AWS_ARGS[@]}" iam create-open-id-connect-provider \
    --url "https://token.actions.githubusercontent.com" \
    --client-id-list "sts.amazonaws.com" \
    --thumbprint-list "6938fd4d98bab03faadb97b34396831e3780aea1" "1c58a3a8518e8759bf075b76b750d4f2df264fcd" >/dev/null
else
  echo "GitHub OIDC provider already exists."
fi

# 1b. Provision a dedicated private, versioned, SSE-S3 (`AES256`) artifacts bucket for AWS Lambda
# Web Function `.zip` bundles. Unlike the CDK bootstrap bucket (which uses AWS-managed `aws:kms`
# where `lambda.amazonaws.com` cannot be granted `kms:Decrypt`), an SSE-S3 bucket with an explicit
# `lambda.amazonaws.com` bucket policy lets `AWS::Lambda::WebFunctionRevision` fetch bundles cleanly.
WEB_ARTIFACTS_BUCKET="inkling-web-ssr-artifacts-${ACCOUNT_ID}-${AWS_REGION}"
if ! aws "${AWS_ARGS[@]}" s3api head-bucket --bucket "$WEB_ARTIFACTS_BUCKET" >/dev/null 2>&1; then
  echo "Creating SSE-S3 Lambda Web Function artifacts bucket s3://${WEB_ARTIFACTS_BUCKET} ..."
  if [[ "$AWS_REGION" == "us-east-1" ]]; then
    aws "${AWS_ARGS[@]}" s3api create-bucket --bucket "$WEB_ARTIFACTS_BUCKET" >/dev/null
  else
    aws "${AWS_ARGS[@]}" s3api create-bucket \
      --bucket "$WEB_ARTIFACTS_BUCKET" \
      --create-bucket-configuration "LocationConstraint=${AWS_REGION}" >/dev/null
  fi
fi
aws "${AWS_ARGS[@]}" s3api put-public-access-block \
  --bucket "$WEB_ARTIFACTS_BUCKET" \
  --public-access-block-configuration \
    "BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true" >/dev/null
aws "${AWS_ARGS[@]}" s3api put-bucket-versioning \
  --bucket "$WEB_ARTIFACTS_BUCKET" \
  --versioning-configuration Status=Enabled >/dev/null
aws "${AWS_ARGS[@]}" s3api put-bucket-encryption \
  --bucket "$WEB_ARTIFACTS_BUCKET" \
  --server-side-encryption-configuration \
    '{"Rules":[{"ApplyServerSideEncryptionByDefault":{"SSEAlgorithm":"AES256"}}]}' >/dev/null
aws "${AWS_ARGS[@]}" s3api put-bucket-lifecycle-configuration \
  --bucket "$WEB_ARTIFACTS_BUCKET" \
  --lifecycle-configuration \
    '{"Rules":[{"ID":"ExpireOldSsrBundles","Status":"Enabled","Filter":{"Prefix":"web-ssr/"},"Expiration":{"Days":30},"NoncurrentVersionExpiration":{"NoncurrentDays":7}}]}' >/dev/null
WEB_ARTIFACTS_POLICY="$(python3 - "$WEB_ARTIFACTS_BUCKET" "$ACCOUNT_ID" <<'PY'
import json, sys
bucket, account = sys.argv[1], sys.argv[2]
print(json.dumps({
    "Version": "2012-10-17",
    "Statement": [
        {
            "Sid": "AllowSSLRequestsOnly",
            "Effect": "Deny",
            "Principal": "*",
            "Action": "s3:*",
            "Resource": [f"arn:aws:s3:::{bucket}", f"arn:aws:s3:::{bucket}/*"],
            "Condition": {"Bool": {"aws:SecureTransport": "false"}},
        },
        {
            "Sid": "AllowLambdaWebFunctionsReadArtifacts",
            "Effect": "Allow",
            "Principal": {"Service": "lambda.amazonaws.com"},
            "Action": ["s3:GetObject", "s3:GetObjectVersion"],
            "Resource": f"arn:aws:s3:::{bucket}/*",
            "Condition": {"StringEquals": {"aws:SourceAccount": account}},
        },
    ],
}))
PY
)"
aws "${AWS_ARGS[@]}" s3api put-bucket-policy \
  --bucket "$WEB_ARTIFACTS_BUCKET" \
  --policy "$WEB_ARTIFACTS_POLICY" >/dev/null

TMP_DIR="$(mktemp -d)"
chmod 700 "$TMP_DIR"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

ensure_env() {
  local gh_env="$1"
  local cdk_env="$2"
  local site_domain="${3:-}"
  local role_name="${gh_env}-inkling-portal-gh"
  local role_arn="arn:aws:iam::${ACCOUNT_ID}:role/${role_name}"
  local signing_secret_name="inkling-portal/${cdk_env}/signing-private-key"
  local origin_secret_name="inkling-portal/${cdk_env}/origin-verify-token"

  echo "=== Configuring environment: GitHub='${gh_env}' / CDK='${cdk_env}' ==="

  # 2a. RSA-2048 PKCS#8 signing private key in Secrets Manager + derived SPKI public key PEM.
  local priv_pem="$TMP_DIR/${cdk_env}-private.pem"
  local pub_pem="$TMP_DIR/${cdk_env}-public.pem"

  if aws "${AWS_ARGS[@]}" secretsmanager describe-secret \
    --secret-id "$signing_secret_name" >/dev/null 2>&1; then
    echo "Signing secret exists (${signing_secret_name}); deriving SPKI public key ..."
    aws "${AWS_ARGS[@]}" secretsmanager get-secret-value \
      --secret-id "$signing_secret_name" --query SecretString --output text > "$priv_pem"
    chmod 600 "$priv_pem"
    openssl pkey -in "$priv_pem" -pubout -out "$pub_pem" 2>/dev/null
  else
    echo "Generating new RSA-2048 PKCS#8 keypair -> Secrets Manager (${signing_secret_name}) ..."
    openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$priv_pem" 2>/dev/null
    chmod 600 "$priv_pem"
    openssl pkey -in "$priv_pem" -pubout -out "$pub_pem" 2>/dev/null
    aws "${AWS_ARGS[@]}" secretsmanager create-secret \
      --name "$signing_secret_name" \
      --description "CloudFront /corpus/* RSA-2048 PKCS#8 signing private key (${cdk_env})" \
      --secret-string "file://${priv_pem}" >/dev/null
  fi
  rm -f "$priv_pem"

  local signing_secret_arn
  signing_secret_arn="$(aws "${AWS_ARGS[@]}" secretsmanager describe-secret \
    --secret-id "$signing_secret_name" --query ARN --output text)"

  # 2b. High-entropy X-Origin-Verify shared token in Secrets Manager.
  if ! aws "${AWS_ARGS[@]}" secretsmanager describe-secret \
    --secret-id "$origin_secret_name" >/dev/null 2>&1; then
    echo "Generating new X-Origin-Verify token -> Secrets Manager (${origin_secret_name}) ..."
    local origin_token_file="$TMP_DIR/${cdk_env}-origin.txt"
    openssl rand -hex 32 | tr -d '\n' > "$origin_token_file"
    chmod 600 "$origin_token_file"
    aws "${AWS_ARGS[@]}" secretsmanager create-secret \
      --name "$origin_secret_name" \
      --description "CloudFront -> API Gateway X-Origin-Verify shared secret (${cdk_env})" \
      --secret-string "file://${origin_token_file}" >/dev/null
    rm -f "$origin_token_file"
  else
    echo "Origin verify secret exists (${origin_secret_name})"
  fi

  local origin_secret_arn
  origin_secret_arn="$(aws "${AWS_ARGS[@]}" secretsmanager describe-secret \
    --secret-id "$origin_secret_name" --query ARN --output text)"

  # 3. Environment-scoped GitHub OIDC IAM role.
  local trust_policy="$TMP_DIR/${cdk_env}-trust.json"
  cat > "$trust_policy" <<EOF
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Principal": {
        "Federated": "${OIDC_ARN}"
      },
      "Action": "sts:AssumeRoleWithWebIdentity",
      "Condition": {
        "StringEquals": {
          "token.actions.githubusercontent.com:aud": "sts.amazonaws.com",
          "token.actions.githubusercontent.com:sub": "${OIDC_SUB_PREFIX}:environment:${gh_env}"
        }
      }
    }
  ]
}
EOF

  if ! aws "${AWS_ARGS[@]}" iam get-role --role-name "$role_name" >/dev/null 2>&1; then
    echo "Creating IAM OIDC role ${role_name} ..."
    aws "${AWS_ARGS[@]}" iam create-role \
      --role-name "$role_name" \
      --description "GitHub Actions OIDC deploy role for InkyTinky portal (${cdk_env})" \
      --assume-role-policy-document "file://${trust_policy}" >/dev/null
  else
    echo "Updating trust policy on existing IAM role ${role_name} ..."
    aws "${AWS_ARGS[@]}" iam update-assume-role-policy \
      --role-name "$role_name" \
      --policy-document "file://${trust_policy}" >/dev/null
  fi

  local deploy_policy="$TMP_DIR/${cdk_env}-policy.json"
  # CloudFormation truncates stack-name prefixes in auto-generated S3/Lambda physical IDs at 25 chars
  # (e.g., `InklingPortalStack-staging` -> `InklingPortalStack-stagin-`).
  local stack_name="InklingPortalStack-${cdk_env}"
  local cfn_prefix="${stack_name:0:25}"
  local s3_prefix
  s3_prefix="$(printf '%s' "$cfn_prefix" | tr '[:upper:]' '[:lower:]')"
  cat > "$deploy_policy" <<EOF
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AssumeCdkBootstrapRoles",
      "Effect": "Allow",
      "Action": "sts:AssumeRole",
      "Resource": "arn:aws:iam::${ACCOUNT_ID}:role/cdk-hnb659fds-*-${ACCOUNT_ID}-${AWS_REGION}"
    },
    {
      "Sid": "ReadCdkBootstrapVersion",
      "Effect": "Allow",
      "Action": "ssm:GetParameter",
      "Resource": "arn:aws:ssm:${AWS_REGION}:${ACCOUNT_ID}:parameter/cdk-bootstrap/hnb659fds/version"
    },
    {
      "Sid": "DescribePortalStack",
      "Effect": "Allow",
      "Action": [
        "cloudformation:DescribeStacks",
        "cloudformation:DescribeStackEvents"
      ],
      "Resource": "arn:aws:cloudformation:${AWS_REGION}:${ACCOUNT_ID}:stack/${stack_name}/*"
    },
    {
      "Sid": "SyncWebAndCorpusBuckets",
      "Effect": "Allow",
      "Action": [
        "s3:ListBucket",
        "s3:GetObject",
        "s3:PutObject",
        "s3:DeleteObject"
      ],
      "Resource": [
        "arn:aws:s3:::${s3_prefix}-*",
        "arn:aws:s3:::${s3_prefix}-*/*",
        "arn:aws:s3:::${WEB_ARTIFACTS_BUCKET}",
        "arn:aws:s3:::${WEB_ARTIFACTS_BUCKET}/*"
      ]
    },
    {
      "Sid": "InvalidateCloudFrontShell",
      "Effect": "Allow",
      "Action": "cloudfront:CreateInvalidation",
      "Resource": "arn:aws:cloudfront::${ACCOUNT_ID}:distribution/*"
    },
    {
      "Sid": "InvokeIndexerLambda",
      "Effect": "Allow",
      "Action": "lambda:InvokeFunction",
      "Resource": "arn:aws:lambda:${AWS_REGION}:${ACCOUNT_ID}:function:${cfn_prefix}-*"
    }
  ]
}
EOF

  aws "${AWS_ARGS[@]}" iam put-role-policy \
    --role-name "$role_name" \
    --policy-name "inkling-portal-ci-deploy-${cdk_env}" \
    --policy-document "file://${deploy_policy}" >/dev/null

  # 4. Provision GitHub Environment secrets & configuration variables.
  echo "Configuring GitHub environment '${gh_env}' secrets and variables ..."
  gh api --method PUT "repos/${GITHUB_REPO}/environments/${gh_env}" >/dev/null

  gh secret set AWS_ACCOUNT_ID --repo "$GITHUB_REPO" --env "$gh_env" --body "$ACCOUNT_ID"
  gh secret set AWS_ROLE_ARN --repo "$GITHUB_REPO" --env "$gh_env" --body "$role_arn"
  gh secret set SIGNING_KEY_SECRET_ARN --repo "$GITHUB_REPO" --env "$gh_env" --body "$signing_secret_arn"
  gh secret set ORIGIN_VERIFY_SECRET_ARN --repo "$GITHUB_REPO" --env "$gh_env" --body "$origin_secret_arn"

  gh variable set AWS_REGION --repo "$GITHUB_REPO" --env "$gh_env" --body "$AWS_REGION"
  gh variable set CDK_ENV_NAME --repo "$GITHUB_REPO" --env "$gh_env" --body "$cdk_env"
  gh variable set CLOUDFRONT_SIGNING_PUBLIC_KEY_PEM --repo "$GITHUB_REPO" --env "$gh_env" < "$pub_pem"

  if [[ -n "$site_domain" && -n "$HOSTED_ZONE_ID" && -n "$HOSTED_ZONE_NAME" ]]; then
    gh secret set HOSTED_ZONE_ID --repo "$GITHUB_REPO" --env "$gh_env" --body "$HOSTED_ZONE_ID"
    gh variable set SITE_DOMAIN --repo "$GITHUB_REPO" --env "$gh_env" --body "$site_domain"
    gh variable set HOSTED_ZONE_NAME --repo "$GITHUB_REPO" --env "$gh_env" --body "$HOSTED_ZONE_NAME"
    echo "  Custom domain configured: https://${site_domain}"
  fi
}

ensure_env "staging" "staging" "$STAGING_DOMAIN"
ensure_env "production" "prod" "$PROD_DOMAIN"

echo "Ensuring GitHub Actions is allowed to create release PRs ..."
gh api --method PUT "repos/${GITHUB_REPO}/actions/permissions/workflow" \
  -f default_workflow_permissions=read \
  -F can_approve_pull_request_reviews=true >/dev/null

echo "Bootstrap complete for staging and production."
