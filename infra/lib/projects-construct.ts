import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Duration, RemovalPolicy, Size } from 'aws-cdk-lib';
import {
  AttributeType,
  BillingMode,
  ProjectionType,
  Table,
  TableEncryption,
} from 'aws-cdk-lib/aws-dynamodb';
import { Platform } from 'aws-cdk-lib/aws-ecr-assets';
import { Rule, Schedule } from 'aws-cdk-lib/aws-events';
import { LambdaFunction as LambdaTarget } from 'aws-cdk-lib/aws-events-targets';
import { Effect, PolicyStatement } from 'aws-cdk-lib/aws-iam';
import {
  Architecture,
  Code,
  DockerImageCode,
  DockerImageFunction,
  Function as LambdaFunction,
  Runtime,
} from 'aws-cdk-lib/aws-lambda';
import { SqsEventSource } from 'aws-cdk-lib/aws-lambda-event-sources';
import type { Bucket } from 'aws-cdk-lib/aws-s3';
import { Queue } from 'aws-cdk-lib/aws-sqs';
import { Construct } from 'constructs';

import {
  NANUS_TIMEOUT_SECONDS_GPU,
  PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB,
  PROJECT_ASSESS_ESM_MAX_CONCURRENCY,
  PROJECT_ASSESS_ESM_MAX_CONCURRENCY_GPU,
  PROJECT_ASSESS_LAMBDA_MEMORY_MIB,
  PROJECT_ASSESS_LAMBDA_TIMEOUT_SECONDS,
  PROJECT_ASSESS_MAX_RECEIVE_COUNT,
  PROJECT_ASSESS_VISIBILITY_TIMEOUT_SECONDS,
  PROJECT_VERIFY_BATCH_SIZE_MAX,
  PROJECT_VERIFY_LAMBDA_MEMORY_MIB,
  PROJECT_VERIFY_LAMBDA_TIMEOUT_SECONDS,
  PROJECT_VERIFY_VISIBILITY_TIMEOUT_SECONDS,
  PROJECT_WATCHER_LAMBDA_MEMORY_MIB,
  PROJECT_WATCHER_LAMBDA_TIMEOUT_SECONDS,
  type PortalStackConfig,
} from './config.js';

const MODULE_DIR = dirname(fileURLToPath(import.meta.url));
const PLACEHOLDER_LAMBDA_DIR = join(MODULE_DIR, '..', 'assets', 'placeholder-lambda');

/** Props for [`ProjectsConstruct`]. */
export interface ProjectsConstructProps {
  readonly config: PortalStackConfig;
  readonly corpusDataBucket: Bucket;
  /** Published `$LATEST.PUBLISHED` ARN of `inky-lambda-gpu-prod` when GPU IAM inference is active. */
  readonly inferenceLambdaArn?: string;
}

/**
 * Provisions the Inkling Projects Explorer index and three-stage event-driven assessment pipeline:
 * - Single-table DynamoDB `ProjectsTable` (`GSI1` directory + `GSI2` status/schedule + TTL)
 * - Stage 1: Non-LLM `project-verifier-lambda` consuming `inkling-project-verify` SQS
 * - Stage 2: Arm64 Lambda container microVM `project-assessor-lambda` (`git` + configurable `nanus`)
 *            consuming `inkling-project-assess.fifo` with bounded concurrency
 * - Stage 3: Daily EventBridge cron driving `project-watcher-lambda`
 */
export class ProjectsConstruct extends Construct {
  public readonly projectsTable: Table;
  public readonly verifyQueue: Queue;
  public readonly verifyDlq: Queue;
  public readonly assessQueue: Queue;
  public readonly assessDlq: Queue;
  public readonly verifierLambda: LambdaFunction;
  public readonly assessorLambda: LambdaFunction;
  public readonly watcherLambda: LambdaFunction;

  constructor(scope: Construct, id: string, props: ProjectsConstructProps) {
    super(scope, id);
    const { config, corpusDataBucket, inferenceLambdaArn } = props;
    const removalPolicy = config.envName === 'prod' ? RemovalPolicy.RETAIN : RemovalPolicy.DESTROY;
    const usesGpuInference = inferenceLambdaArn !== undefined;

    this.projectsTable = new Table(this, 'ProjectsTable', {
      partitionKey: { name: 'pk', type: AttributeType.STRING },
      sortKey: { name: 'sk', type: AttributeType.STRING },
      billingMode: BillingMode.PAY_PER_REQUEST,
      encryption: TableEncryption.AWS_MANAGED,
      pointInTimeRecoverySpecification: {
        pointInTimeRecoveryEnabled: config.envName === 'prod',
      },
      timeToLiveAttribute: 'ttl_epoch',
      removalPolicy,
    });

    this.projectsTable.addGlobalSecondaryIndex({
      indexName: 'GSI1',
      partitionKey: { name: 'gsi1_pk', type: AttributeType.STRING },
      sortKey: { name: 'gsi1_sk', type: AttributeType.STRING },
      projectionType: ProjectionType.ALL,
    });
    this.projectsTable.addGlobalSecondaryIndex({
      indexName: 'GSI2',
      partitionKey: { name: 'gsi2_pk', type: AttributeType.STRING },
      sortKey: { name: 'gsi2_sk', type: AttributeType.STRING },
      projectionType: ProjectionType.ALL,
    });

    this.verifyDlq = new Queue(this, 'ProjectVerifyDlq', {
      queueName: `inkling-project-verify-dlq-${config.envName}`,
      enforceSSL: true,
      retentionPeriod: Duration.days(14),
    });
    this.verifyQueue = new Queue(this, 'ProjectVerifyQueue', {
      queueName: `inkling-project-verify-${config.envName}`,
      enforceSSL: true,
      visibilityTimeout: Duration.seconds(PROJECT_VERIFY_VISIBILITY_TIMEOUT_SECONDS),
      deadLetterQueue: {
        queue: this.verifyDlq,
        maxReceiveCount: PROJECT_ASSESS_MAX_RECEIVE_COUNT,
      },
    });

    this.assessDlq = new Queue(this, 'ProjectAssessDlq', {
      queueName: `inkling-project-assess-dlq-${config.envName}.fifo`,
      fifo: true,
      contentBasedDeduplication: true,
      enforceSSL: true,
      retentionPeriod: Duration.days(14),
    });
    this.assessQueue = new Queue(this, 'ProjectAssessQueue', {
      queueName: `inkling-project-assess-${config.envName}.fifo`,
      fifo: true,
      contentBasedDeduplication: false,
      enforceSSL: true,
      visibilityTimeout: Duration.seconds(PROJECT_ASSESS_VISIBILITY_TIMEOUT_SECONDS),
      deadLetterQueue: {
        queue: this.assessDlq,
        maxReceiveCount: PROJECT_ASSESS_MAX_RECEIVE_COUNT,
      },
    });

    // Stage 1: Lightweight non-LLM URL reachability, SSRF, HEAD diff, and dedup lease verifier.
    this.verifierLambda = new LambdaFunction(this, 'ProjectVerifierLambda', {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: Architecture.ARM_64,
      handler: 'bootstrap',
      memorySize: PROJECT_VERIFY_LAMBDA_MEMORY_MIB,
      timeout: Duration.seconds(PROJECT_VERIFY_LAMBDA_TIMEOUT_SECONDS),
      code: resolveLambdaCode(config.projectVerifierLambdaCodeDir),
      environment: {
        PROJECTS_TABLE_NAME: this.projectsTable.tableName,
        PROJECT_ASSESS_QUEUE_URL: this.assessQueue.queueUrl,
        // One shared FIFO group only when jobs must be paired 1:1 with the single GPU environment;
        // otherwise each project keeps its own group so one failing repo cannot stall the rest.
        PROJECT_ASSESS_SINGLE_GROUP: usesGpuInference ? 'true' : 'false',
        RUST_LOG: 'info,portal_core=info,project_verifier_lambda=info',
      },
    });
    this.verifierLambda.addEventSource(
      new SqsEventSource(this.verifyQueue, {
        batchSize: PROJECT_VERIFY_BATCH_SIZE_MAX,
        reportBatchItemFailures: true,
      }),
    );
    grantVerifierLeastPrivilege(this.verifierLambda, this.projectsTable, this.assessQueue);

    // Stage 2: Arm64 Lambda container microVM running git shallow clone + configurable nanus.
    const assessorEnv: Record<string, string> = {
      PROJECTS_TABLE_NAME: this.projectsTable.tableName,
      CORPUS_BUCKET_NAME: corpusDataBucket.bucketName,
      NANUS_PROVIDER: config.nanusProvider,
      NANUS_MODEL: config.nanusModel,
      NANUS_CONTEXT_MODE: config.nanusContextMode,
      NANUS_STREAM_USAGE: config.nanusStreamUsage,
      SQS_MAX_RECEIVE_COUNT: String(PROJECT_ASSESS_MAX_RECEIVE_COUNT),
      ...(config.nanusBaseUrl !== undefined ? { NANUS_BASE_URL: config.nanusBaseUrl } : {}),
      ...(usesGpuInference
        ? {
            NANUS_INFERENCE_LAMBDA_ARN: inferenceLambdaArn,
            NANUS_INFERENCE_STREAMING: config.inferenceStreaming ? 'true' : 'false',
            NANUS_TIMEOUT_SECONDS: String(NANUS_TIMEOUT_SECONDS_GPU),
            // Lets the assessor release failed messages early: they block the shared FIFO group.
            PROJECT_ASSESS_RELEASE_QUEUE_URL: this.assessQueue.queueUrl,
          }
        : {
            NANUS_LLM_SECRET_ARN: config.nanusLlmSecretArn,
          }),
    };
    this.assessorLambda = createAssessorFunction(this, config, assessorEnv);
    // In GPU mode the single MessageGroupId ("project-assess") + batchSize 1 enforces strictly 1
    // in-flight assessment at a time; maxConcurrency = 2 only satisfies AWS Lambda's ESM floor.
    this.assessorLambda.addEventSource(
      new SqsEventSource(this.assessQueue, {
        batchSize: 1,
        maxConcurrency: usesGpuInference
          ? PROJECT_ASSESS_ESM_MAX_CONCURRENCY_GPU
          : PROJECT_ASSESS_ESM_MAX_CONCURRENCY,
        reportBatchItemFailures: true,
      }),
    );
    grantAssessorLeastPrivilege(
      this.assessorLambda,
      this.projectsTable,
      corpusDataBucket,
      config.nanusLlmSecretArn,
      inferenceLambdaArn,
    );

    // Stage 3: Daily EventBridge schedule sweeping active projects into Stage-1 verify queue.
    this.watcherLambda = new LambdaFunction(this, 'ProjectWatcherLambda', {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: Architecture.ARM_64,
      handler: 'bootstrap',
      memorySize: PROJECT_WATCHER_LAMBDA_MEMORY_MIB,
      timeout: Duration.seconds(PROJECT_WATCHER_LAMBDA_TIMEOUT_SECONDS),
      code: resolveLambdaCode(config.projectWatcherLambdaCodeDir),
      environment: {
        PROJECTS_TABLE_NAME: this.projectsTable.tableName,
        PROJECT_VERIFY_QUEUE_URL: this.verifyQueue.queueUrl,
        RUST_LOG: 'info,portal_core=info,project_watcher_lambda=info',
      },
    });
    grantWatcherLeastPrivilege(this.watcherLambda, this.projectsTable, this.verifyQueue);

    new Rule(this, 'DailyProjectRefreshRule', {
      description: 'Daily sweep of tracked Inkling projects enqueueing Stage-1 change checks',
      schedule: Schedule.cron({ minute: '0', hour: '3' }),
      targets: [new LambdaTarget(this.watcherLambda)],
    });
  }
}

function createAssessorFunction(
  scope: Construct,
  config: PortalStackConfig,
  environment: Record<string, string>,
): LambdaFunction {
  if (config.projectAssessorImageDir !== undefined && existsSync(config.projectAssessorImageDir)) {
    return new DockerImageFunction(scope, 'ProjectAssessorLambda', {
      architecture: Architecture.ARM_64,
      memorySize: PROJECT_ASSESS_LAMBDA_MEMORY_MIB,
      ephemeralStorageSize: Size.mebibytes(PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB),
      timeout: Duration.seconds(PROJECT_ASSESS_LAMBDA_TIMEOUT_SECONDS),
      code: DockerImageCode.fromImageAsset(config.projectAssessorImageDir, {
        file: 'services/project-assessor/Dockerfile',
        platform: Platform.LINUX_ARM64,
        exclude: [
          '.git',
          '.jj',
          '.github',
          '.changeset',
          '.dev-local',
          'target',
          'node_modules',
          'notes',
          'apps',
          'crates',
          'infra',
          'scripts',
          'vendor',
          '.specs',
          'README.md',
          'Cargo.toml',
          'Cargo.lock',
          'package.json',
          'pnpm-lock.yaml',
          'pnpm-workspace.yaml',
          '.gitignore',
          '**/__pycache__',
          '**/*.pyc',
        ],
      }),
      environment,
    });
  }
  // Offline synthesis fallback when Docker daemon / image build directory is omitted.
  return new LambdaFunction(scope, 'ProjectAssessorLambda', {
    runtime: Runtime.PROVIDED_AL2023,
    architecture: Architecture.ARM_64,
    handler: 'bootstrap',
    memorySize: PROJECT_ASSESS_LAMBDA_MEMORY_MIB,
    ephemeralStorageSize: Size.mebibytes(PROJECT_ASSESS_EPHEMERAL_STORAGE_MIB),
    timeout: Duration.seconds(PROJECT_ASSESS_LAMBDA_TIMEOUT_SECONDS),
    code: Code.fromAsset(PLACEHOLDER_LAMBDA_DIR),
    environment,
  });
}

function resolveLambdaCode(dir: string | undefined): Code {
  if (dir !== undefined && existsSync(dir)) {
    return Code.fromAsset(dir);
  }
  return Code.fromAsset(PLACEHOLDER_LAMBDA_DIR);
}

function grantVerifierLeastPrivilege(
  verifierLambda: LambdaFunction,
  projectsTable: Table,
  assessQueue: Queue,
): void {
  verifierLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['dynamodb:GetItem', 'dynamodb:PutItem', 'dynamodb:UpdateItem'],
      resources: [projectsTable.tableArn],
    }),
  );
  verifierLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['sqs:SendMessage'],
      resources: [assessQueue.queueArn],
    }),
  );
}

function grantAssessorLeastPrivilege(
  assessorLambda: LambdaFunction,
  projectsTable: Table,
  corpusDataBucket: Bucket,
  llmSecretArn: string,
  inferenceLambdaArn: string | undefined,
): void {
  assessorLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['dynamodb:GetItem', 'dynamodb:PutItem', 'dynamodb:UpdateItem'],
      resources: [projectsTable.tableArn],
    }),
  );
  assessorLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:ListBucket'],
      resources: [corpusDataBucket.bucketArn],
      conditions: {
        StringLikeIfExists: {
          's3:prefix': ['corpus/*', 'index/*', 'index-state/*'],
        },
      },
    }),
  );
  assessorLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:GetObject'],
      resources: [
        corpusDataBucket.arnForObjects('index/*'),
        corpusDataBucket.arnForObjects('index-state/scope.json'),
      ],
    }),
  );
  assessorLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:PutObject'],
      resources: [corpusDataBucket.arnForObjects('corpus/notes/projects/*')],
    }),
  );
  if (inferenceLambdaArn !== undefined) {
    // lambda:InvokeFunction authorizes both InvokeWithResponseStream and Invoke.
    assessorLambda.addToRolePolicy(
      new PolicyStatement({
        effect: Effect.ALLOW,
        actions: ['lambda:InvokeFunction'],
        resources: [inferenceLambdaArn],
      }),
    );
  } else {
    assessorLambda.addToRolePolicy(
      new PolicyStatement({
        effect: Effect.ALLOW,
        actions: ['secretsmanager:GetSecretValue'],
        resources: [llmSecretArn],
      }),
    );
  }
}

function grantWatcherLeastPrivilege(
  watcherLambda: LambdaFunction,
  projectsTable: Table,
  verifyQueue: Queue,
): void {
  watcherLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['dynamodb:Query'],
      resources: [`${projectsTable.tableArn}/index/GSI2`],
    }),
  );
  watcherLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['sqs:SendMessage'],
      resources: [verifyQueue.queueArn],
    }),
  );
}
