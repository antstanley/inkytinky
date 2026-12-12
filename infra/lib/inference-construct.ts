import { Duration, RemovalPolicy, Size, Stack } from 'aws-cdk-lib';
import {
  GatewayVpcEndpointAwsService,
  type IVpc,
  InstanceType,
  InterfaceVpcEndpointAwsService,
  IpAddresses,
  Port,
  SecurityGroup,
  SubnetType,
  Vpc,
} from 'aws-cdk-lib/aws-ec2';
import { Repository } from 'aws-cdk-lib/aws-ecr';
import {
  Effect,
  ManagedPolicy,
  PolicyStatement,
  Role,
  ServicePrincipal,
} from 'aws-cdk-lib/aws-iam';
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
import { LogGroup, RetentionDays } from 'aws-cdk-lib/aws-logs';
import { Construct } from 'constructs';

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

/** Props for [`InferenceConstruct`]. */
export interface InferenceConstructProps {
  readonly config: PortalStackConfig;
}

interface ParsedEcrImageUri {
  readonly account: string;
  readonly region: string;
  readonly repositoryName: string;
  readonly tagOrDigest: string;
}

const ECR_REGISTRY_HOST_REGEX = /^(\d{12})\.dkr\.ecr\.([a-z0-9-]+)\.amazonaws\.com$/;

/**
 * Splits a validated ECR image URI into account, region, repository name, and tag/digest for
 * `DockerImageCode.fromEcr` so exact registry coordinates are preserved in environment-agnostic stacks.
 */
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

function createInferenceExecutionRole(scope: Construct, modelBucketName: string): Role {
  // Explicit execution role: vpc is attached to CapacityProvider (not DockerImageFunction), so
  // AWSLambdaVPCAccessExecutionRole must be attached explicitly alongside exact-bucket read-only S3.
  const executionRole = new Role(scope, 'InferenceExecutionRole', {
    assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
    managedPolicies: [
      ManagedPolicy.fromAwsManagedPolicyName('service-role/AWSLambdaBasicExecutionRole'),
      ManagedPolicy.fromAwsManagedPolicyName('service-role/AWSLambdaVPCAccessExecutionRole'),
    ],
  });
  const modelBucketArn = `arn:aws:s3:::${modelBucketName}`;
  executionRole.addToPolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:ListBucket'],
      resources: [modelBucketArn],
    }),
  );
  executionRole.addToPolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:GetObject'],
      resources: [`${modelBucketArn}/*`],
    }),
  );
  return executionRole;
}

/**
 * Provisions the private, scale-to-zero AWS Lambda Managed Instances (GPU) inference tier:
 * - Dedicated `PRIVATE_ISOLATED` VPC (`10.78.0.0/16`, zero IGW, zero NAT GW, zero public IPv4)
 * - S3 VPC Gateway Endpoint (`$0.00/GB` model & `.ikv` cartridge pulls) + zero-inbound Security Group
 * - CloudWatch Logs VPC Interface Endpoint (function logs; billed hourly per AZ even at zero scale)
 * - Native `AWS::Lambda::CapacityProvider` (`x86_64`, `g6e.xlarge`, `MaxVCpuCount >= 12`)
 * - Native `AWS::Lambda::Function` (`inky-lambda-gpu-<env>:$LATEST.PUBLISHED`) with `AcceleratorConfig`,
 *   `PerExecutionEnvironmentMaxConcurrency = 1`, `MinExecutionEnvironments = 0`, `MaxExecutionEnvironments = 1`,
 *   and 100% read-only S3 IAM scoped strictly to `InferenceModelBucket`.
 */
export class InferenceConstruct extends Construct {
  public readonly vpc: Vpc;
  public readonly securityGroup: SecurityGroup;
  public readonly capacityProvider: CapacityProvider;
  public readonly inferenceLambda: DockerImageFunction;
  public readonly publishedFunctionArn: string;
  public readonly capacityProviderArn: string;

  constructor(scope: Construct, id: string, props: InferenceConstructProps) {
    super(scope, id);
    const { config } = props;
    if (config.inferenceImageUri === undefined) {
      throw new Error('InferenceConstruct requires config.inferenceImageUri');
    }

    const removalPolicy = config.envName === 'prod' ? RemovalPolicy.RETAIN : RemovalPolicy.DESTROY;

    // Dedicated zero-inbound PRIVATE_ISOLATED VPC with S3 VPC Gateway Endpoint ($0.00/GB).
    this.vpc = new Vpc(this, 'InferenceVpc', {
      vpcName: `inkytinky-lmi-gpu-${config.envName}`,
      ipAddresses: IpAddresses.cidr('10.78.0.0/16'),
      maxAzs: 2,
      natGateways: 0,
      subnetConfiguration: [
        {
          name: 'isolated',
          subnetType: SubnetType.PRIVATE_ISOLATED,
          cidrMask: 24,
        },
      ],
    });
    this.vpc.addGatewayEndpoint('S3GatewayEndpoint', {
      service: GatewayVpcEndpointAwsService.S3,
    });

    this.securityGroup = new SecurityGroup(this, 'InferenceSecurityGroup', {
      // aws-cdk-lib Vpc declares `vpnGatewayId: string | undefined` vs IVpc's optional property
      // under `exactOptionalPropertyTypes: true`.
      vpc: this.vpc as unknown as IVpc,
      description: 'Zero-inbound security group for Lambda Managed Instances GPU inference',
      allowAllOutbound: true,
    });

    // Managed Instances ship function logs through this VPC, which has no other route to CloudWatch.
    const logsEndpointSecurityGroup = new SecurityGroup(this, 'LogsEndpointSecurityGroup', {
      vpc: this.vpc as unknown as IVpc,
      description: 'HTTPS from GPU inference instances to the CloudWatch Logs endpoint',
      allowAllOutbound: false,
    });
    logsEndpointSecurityGroup.addIngressRule(
      this.securityGroup,
      Port.tcp(443),
      'GPU inference function logs',
    );
    this.vpc.addInterfaceEndpoint('LogsInterfaceEndpoint', {
      service: InterfaceVpcEndpointAwsService.CLOUDWATCH_LOGS,
      securityGroups: [logsEndpointSecurityGroup],
      open: false,
    });

    const operatorRole = new Role(this, 'CapacityProviderOperatorRole', {
      roleName: `inky-lambda-cp-operator-${config.envName}`,
      assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
      managedPolicies: [
        ManagedPolicy.fromAwsManagedPolicyName('AWSLambdaManagedEC2ResourceOperator'),
      ],
    });

    const cpLogGroup = new LogGroup(this, 'CapacityProviderLogGroup', {
      retention: RetentionDays.TWO_WEEKS,
      removalPolicy,
    });

    this.capacityProvider = new CapacityProvider(this, 'GpuCapacityProvider', {
      capacityProviderName: `inky-lambda-gpu-cp-${config.envName}`,
      subnets: this.vpc.isolatedSubnets,
      securityGroups: [this.securityGroup],
      operatorRole,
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
      logGroup: cpLogGroup,
      systemLogLevel: SystemLogLevel.INFO,
    });

    const executionRole = createInferenceExecutionRole(this, config.inferenceModelBucketName);

    const parsedImage = parseEcrImageUri(config.inferenceImageUri);
    const ecrRepoArn = `arn:${Stack.of(this).partition}:ecr:${parsedImage.region}:${parsedImage.account}:repository/${parsedImage.repositoryName}`;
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
      role: executionRole,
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
  }
}
