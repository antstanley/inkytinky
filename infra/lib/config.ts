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
export const WEB_SSR_LAMBDA_TIMEOUT_SECONDS = 15;
export const WEB_SSR_LAMBDA_MAX_CONCURRENCY = 64;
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
export const NANUS_TIMEOUT_SECONDS_GPU = 780;
export const PROJECT_ASSESS_ESM_MAX_CONCURRENCY = 3;
// AWS Lambda SQS Event Source Mapping enforces ScalingConfig.MaximumConcurrency >= 2, so GPU mode's strict
// 1-at-a-time execution comes from the SQS FIFO single MessageGroupId ("project-assess") + batchSize 1.
export const PROJECT_ASSESS_ESM_MAX_CONCURRENCY_GPU = 2;
export const PROJECT_ASSESS_MAX_RECEIVE_COUNT = 3;
export const PROJECT_WATCHER_LAMBDA_MEMORY_MIB = 256;
export const PROJECT_WATCHER_LAMBDA_TIMEOUT_SECONDS = 60;

const INFERENCE_GPU_MEMORY_MIB_G6E = 24_576;
const INFERENCE_GPU_MEMORY_MIB_G6E_MONO = 16_384;
const INFERENCE_GPU_MEMORY_MIB_24G = 8_192;
const INFERENCE_GPU_MEM_GIB_PER_VCPU_G6E = 8.0;
const INFERENCE_GPU_MEM_GIB_PER_VCPU_24G = 4.0;
export const INFERENCE_GPU_EPHEMERAL_MIB = 32_768;
export const INFERENCE_GPU_TIMEOUT_SECONDS = 900;
export const INFERENCE_GPU_MAX_CONCURRENCY_PER_ENV = 1;
export const INFERENCE_LOGS_IPV6_REGION = 'us-east-1';
// Block in https://ip-ranges.amazonaws.com/ip-ranges.json (region us-east-1, services AMAZON and EC2)
// that holds logs.us-east-1.api.aws. Other dual-stack endpoints, such as lambda.us-east-1.api.aws, sit
// in other blocks. Allowing only this block, not every us-east-1 range, stays within the default quota
// of 60 rules per security group.
export const INFERENCE_LOGS_IPV6_CIDR = '2600:1f70:8000::/39';
const INFERENCE_GPU_MIN_ENVS = 0;
const INFERENCE_GPU_MAX_ENVS = 1;
const INFERENCE_GPU_MAX_VCPU = 12;
export const INFERENCE_POOL_RAM_BUDGET_GIB_G6E = 14.0;
export const INFERENCE_POOL_RAM_BUDGET_GIB_24G = 4.0;
export const INFERENCE_POOL_TMP_BUDGET_GIB = 24.0;
export const INFERENCE_POOL_MAX_ACTIVE_TOKS = 500_000;
export const INFERENCE_POOL_TOP_CHUNKS = 2;
export const INFERENCE_POOL_SLAB_PAGES = 256;
export const INFERENCE_POOL_SPARSE_LEADERS = 8;

const NonEmptyStringSchema = v.pipe(v.string(), v.trim(), v.minLength(1));
const DnsHostnameSchema = v.pipe(
  NonEmptyStringSchema,
  v.regex(/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$/),
);
const HostedZoneIdSchema = v.pipe(NonEmptyStringSchema, v.regex(/^Z[A-Z0-9]+$/));
const NANUS_BUILTIN_PROVIDERS = new Set(['anthropic', 'openai', 'deepseek', 'zai', 'inception']);
const NANUS_CUSTOM_PROVIDER_REGEX = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const ECR_IMAGE_URI_REGEX =
  /^\d{12}\.dkr\.ecr\.[a-z0-9-]+\.amazonaws\.com\/[a-z0-9][a-z0-9._/-]*(?::[a-zA-Z0-9._-]+|@sha256:[0-9a-f]{64})$/;
const PUBLISHED_LAMBDA_ARN_REGEX =
  /^arn:aws:lambda:[a-z0-9-]+:\d{12}:function:[a-zA-Z0-9-_]+:\$LATEST\.PUBLISHED$/;
const S3_BUCKET_NAME_REGEX = /^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$/;
const EC2_INSTANCE_TYPE_REGEX = /^[a-z][a-z0-9]*\.[a-z0-9]+$/;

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
  webFunctionS3Bucket: v.optional(v.pipe(NonEmptyStringSchema, v.regex(S3_BUCKET_NAME_REGEX))),
  webFunctionS3Key: v.optional(NonEmptyStringSchema),
  nanusLlmSecretArn: v.optional(
    v.pipe(NonEmptyStringSchema, v.regex(/^arn:aws:secretsmanager:[a-z0-9-]+:\d{12}:secret:.+$/)),
    'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-nanus-llm-key-placeholder',
  ),
  nanusProvider: v.optional(NonEmptyStringSchema, 'anthropic'),
  nanusModel: v.optional(NonEmptyStringSchema, 'claude-sonnet-4-20250514'),
  nanusBaseUrl: v.optional(NonEmptyStringSchema),
  nanusContextMode: v.optional(v.picklist(['managed', 'legacy'])),
  nanusStreamUsage: v.optional(v.picklist(['true', 'false']), 'true'),
  enableGpuInference: v.optional(v.boolean(), false),
  sharedInferenceLambdaArn: v.optional(
    v.pipe(NonEmptyStringSchema, v.regex(PUBLISHED_LAMBDA_ARN_REGEX)),
  ),
  inferenceStreaming: v.optional(v.boolean(), true),
  inferenceImageUri: v.optional(v.pipe(NonEmptyStringSchema, v.regex(ECR_IMAGE_URI_REGEX))),
  inferenceModelBucketName: v.optional(
    v.pipe(NonEmptyStringSchema, v.regex(S3_BUCKET_NAME_REGEX)),
    'inky-lambda-models-977033859625-us-east-1',
  ),
  inferenceModelS3Key: v.optional(NonEmptyStringSchema, 'Inkling-2-Mini-Q4_K_M.gguf'),
  inferenceCartridgeMode: v.optional(v.picklist(['pool', 'monolithic', 'none']), 'pool'),
  inferencePoolS3Prefix: v.optional(
    NonEmptyStringSchema,
    'cartridges/inkling-research-graph/full_105/',
  ),
  inferenceMonolithicIkvKey: v.optional(
    NonEmptyStringSchema,
    'cartridges/inkling-research-graph/monolithic/research_notes_684k.ikv',
  ),
  inferenceInstanceTypes: v.optional(
    v.pipe(
      v.array(v.pipe(NonEmptyStringSchema, v.regex(EC2_INSTANCE_TYPE_REGEX))),
      v.minLength(1),
      v.maxLength(8),
    ),
    ['g6e.xlarge'],
  ),
  inferenceAcceleratorGib: v.optional(v.picklist([24, 48]), 48),
  inferenceMemoryMib: v.optional(
    v.pipe(v.number(), v.integer(), v.minValue(2_048), v.maxValue(65_536)),
  ),
  inferenceMemoryGibPerVcpu: v.optional(v.pipe(v.number(), v.minValue(2.0), v.maxValue(8.0))),
  inferenceHostPaged: v.optional(v.boolean(), true),
  inferenceMinEnvs: v.optional(
    v.pipe(v.number(), v.integer(), v.minValue(0), v.maxValue(INFERENCE_GPU_MAX_ENVS)),
    INFERENCE_GPU_MIN_ENVS,
  ),
  inferenceMaxEnvs: v.optional(
    v.pipe(v.number(), v.integer(), v.minValue(1), v.maxValue(INFERENCE_GPU_MAX_ENVS)),
    INFERENCE_GPU_MAX_ENVS,
  ),
  inferenceMaxVcpu: v.optional(
    v.pipe(v.number(), v.integer(), v.minValue(INFERENCE_GPU_MAX_VCPU), v.maxValue(64)),
    INFERENCE_GPU_MAX_VCPU,
  ),
});

type RawPortalStackConfig = v.InferOutput<typeof PortalStackConfigSchema>;

/** Validated deployment configuration for [`PortalStack`] with resolved GPU sizing defaults. */
export type PortalStackConfig = Omit<
  RawPortalStackConfig,
  'inferenceMemoryMib' | 'inferenceMemoryGibPerVcpu' | 'nanusContextMode'
> & {
  readonly inferenceMemoryMib: number;
  readonly inferenceMemoryGibPerVcpu: number;
  readonly nanusContextMode: 'managed' | 'legacy';
};

function resolveAndValidateGpuConfig(cfg: RawPortalStackConfig): {
  readonly inferenceMemoryMib: number;
  readonly inferenceMemoryGibPerVcpu: number;
} {
  if (cfg.enableGpuInference && cfg.sharedInferenceLambdaArn !== undefined) {
    throw new Error('enableGpuInference and sharedInferenceLambdaArn are mutually exclusive');
  }
  if (cfg.enableGpuInference && cfg.inferenceImageUri === undefined) {
    throw new Error('enableGpuInference requires a valid ECR inferenceImageUri');
  }
  if (cfg.inferenceAcceleratorGib <= 24) {
    if (!cfg.inferenceHostPaged) {
      throw new Error(
        'inferenceHostPaged must be true when inferenceAcceleratorGib <= 24 to avoid Bulk-DMA VRAM OOM',
      );
    }
    if (cfg.inferenceCartridgeMode === 'monolithic') {
      throw new Error(
        'inferenceCartridgeMode cannot be monolithic when inferenceAcceleratorGib <= 24',
      );
    }
  }
  if (cfg.inferenceMinEnvs > cfg.inferenceMaxEnvs) {
    throw new Error('inferenceMinEnvs cannot exceed inferenceMaxEnvs');
  }

  const defaultMemoryMib =
    cfg.inferenceAcceleratorGib <= 24
      ? INFERENCE_GPU_MEMORY_MIB_24G
      : cfg.inferenceCartridgeMode === 'monolithic'
        ? INFERENCE_GPU_MEMORY_MIB_G6E_MONO
        : INFERENCE_GPU_MEMORY_MIB_G6E;
  const inferenceMemoryMib = cfg.inferenceMemoryMib ?? defaultMemoryMib;

  const defaultMemPerVcpu =
    inferenceMemoryMib > INFERENCE_GPU_MEMORY_MIB_G6E_MONO
      ? INFERENCE_GPU_MEM_GIB_PER_VCPU_G6E
      : INFERENCE_GPU_MEM_GIB_PER_VCPU_24G;
  const inferenceMemoryGibPerVcpu = cfg.inferenceMemoryGibPerVcpu ?? defaultMemPerVcpu;

  if (
    inferenceMemoryMib > INFERENCE_GPU_MEMORY_MIB_G6E_MONO &&
    inferenceMemoryGibPerVcpu < INFERENCE_GPU_MEM_GIB_PER_VCPU_G6E
  ) {
    throw new Error(
      `inferenceMemoryMib (${inferenceMemoryMib}) > 16384 requires inferenceMemoryGibPerVcpu >= 8.0 on 4-vCPU hosts`,
    );
  }
  return { inferenceMemoryMib, inferenceMemoryGibPerVcpu };
}

function validateNanusProviderConfig(cfg: RawPortalStackConfig): string {
  const usesGpuInference = cfg.enableGpuInference || cfg.sharedInferenceLambdaArn !== undefined;
  const normalizedProvider = cfg.nanusProvider.trim().toLowerCase();
  if (!NANUS_BUILTIN_PROVIDERS.has(normalizedProvider)) {
    if (!NANUS_CUSTOM_PROVIDER_REGEX.test(normalizedProvider)) {
      throw new Error(
        `Custom nanusProvider (${cfg.nanusProvider}) must match ^[a-z0-9][a-z0-9_-]{0,63}$`,
      );
    }
    const allowOmittedBaseUrl = usesGpuInference && normalizedProvider === 'inkling-2-mini';
    if (cfg.nanusBaseUrl === undefined) {
      if (!allowOmittedBaseUrl) {
        throw new Error(
          `Custom nanusProvider (${normalizedProvider}) requires an http:// or https:// nanusBaseUrl`,
        );
      }
    } else if (
      !cfg.nanusBaseUrl.startsWith('http://') &&
      !cfg.nanusBaseUrl.startsWith('https://')
    ) {
      throw new Error(
        `Custom nanusProvider (${normalizedProvider}) requires an http:// or https:// nanusBaseUrl`,
      );
    }
    return normalizedProvider;
  }

  if (usesGpuInference) {
    throw new Error(
      `GPU IAM inference requires a custom OpenAI-compatible nanusProvider (e.g. 'inkling-2-mini'), not built-in '${normalizedProvider}'`,
    );
  }
  if (
    cfg.nanusBaseUrl !== undefined &&
    !cfg.nanusBaseUrl.startsWith('http://') &&
    !cfg.nanusBaseUrl.startsWith('https://')
  ) {
    throw new Error('nanusBaseUrl must start with http:// or https://');
  }
  return normalizedProvider;
}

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

  if ((cfg.webFunctionS3Bucket === undefined) !== (cfg.webFunctionS3Key === undefined)) {
    throw new Error('webFunctionS3Bucket and webFunctionS3Key must be provided together');
  }

  const { inferenceMemoryMib, inferenceMemoryGibPerVcpu } = resolveAndValidateGpuConfig(cfg);
  const normalizedProvider = validateNanusProviderConfig(cfg);
  const nanusContextMode =
    cfg.nanusContextMode ??
    (NANUS_BUILTIN_PROVIDERS.has(normalizedProvider) ? 'managed' : 'legacy');

  // AWS::CloudFront::PublicKey rejects EncodedKey values lacking a trailing LF newline.
  const normalizedPem = `${cfg.signingPublicKeyPem.replaceAll('\r\n', '\n').trim()}\n`;
  return {
    ...cfg,
    inferenceMemoryMib,
    inferenceMemoryGibPerVcpu,
    nanusProvider: normalizedProvider,
    nanusContextMode,
    signingPublicKeyPem: normalizedPem,
  };
}
