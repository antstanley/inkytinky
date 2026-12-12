import { CfnOutput, Duration, Size, Stack, type StackProps } from 'aws-cdk-lib';
import { InstanceType } from 'aws-cdk-lib/aws-ec2';
import { Repository } from 'aws-cdk-lib/aws-ecr';
import {
  AcceleratorMemorySize,
  Architecture,
  CapacityProvider,
  DockerImageCode,
  DockerImageFunction,
  InstanceTypeFilter,
  PropagateTags,
  ScalingOptions,
  SystemLogLevel,
} from 'aws-cdk-lib/aws-lambda';
import type { Construct } from 'constructs';

import {
  INFERENCE_GPU_EPHEMERAL_MIB,
  INFERENCE_GPU_MAX_CONCURRENCY_PER_ENV,
  INFERENCE_GPU_TIMEOUT_SECONDS,
  INFERENCE_POOL_MAX_ACTIVE_TOKS,
  INFERENCE_POOL_RAM_BUDGET_GIB_24G,
  INFERENCE_POOL_RAM_BUDGET_GIB_G6E,
  INFERENCE_POOL_SLAB_PAGES,
  INFERENCE_POOL_SPARSE_LEADERS,
  INFERENCE_POOL_TMP_BUDGET_GIB,
  INFERENCE_POOL_TOP_CHUNKS,
  type PortalStackConfig,
} from './config.js';
import type { InferenceNetworkStack } from './inference-network-stack.js';

/** Props for [`InferenceGpuStack`]. */
export interface InferenceGpuStackProps extends StackProps {
  readonly config: PortalStackConfig;
  readonly network: InferenceNetworkStack;
}

interface ParsedEcrImageUri {
  readonly account: string;
  readonly region: string;
  readonly repositoryName: string;
  readonly tagOrDigest: string;
}

const ECR_REGISTRY_HOST_REGEX = /^(\d{12})\.dkr\.ecr\.([a-z0-9-]+)\.amazonaws\.com$/;

function parseEcrImageUri(imageUri: string): ParsedEcrImageUri {
  const slashIdx = imageUri.indexOf('/');
  if (slashIdx <= 0 || slashIdx >= imageUri.length - 1) {
    throw new Error(`Invalid ECR image URI: ${imageUri}`);
  }
  const host = imageUri.slice(0, slashIdx);
  const hostMatch = ECR_REGISTRY_HOST_REGEX.exec(host);
  if (hostMatch === null || hostMatch[1] === undefined || hostMatch[2] === undefined) {
    throw new Error(`Invalid ECR registry host in URI: ${imageUri}`);
  }
  const account = hostMatch[1];
  const region = hostMatch[2];
  const repoAndRef = imageUri.slice(slashIdx + 1);
  const digestIdx = repoAndRef.indexOf('@sha256:');
  if (digestIdx > 0) {
    return {
      account,
      region,
      repositoryName: repoAndRef.slice(0, digestIdx),
      tagOrDigest: repoAndRef.slice(digestIdx + 1),
    };
  }
  const tagIdx = repoAndRef.lastIndexOf(':');
  if (tagIdx <= 0 || tagIdx >= repoAndRef.length - 1) {
    throw new Error(`ECR image URI must specify an immutable tag or @sha256 digest: ${imageUri}`);
  }
  return {
    account,
    region,
    repositoryName: repoAndRef.slice(0, tagIdx),
    tagOrDigest: repoAndRef.slice(tagIdx + 1),
  };
}

function stripLeadingSlashes(key: string): string {
  return key.replace(/^\/+/, '');
}

function buildInferenceEnvironment(config: PortalStackConfig): Record<string, string> {
  const modelKey = stripLeadingSlashes(config.inferenceModelS3Key);
  const rawPoolPrefix = stripLeadingSlashes(config.inferencePoolS3Prefix);
  const normalizedPoolPrefix = rawPoolPrefix.endsWith('/') ? rawPoolPrefix : `${rawPoolPrefix}/`;
  const monolithicIkvKey = stripLeadingSlashes(config.inferenceMonolithicIkvKey);
  const ramBudgetGib =
    config.inferenceAcceleratorGib <= 24
      ? INFERENCE_POOL_RAM_BUDGET_GIB_24G
      : INFERENCE_POOL_RAM_BUDGET_GIB_G6E;

  return {
    INKY_MODE: config.inferenceCartridgeMode === 'pool' ? 'pool' : 'infer',
    INKY_CARTRIDGE_MODE: config.inferenceCartridgeMode,
    INKY_MODEL_S3: `s3://${config.inferenceModelBucketName}/${modelKey}`,
    INKY_KV4: '1',
    INKY_SPARSE: '1',
    INKY_HOST_PAGED: config.inferenceHostPaged ? '1' : '0',
    INKY_SLAB_PAGES: String(INFERENCE_POOL_SLAB_PAGES),
    INKY_SPARSE_LEADERS: String(INFERENCE_POOL_SPARSE_LEADERS),
    INKY_MAX_ACTIVE_TOKS: String(INFERENCE_POOL_MAX_ACTIVE_TOKS),
    INKY_TOP_CHUNKS: String(INFERENCE_POOL_TOP_CHUNKS),
    INKY_POOL_RAM_BUDGET_GIB: String(ramBudgetGib),
    INKY_POOL_TMP_BUDGET_GIB: String(INFERENCE_POOL_TMP_BUDGET_GIB),
    INKY_POOL_ANCHOR_CHUNK: 'core_curated',
    RUST_LOG: 'info',
    ...(config.inferenceCartridgeMode === 'pool'
      ? {
          INKY_POOL_S3_PREFIX: `s3://${config.inferenceModelBucketName}/${normalizedPoolPrefix}`,
          INKY_POOL_ROUTER_S3: `s3://${config.inferenceModelBucketName}/${normalizedPoolPrefix}router.idx`,
        }
      : {}),
    ...(config.inferenceCartridgeMode === 'monolithic'
      ? {
          INKY_IKV_S3: `s3://${config.inferenceModelBucketName}/${monolithicIkvKey}`,
        }
      : {}),
  };
}

/**
 * EC2 / AWS Lambda Managed Instances (GPU) compute stack for Inkling 2 Mini inference.
 *
 * Separated from [`InferenceNetworkStack`] and [`PortalStack`] so GPU CapacityProvider and
 * `$LATEST.PUBLISHED` rollouts can be deployed or retried independently when EC2 GPU capacity
 * fluctuates, without rolling back the VPC or blocking portal updates.
 */
export class InferenceGpuStack extends Stack {
  public readonly capacityProvider: CapacityProvider;
  public readonly inferenceLambda: DockerImageFunction;
  public readonly publishedFunctionArn: string;
  public readonly capacityProviderArn: string;

  constructor(scope: Construct, id: string, props: InferenceGpuStackProps) {
    super(scope, id, props);
    const { config, network } = props;
    if (config.inferenceImageUri === undefined) {
      throw new Error('InferenceGpuStack requires config.inferenceImageUri');
    }

    this.capacityProvider = new CapacityProvider(this, 'GpuCapacityProvider', {
      capacityProviderName: `inky-lambda-gpu-cp-${config.envName}`,
      subnets: network.vpc.isolatedSubnets,
      securityGroups: [network.securityGroup],
      operatorRole: network.operatorRole,
      architectures: [Architecture.X86_64],
      instanceTypeFilter: InstanceTypeFilter.allow(
        config.inferenceInstanceTypes.map((instanceType) => new InstanceType(instanceType)),
      ),
      maxVCpuCount: config.inferenceMaxVcpu,
      scalingOptions: ScalingOptions.auto(),
      propagateTags: PropagateTags.explicit({
        Project: 'inkytinky',
        Env: config.envName,
        Service: 'inky-lambda-gpu',
      }),
      logGroup: network.cpLogGroup,
      systemLogLevel: SystemLogLevel.INFO,
    });

    const parsedImage = parseEcrImageUri(config.inferenceImageUri);
    const ecrRepoArn = `arn:${this.partition}:ecr:${parsedImage.region}:${parsedImage.account}:repository/${parsedImage.repositoryName}`;
    const ecrRepo = Repository.fromRepositoryAttributes(this, 'InferenceEcrRepository', {
      repositoryArn: ecrRepoArn,
      repositoryName: parsedImage.repositoryName,
    });

    const inferenceEnv = buildInferenceEnvironment(config);

    const acceleratorMemorySize =
      config.inferenceAcceleratorGib === 48
        ? AcceleratorMemorySize.GIB_48
        : AcceleratorMemorySize.GIB_24;

    this.inferenceLambda = new DockerImageFunction(this, 'InferenceLambda', {
      functionName: `inky-lambda-gpu-${config.envName}`,
      role: network.executionRole,
      architecture: Architecture.X86_64,
      code: DockerImageCode.fromEcr(ecrRepo, {
        tagOrDigest: parsedImage.tagOrDigest,
      }),
      acceleratorConfig: {
        acceleratorMemorySize,
      },
      memorySize: config.inferenceMemoryMib,
      ephemeralStorageSize: Size.mebibytes(INFERENCE_GPU_EPHEMERAL_MIB),
      timeout: Duration.seconds(INFERENCE_GPU_TIMEOUT_SECONDS),
      environment: inferenceEnv,
    });

    this.capacityProvider.addFunction(this.inferenceLambda, {
      perExecutionEnvironmentMaxConcurrency: INFERENCE_GPU_MAX_CONCURRENCY_PER_ENV,
      executionEnvironmentMemoryGiBPerVCpu: config.inferenceMemoryGibPerVcpu,
      publishToLatestPublished: true,
      latestPublishedScalingConfig: {
        minExecutionEnvironments: config.inferenceMinEnvs,
        maxExecutionEnvironments: config.inferenceMaxEnvs,
      },
    });

    this.publishedFunctionArn = `${this.inferenceLambda.functionArn}:$LATEST.PUBLISHED`;
    this.capacityProviderArn = this.capacityProvider.capacityProviderArn;

    new CfnOutput(this, 'InferenceFunctionArn', {
      value: this.publishedFunctionArn,
      description:
        'Published ARN ($LATEST.PUBLISHED) of the private scale-to-zero GPU inference Lambda',
    });
    new CfnOutput(this, 'InferenceCapacityProviderArn', {
      value: this.capacityProviderArn,
      description: 'AWS Lambda Managed Instances GPU Capacity Provider ARN',
    });
  }
}
