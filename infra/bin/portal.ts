import { App } from 'aws-cdk-lib';

import { parsePortalStackConfig } from '../lib/config.js';
import { InferenceGpuStack } from '../lib/inference-gpu-stack.js';
import { InferenceNetworkStack } from '../lib/inference-network-stack.js';
import { PortalStack } from '../lib/portal-stack.js';

// Non-secret synth placeholder public key used only when offline `cdk synth` runs without context.
const SYNTH_PLACEHOLDER_PUBLIC_KEY_PEM = [
  '-----BEGIN PUBLIC KEY-----',
  'MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAv8jS6J5nK8hB1K1E8s2Q',
  '3mL2t7Q4P9vR1z2X3c4V5b6N7m8Q9w0E1r2T3y4U5i6O7p8A9s0D1f2G3h4J5k6L',
  '7z8X9c0V1b2N3m4Q5w6E7r8T9y0U1i2O3p4A5s6D7f8G9h0J1k2L3z4X5c6V7b8N',
  '9m0Q1w2E3r4T5y6U7i8O9p0A1s2D3f4G5h6J7k8L9z0X1c2V3b4N5m6Q7w8E9r0T',
  '1y2U3i4O5p6A7s8D9f0G1h2J3k4L5z6X7c8V9b0N1m2Q3w4E5r6T7y8U9i0O1p2A',
  '3s4D5f6G7h8J9k0L1z2X3c4V5b6N7m8Q9w0E1r2T3y4U5i6O7p8A9s0D1f2G3h4J',
  '5QIDAQAB',
  '-----END PUBLIC KEY-----',
].join('\n');

const PLACEHOLDER_SIGNING_SECRET_ARN =
  'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-portal-signing-key-placeholder';
const PLACEHOLDER_ORIGIN_VERIFY_SECRET_ARN =
  'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-portal-origin-verify-placeholder';

const app = new App();

const rawContext = (key: string): unknown => app.node.tryGetContext(key);

const nonEmptyString = (value: unknown): string | undefined =>
  typeof value === 'string' && value.trim().length > 0 ? value.trim() : undefined;

const resolveParam = (contextKey: string, envKey: string): string | undefined =>
  nonEmptyString(rawContext(contextKey)) ?? nonEmptyString(process.env[envKey]);

const resolveBool = (contextKey: string, envKey: string): boolean | undefined => {
  const ctx = rawContext(contextKey);
  if (typeof ctx === 'boolean') {
    return ctx;
  }
  const str = resolveParam(contextKey, envKey);
  if (str === undefined) {
    return undefined;
  }
  const lowered = str.toLowerCase();
  if (lowered === 'true' || lowered === '1') {
    return true;
  }
  if (lowered === 'false' || lowered === '0') {
    return false;
  }
  throw new Error(`Invalid boolean for ${contextKey}/${envKey}: ${str}`);
};

const resolveNumber = (contextKey: string, envKey: string): number | undefined => {
  const ctx = rawContext(contextKey);
  if (typeof ctx === 'number') {
    return ctx;
  }
  const str = resolveParam(contextKey, envKey);
  if (str === undefined) {
    return undefined;
  }
  const num = Number(str);
  if (!Number.isFinite(num)) {
    throw new Error(`Invalid number for ${contextKey}/${envKey}: ${str}`);
  }
  return num;
};

const resolveStringArray = (contextKey: string, envKey: string): string[] | undefined => {
  const ctx = rawContext(contextKey);
  if (Array.isArray(ctx)) {
    return ctx.map((item) => String(item).trim()).filter((item) => item.length > 0);
  }
  const str = resolveParam(contextKey, envKey);
  if (str === undefined) {
    return undefined;
  }
  return str
    .split(',')
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
};

const originVerifySecretArn =
  resolveParam('originVerifySecretArn', 'ORIGIN_VERIFY_SECRET_ARN') ??
  PLACEHOLDER_ORIGIN_VERIFY_SECRET_ARN;
const derivedOriginVerifyHeader = `{{resolve:secretsmanager:${originVerifySecretArn}:SecretString:::}}`;

const domainName = resolveParam('domainName', 'SITE_DOMAIN');
const hostedZoneId = resolveParam('hostedZoneId', 'HOSTED_ZONE_ID');
const hostedZoneName = resolveParam('hostedZoneName', 'HOSTED_ZONE_NAME');
const apiLambdaCodeDir = resolveParam('apiLambdaCodeDir', 'API_LAMBDA_CODE_DIR');
const indexerLambdaCodeDir = resolveParam('indexerLambdaCodeDir', 'INDEXER_LAMBDA_CODE_DIR');
const projectVerifierLambdaCodeDir = resolveParam(
  'projectVerifierLambdaCodeDir',
  'PROJECT_VERIFIER_LAMBDA_CODE_DIR',
);
const projectWatcherLambdaCodeDir = resolveParam(
  'projectWatcherLambdaCodeDir',
  'PROJECT_WATCHER_LAMBDA_CODE_DIR',
);
const projectAssessorImageDir = resolveParam(
  'projectAssessorImageDir',
  'PROJECT_ASSESSOR_IMAGE_DIR',
);
const webFunctionS3Bucket = resolveParam('webFunctionS3Bucket', 'WEB_FUNCTION_S3_BUCKET');
const webFunctionS3Key = resolveParam('webFunctionS3Key', 'WEB_FUNCTION_S3_KEY');
const nanusLlmSecretArn = resolveParam('nanusLlmSecretArn', 'NANUS_LLM_SECRET_ARN');
const nanusProvider = resolveParam('nanusProvider', 'NANUS_PROVIDER');
const nanusModel = resolveParam('nanusModel', 'NANUS_MODEL');
const nanusBaseUrl = resolveParam('nanusBaseUrl', 'NANUS_BASE_URL');
const nanusContextMode = resolveParam('nanusContextMode', 'NANUS_CONTEXT_MODE');
const nanusStreamUsage = resolveParam('nanusStreamUsage', 'NANUS_STREAM_USAGE');
const enableGpuInference = resolveBool('enableGpuInference', 'ENABLE_GPU_INFERENCE');
const sharedInferenceLambdaArn = resolveParam(
  'sharedInferenceLambdaArn',
  'SHARED_INFERENCE_LAMBDA_ARN',
);
const inferenceStreaming = resolveBool('inferenceStreaming', 'INFERENCE_STREAMING');
const inferenceImageUri = resolveParam('inferenceImageUri', 'INFERENCE_IMAGE_URI');
const inferenceModelBucketName = resolveParam(
  'inferenceModelBucketName',
  'INFERENCE_MODEL_BUCKET_NAME',
);
const inferenceModelS3Key = resolveParam('inferenceModelS3Key', 'INFERENCE_MODEL_S3_KEY');
const inferenceCartridgeMode = resolveParam('inferenceCartridgeMode', 'INFERENCE_CARTRIDGE_MODE');
const inferencePoolS3Prefix = resolveParam('inferencePoolS3Prefix', 'INFERENCE_POOL_S3_PREFIX');
const inferenceMonolithicIkvKey = resolveParam(
  'inferenceMonolithicIkvKey',
  'INFERENCE_MONOLITHIC_IKV_KEY',
);
const inferenceInstanceTypes = resolveStringArray(
  'inferenceInstanceTypes',
  'INFERENCE_INSTANCE_TYPES',
);
const inferenceAcceleratorGib = resolveNumber(
  'inferenceAcceleratorGib',
  'INFERENCE_ACCELERATOR_GIB',
);
const inferenceMemoryMib = resolveNumber('inferenceMemoryMib', 'INFERENCE_MEMORY_MIB');
const inferenceMemoryGibPerVcpu = resolveNumber(
  'inferenceMemoryGibPerVcpu',
  'INFERENCE_MEMORY_GIB_PER_VCPU',
);
const inferenceHostPaged = resolveBool('inferenceHostPaged', 'INFERENCE_HOST_PAGED');
const inferenceMinEnvs = resolveNumber('inferenceMinEnvs', 'INFERENCE_MIN_ENVS');
const inferenceMaxEnvs = resolveNumber('inferenceMaxEnvs', 'INFERENCE_MAX_ENVS');
const inferenceMaxVcpu = resolveNumber('inferenceMaxVcpu', 'INFERENCE_MAX_VCPU');

const config = parsePortalStackConfig({
  envName: resolveParam('envName', 'CDK_ENV_NAME') ?? 'dev',
  signingPublicKeyPem:
    resolveParam('signingPublicKeyPem', 'CLOUDFRONT_SIGNING_PUBLIC_KEY_PEM') ??
    SYNTH_PLACEHOLDER_PUBLIC_KEY_PEM,
  signingKeySecretArn:
    resolveParam('signingKeySecretArn', 'SIGNING_KEY_SECRET_ARN') ?? PLACEHOLDER_SIGNING_SECRET_ARN,
  originVerifySecretArn,
  originVerifyHeaderValue:
    resolveParam('originVerifyHeaderValue', 'ORIGIN_VERIFY_HEADER_VALUE') ??
    derivedOriginVerifyHeader,
  ...(domainName !== undefined ? { domainName } : {}),
  ...(hostedZoneId !== undefined ? { hostedZoneId } : {}),
  ...(hostedZoneName !== undefined ? { hostedZoneName } : {}),
  ...(apiLambdaCodeDir !== undefined ? { apiLambdaCodeDir } : {}),
  ...(indexerLambdaCodeDir !== undefined ? { indexerLambdaCodeDir } : {}),
  ...(projectVerifierLambdaCodeDir !== undefined ? { projectVerifierLambdaCodeDir } : {}),
  ...(projectWatcherLambdaCodeDir !== undefined ? { projectWatcherLambdaCodeDir } : {}),
  ...(projectAssessorImageDir !== undefined ? { projectAssessorImageDir } : {}),
  ...(webFunctionS3Bucket !== undefined ? { webFunctionS3Bucket } : {}),
  ...(webFunctionS3Key !== undefined ? { webFunctionS3Key } : {}),
  ...(nanusLlmSecretArn !== undefined ? { nanusLlmSecretArn } : {}),
  ...(nanusProvider !== undefined ? { nanusProvider } : {}),
  ...(nanusModel !== undefined ? { nanusModel } : {}),
  ...(nanusBaseUrl !== undefined ? { nanusBaseUrl } : {}),
  ...(nanusContextMode !== undefined ? { nanusContextMode } : {}),
  ...(nanusStreamUsage !== undefined ? { nanusStreamUsage } : {}),
  ...(enableGpuInference !== undefined ? { enableGpuInference } : {}),
  ...(sharedInferenceLambdaArn !== undefined ? { sharedInferenceLambdaArn } : {}),
  ...(inferenceStreaming !== undefined ? { inferenceStreaming } : {}),
  ...(inferenceImageUri !== undefined ? { inferenceImageUri } : {}),
  ...(inferenceModelBucketName !== undefined ? { inferenceModelBucketName } : {}),
  ...(inferenceModelS3Key !== undefined ? { inferenceModelS3Key } : {}),
  ...(inferenceCartridgeMode !== undefined ? { inferenceCartridgeMode } : {}),
  ...(inferencePoolS3Prefix !== undefined ? { inferencePoolS3Prefix } : {}),
  ...(inferenceMonolithicIkvKey !== undefined ? { inferenceMonolithicIkvKey } : {}),
  ...(inferenceInstanceTypes !== undefined ? { inferenceInstanceTypes } : {}),
  ...(inferenceAcceleratorGib !== undefined ? { inferenceAcceleratorGib } : {}),
  ...(inferenceMemoryMib !== undefined ? { inferenceMemoryMib } : {}),
  ...(inferenceMemoryGibPerVcpu !== undefined ? { inferenceMemoryGibPerVcpu } : {}),
  ...(inferenceHostPaged !== undefined ? { inferenceHostPaged } : {}),
  ...(inferenceMinEnvs !== undefined ? { inferenceMinEnvs } : {}),
  ...(inferenceMaxEnvs !== undefined ? { inferenceMaxEnvs } : {}),
  ...(inferenceMaxVcpu !== undefined ? { inferenceMaxVcpu } : {}),
});

const account =
  resolveParam('account', 'AWS_ACCOUNT_ID') ?? nonEmptyString(process.env['CDK_DEFAULT_ACCOUNT']);
const region =
  resolveParam('region', 'AWS_REGION') ?? nonEmptyString(process.env['CDK_DEFAULT_REGION']);

const stackEnv = account !== undefined && region !== undefined ? { env: { account, region } } : {};

if (config.enableGpuInference) {
  const networkStack = new InferenceNetworkStack(
    app,
    `InklingInferenceNetworkStack-${config.envName}`,
    {
      config,
      ...stackEnv,
      description:
        'Durable dual-stack VPC, S3 Gateway Endpoint, IPv6 logs egress, and IAM roles for GPU inference',
    },
  );
  new InferenceGpuStack(app, `InklingInferenceGpuStack-${config.envName}`, {
    config,
    network: networkStack,
    ...stackEnv,
    description:
      'AWS Lambda Managed Instances (GPU) CapacityProvider and Inkling 2 Mini inference function',
  });
}

new PortalStack(app, `InklingPortalStack-${config.envName}`, {
  config,
  ...stackEnv,
  description: 'Two-tier Inkling Research Portal (CloudFront + S3 OAC + Rust Lambdas + SQS FIFO)',
});
