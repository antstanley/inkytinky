import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { App, FileSystem, IgnoreMode } from 'aws-cdk-lib';
import { Match, Template } from 'aws-cdk-lib/assertions';
import { describe, expect, it } from 'vite-plus/test';

import { parsePortalStackConfig } from '../lib/config.js';
import { InferenceGpuStack } from '../lib/inference-gpu-stack.js';
import { InferenceNetworkStack } from '../lib/inference-network-stack.js';
import { PortalStack } from '../lib/portal-stack.js';

const TEST_DIR = dirname(fileURLToPath(import.meta.url));

const TEST_PUBLIC_KEY_PEM = [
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

function synthPortalTemplate(): Template {
  const app = new App();
  const config = parsePortalStackConfig({
    envName: 'dev',
    signingPublicKeyPem: TEST_PUBLIC_KEY_PEM,
    signingKeySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:signing-key-abc',
    originVerifySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:origin-verify-xyz',
    originVerifyHeaderValue: 'test-origin-verify-header-value',
  });
  const stack = new PortalStack(app, 'TestInklingPortalStack', { config });
  return Template.fromStack(stack);
}

describe('PortalStack CDK topology and security boundaries', () => {
  const template = synthPortalTemplate();

  it('provisions two private S3 buckets with BLOCK_ALL, SSE-S3, and 24h retired-shard lifecycle', () => {
    template.resourceCountIs('AWS::S3::Bucket', 2);

    // Prove EVERY S3 bucket (both WebAssetsBucket and CorpusDataBucket) enforces BLOCK_ALL & SSE-S3.
    template.allResourcesProperties('AWS::S3::Bucket', {
      PublicAccessBlockConfiguration: {
        BlockPublicAcls: true,
        BlockPublicPolicy: true,
        IgnorePublicAcls: true,
        RestrictPublicBuckets: true,
      },
      BucketEncryption: {
        ServerSideEncryptionConfiguration: Match.arrayWith([
          Match.objectLike({
            ServerSideEncryptionByDefault: { SSEAlgorithm: 'AES256' },
          }),
        ]),
      },
    });

    template.hasResourceProperties('AWS::S3::Bucket', {
      VersioningConfiguration: { Status: 'Enabled' },
      LifecycleConfiguration: {
        Rules: Match.arrayWith([
          Match.objectLike({
            Prefix: 'index/',
            Status: 'Enabled',
            ExpirationInDays: 1,
            NoncurrentVersionExpiration: { NoncurrentDays: 1 },
            TagFilters: [{ Key: 'retired', Value: 'true' }],
          }),
          Match.objectLike({
            Prefix: 'index-state/',
            Status: 'Enabled',
            ExpirationInDays: 1,
            NoncurrentVersionExpiration: { NoncurrentDays: 1 },
            TagFilters: [{ Key: 'retired', Value: 'true' }],
          }),
        ]),
      },
    });

    template.hasResourceProperties('Custom::S3BucketNotifications', {
      NotificationConfiguration: {
        EventBridgeConfiguration: {},
      },
    });
  });

  it('provisions one CloudFront distribution fronting the SSR Lambda Web Function via OAC, static S3 behaviors, Key Group on /corpus/*, and ZERO global CustomErrorResponses', () => {
    template.resourceCountIs('AWS::CloudFront::Distribution', 1);
    template.resourceCountIs('AWS::CloudFront::KeyGroup', 1);
    // Bare `dev` stacks without a custom domain forward the public CloudFront Host in x-forwarded-host.
    template.resourceCountIs('AWS::CloudFront::Function', 1);

    template.hasResourceProperties('AWS::CloudFront::OriginAccessControl', {
      OriginAccessControlConfig: {
        Name: 'inkling-web-ssr-oac-dev',
        OriginAccessControlOriginType: 'lambda',
        SigningBehavior: 'always-amz-auth',
        SigningProtocol: 'sigv4',
      },
    });

    template.hasResourceProperties('AWS::CloudFront::Distribution', {
      DistributionConfig: {
        HttpVersion: 'http2and3',
        DefaultRootObject: Match.absent(),
        CustomErrorResponses: Match.absent(),
        DefaultCacheBehavior: Match.objectLike({
          ViewerProtocolPolicy: 'redirect-to-https',
          AllowedMethods: ['GET', 'HEAD', 'OPTIONS'],
          FunctionAssociations: [
            Match.objectLike({
              EventType: 'viewer-request',
            }),
          ],
        }),
        CacheBehaviors: [
          Match.objectLike({
            PathPattern: '/_app/immutable/*',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/fonts/*',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/og/projects/*',
            ViewerProtocolPolicy: 'redirect-to-https',
            AllowedMethods: ['GET', 'HEAD'],
            CachePolicyId: { Ref: Match.stringLikeRegexp('^CdnSsrOgImageCachePolicy') },
            OriginRequestPolicyId: 'b689b0a8-53d0-40ab-baf2-68738e2966ac',
            FunctionAssociations: [Match.objectLike({ EventType: 'viewer-request' })],
          }),
          Match.objectLike({
            PathPattern: '/og/doc/*',
            ViewerProtocolPolicy: 'redirect-to-https',
            AllowedMethods: ['GET', 'HEAD'],
            CachePolicyId: { Ref: Match.stringLikeRegexp('^CdnSsrOgImageCachePolicy') },
            OriginRequestPolicyId: 'b689b0a8-53d0-40ab-baf2-68738e2966ac',
            FunctionAssociations: [Match.objectLike({ EventType: 'viewer-request' })],
          }),
          Match.objectLike({
            PathPattern: '/og/*',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/service-worker.js',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/api/*',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/index/manifest.osnm',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/index/*.osns',
            ViewerProtocolPolicy: 'redirect-to-https',
          }),
          Match.objectLike({
            PathPattern: '/corpus/*',
            ViewerProtocolPolicy: 'redirect-to-https',
            TrustedKeyGroups: Match.arrayWith([
              { Ref: Match.stringLikeRegexp('^CdnCorpusTrustedKeyGroup') },
            ]),
          }),
        ],
      },
    });

    // SSR response headers policy keeps CSP Override=false so SvelteKit's hash-locked CSP passes through.
    template.hasResourceProperties('AWS::CloudFront::ResponseHeadersPolicy', {
      ResponseHeadersPolicyConfig: {
        Name: 'inkling-portal-ssr-headers-dev',
        SecurityHeadersConfig: Match.objectLike({
          ContentSecurityPolicy: Match.objectLike({
            Override: false,
          }),
        }),
      },
    });

    // SSR cache policy honors origin Cache-Control (DefaultTTL=0) and forwards all query strings.
    template.hasResourceProperties('AWS::CloudFront::CachePolicy', {
      CachePolicyConfig: {
        Name: 'inkling-ssr-cache-dev',
        MinTTL: 0,
        DefaultTTL: 0,
        MaxTTL: 300,
        ParametersInCacheKeyAndForwardedToOrigin: Match.objectLike({
          QueryStringsConfig: {
            QueryStringBehavior: 'all',
          },
          EnableAcceptEncodingGzip: true,
          EnableAcceptEncodingBrotli: true,
        }),
      },
    });

    // Dynamic OG PNG cache policy honors origin Cache-Control up to 24h, keys only on ?v=, and skips re-compression.
    template.hasResourceProperties('AWS::CloudFront::CachePolicy', {
      CachePolicyConfig: {
        Name: 'inkling-ssr-og-image-dev',
        MinTTL: 0,
        DefaultTTL: 0,
        MaxTTL: 86_400,
        ParametersInCacheKeyAndForwardedToOrigin: Match.objectLike({
          QueryStringsConfig: {
            QueryStringBehavior: 'whitelist',
            QueryStrings: ['v'],
          },
          EnableAcceptEncodingGzip: false,
          EnableAcceptEncodingBrotli: false,
        }),
      },
    });

    // Verify /corpus/* caches solely on query param `v` and /index/*.osns disables re-compression.
    template.hasResourceProperties('AWS::CloudFront::CachePolicy', {
      CachePolicyConfig: {
        Name: 'inkling-corpus-signed-dev',
        ParametersInCacheKeyAndForwardedToOrigin: Match.objectLike({
          QueryStringsConfig: {
            QueryStringBehavior: 'whitelist',
            QueryStrings: ['v'],
          },
        }),
      },
    });
    template.hasResourceProperties('AWS::CloudFront::CachePolicy', {
      CachePolicyConfig: {
        Name: 'inkling-shard-immutable-dev',
        ParametersInCacheKeyAndForwardedToOrigin: Match.objectLike({
          EnableAcceptEncodingGzip: false,
          EnableAcceptEncodingBrotli: false,
        }),
      },
    });
  });

  it('explicitly denies CloudFront OAC access to index-state/*', () => {
    template.hasResourceProperties('AWS::S3::BucketPolicy', {
      PolicyDocument: {
        Statement: Match.arrayWith([
          Match.objectLike({
            Sid: 'DenyCloudFrontAccessToIndexState',
            Effect: 'Deny',
            Action: 's3:GetObject',
            Principal: { Service: 'cloudfront.amazonaws.com' },
            Resource: {
              'Fn::Join': ['', [Match.anyValue(), '/index-state/*']],
            },
          }),
        ]),
      },
    });
  });

  it('provisions arm64 provided.al2023 Lambdas, SQS FIFO with DLQ, and batchSize 10 ESM', () => {
    template.hasResourceProperties('AWS::Lambda::Function', {
      Runtime: 'provided.al2023',
      Architectures: ['arm64'],
      MemorySize: 1024,
      Timeout: 60,
    });
    template.hasResourceProperties('AWS::Lambda::Function', {
      Runtime: 'provided.al2023',
      Architectures: ['arm64'],
      MemorySize: 256,
      Timeout: 15,
    });

    template.hasResourceProperties('AWS::SQS::Queue', {
      FifoQueue: true,
      ContentBasedDeduplication: true,
      VisibilityTimeout: 300,
      RedrivePolicy: Match.objectLike({ maxReceiveCount: 5 }),
    });

    template.hasResourceProperties('AWS::Lambda::EventSourceMapping', {
      BatchSize: 10,
      FunctionResponseTypes: ['ReportBatchItemFailures'],
    });
  });

  it('enforces least-privilege IAM boundaries on api-lambda and indexer-lambda', () => {
    const policies = template.findResources('AWS::IAM::Policy');
    const apiEntry = Object.entries(policies).find(([id]) => id.includes('ApiLambda'));
    const indexerEntry = Object.entries(policies).find(([id]) => id.includes('IndexerLambda'));
    expect(apiEntry).toBeDefined();
    expect(indexerEntry).toBeDefined();

    const apiPolicyJson = JSON.stringify(apiEntry?.[1]);
    expect(apiPolicyJson).not.toContain('"s3:PutObject"');
    expect(apiPolicyJson).not.toContain('"s3:DeleteObject"');
    expect(apiPolicyJson).not.toContain('index-state/');
    expect(apiPolicyJson).not.toContain('ProjectAssessQueue');
    expect(apiPolicyJson).not.toContain('CorpusChangesQueue');
    expect(apiPolicyJson).toContain('"sqs:SendMessage"');
    expect(apiPolicyJson).toContain('"dynamodb:TransactWriteItems"');
    expect(apiPolicyJson).toContain('"StringLikeIfExists"');

    // Verify api-lambda ListBucket and GetObject IAM boundaries structurally so missing
    // index/manifest.osnm on first environment bootstrap returns 404 (503 index_not_ready),
    // not 403 AccessDenied (502 upstream_error), without broadening bucket or object access.
    interface IamStatement {
      Effect?: string;
      Action?: string | string[];
      Resource?: unknown;
      Condition?: { StringLikeIfExists?: { 's3:prefix'?: string[] } };
    }
    const extractStatements = (entry: [string, unknown] | undefined): IamStatement[] =>
      (
        entry?.[1] as {
          Properties?: { PolicyDocument?: { Statement?: IamStatement[] } };
        }
      )?.Properties?.PolicyDocument?.Statement ?? [];
    const hasAction = (stmt: IamStatement, action: string): boolean =>
      stmt.Action === action || (Array.isArray(stmt.Action) && stmt.Action.includes(action));

    const apiStatements = extractStatements(apiEntry);
    const apiListStmts = apiStatements.filter((s) => hasAction(s, 's3:ListBucket'));
    expect(apiListStmts).toHaveLength(1);
    expect(apiListStmts[0]?.Effect).toBe('Allow');
    // s3:ListBucket must target the bucket ARN itself (Fn::GetAtt [StorageCorpusDataBucket*, Arn]),
    // never an object wildcard `/*`.
    expect(apiListStmts[0]?.Resource).toEqual({
      'Fn::GetAtt': [expect.stringMatching(/^StorageCorpusDataBucket/), 'Arn'],
    });
    expect(apiListStmts[0]?.Condition).toEqual({
      StringLikeIfExists: {
        's3:prefix': ['corpus/*', 'index/*'],
      },
    });

    const apiGetStmts = apiStatements.filter((s) => hasAction(s, 's3:GetObject'));
    expect(apiGetStmts).toHaveLength(1);
    expect(apiGetStmts[0]?.Effect).toBe('Allow');
    expect(apiGetStmts[0]?.Resource).toEqual([
      {
        'Fn::Join': [
          '',
          [
            { 'Fn::GetAtt': [expect.stringMatching(/^StorageCorpusDataBucket/), 'Arn'] },
            '/index/manifest.osnm',
          ],
        ],
      },
      {
        'Fn::Join': [
          '',
          [
            { 'Fn::GetAtt': [expect.stringMatching(/^StorageCorpusDataBucket/), 'Arn'] },
            '/corpus/*',
          ],
        ],
      },
    ]);

    const indexerPolicyJson = JSON.stringify(indexerEntry?.[1]);
    expect(indexerPolicyJson).not.toContain('"s3:DeleteObject"');
    expect(indexerPolicyJson).not.toContain('secretsmanager:');
    expect(indexerPolicyJson).toContain('cloudfront:CreateInvalidation');
    expect(indexerPolicyJson).toContain('"StringLikeIfExists"');

    const indexerStatements = extractStatements(indexerEntry);
    const indexerListStmts = indexerStatements.filter((s) => hasAction(s, 's3:ListBucket'));
    expect(indexerListStmts).toHaveLength(1);
    expect(indexerListStmts[0]?.Effect).toBe('Allow');
    expect(indexerListStmts[0]?.Resource).toEqual({
      'Fn::GetAtt': [expect.stringMatching(/^StorageCorpusDataBucket/), 'Arn'],
    });
    expect(indexerListStmts[0]?.Condition).toEqual({
      StringLikeIfExists: {
        's3:prefix': ['corpus/*', 'index/*', 'index-state/*'],
      },
    });

    // Verify EventBridge rules route into SQS FIFO with static MessageGroupId "corpus-index".
    template.hasResourceProperties('AWS::Events::Rule', {
      Targets: Match.arrayWith([
        Match.objectLike({
          SqsParameters: { MessageGroupId: 'corpus-index' },
        }),
      ]),
    });
  });

  it('provisions ProjectsTable DynamoDB index, two-stage SQS pipeline, and daily watcher', () => {
    template.resourceCountIs('AWS::DynamoDB::Table', 1);
    template.hasResourceProperties('AWS::DynamoDB::Table', {
      BillingMode: 'PAY_PER_REQUEST',
      TimeToLiveSpecification: { AttributeName: 'ttl_epoch', Enabled: true },
      GlobalSecondaryIndexes: Match.arrayWith([
        Match.objectLike({ IndexName: 'GSI1' }),
        Match.objectLike({ IndexName: 'GSI2' }),
      ]),
    });

    // Stage-2 FIFO assess queue + bounded concurrency ESM. Without GPU inference each project keeps
    // its own FIFO group, so failures stay isolated and 3 assessments run in parallel.
    template.hasResourceProperties('AWS::SQS::Queue', {
      FifoQueue: true,
      VisibilityTimeout: 1080,
      RedrivePolicy: Match.objectLike({ maxReceiveCount: 3 }),
    });
    template.hasResourceProperties('AWS::Lambda::EventSourceMapping', {
      BatchSize: 1,
      ScalingConfig: { MaximumConcurrency: 3 },
      FunctionResponseTypes: ['ReportBatchItemFailures'],
    });
    template.hasResourceProperties('AWS::Lambda::Function', {
      Environment: {
        Variables: Match.objectLike({ PROJECT_ASSESS_SINGLE_GROUP: 'false' }),
      },
    });

    // Stage-2 microVM Lambda provisioned with 3008 MiB RAM, 4096 MiB /tmp, 900s timeout, and configurable nanus env.
    template.hasResourceProperties('AWS::Lambda::Function', {
      Architectures: ['arm64'],
      MemorySize: 3008,
      Timeout: 900,
      EphemeralStorage: { Size: 4096 },
      Environment: {
        Variables: Match.objectLike({
          NANUS_PROVIDER: 'anthropic',
          NANUS_MODEL: 'claude-sonnet-4-20250514',
          SQS_MAX_RECEIVE_COUNT: '3',
          PROJECT_ASSESS_RELEASE_QUEUE_URL: Match.absent(),
        }),
      },
    });

    // Daily EventBridge cron rule triggering Stage-3 watcher.
    template.hasResourceProperties('AWS::Events::Rule', {
      ScheduleExpression: 'cron(0 3 * * ? *)',
    });

    // Paired IAM isolation: Stage-1 verifier has zero Secrets Manager or S3 write access;
    // Stage-2 assessor S3 PutObject is restricted strictly to corpus/notes/projects/*.
    const policies = template.findResources('AWS::IAM::Policy');
    const verifierEntry = Object.entries(policies).find(([id]) =>
      id.includes('ProjectVerifierLambda'),
    );
    const assessorEntry = Object.entries(policies).find(([id]) =>
      id.includes('ProjectAssessorLambda'),
    );
    const watcherEntry = Object.entries(policies).find(([id]) =>
      id.includes('ProjectWatcherLambda'),
    );
    expect(verifierEntry).toBeDefined();
    expect(assessorEntry).toBeDefined();
    expect(watcherEntry).toBeDefined();

    const verifierJson = JSON.stringify(verifierEntry?.[1]);
    expect(verifierJson).not.toContain('secretsmanager:');
    expect(verifierJson).not.toContain('s3:PutObject');
    expect(verifierJson).toContain('sqs:SendMessage');

    const assessorJson = JSON.stringify(assessorEntry?.[1]);
    expect(assessorJson).toContain('/corpus/notes/projects/*');
    expect(assessorJson).toContain('secretsmanager:GetSecretValue');
    expect(assessorJson).toContain('"s3:ListBucket"');
    expect(assessorJson).toContain('"StringLikeIfExists"');

    const watcherJson = JSON.stringify(watcherEntry?.[1]);
    expect(watcherJson).not.toContain('ProjectAssessQueue');
    expect(watcherJson).not.toContain('secretsmanager:');
  });
});

describe('AWS Lambda Web Function SSR topology and least-privilege IAM', () => {
  const template = synthPortalTemplate();

  it('provisions WebFunction, nodejs24.x WebFunctionRevision, HomeRegion IamAuth Endpoint, and CloudFront ResourcePolicy', () => {
    template.resourceCountIs('AWS::Lambda::WebFunction', 1);
    template.resourceCountIs('AWS::Lambda::WebFunctionRevision', 1);
    template.resourceCountIs('AWS::Lambda::WebFunctionEndpoint', 1);
    template.resourceCountIs('AWS::Lambda::ResourcePolicy', 1);

    template.hasResourceProperties('AWS::Lambda::WebFunction', {
      FunctionName: 'inkling-portal-web-ssr-dev',
    });

    template.hasResourceProperties('AWS::Lambda::WebFunctionRevision', {
      FunctionName: 'inkling-portal-web-ssr-dev',
      BuildConfig: {
        RuntimeConfig: {
          Runtime: 'nodejs24.x',
        },
        CodeConfig: {
          S3Object: {
            Bucket: Match.anyValue(),
            Key: Match.stringLikeRegexp('\\.zip$'),
          },
        },
      },
      ServiceConfig: Match.objectLike({
        TimeoutSeconds: 15,
        MaxConcurrencyPerEnvironment: 64,
        EnvironmentVariables: Match.objectLike({
          AWS_LAMBDA_NODEJS_ENTRYPOINT: 'index.js',
          PROTOCOL_HEADER: Match.absent(),
          HOST_HEADER: 'x-forwarded-host',
          ORIGIN_VERIFY_SECRET_ARN:
            'arn:aws:secretsmanager:us-east-1:123456789012:secret:origin-verify-xyz',
        }),
      }),
    });

    template.hasResourceProperties('AWS::Lambda::WebFunctionEndpoint', {
      FunctionName: 'inkling-portal-web-ssr-dev',
      EndpointName: 'portal-dev',
      EndpointType: 'HomeRegion',
      AuthType: 'IamAuth',
      RevisionWeights: [
        {
          RevisionId: {
            'Fn::GetAtt': [Match.stringLikeRegexp('^WebSsrWebSsrRevision'), 'RevisionId'],
          },
          Weight: 100,
        },
      ],
    });

    template.hasResourceProperties('AWS::Lambda::ResourcePolicy', {
      ResourceArn: {
        'Fn::GetAtt': [Match.stringLikeRegexp('^WebSsrWebSsrFunction'), 'FunctionArn'],
      },
      PolicyDocument: {
        Version: '2012-10-17',
        Statement: [
          Match.objectLike({
            Sid: 'AllowCloudFrontOacInvoke',
            Effect: 'Allow',
            Principal: { Service: 'cloudfront.amazonaws.com' },
            Action: 'lambda:InvokeWebFunctionEndpoint',
            Resource: {
              'Fn::GetAtt': [Match.stringLikeRegexp('^WebSsrWebSsrEndpoint'), 'EndpointArn'],
            },
            Condition: {
              StringEquals: {
                'AWS:SourceArn': Match.anyValue(),
              },
            },
          }),
        ],
      },
    });
  });

  it('restricts WebSsrExecutionRole to origin-verify Secrets Manager read only', () => {
    const policies = template.findResources('AWS::IAM::Policy');
    const webSsrEntry = Object.entries(policies).find(([id]) => id.includes('WebSsrExecutionRole'));
    expect(webSsrEntry).toBeDefined();
    const policyJson = JSON.stringify(webSsrEntry?.[1]);
    expect(policyJson).toContain('secretsmanager:GetSecretValue');
    expect(policyJson).toContain('origin-verify-xyz');
    expect(policyJson).not.toContain('signing-key-abc');
    expect(policyJson).not.toContain('s3:');
    expect(policyJson).not.toContain('dynamodb:');
    expect(policyJson).not.toContain('sqs:');
  });
});

describe('parsePortalStackConfig validation bounds', () => {
  const validInput = {
    signingPublicKeyPem: TEST_PUBLIC_KEY_PEM,
    signingKeySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:signing-key-abc',
    originVerifySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:origin-verify-xyz',
    originVerifyHeaderValue: 'origin-token',
  };

  it('rejects out-of-range TTLs, malformed ARNs, and non-PEM keys', () => {
    expect(() => parsePortalStackConfig({ ...validInput, signedUrlTtlSeconds: 29 })).toThrow();
    expect(() => parsePortalStackConfig({ ...validInput, signedUrlTtlSeconds: 901 })).toThrow();
    expect(() =>
      parsePortalStackConfig({ ...validInput, signingKeySecretArn: 'not-an-arn' }),
    ).toThrow();
    expect(() =>
      parsePortalStackConfig({ ...validInput, signingPublicKeyPem: 'not-a-pem' }),
    ).toThrow();
    expect(
      parsePortalStackConfig({ ...validInput, signedUrlTtlSeconds: 30 }).signedUrlTtlSeconds,
    ).toBe(30);
    expect(
      parsePortalStackConfig({ ...validInput, signedUrlTtlSeconds: 900 }).signedUrlTtlSeconds,
    ).toBe(900);
    const normalized = parsePortalStackConfig({
      ...validInput,
      signingPublicKeyPem: TEST_PUBLIC_KEY_PEM.replaceAll('\n', '\r\n'),
    });
    expect(normalized.signingPublicKeyPem.endsWith('\n')).toBe(true);
    expect(normalized.signingPublicKeyPem.includes('\r')).toBe(false);

    // Partial or mismatched custom domain configurations must be rejected.
    expect(() =>
      parsePortalStackConfig({ ...validInput, domainName: 'staging.example.dev' }),
    ).toThrow();
    expect(() =>
      parsePortalStackConfig({
        ...validInput,
        webFunctionS3Bucket: 'inkling-web-ssr-artifacts-123456789012-us-east-1',
      }),
    ).toThrow();
    expect(() =>
      parsePortalStackConfig({
        ...validInput,
        webFunctionS3Key: 'web-ssr/dev/web-ssr-0123456789abcdef.zip',
      }),
    ).toThrow();
    expect(() =>
      parsePortalStackConfig({
        ...validInput,
        domainName: 'other.org',
        hostedZoneId: 'Z1234567890ABC',
        hostedZoneName: 'example.dev',
      }),
    ).toThrow();

    // Custom nanus provider must specify an http(s) base URL.
    expect(() =>
      parsePortalStackConfig({
        ...validInput,
        nanusProvider: 'inkling-2-mini',
      }),
    ).toThrow();
    expect(
      parsePortalStackConfig({
        ...validInput,
        nanusProvider: 'inkling-2-mini',
        nanusBaseUrl: 'https://inference.internal.example/v1',
      }).nanusProvider,
    ).toBe('inkling-2-mini');
  });
});

describe('PortalStack custom domain, ACM certificate, and Route 53 aliases', () => {
  function synthCustomDomain(envName: 'staging' | 'prod', domainName: string): Template {
    const app = new App();
    const config = parsePortalStackConfig({
      envName,
      signingPublicKeyPem: TEST_PUBLIC_KEY_PEM,
      signingKeySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:signing-key-abc',
      originVerifySecretArn:
        'arn:aws:secretsmanager:us-east-1:123456789012:secret:origin-verify-xyz',
      originVerifyHeaderValue: 'test-origin-verify-header-value',
      domainName,
      hostedZoneId: 'Z1234567890ABC',
      hostedZoneName: 'example.dev',
    });
    const stack = new PortalStack(app, `CustomDomainStack-${envName}`, { config });
    return Template.fromStack(stack);
  }

  it('provisions ACM cert, CloudFront alias, A/AAAA records, and same-origin signing domain for staging subdomain', () => {
    const t = synthCustomDomain('staging', 'staging.example.dev');
    t.hasResourceProperties('AWS::CertificateManager::Certificate', {
      DomainName: 'staging.example.dev',
      ValidationMethod: 'DNS',
    });
    t.hasResourceProperties('AWS::CloudFront::Distribution', {
      DistributionConfig: {
        Aliases: ['staging.example.dev'],
        ViewerCertificate: Match.objectLike({
          AcmCertificateArn: Match.anyValue(),
          SslSupportMethod: 'sni-only',
        }),
      },
    });
    t.hasResourceProperties('AWS::Route53::RecordSet', {
      Name: 'staging.example.dev.',
      Type: 'A',
      HostedZoneId: 'Z1234567890ABC',
      AliasTarget: Match.anyValue(),
    });
    t.hasResourceProperties('AWS::Route53::RecordSet', {
      Name: 'staging.example.dev.',
      Type: 'AAAA',
      HostedZoneId: 'Z1234567890ABC',
      AliasTarget: Match.anyValue(),
    });
    t.hasResourceProperties('AWS::Lambda::Function', {
      Environment: {
        Variables: Match.objectLike({
          CLOUDFRONT_DOMAIN: 'staging.example.dev',
        }),
      },
    });
    t.hasResourceProperties('AWS::Lambda::WebFunctionRevision', {
      ServiceConfig: Match.objectLike({
        EnvironmentVariables: Match.objectLike({
          ORIGIN: 'https://staging.example.dev',
          PROTOCOL_HEADER: Match.absent(),
          HOST_HEADER: Match.absent(),
        }),
      }),
    });
    // Custom-domain stacks pin ORIGIN directly and need zero CloudFront Functions.
    t.resourceCountIs('AWS::CloudFront::Function', 0);
    t.hasOutput('PublicUrl', { Value: 'https://staging.example.dev' });
  });

  it('provisions apex A/AAAA records and same-origin signing domain for prod root domain', () => {
    const t = synthCustomDomain('prod', 'example.dev');
    t.resourceCountIs('AWS::CloudFront::Function', 0);
    t.hasResourceProperties('AWS::Route53::RecordSet', {
      Name: 'example.dev.',
      Type: 'A',
      HostedZoneId: 'Z1234567890ABC',
      AliasTarget: Match.anyValue(),
    });
    t.hasResourceProperties('AWS::Route53::RecordSet', {
      Name: 'example.dev.',
      Type: 'AAAA',
      HostedZoneId: 'Z1234567890ABC',
      AliasTarget: Match.anyValue(),
    });
    t.hasResourceProperties('AWS::Lambda::Function', {
      Environment: {
        Variables: Match.objectLike({
          CLOUDFRONT_DOMAIN: 'example.dev',
        }),
      },
    });
    t.hasResourceProperties('AWS::Lambda::WebFunctionRevision', {
      ServiceConfig: Match.objectLike({
        EnvironmentVariables: Match.objectLike({
          ORIGIN: 'https://example.dev',
          PROTOCOL_HEADER: Match.absent(),
          HOST_HEADER: Match.absent(),
        }),
      }),
    });
    t.hasOutput('PublicUrl', { Value: 'https://example.dev' });
  });
});

describe('InferenceConstruct and shared GPU inference topology', () => {
  const TEST_ECR_IMAGE =
    '977033859625.dkr.ecr.us-east-1.amazonaws.com/inky-lambda:v0.2.0-pool-stream-tools';
  const TEST_SHARED_GPU_ARN =
    'arn:aws:lambda:us-east-1:977033859625:function:inky-lambda-gpu-prod:$LATEST.PUBLISHED';

  const baseConfig = {
    signingPublicKeyPem: TEST_PUBLIC_KEY_PEM,
    signingKeySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:signing-key-abc',
    originVerifySecretArn: 'arn:aws:secretsmanager:us-east-1:123456789012:secret:origin-verify-xyz',
    originVerifyHeaderValue: 'test-origin-verify-header-value',
  };

  it('splits GPU VPC network, EC2/LMI compute, and PortalStack into independent stacks in prod', () => {
    const app = new App();
    const config = parsePortalStackConfig({
      ...baseConfig,
      envName: 'prod',
      enableGpuInference: true,
      inferenceImageUri: TEST_ECR_IMAGE,
      nanusProvider: 'inkling-2-mini',
      nanusModel: 'inkling-2-mini',
    });
    expect(config.inferenceMemoryMib).toBe(24_576);
    expect(config.inferenceMemoryGibPerVcpu).toBe(8.0);
    expect(config.nanusBaseUrl).toBeUndefined();

    const env = { account: '977033859625', region: 'us-east-1' };
    const netStack = new InferenceNetworkStack(app, 'GpuProdNetworkStack', { config, env });
    const gpuStack = new InferenceGpuStack(app, 'GpuProdComputeStack', {
      config,
      network: netStack,
      env,
    });
    const portalStack = new PortalStack(app, 'GpuProdPortalStack', { config, env });

    const net = Template.fromStack(netStack);
    const gpu = Template.fromStack(gpuStack);
    const t = Template.fromStack(portalStack);

    // Zero Custom Resource Lambdas, zero IGWs, zero NAT Gateways, zero Function URLs across all stacks.
    for (const tmpl of [net, gpu, t]) {
      tmpl.resourceCountIs('AWS::CloudFormation::CustomResource', 0);
      tmpl.resourceCountIs('AWS::EC2::InternetGateway', 0);
      tmpl.resourceCountIs('AWS::EC2::NatGateway', 0);
      tmpl.resourceCountIs('AWS::Lambda::Url', 0);
    }

    // PortalStack stays 100% decoupled from EC2 VPC and CapacityProvider capacity.
    t.resourceCountIs('AWS::EC2::VPC', 0);
    t.resourceCountIs('AWS::Lambda::CapacityProvider', 0);

    // InferenceNetworkStack owns dedicated 10.78.0.0/16 4-AZ VPC + S3 Gateway Endpoint + zero-inbound SG.
    net.hasResourceProperties('AWS::EC2::VPC', {
      CidrBlock: '10.78.0.0/16',
    });
    net.resourceCountIs('AWS::EC2::VPCEndpoint', 1);
    net.hasResourceProperties('AWS::EC2::VPCEndpoint', {
      VpcEndpointType: 'Gateway',
    });
    // Function logs leave over IPv6 on 443 to the AWS API block only: no default route in either family.
    net.resourceCountIs('AWS::EC2::EgressOnlyInternetGateway', 1);
    const routes = Object.values(net.findResources('AWS::EC2::Route'));
    expect(routes).toHaveLength(4);
    for (const route of routes) {
      const props = route.Properties as Record<string, unknown>;
      expect(props['DestinationIpv6CidrBlock']).toBe('2600:1f70:8000::/39');
      expect(props['EgressOnlyInternetGatewayId']).toBeDefined();
      expect(props['DestinationCidrBlock']).toBeUndefined();
    }
    const subnets = Object.values(net.findResources('AWS::EC2::Subnet'));
    expect(subnets).toHaveLength(4);
    for (const subnet of subnets) {
      const props = subnet.Properties as Record<string, unknown>;
      expect(props['AssignIpv6AddressOnCreation']).toBe(true);
      expect(props['MapPublicIpOnLaunch']).toBe(false);
    }
    net.resourceCountIs('AWS::EC2::SecurityGroupIngress', 0);
    net.hasResourceProperties('AWS::EC2::SecurityGroup', {
      SecurityGroupEgress: [
        Match.objectLike({ CidrIp: '0.0.0.0/0', IpProtocol: '-1' }),
        Match.objectLike({
          CidrIpv6: '2600:1f70:8000::/39',
          IpProtocol: 'tcp',
          FromPort: 443,
          ToPort: 443,
        }),
      ],
    });
    const sgs = net.findResources('AWS::EC2::SecurityGroup');
    for (const sg of Object.values(sgs)) {
      const props = sg.Properties as Record<string, unknown>;
      expect(props['SecurityGroupIngress']).toBeUndefined();
    }

    // GPU execution role attaches both basic + VPC managed policies and exact-bucket read-only S3.
    const netRoles = net.findResources('AWS::IAM::Role');
    const gpuRoleEntry = Object.entries(netRoles).find(([id]) =>
      id.includes('InferenceExecutionRole'),
    );
    expect(gpuRoleEntry).toBeDefined();
    const gpuRoleJson = JSON.stringify(gpuRoleEntry?.[1]);
    expect(gpuRoleJson).toContain('AWSLambdaBasicExecutionRole');
    expect(gpuRoleJson).toContain('AWSLambdaVPCAccessExecutionRole');

    const netPolicies = net.findResources('AWS::IAM::Policy');
    const gpuPolicyEntry = Object.entries(netPolicies).find(([id]) =>
      id.includes('InferenceExecutionRole'),
    );
    expect(gpuPolicyEntry).toBeDefined();
    const gpuPolicyJson = JSON.stringify(gpuPolicyEntry?.[1]);
    expect(gpuPolicyJson).toContain('arn:aws:s3:::inky-lambda-models-977033859625-us-east-1');
    expect(gpuPolicyJson).toContain('s3:GetObject');
    expect(gpuPolicyJson).toContain('s3:ListBucket');
    expect(gpuPolicyJson).not.toContain('s3:PutObject');
    expect(gpuPolicyJson).not.toContain('s3:DeleteObject');
    expect(gpuPolicyJson).not.toContain('inky-lambda-models-*');

    // InferenceGpuStack owns native AWS::Lambda::CapacityProvider + GPU DockerImageFunction.
    gpu.resourceCountIs('AWS::Lambda::CapacityProvider', 1);
    gpu.hasResourceProperties('AWS::Lambda::CapacityProvider', {
      CapacityProviderName: 'inky-lambda-gpu-cp-prod',
      InstanceRequirements: {
        Architectures: ['x86_64'],
        AllowedInstanceTypes: ['g6e.xlarge'],
      },
      CapacityProviderScalingConfig: {
        MaxVCpuCount: 12,
        ScalingMode: 'Auto',
      },
    });
    gpu.hasResourceProperties('AWS::Lambda::Function', {
      FunctionName: 'inky-lambda-gpu-prod',
      PackageType: 'Image',
      Architectures: ['x86_64'],
      MemorySize: 24576,
      EphemeralStorage: { Size: 32768 },
      Timeout: 900,
      PublishToLatestPublished: true,
      AcceleratorConfig: {
        AcceleratorMemorySize: 48,
      },
      CapacityProviderConfig: {
        LambdaManagedInstancesCapacityProviderConfig: {
          CapacityProviderArn: Match.anyValue(),
          PerExecutionEnvironmentMaxConcurrency: 1,
          ExecutionEnvironmentMemoryGiBPerVCpu: 8,
        },
      },
      FunctionScalingConfig: {
        MinExecutionEnvironments: 0,
        MaxExecutionEnvironments: 1,
      },
      Environment: {
        Variables: Match.objectLike({
          INKY_MODE: 'pool',
          INKY_CARTRIDGE_MODE: 'pool',
          INKY_HOST_PAGED: '1',
          INKY_SLAB_PAGES: '256',
          INKY_SPARSE_LEADERS: '8',
          INKY_POOL_RAM_BUDGET_GIB: '14',
          INKY_POOL_TMP_BUDGET_GIB: '24',
          INKY_MODEL_S3:
            's3://inky-lambda-models-977033859625-us-east-1/Inkling-2-Mini-Q4_K_M.gguf',
        }),
      },
    });
    gpu.hasOutput('InferenceFunctionArn', { Value: Match.anyValue() });
    gpu.hasOutput('InferenceCapacityProviderArn', { Value: Match.anyValue() });

    const policies = t.findResources('AWS::IAM::Policy');

    // Stage-2 assessor configured with 900s on-demand Lambda max timeout, 1080s SQS visibility,
    // 780s nanus timeout, lambda:InvokeFunction on $LATEST.PUBLISHED, and zero secretsmanager access.
    t.hasResourceProperties('AWS::SQS::Queue', {
      FifoQueue: true,
      VisibilityTimeout: 1080,
    });
    t.hasResourceProperties('AWS::Lambda::Function', {
      Architectures: ['arm64'],
      MemorySize: 3008,
      Timeout: 900,
      Environment: {
        Variables: Match.objectLike({
          NANUS_PROVIDER: 'inkling-2-mini',
          NANUS_INFERENCE_STREAMING: 'true',
          NANUS_TIMEOUT_SECONDS: '780',
          NANUS_INFERENCE_LAMBDA_ARN: Match.anyValue(),
          INFERENCE_INSTANCE_TYPES: 'g6e.xlarge',
          INFERENCE_ACCELERATOR_GIB: '48',
          PROJECT_ASSESS_RELEASE_QUEUE_URL: Match.anyValue(),
        }),
      },
    });
    // GPU mode serializes all assessments through one FIFO group (ESM floor is 2).
    t.hasResourceProperties('AWS::Lambda::EventSourceMapping', {
      BatchSize: 1,
      ScalingConfig: { MaximumConcurrency: 2 },
    });
    t.hasResourceProperties('AWS::Lambda::Function', {
      Environment: {
        Variables: Match.objectLike({ PROJECT_ASSESS_SINGLE_GROUP: 'true' }),
      },
    });
    const assessorPolicyEntry = Object.entries(policies).find(([id]) =>
      id.includes('ProjectAssessorLambda'),
    );
    expect(assessorPolicyEntry).toBeDefined();
    const assessorPolicyJson = JSON.stringify(assessorPolicyEntry?.[1]);
    expect(assessorPolicyJson).toContain('lambda:InvokeFunction');
    expect(assessorPolicyJson).toContain(':$LATEST.PUBLISHED');
    expect(assessorPolicyJson).toContain('sqs:ChangeMessageVisibility');
    expect(assessorPolicyJson).not.toContain('secretsmanager:GetSecretValue');

    t.hasOutput('InferenceFunctionArn', { Value: Match.anyValue() });
  });

  it('rejects GPU inference network outside the region its logs CIDR belongs to', () => {
    const config = parsePortalStackConfig({
      ...baseConfig,
      envName: 'prod',
      enableGpuInference: true,
      inferenceImageUri: TEST_ECR_IMAGE,
      nanusProvider: 'inkling-2-mini',
      nanusModel: 'inkling-2-mini',
    });
    expect(
      () =>
        new InferenceNetworkStack(new App(), 'WrongRegionStack', {
          config,
          env: { account: '977033859625', region: 'eu-west-1' },
        }),
    ).toThrow(/supports only us-east-1/);
    // An environment-agnostic stack could be deployed to any region, so it is rejected too.
    expect(() => new InferenceNetworkStack(new App(), 'AgnosticRegionStack', { config })).toThrow(
      /needs an explicit stack env/,
    );
  });

  it('wires staging to prod shared GPU Lambda via IAM without provisioning duplicate GPU resources', () => {
    const app = new App();
    const config = parsePortalStackConfig({
      ...baseConfig,
      envName: 'staging',
      sharedInferenceLambdaArn: TEST_SHARED_GPU_ARN,
      nanusProvider: 'inkling-2-mini',
      nanusModel: 'inkling-2-mini',
    });
    const stack = new PortalStack(app, 'SharedGpuStagingStack', { config });
    const t = Template.fromStack(stack);

    t.resourceCountIs('AWS::Lambda::CapacityProvider', 0);
    t.resourceCountIs('AWS::EC2::VPC', 0);

    t.hasResourceProperties('AWS::Lambda::Function', {
      Architectures: ['arm64'],
      Timeout: 900,
      Environment: {
        Variables: Match.objectLike({
          NANUS_INFERENCE_LAMBDA_ARN: TEST_SHARED_GPU_ARN,
          NANUS_INFERENCE_STREAMING: 'true',
          NANUS_TIMEOUT_SECONDS: '780',
          INFERENCE_INSTANCE_TYPES: 'g6e.xlarge',
          INFERENCE_ACCELERATOR_GIB: '48',
        }),
      },
    });
    const policies = t.findResources('AWS::IAM::Policy');
    const assessorPolicyEntry = Object.entries(policies).find(([id]) =>
      id.includes('ProjectAssessorLambda'),
    );
    const assessorPolicyJson = JSON.stringify(assessorPolicyEntry?.[1]);
    expect(assessorPolicyJson).toContain('lambda:InvokeFunction');
    expect(assessorPolicyJson).toContain(TEST_SHARED_GPU_ARN);
    expect(assessorPolicyJson).not.toContain('secretsmanager:GetSecretValue');
  });

  it('enforces GPU config invariants and supports digest-pinned ECR image URIs', () => {
    const digestApp = new App();
    const digestConfig = parsePortalStackConfig({
      ...baseConfig,
      envName: 'prod',
      enableGpuInference: true,
      inferenceImageUri:
        '977033859625.dkr.ecr.us-east-1.amazonaws.com/org/inky-lambda@sha256:' + 'a'.repeat(64),
      inferenceCartridgeMode: 'monolithic',
      nanusProvider: 'inkling-2-mini',
      nanusModel: 'inkling-2-mini',
    });
    expect(digestConfig.inferenceMemoryMib).toBe(16_384);
    expect(digestConfig.inferenceMemoryGibPerVcpu).toBe(4.0);
    const digestEnv = { account: '977033859625', region: 'us-east-1' };
    const digestNet = new InferenceNetworkStack(digestApp, 'GpuMonoDigestNetStack', {
      config: digestConfig,
      env: digestEnv,
    });
    const digestTemplate = Template.fromStack(
      new InferenceGpuStack(digestApp, 'GpuMonoDigestStack', {
        config: digestConfig,
        network: digestNet,
        env: digestEnv,
      }),
    );
    digestTemplate.hasResourceProperties('AWS::Lambda::Function', {
      FunctionName: 'inky-lambda-gpu-prod',
      MemorySize: 16384,
      Code: {
        ImageUri: Match.objectLike({
          'Fn::Join': [
            '',
            [
              '977033859625.dkr.ecr.us-east-1.',
              { Ref: 'AWS::URLSuffix' },
              `/org/inky-lambda@sha256:${'a'.repeat(64)}`,
            ],
          ],
        }),
      },
      CapacityProviderConfig: {
        LambdaManagedInstancesCapacityProviderConfig: Match.objectLike({
          ExecutionEnvironmentMemoryGiBPerVCpu: 4,
        }),
      },
      Environment: {
        Variables: Match.objectLike({
          INKY_MODE: 'infer',
          INKY_CARTRIDGE_MODE: 'monolithic',
          INKY_IKV_S3:
            's3://inky-lambda-models-977033859625-us-east-1/cartridges/inkling-research-graph/monolithic/research_notes_684k.ikv',
        }),
      },
    });

    // Reject built-in providers (e.g. default anthropic) when GPU IAM inference is active.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        enableGpuInference: true,
        inferenceImageUri: TEST_ECR_IMAGE,
        nanusProvider: 'anthropic',
      }),
    ).toThrow(/OpenAI-compatible/);
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        sharedInferenceLambdaArn: TEST_SHARED_GPU_ARN,
      }),
    ).toThrow(/OpenAI-compatible/);

    // Mutually exclusive enableGpuInference + sharedInferenceLambdaArn.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        enableGpuInference: true,
        inferenceImageUri: TEST_ECR_IMAGE,
        sharedInferenceLambdaArn: TEST_SHARED_GPU_ARN,
      }),
    ).toThrow(/mutually exclusive/);

    // Missing inferenceImageUri when enableGpuInference is true.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        enableGpuInference: true,
      }),
    ).toThrow(/inferenceImageUri/);

    // 24 GiB accelerator forbids Bulk-DMA (hostPaged=false) and monolithic cartridges.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        inferenceAcceleratorGib: 24,
        inferenceHostPaged: false,
      }),
    ).toThrow(/inferenceHostPaged/);
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        inferenceAcceleratorGib: 24,
        inferenceCartridgeMode: 'monolithic',
      }),
    ).toThrow(/monolithic/);

    // >16384 MiB container RAM requires >= 8.0 GiB/vCPU on 4-vCPU hosts.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        inferenceMemoryMib: 24_576,
        inferenceMemoryGibPerVcpu: 4.0,
      }),
    ).toThrow(/inferenceMemoryGibPerVcpu/);

    // Cap inferenceMaxEnvs strictly at 1 and inferenceMaxVcpu >= 12.
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        inferenceMaxEnvs: 2,
      }),
    ).toThrow();
    expect(() =>
      parsePortalStackConfig({
        ...baseConfig,
        inferenceMaxVcpu: 4,
      }),
    ).toThrow();
  });

  it('stages only Dockerfile, bootstrap, and config assets under .dockerignore and CDK IgnoreMode.DOCKER', () => {
    const repoRoot = join(TEST_DIR, '..', '..');
    const dockerignoreText = readFileSync(join(repoRoot, '.dockerignore'), 'utf8');
    const dockerignoreLines = dockerignoreText
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l.length > 0 && !l.startsWith('#'));

    const src = mkdtempSync(join(tmpdir(), 'inkytinky-docker-src-'));
    const dst = mkdtempSync(join(tmpdir(), 'inkytinky-docker-dst-'));
    try {
      mkdirSync(join(src, 'crates/project-assessor-lambda/src'), { recursive: true });
      mkdirSync(join(src, 'config'), { recursive: true });
      mkdirSync(join(src, 'target/lambda/project-assessor-lambda'), { recursive: true });
      mkdirSync(join(src, 'target/lambda/api-lambda'), { recursive: true });
      mkdirSync(join(src, 'apps/web'), { recursive: true });

      writeFileSync(join(src, '.dockerignore'), dockerignoreText);
      writeFileSync(join(src, 'crates/project-assessor-lambda/Dockerfile'), 'FROM scratch\n');
      writeFileSync(join(src, 'crates/project-assessor-lambda/src/main.rs'), 'fn main() {}\n');
      writeFileSync(join(src, 'config/project-taxonomy.json'), '{}');
      writeFileSync(join(src, 'config/project-page-template.md'), '# template\n');
      writeFileSync(join(src, 'config/other.json'), '{}');
      writeFileSync(join(src, 'target/lambda/project-assessor-lambda/bootstrap'), 'elf');
      writeFileSync(join(src, 'target/lambda/api-lambda/bootstrap'), 'other-elf');
      writeFileSync(join(src, 'apps/web/index.html'), '<html/>');

      // Mirror DockerImageAsset's exact merge: .dockerignore lines + construct exclude + !.dockerignore.
      FileSystem.copyDirectory(src, dst, {
        ignoreMode: IgnoreMode.DOCKER,
        exclude: [
          ...dockerignoreLines,
          '**',
          '!crates/project-assessor-lambda/Dockerfile',
          '!config/project-taxonomy.json',
          '!config/project-page-template.md',
          '!target/lambda/project-assessor-lambda/bootstrap',
          '!.dockerignore',
        ],
      });

      const walk = (dir: string, prefix = ''): string[] => {
        const files: string[] = [];
        for (const entry of readdirSync(dir, { withFileTypes: true })) {
          const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
          if (entry.isDirectory()) {
            files.push(...walk(join(dir, entry.name), rel));
          } else {
            files.push(rel);
          }
        }
        return files.sort();
      };

      expect(walk(dst)).toEqual([
        '.dockerignore',
        'config/project-page-template.md',
        'config/project-taxonomy.json',
        'crates/project-assessor-lambda/Dockerfile',
        'target/lambda/project-assessor-lambda/bootstrap',
      ]);

      // Verify .dockerignore alone (as read by the Docker daemon on the staged context)
      // admits every COPY source required by crates/project-assessor-lambda/Dockerfile.
      const dstDockerOnly = mkdtempSync(join(tmpdir(), 'inkytinky-docker-only-'));
      try {
        FileSystem.copyDirectory(dst, dstDockerOnly, {
          ignoreMode: IgnoreMode.DOCKER,
          exclude: dockerignoreLines,
        });
        expect(walk(dstDockerOnly)).toEqual([
          'config/project-page-template.md',
          'config/project-taxonomy.json',
          'crates/project-assessor-lambda/Dockerfile',
          'target/lambda/project-assessor-lambda/bootstrap',
        ]);
      } finally {
        rmSync(dstDockerOnly, { recursive: true, force: true });
      }
    } finally {
      rmSync(src, { recursive: true, force: true });
      rmSync(dst, { recursive: true, force: true });
    }
  });
});
