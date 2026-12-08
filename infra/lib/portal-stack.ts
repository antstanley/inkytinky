import { CfnOutput, Stack, type StackProps } from 'aws-cdk-lib';
import type { Construct } from 'constructs';

import { CdnConstruct } from './cdn-construct.js';
import { ComputeConstruct } from './compute-construct.js';
import type { PortalStackConfig } from './config.js';
import { IndexingConstruct } from './indexing-construct.js';
import { StorageConstruct } from './storage-construct.js';

/** Props for [`PortalStack`]. */
export interface PortalStackProps extends StackProps {
  readonly config: PortalStackConfig;
}

/**
 * Root AWS CDK stack composing storage, compute, S3/SQS indexing, and single CloudFront CDN.
 */
export class PortalStack extends Stack {
  public readonly storage: StorageConstruct;
  public readonly compute: ComputeConstruct;
  public readonly indexing: IndexingConstruct;
  public readonly cdn: CdnConstruct;

  constructor(scope: Construct, id: string, props: PortalStackProps) {
    super(scope, id, props);
    const { config } = props;

    this.storage = new StorageConstruct(this, 'Storage', {
      envName: config.envName,
    });

    this.compute = new ComputeConstruct(this, 'Compute', {
      config,
      corpusDataBucket: this.storage.corpusDataBucket,
    });

    this.indexing = new IndexingConstruct(this, 'Indexing', {
      envName: config.envName,
      corpusDataBucket: this.storage.corpusDataBucket,
      indexerLambda: this.compute.indexerLambda,
    });

    this.cdn = new CdnConstruct(this, 'Cdn', {
      config,
      webAssetsBucket: this.storage.webAssetsBucket,
      corpusDataBucket: this.storage.corpusDataBucket,
      httpApi: this.compute.httpApi,
    });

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
        'Single CloudFront distribution domain serving SPA, index, signed corpus, and API',
    });
    new CfnOutput(this, 'DistributionId', {
      value: this.cdn.distribution.distributionId,
      description: 'CloudFront distribution ID for cache invalidation',
    });
    new CfnOutput(this, 'WebAssetsBucketName', {
      value: this.storage.webAssetsBucket.bucketName,
      description: 'Private S3 bucket hosting SvelteKit 3 SPA assets',
    });
    new CfnOutput(this, 'CorpusDataBucketName', {
      value: this.storage.corpusDataBucket.bucketName,
      description: 'Private S3 bucket hosting corpus/, index/, and index-state/',
    });
    new CfnOutput(this, 'IndexerFunctionName', {
      value: this.compute.indexerLambda.functionName,
      description: 'Rust Indexer Lambda name for manual rebuild invocations',
    });
  }
}
