import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Duration } from 'aws-cdk-lib';
import { HttpApi, HttpMethod } from 'aws-cdk-lib/aws-apigatewayv2';
import { HttpLambdaIntegration } from 'aws-cdk-lib/aws-apigatewayv2-integrations';
import type { Table } from 'aws-cdk-lib/aws-dynamodb';
import { Effect, PolicyStatement } from 'aws-cdk-lib/aws-iam';
import { Architecture, Code, Function as LambdaFunction, Runtime } from 'aws-cdk-lib/aws-lambda';
import type { Bucket } from 'aws-cdk-lib/aws-s3';
import type { Queue } from 'aws-cdk-lib/aws-sqs';
import { Construct } from 'constructs';

import {
  INDEXER_LAMBDA_MEMORY_MIB,
  INDEXER_LAMBDA_TIMEOUT_SECONDS,
  type PortalStackConfig,
} from './config.js';

/** Props for [`ComputeConstruct`]. */
export interface ComputeConstructProps {
  readonly config: PortalStackConfig;
  readonly corpusDataBucket: Bucket;
  readonly projectsTable: Table;
  readonly projectVerifyQueue: Queue;
}

/**
 * Provisions the arm64 `provided.al2023` Rust API and Indexer Lambdas, API Gateway HTTP API v2,
 * and least-privilege IAM policies matching Spec 02.
 */
export class ComputeConstruct extends Construct {
  /** Public read-only HTTP API Lambda (`api-lambda`). */
  public readonly apiLambda: LambdaFunction;
  /** S3/SQS-driven `okf-search` sharded index rebuilder Lambda (`indexer-lambda`). */
  public readonly indexerLambda: LambdaFunction;
  /** API Gateway HTTP API v2 fronting `api-lambda` behind CloudFront `/api/*`. */
  public readonly httpApi: HttpApi;

  constructor(scope: Construct, id: string, props: ComputeConstructProps) {
    super(scope, id);
    const { config, corpusDataBucket, projectsTable, projectVerifyQueue } = props;

    this.apiLambda = new LambdaFunction(this, 'ApiLambda', {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: Architecture.ARM_64,
      handler: 'bootstrap',
      memorySize: 256,
      timeout: Duration.seconds(15),
      code: resolveLambdaCode(config.apiLambdaCodeDir),
      environment: {
        CORPUS_BUCKET_NAME: corpusDataBucket.bucketName,
        SIGNING_KEY_SECRET_ARN: config.signingKeySecretArn,
        ORIGIN_VERIFY_SECRET_ARN: config.originVerifySecretArn,
        SIGNED_URL_TTL_SECONDS: String(config.signedUrlTtlSeconds),
        PROJECTS_TABLE_NAME: projectsTable.tableName,
        PROJECT_VERIFY_QUEUE_URL: projectVerifyQueue.queueUrl,
        RUST_LOG: 'info,portal_core=info,api_lambda=info',
      },
    });

    this.indexerLambda = new LambdaFunction(this, 'IndexerLambda', {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: Architecture.ARM_64,
      handler: 'bootstrap',
      memorySize: INDEXER_LAMBDA_MEMORY_MIB,
      timeout: Duration.seconds(INDEXER_LAMBDA_TIMEOUT_SECONDS),
      code: resolveLambdaCode(config.indexerLambdaCodeDir),
      environment: {
        CORPUS_BUCKET_NAME: corpusDataBucket.bucketName,
        BUNDLE_KEY: config.bundleKey,
        FULL_REBUILD_BATCH_THRESHOLD: String(config.fullRebuildBatchThreshold),
        S3_FETCH_CONCURRENCY: String(config.s3FetchConcurrency),
        S3_UPLOAD_CONCURRENCY: String(config.s3UploadConcurrency),
        RUST_LOG: 'info,portal_core=info,indexer_lambda=info',
      },
    });

    grantApiLeastPrivilege(
      this.apiLambda,
      corpusDataBucket,
      projectsTable,
      projectVerifyQueue,
      config,
    );
    grantIndexerLeastPrivilege(this.indexerLambda, corpusDataBucket);

    const integration = new HttpLambdaIntegration('ApiLambdaIntegration', this.apiLambda);
    this.httpApi = new HttpApi(this, 'PortalHttpApi', {
      apiName: `inkling-portal-api-${config.envName}`,
      createDefaultStage: true,
    });
    this.httpApi.addRoutes({
      path: '/api/{proxy+}',
      methods: [HttpMethod.GET, HttpMethod.HEAD, HttpMethod.OPTIONS, HttpMethod.POST],
      integration,
    });
  }

  /** Wires CloudFront distribution outputs back into Lambda environment and invalidation IAM. */
  public bindDistribution(
    distributionDomainName: string,
    distributionId: string,
    distributionArn: string,
    keyPairId: string,
  ): void {
    if (distributionDomainName.trim().length === 0 || keyPairId.trim().length === 0) {
      throw new Error('distributionDomainName and keyPairId must be non-empty');
    }
    this.apiLambda.addEnvironment('CLOUDFRONT_DOMAIN', distributionDomainName);
    this.apiLambda.addEnvironment('CLOUDFRONT_KEY_PAIR_ID', keyPairId);
    this.indexerLambda.addEnvironment('CLOUDFRONT_DISTRIBUTION_ID', distributionId);

    this.indexerLambda.addToRolePolicy(
      new PolicyStatement({
        effect: Effect.ALLOW,
        actions: ['cloudfront:CreateInvalidation'],
        resources: [distributionArn],
      }),
    );
  }
}

const MODULE_DIR = dirname(fileURLToPath(import.meta.url));
const PLACEHOLDER_LAMBDA_DIR = join(MODULE_DIR, '..', 'assets', 'placeholder-lambda');

function resolveLambdaCode(dir: string | undefined): Code {
  if (dir !== undefined && existsSync(dir)) {
    return Code.fromAsset(dir);
  }
  // Allows offline `cdk synth` and template assertion tests before `cargo lambda build`.
  return Code.fromAsset(PLACEHOLDER_LAMBDA_DIR);
}

function grantApiLeastPrivilege(
  apiLambda: LambdaFunction,
  corpusDataBucket: Bucket,
  projectsTable: Table,
  projectVerifyQueue: Queue,
  config: PortalStackConfig,
): void {
  apiLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:GetObject'],
      resources: [
        corpusDataBucket.arnForObjects('index/manifest.osnm'),
        corpusDataBucket.arnForObjects('corpus/*'),
      ],
    }),
  );
  apiLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:ListBucket'],
      resources: [corpusDataBucket.bucketArn],
      conditions: {
        // StringLikeIfExists keeps ListBucket scoped to `corpus/*` and `index/*` while allowing
        // S3's internal ListBucket check during HeadObject/GetObject to return honest 404s
        // (so an unpopulated bucket yields 503 index_not_ready on index/manifest.osnm, not 403/502).
        StringLikeIfExists: {
          's3:prefix': ['corpus/*', 'index/*'],
        },
      },
    }),
  );
  apiLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['secretsmanager:GetSecretValue'],
      resources: [config.signingKeySecretArn, config.originVerifySecretArn],
    }),
  );
  apiLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: [
        'dynamodb:GetItem',
        'dynamodb:Query',
        'dynamodb:PutItem',
        'dynamodb:UpdateItem',
        'dynamodb:TransactWriteItems',
      ],
      resources: [
        projectsTable.tableArn,
        `${projectsTable.tableArn}/index/GSI1`,
        `${projectsTable.tableArn}/index/GSI2`,
      ],
    }),
  );
  apiLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['sqs:SendMessage'],
      resources: [projectVerifyQueue.queueArn],
    }),
  );
}

function grantIndexerLeastPrivilege(indexerLambda: LambdaFunction, corpusDataBucket: Bucket): void {
  indexerLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:ListBucket'],
      resources: [corpusDataBucket.bucketArn],
      conditions: {
        // StringLikeIfExists keeps ListBucket scoped while letting GetObject return honest
        // 404 NoSuchKey when manifests do not exist yet on first environment bootstrap.
        StringLikeIfExists: {
          's3:prefix': ['corpus/*', 'index/*', 'index-state/*'],
        },
      },
    }),
  );
  indexerLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:GetObject'],
      resources: [
        corpusDataBucket.arnForObjects('corpus/*'),
        corpusDataBucket.arnForObjects('index/*'),
        corpusDataBucket.arnForObjects('index-state/*'),
      ],
    }),
  );
  indexerLambda.addToRolePolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:PutObject', 's3:PutObjectTagging', 's3:DeleteObjectTagging'],
      resources: [
        corpusDataBucket.arnForObjects('index/*'),
        corpusDataBucket.arnForObjects('index-state/*'),
      ],
    }),
  );
}
