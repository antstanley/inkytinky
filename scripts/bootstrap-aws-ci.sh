#!/usr/bin/env bash
set -euo pipefail

# Idempotent one-time AWS + GitHub CI/CD bootstrap for staging and prod deployments.
#
# Provisions in the target AWS account/region:
#   1. IAM GitHub OIDC provider (https://token.actions.githubusercontent.com)
#   2. Per-environment Secrets Manager RSA-2048 PKCS#8 private key + X-Origin-Verify token
#      (private key material NEVER leaves AWS Secrets Manager or local ephemeral memory)
#   3. Per-environment OIDC IAM deploy roles scoped strictly to GitHub Environment subjects
#   4. GitHub Environments (`staging`, `production`) populated with non-secret ARNs & public keys

AWS_PROFILE_NAME="${AWS_PROFILE_NAME:-inky-playground}"
AWS_REGION="${AWS_REGION:-us-east-1}"
GITHUB_REPO="${GITHUB_REPO:-antstanley/inkling-research-graph}"

ACCOUNT_ID="$(aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" sts get-caller-identity --query Account --output text)"
OIDC_SUB_PREFIX="$(gh api "repos/${GITHUB_REPO}/actions/oidc/customization/sub" --jq '.sub_claim_prefix // empty')"
if [[ -z "$OIDC_SUB_PREFIX" ]]; then
  OIDC_SUB_PREFIX="repo:${GITHUB_REPO}"
fi
echo "Bootstrapping Inkling Research Portal CI/CD in AWS account $ACCOUNT_ID ($AWS_REGION) for $GITHUB_REPO"
echo "Using GitHub OIDC subject prefix: $OIDC_SUB_PREFIX"

# 1. Ensure GitHub OIDC identity provider exists.
OIDC_ARN="arn:aws:iam::${ACCOUNT_ID}:oidc-provider/token.actions.githubusercontent.com"
if ! aws --profile "$AWS_PROFILE_NAME" iam get-open-id-connect-provider --open-id-connect-provider-arn "$OIDC_ARN" >/dev/null 2>&1; then
  echo "Creating GitHub OIDC provider in IAM ..."
  aws --profile "$AWS_PROFILE_NAME" iam create-open-id-connect-provider \
    --url "https://token.actions.githubusercontent.com" \
    --client-id-list "sts.amazonaws.com" \
    --thumbprint-list "6938fd4d98bab03faadb97b34396831e3780aea1" "1c58a3a8518e8759bf075b76b750d4f2df264fcd" >/dev/null
else
  echo "GitHub OIDC provider already exists: $OIDC_ARN"
fi

TMP_DIR="$(mktemp -d)"
chmod 700 "$TMP_DIR"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

ensure_env() {
  local gh_env="$1"
  local cdk_env="$2"
  local role_name="${gh_env}-inkling-portal-gh"
  local signing_secret_name="inkling-portal/${cdk_env}/signing-private-key"
  local origin_secret_name="inkling-portal/${cdk_env}/origin-verify-token"

  echo "=== Configuring environment: GitHub='$gh_env' / CDK='$cdk_env' ==="

  # 2a. RSA-2048 PKCS#8 signing private key in Secrets Manager + derived SPKI public key PEM.
  local priv_pem="$TMP_DIR/${cdk_env}-private.pem"
  local pub_pem="$TMP_DIR/${cdk_env}-public.pem"

  if aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager describe-secret \
    --secret-id "$signing_secret_name" >/dev/null 2>&1; then
    echo "Signing secret exists ($signing_secret_name); deriving SPKI public key ..."
    aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager get-secret-value \
      --secret-id "$signing_secret_name" --query SecretString --output text > "$priv_pem"
    chmod 600 "$priv_pem"
    openssl pkey -in "$priv_pem" -pubout -out "$pub_pem" 2>/dev/null
  else
    echo "Generating new RSA-2048 PKCS#8 keypair -> Secrets Manager ($signing_secret_name) ..."
    openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$priv_pem" 2>/dev/null
    chmod 600 "$priv_pem"
    openssl pkey -in "$priv_pem" -pubout -out "$pub_pem" 2>/dev/null
    aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager create-secret \
      --name "$signing_secret_name" \
      --description "CloudFront /corpus/* RSA-2048 PKCS#8 signing private key (${cdk_env})" \
      --secret-string "file://${priv_pem}" >/dev/null
  fi
  rm -f "$priv_pem"

  local signing_secret_arn
  signing_secret_arn="$(aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager describe-secret \
    --secret-id "$signing_secret_name" --query ARN --output text)"

  # 2b. High-entropy X-Origin-Verify shared token in Secrets Manager.
  if ! aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager describe-secret \
    --secret-id "$origin_secret_name" >/dev/null 2>&1; then
    echo "Generating new X-Origin-Verify token -> Secrets Manager ($origin_secret_name) ..."
    local origin_token_file="$TMP_DIR/${cdk_env}-origin.txt"
    openssl rand -hex 32 | tr -d '\n' > "$origin_token_file"
    chmod 600 "$origin_token_file"
    aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager create-secret \
      --name "$origin_secret_name" \
      --description "CloudFront -> API Gateway X-Origin-Verify shared secret (${cdk_env})" \
      --secret-string "file://${origin_token_file}" >/dev/null
    rm -f "$origin_token_file"
  else
    echo "Origin verify secret exists ($origin_secret_name)"
  fi

  local origin_secret_arn
  origin_secret_arn="$(aws --profile "$AWS_PROFILE_NAME" --region "$AWS_REGION" secretsmanager describe-secret \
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

  if ! aws --profile "$AWS_PROFILE_NAME" iam get-role --role-name "$role_name" >/dev/null 2>&1; then
    echo "Creating IAM OIDC role $role_name ..."
    aws --profile "$AWS_PROFILE_NAME" iam create-role \
      --role-name "$role_name" \
      --description "GitHub Actions OIDC deploy role for Inkling Research Portal (${cdk_env})" \
      --assume-role-policy-document "file://${trust_policy}" >/dev/null
  else
    echo "Updating trust policy on existing IAM role $role_name ..."
    aws --profile "$AWS_PROFILE_NAME" iam update-assume-role-policy \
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
        "arn:aws:s3:::${s3_prefix}-*/*"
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

  aws --profile "$AWS_PROFILE_NAME" iam put-role-policy \
    --role-name "$role_name" \
    --policy-name "inkling-portal-ci-deploy-${cdk_env}" \
    --policy-document "file://${deploy_policy}" >/dev/null

  # 4. Provision GitHub Environment and non-secret deployment variables.
  echo "Configuring GitHub environment '$gh_env' variables ..."
  gh api --method PUT "repos/${GITHUB_REPO}/environments/${gh_env}" >/dev/null
  gh variable set SIGNING_KEY_SECRET_ARN --repo "$GITHUB_REPO" --env "$gh_env" --body "$signing_secret_arn"
  gh variable set ORIGIN_VERIFY_SECRET_ARN --repo "$GITHUB_REPO" --env "$gh_env" --body "$origin_secret_arn"
  gh variable set CLOUDFRONT_SIGNING_PUBLIC_KEY_PEM --repo "$GITHUB_REPO" --env "$gh_env" < "$pub_pem"

  echo "  Role ARN: arn:aws:iam::${ACCOUNT_ID}:role/${role_name}"
  echo "  Signing secret ARN: $signing_secret_arn"
  echo "  Origin verify secret ARN: $origin_secret_arn"
}

ensure_env "staging" "staging"
ensure_env "production" "prod"

echo "Ensuring GitHub Actions is allowed to create release PRs ..."
gh api --method PUT "repos/${GITHUB_REPO}/actions/permissions/workflow" \
  -f default_workflow_permissions=read \
  -F can_approve_pull_request_reviews=true >/dev/null

echo "Bootstrap complete for staging and production."
