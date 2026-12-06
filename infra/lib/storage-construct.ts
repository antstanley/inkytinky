import { Duration, RemovalPolicy } from 'aws-cdk-lib';
import { BlockPublicAccess, Bucket, BucketEncryption } from 'aws-cdk-lib/aws-s3';
import { Construct } from 'constructs';

import { SHARD_RETIRED_EXPIRY_DAYS } from './config.js';

/** Props for [`StorageConstruct`]. */
export interface StorageConstructProps {
  readonly envName: string;
}

/**
 * Provisions the two private S3 buckets isolating static SPA assets from the OKF corpus and index.
 *
 * Both buckets enforce `BlockPublicAccess.BLOCK_ALL`, TLS-only access, and SSE-S3 encryption.
 */
export class StorageConstruct extends Construct {
  /** Private S3 bucket hosting SvelteKit 3 SPA static build output (`/*`). */
  public readonly webAssetsBucket: Bucket;
  /** Private S3 bucket hosting `corpus/`, `index/`, and `index-state/` with versioning and EventBridge. */
  public readonly corpusDataBucket: Bucket;

  constructor(scope: Construct, id: string, props: StorageConstructProps) {
    super(scope, id);
    if (props.envName.trim().length === 0) {
      throw new Error('StorageConstruct requires a non-empty envName');
    }

    const removalPolicy = props.envName === 'prod' ? RemovalPolicy.RETAIN : RemovalPolicy.DESTROY;

    this.webAssetsBucket = new Bucket(this, 'WebAssetsBucket', {
      blockPublicAccess: BlockPublicAccess.BLOCK_ALL,
      enforceSSL: true,
      encryption: BucketEncryption.S3_MANAGED,
      versioned: false,
      removalPolicy,
    });

    this.corpusDataBucket = new Bucket(this, 'CorpusDataBucket', {
      blockPublicAccess: BlockPublicAccess.BLOCK_ALL,
      enforceSSL: true,
      encryption: BucketEncryption.S3_MANAGED,
      versioned: true,
      eventBridgeEnabled: true,
      removalPolicy,
      lifecycleRules: [
        {
          id: 'ExpireRetiredPublicShards24h',
          enabled: true,
          prefix: 'index/',
          tagFilters: { retired: 'true' },
          expiration: Duration.days(SHARD_RETIRED_EXPIRY_DAYS),
          noncurrentVersionExpiration: Duration.days(SHARD_RETIRED_EXPIRY_DAYS),
        },
        {
          id: 'ExpireRetiredStateShards24h',
          enabled: true,
          prefix: 'index-state/',
          tagFilters: { retired: 'true' },
          expiration: Duration.days(SHARD_RETIRED_EXPIRY_DAYS),
          noncurrentVersionExpiration: Duration.days(SHARD_RETIRED_EXPIRY_DAYS),
        },
      ],
    });
  }
}
