import { Duration } from 'aws-cdk-lib';
import { Match, Rule } from 'aws-cdk-lib/aws-events';
import { SqsQueue } from 'aws-cdk-lib/aws-events-targets';
import type { IFunction } from 'aws-cdk-lib/aws-lambda';
import { SqsEventSource } from 'aws-cdk-lib/aws-lambda-event-sources';
import type { Bucket } from 'aws-cdk-lib/aws-s3';
import { Queue } from 'aws-cdk-lib/aws-sqs';
import { Construct } from 'constructs';

import {
  SQS_FIFO_BATCH_SIZE_MAX,
  SQS_MAX_RECEIVE_COUNT,
  SQS_VISIBILITY_TIMEOUT_SECONDS,
} from './config.js';

/** Static SQS FIFO MessageGroupId serializing index writes without reserved Lambda concurrency. */
const CORPUS_INDEX_MESSAGE_GROUP_ID = 'corpus-index';

/** Props for [`IndexingConstruct`]. */
export interface IndexingConstructProps {
  readonly envName: string;
  readonly corpusDataBucket: Bucket;
  readonly indexerLambda: IFunction;
}

/**
 * Provisions the deterministic S3 EventBridge → SQS FIFO (plus DLQ) → `indexer-lambda` pipeline.
 */
export class IndexingConstruct extends Construct {
  /** Serialized FIFO queue delivering S3 corpus and scope mutations. */
  public readonly corpusChangesQueue: Queue;
  /** Dead-letter FIFO queue receiving batches exceeding `SQS_MAX_RECEIVE_COUNT`. */
  public readonly corpusChangesDlq: Queue;

  constructor(scope: Construct, id: string, props: IndexingConstructProps) {
    super(scope, id);
    const { envName, corpusDataBucket, indexerLambda } = props;

    this.corpusChangesDlq = new Queue(this, 'CorpusChangesDlq', {
      queueName: `inkling-corpus-changes-dlq-${envName}.fifo`,
      fifo: true,
      contentBasedDeduplication: true,
      enforceSSL: true,
      retentionPeriod: Duration.days(14),
    });

    this.corpusChangesQueue = new Queue(this, 'CorpusChangesQueue', {
      queueName: `inkling-corpus-changes-${envName}.fifo`,
      fifo: true,
      contentBasedDeduplication: true,
      enforceSSL: true,
      visibilityTimeout: Duration.seconds(SQS_VISIBILITY_TIMEOUT_SECONDS),
      deadLetterQueue: {
        queue: this.corpusChangesDlq,
        maxReceiveCount: SQS_MAX_RECEIVE_COUNT,
      },
    });

    const fifoTarget = new SqsQueue(this.corpusChangesQueue, {
      messageGroupId: CORPUS_INDEX_MESSAGE_GROUP_ID,
    });

    // Rule 1: `corpus/**/*.md` Object Created and Object Deleted notifications.
    new Rule(this, 'CorpusMarkdownChangesRule', {
      description: 'Route S3 corpus/*.md changes into serialized SQS FIFO queue',
      eventPattern: {
        source: ['aws.s3'],
        detailType: ['Object Created', 'Object Deleted'],
        detail: {
          bucket: {
            name: [corpusDataBucket.bucketName],
          },
          object: {
            key: Match.wildcard('corpus/*.md'),
          },
        },
      },
      targets: [fifoTarget],
    });

    // Rule 2: `index-state/scope.json` updates promoting indexer-lambda to scoped full rebuild.
    new Rule(this, 'ScopeManifestChangesRule', {
      description: 'Route index-state/scope.json changes into serialized SQS FIFO queue',
      eventPattern: {
        source: ['aws.s3'],
        detailType: ['Object Created', 'Object Deleted'],
        detail: {
          bucket: {
            name: [corpusDataBucket.bucketName],
          },
          object: {
            key: ['index-state/scope.json'],
          },
        },
      },
      targets: [fifoTarget],
    });

    indexerLambda.addEventSource(
      new SqsEventSource(this.corpusChangesQueue, {
        batchSize: SQS_FIFO_BATCH_SIZE_MAX,
        reportBatchItemFailures: true,
      }),
    );
  }
}
