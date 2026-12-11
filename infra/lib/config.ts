import * as v from 'valibot';

const SIGNED_URL_TTL_SECONDS_MIN = 30;
const SIGNED_URL_TTL_SECONDS_DEFAULT = 300;
const SIGNED_URL_TTL_SECONDS_MAX = 900;
const FULL_REBUILD_BATCH_THRESHOLD_MIN = 1;
const FULL_REBUILD_BATCH_THRESHOLD_DEFAULT = 200;
const FULL_REBUILD_BATCH_THRESHOLD_MAX = 1_000;
const S3_FETCH_CONCURRENCY_MIN = 1;
const S3_FETCH_CONCURRENCY_DEFAULT = 32;
const S3_FETCH_CONCURRENCY_MAX = 64;
const S3_UPLOAD_CONCURRENCY_MIN = 1;
const S3_UPLOAD_CONCURRENCY_DEFAULT = 16;
const S3_UPLOAD_CONCURRENCY_MAX = 32;
export const INDEXER_LAMBDA_MEMORY_MIB = 1_024;
export const INDEXER_LAMBDA_TIMEOUT_SECONDS = 60;
export const SQS_VISIBILITY_TIMEOUT_SECONDS = 300;
export const SQS_FIFO_BATCH_SIZE_MAX = 10;
export const SQS_MAX_RECEIVE_COUNT = 5;
export const SHARD_RETIRED_EXPIRY_DAYS = 1;
export const PROJECT_VERIFY_LAMBDA_MEMORY_MIB = 512;
export const PROJECT_VERIFY_LAMBDA_TIMEOUT_SECONDS = 30;
export const PROJECT_VERIFY_VISIBILITY_TIMEOUT_SECONDS = 180;
export const PROJECT_VERIFY_BATCH_SIZE_MAX = 5;
export const PROJECT_ASSESS_LAMBDA_MEMORY_MIB = 3_008;
export const PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB = 4_096;
export const PROJECT_ASSESS_LAMBDA_TIMEOUT_SECONDS = 900;
export const PROJECT_ASSESS_VISIBILITY_TIMEOUT_SECONDS = 1_080;
export const PROJECT_ASSESS_MAX_CONCURRENCY = 3;
export const PROJECT_ASSESS_MAX_RECEIVE_COUNT = 3;
export const PROJECT_WATCHER_LAMBDA_MEMORY_MIB = 256;
export const PROJECT_WATCHER_LAMBDA_TIMEOUT_SECONDS = 60;

const NonEmptyStringSchema = v.pipe(v.string(), v.trim(), v.minLength(1));
const DnsHostnameSchema = v.pipe(
  NonEmptyStringSchema,
  v.regex(/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$/),
);
const HostedZoneIdSchema = v.pipe(NonEmptyStringSchema, v.regex(/^Z[A-Z0-9]+$/));
const NANUS_BUILTIN_PROVIDERS = new Set(['anthropic', 'openai', 'deepseek', 'zai', 'inception']);
const NANUS_CUSTOM_PROVIDER_REGEX = /^[a-z0-9][a-z0-9_-]{0,63}$/;

const PortalStackConfigSchema = v.strictObject({
  envName: v.optional(v.picklist(['dev', 'staging', 'prod']), 'dev'),
  bundleKey: v.optional(v.pipe(v.string(), v.regex(/^[a-z0-9][a-z0-9._-]{0,127}$/)), 'inkling'),
  signingPublicKeyPem: NonEmptyStringSchema,
  signingKeySecretArn: v.pipe(
    NonEmptyStringSchema,
    v.regex(/^arn:aws:secretsmanager:[a-z0-9-]+:\d{12}:secret:.+$/),
  ),
  originVerifySecretArn: v.pipe(
    NonEmptyStringSchema,
    v.regex(/^arn:aws:secretsmanager:[a-z0-9-]+:\d{12}:secret:.+$/),
  ),
  originVerifyHeaderValue: NonEmptyStringSchema,
  domainName: v.optional(DnsHostnameSchema),
  hostedZoneId: v.optional(HostedZoneIdSchema),
  hostedZoneName: v.optional(DnsHostnameSchema),
  signedUrlTtlSeconds: v.optional(
    v.pipe(
      v.number(),
      v.integer(),
      v.minValue(SIGNED_URL_TTL_SECONDS_MIN),
      v.maxValue(SIGNED_URL_TTL_SECONDS_MAX),
    ),
    SIGNED_URL_TTL_SECONDS_DEFAULT,
  ),
  fullRebuildBatchThreshold: v.optional(
    v.pipe(
      v.number(),
      v.integer(),
      v.minValue(FULL_REBUILD_BATCH_THRESHOLD_MIN),
      v.maxValue(FULL_REBUILD_BATCH_THRESHOLD_MAX),
    ),
    FULL_REBUILD_BATCH_THRESHOLD_DEFAULT,
  ),
  s3FetchConcurrency: v.optional(
    v.pipe(
      v.number(),
      v.integer(),
      v.minValue(S3_FETCH_CONCURRENCY_MIN),
      v.maxValue(S3_FETCH_CONCURRENCY_MAX),
    ),
    S3_FETCH_CONCURRENCY_DEFAULT,
  ),
  s3UploadConcurrency: v.optional(
    v.pipe(
      v.number(),
      v.integer(),
      v.minValue(S3_UPLOAD_CONCURRENCY_MIN),
      v.maxValue(S3_UPLOAD_CONCURRENCY_MAX),
    ),
    S3_UPLOAD_CONCURRENCY_DEFAULT,
  ),
  apiLambdaCodeDir: v.optional(NonEmptyStringSchema),
  indexerLambdaCodeDir: v.optional(NonEmptyStringSchema),
  projectVerifierLambdaCodeDir: v.optional(NonEmptyStringSchema),
  projectWatcherLambdaCodeDir: v.optional(NonEmptyStringSchema),
  projectAssessorImageDir: v.optional(NonEmptyStringSchema),
  nanusLlmSecretArn: v.optional(
    v.pipe(NonEmptyStringSchema, v.regex(/^arn:aws:secretsmanager:[a-z0-9-]+:\d{12}:secret:.+$/)),
    'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-nanus-llm-key-placeholder',
  ),
  nanusProvider: v.optional(NonEmptyStringSchema, 'anthropic'),
  nanusModel: v.optional(NonEmptyStringSchema, 'claude-sonnet-4-20250514'),
  nanusBaseUrl: v.optional(NonEmptyStringSchema),
  nanusContextMode: v.optional(v.picklist(['managed', 'legacy']), 'managed'),
  nanusStreamUsage: v.optional(v.picklist(['true', 'false']), 'true'),
});

/** Validated deployment configuration for [`PortalStack`]. */
export type PortalStackConfig = v.InferOutput<typeof PortalStackConfigSchema>;

/** Parses and enforces all declared limits on stack configuration at synthesis time. */
export function parsePortalStackConfig(raw: unknown): PortalStackConfig {
  const parsed = v.safeParse(PortalStackConfigSchema, raw);
  if (!parsed.success) {
    const summary = parsed.issues.map((issue) => issue.message).join('; ');
    throw new Error(`Invalid PortalStackConfig: ${summary}`);
  }
  const cfg = parsed.output;
  if (!cfg.signingPublicKeyPem.includes('BEGIN PUBLIC KEY')) {
    throw new Error('signingPublicKeyPem must be an SPKI PEM-encoded RSA public key');
  }
  const domainFields = [cfg.domainName, cfg.hostedZoneId, cfg.hostedZoneName];
  const presentDomainFields = domainFields.filter((f) => f !== undefined).length;
  if (presentDomainFields !== 0 && presentDomainFields !== 3) {
    throw new Error('domainName, hostedZoneId, and hostedZoneName must all be provided together');
  }
  if (
    cfg.domainName !== undefined &&
    cfg.hostedZoneName !== undefined &&
    cfg.domainName !== cfg.hostedZoneName &&
    !cfg.domainName.endsWith(`.${cfg.hostedZoneName}`)
  ) {
    throw new Error(
      `domainName (${cfg.domainName}) must equal or be a subdomain of hostedZoneName (${cfg.hostedZoneName})`,
    );
  }
  const normalizedProvider = cfg.nanusProvider.trim().toLowerCase();
  if (!NANUS_BUILTIN_PROVIDERS.has(normalizedProvider)) {
    if (!NANUS_CUSTOM_PROVIDER_REGEX.test(normalizedProvider)) {
      throw new Error(
        `Custom nanusProvider (${cfg.nanusProvider}) must match ^[a-z0-9][a-z0-9_-]{0,63}$`,
      );
    }
    if (
      cfg.nanusBaseUrl === undefined ||
      (!cfg.nanusBaseUrl.startsWith('http://') && !cfg.nanusBaseUrl.startsWith('https://'))
    ) {
      throw new Error(
        `Custom nanusProvider (${normalizedProvider}) requires an http:// or https:// nanusBaseUrl`,
      );
    }
  } else if (
    cfg.nanusBaseUrl !== undefined &&
    !cfg.nanusBaseUrl.startsWith('http://') &&
    !cfg.nanusBaseUrl.startsWith('https://')
  ) {
    throw new Error('nanusBaseUrl must start with http:// or https://');
  }
  // AWS::CloudFront::PublicKey rejects EncodedKey values lacking a trailing LF newline.
  const normalizedPem = `${cfg.signingPublicKeyPem.replaceAll('\r\n', '\n').trim()}\n`;
  return {
    ...cfg,
    nanusProvider: normalizedProvider,
    signingPublicKeyPem: normalizedPem,
  };
}
