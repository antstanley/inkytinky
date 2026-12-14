import { CfnOutput, Stack, type StackProps } from 'aws-cdk-lib';
import type { Construct } from 'constructs';

import { CdnConstruct } from './cdn-construct.js';
import { ComputeConstruct } from './compute-construct.js';
import type { PortalStackConfig } from './config.js';
import { IndexingConstruct } from './indexing-construct.js';
import { ProjectsConstruct } from './projects-construct.js';
import { StorageConstruct } from './storage-construct.js';
import { WebFunctionConstruct } from './web-function-construct.js';

/** Props for [`PortalStack`]. */
export interface PortalStackProps extends StackProps {
  readonly config: PortalStackConfig;
}

/**
 * Root AWS CDK stack composing storage, compute, SvelteKit 3 SSR Lambda Web Function,
 * S3/SQS indexing, and single CloudFront CDN.
 *
 * GPU inference networking (`InferenceNetworkStack`) and EC2/LMI compute (`InferenceGpuStack`)
 * live in separate stacks so portal deploys never block on or roll back with EC2 GPU capacity.
 */
export class PortalStack extends Stack {
  public readonly storage: StorageConstruct;
  public readonly projects: ProjectsConstruct;
  public readonly compute: ComputeConstruct;
  public readonly indexing: IndexingConstruct;
  public readonly webFunction: WebFunctionConstruct;
  public readonly cdn: CdnConstruct;

  constructor(scope: Construct, id: string, props: PortalStackProps) {
    super(scope, id, props);
    const { config } = props;

    this.storage = new StorageConstruct(this, 'Storage', {
      envName: config.envName,
    });

    const inferenceLambdaArn = config.enableGpuInference
      ? `arn:${this.partition}:lambda:${this.region}:${this.account}:function:inky-lambda-gpu-${config.envName}:$LATEST.PUBLISHED`
      : config.sharedInferenceLambdaArn;

    this.projects = new ProjectsConstruct(this, 'Projects', {
      config,
      corpusDataBucket: this.storage.corpusDataBucket,
      ...(inferenceLambdaArn !== undefined ? { inferenceLambdaArn } : {}),
    });

    this.compute = new ComputeConstruct(this, 'Compute', {
      config,
      corpusDataBucket: this.storage.corpusDataBucket,
      projectsTable: this.projects.projectsTable,
      projectVerifyQueue: this.projects.verifyQueue,
    });

    this.indexing = new IndexingConstruct(this, 'Indexing', {
      envName: config.envName,
      corpusDataBucket: this.storage.corpusDataBucket,
      indexerLambda: this.compute.indexerLambda,
    });

    this.webFunction = new WebFunctionConstruct(this, 'WebSsr', {
      config,
      httpApi: this.compute.httpApi,
    });

    this.cdn = new CdnConstruct(this, 'Cdn', {
      config,
      webAssetsBucket: this.storage.webAssetsBucket,
      corpusDataBucket: this.storage.corpusDataBucket,
      httpApi: this.compute.httpApi,
      webFunctionEndpointDomainName: this.webFunction.endpointDomainName,
    });

    this.webFunction.bindDistribution(this.cdn.distributionArn);

    this.compute.bindDistribution(
      this.cdn.publicDomainName,
      this.cdn.distribution.distributionId,
      this.cdn.distributionArn,
      this.cdn.keyPairId,
    );

    new CfnOutput(this, 'PublicDomainName', {
      value: this.cdn.publicDomainName,
      description: 'Public portal domain (custom domain when configured, else CloudFront domain)',
    });
    new CfnOutput(this, 'PublicUrl', {
      value: `https://${this.cdn.publicDomainName}`,
      description: 'Public HTTPS portal origin URL',
    });
    new CfnOutput(this, 'DistributionDomainName', {
      value: this.cdn.distribution.distributionDomainName,
      description:
        'Single CloudFront distribution domain serving SSR Web Function, static assets, index, signed corpus, and API',
    });
    new CfnOutput(this, 'DistributionId', {
      value: this.cdn.distribution.distributionId,
      description: 'CloudFront distribution ID for cache invalidation',
    });
    new CfnOutput(this, 'WebAssetsBucketName', {
      value: this.storage.webAssetsBucket.bucketName,
      description:
        'Private S3 bucket hosting SvelteKit 3 immutable client chunks, fonts, and OG PNGs',
    });
    new CfnOutput(this, 'WebFunctionName', {
      value: this.webFunction.webFunction.functionName,
      description: 'AWS Lambda Web Function name serving SvelteKit 3 SSR HTML',
    });
    new CfnOutput(this, 'WebFunctionEndpointDomainName', {
      value: this.webFunction.endpointDomainName,
      description: 'IAM-authenticated Lambda Web Function endpoint domain behind CloudFront OAC',
    });
    new CfnOutput(this, 'CorpusDataBucketName', {
      value: this.storage.corpusDataBucket.bucketName,
      description: 'Private S3 bucket hosting corpus/, index/, and index-state/',
    });
    new CfnOutput(this, 'IndexerFunctionName', {
      value: this.compute.indexerLambda.functionName,
      description: 'Rust Indexer Lambda name for manual rebuild invocations',
    });
    new CfnOutput(this, 'ProjectsTableName', {
      value: this.projects.projectsTable.tableName,
      description: 'DynamoDB single-table index for tracked Inkling 2 Mini projects',
    });
    new CfnOutput(this, 'ProjectVerifyQueueUrl', {
      value: this.projects.verifyQueue.queueUrl,
      description: 'Stage-1 non-LLM verification SQS queue URL',
    });
    new CfnOutput(this, 'ProjectAssessQueueUrl', {
      value: this.projects.assessQueue.queueUrl,
      description: 'Stage-2 nanus Lambda microVM FIFO queue URL',
    });
    new CfnOutput(this, 'ProjectWatcherFunctionName', {
      value: this.projects.watcherLambda.functionName,
      description: 'Stage-3 daily project refresh watcher Lambda name',
    });

    if (inferenceLambdaArn !== undefined) {
      new CfnOutput(this, 'InferenceFunctionArn', {
        value: inferenceLambdaArn,
        description:
          'Published ARN ($LATEST.PUBLISHED) of the private scale-to-zero GPU inference Lambda',
      });
    }
  }
}
