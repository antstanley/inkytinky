import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { App } from 'aws-cdk-lib';
import { Match, Template } from 'aws-cdk-lib/assertions';
import { describe, expect, it } from 'vite-plus/test';

import { parsePortalStackConfig } from '../lib/config.js';
import { PortalStack } from '../lib/portal-stack.js';

const TEST_DIR = dirname(fileURLToPath(import.meta.url));
const SPA_REWRITE_JS_PATH = join(TEST_DIR, '..', 'lib', 'spa-rewrite.js');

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

  it('provisions one CloudFront distribution with 5 behaviors, Key Group on /corpus/*, and ZERO global CustomErrorResponses', () => {
    template.resourceCountIs('AWS::CloudFront::Distribution', 1);
    template.resourceCountIs('AWS::CloudFront::KeyGroup', 1);
    template.resourceCountIs('AWS::CloudFront::Function', 1);

    template.hasResourceProperties('AWS::CloudFront::Distribution', {
      DistributionConfig: {
        HttpVersion: 'http2and3',
        CustomErrorResponses: Match.absent(),
        DefaultCacheBehavior: {
          ViewerProtocolPolicy: 'redirect-to-https',
          FunctionAssociations: Match.arrayWith([
            Match.objectLike({ EventType: 'viewer-request' }),
          ]),
        },
        CacheBehaviors: [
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

    // Stage-2 FIFO assess queue + bounded concurrency ESM (batchSize 1, maxConcurrency 3).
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

    // Stage-2 microVM Lambda provisioned with 3072 MiB RAM, 4096 MiB /tmp, 900s timeout, and configurable nanus env.
    template.hasResourceProperties('AWS::Lambda::Function', {
      Architectures: ['arm64'],
      MemorySize: 3072,
      Timeout: 900,
      EphemeralStorage: { Size: 4096 },
      Environment: {
        Variables: Match.objectLike({
          NANUS_PROVIDER: 'anthropic',
          NANUS_MODEL: 'claude-sonnet-4-20250514',
          SQS_MAX_RECEIVE_COUNT: '3',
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

describe('spa-rewrite.js CloudFront Function', () => {
  const source = readFileSync(SPA_REWRITE_JS_PATH, 'utf8');
  const context = vm.createContext({});
  vm.runInContext(`${source}\nthis.__handler = handler;`, context);
  const runRewrite = (uri: string): string => {
    const fn = context['__handler'] as (ev: { request: { uri: string } }) => { uri: string };
    const result = fn({ request: { uri } });
    return result.uri;
  };

  it('rewrites SPA routes including /doc/**/*.md and /relations/**/*.md to /index.html', () => {
    expect(runRewrite('/')).toBe('/index.html');
    expect(runRewrite('/search')).toBe('/index.html');
    expect(runRewrite('/status')).toBe('/index.html');
    expect(runRewrite('/doc/notes/article/inkling-ikv.md')).toBe('/index.html');
    expect(runRewrite('/graph')).toBe('/index.html');
    expect(runRewrite('/graph/notes/article/inkling-ikv.md')).toBe('/index.html');
    expect(runRewrite('/relations/notes/papers/mooncake.md')).toBe('/index.html');
    expect(runRewrite('/projects')).toBe('/index.html');
    expect(runRewrite('/projects/new')).toBe('/index.html');
    expect(runRewrite('/projects/github-antstanley-inky-lambda')).toBe('/index.html');
    expect(runRewrite('/projects/llama.cpp')).toBe('/index.html');
  });

  it('passes static assets, fonts, and SvelteKit chunks through unchanged for honest 404s', () => {
    expect(runRewrite('/_app/immutable/entry/app.js')).toBe('/_app/immutable/entry/app.js');
    expect(runRewrite('/_app/immutable/assets/okf_search_wasm_bg.wasm')).toBe(
      '/_app/immutable/assets/okf_search_wasm_bg.wasm',
    );
    expect(runRewrite('/fonts/NordwandMono-Medium.woff2')).toBe('/fonts/NordwandMono-Medium.woff2');
    expect(runRewrite('/sw.js')).toBe('/sw.js');
    expect(runRewrite('/favicon.ico')).toBe('/favicon.ico');
    expect(runRewrite('/does-not-exist.js')).toBe('/does-not-exist.js');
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
    t.hasOutput('PublicUrl', { Value: 'https://staging.example.dev' });
  });

  it('provisions apex A/AAAA records and same-origin signing domain for prod root domain', () => {
    const t = synthCustomDomain('prod', 'example.dev');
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
    t.hasOutput('PublicUrl', { Value: 'https://example.dev' });
  });
});
