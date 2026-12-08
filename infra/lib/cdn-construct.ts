import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Duration, Fn, Stack } from 'aws-cdk-lib';
import type { HttpApi } from 'aws-cdk-lib/aws-apigatewayv2';
import { Certificate, CertificateValidation } from 'aws-cdk-lib/aws-certificatemanager';
import {
  AllowedMethods,
  type BehaviorOptions,
  CachePolicy,
  CacheQueryStringBehavior,
  Distribution,
  Function as CloudFrontFunction,
  FunctionCode,
  FunctionEventType,
  FunctionRuntime,
  HeadersFrameOption,
  HeadersReferrerPolicy,
  HttpVersion,
  KeyGroup,
  OriginRequestPolicy,
  PublicKey,
  ResponseHeadersPolicy,
  SecurityPolicyProtocol,
  ViewerProtocolPolicy,
} from 'aws-cdk-lib/aws-cloudfront';
import { HttpOrigin, S3BucketOrigin } from 'aws-cdk-lib/aws-cloudfront-origins';
import type { IOrigin } from 'aws-cdk-lib/aws-cloudfront';
import { Effect, PolicyStatement, ServicePrincipal } from 'aws-cdk-lib/aws-iam';
import { AaaaRecord, ARecord, HostedZone, RecordTarget } from 'aws-cdk-lib/aws-route53';
import { CloudFrontTarget } from 'aws-cdk-lib/aws-route53-targets';
import type { Bucket, IBucket } from 'aws-cdk-lib/aws-s3';
import { Construct } from 'constructs';

import type { PortalStackConfig } from './config.js';

const MODULE_DIR = dirname(fileURLToPath(import.meta.url));
const SPA_REWRITE_PATH = join(MODULE_DIR, 'spa-rewrite.js');

/** Props for [`CdnConstruct`]. */
export interface CdnConstructProps {
  readonly config: PortalStackConfig;
  readonly webAssetsBucket: Bucket;
  readonly corpusDataBucket: Bucket;
  readonly httpApi: HttpApi;
}

/**
 * Provisions the single Amazon CloudFront distribution unifying `/*` (SPA), `/index/manifest.osnm`,
 * `/index/*.osns`, `/corpus/*` (Trusted Key Group), and `/api/*` (API Gateway HTTP API v2).
 */
export class CdnConstruct extends Construct {
  /** Single unified CloudFront distribution for all portal traffic. */
  public readonly distribution: Distribution;
  /** CloudFront public key ID registered inside the `/corpus/*` Trusted Key Group. */
  public readonly keyPairId: string;
  /** Full ARN of the CloudFront distribution for scoped IAM policies. */
  public readonly distributionArn: string;
  /** Public HTTPS hostname serving the portal (custom domain when configured, else CloudFront domain). */
  public readonly publicDomainName: string;

  constructor(scope: Construct, id: string, props: CdnConstructProps) {
    super(scope, id);
    const { config, webAssetsBucket, corpusDataBucket, httpApi } = props;

    const publicKey = new PublicKey(this, 'CorpusSigningPublicKey', {
      encodedKey: config.signingPublicKeyPem,
      comment: `Inkling portal /corpus/* RSA-2048 signing public key (${config.envName})`,
    });
    this.keyPairId = publicKey.publicKeyId;

    const corpusKeyGroup = new KeyGroup(this, 'CorpusTrustedKeyGroup', {
      items: [publicKey],
      comment: `Restricts /corpus/* viewer access to api-lambda signed URLs (${config.envName})`,
    });

    const spaRewriteFunction = new CloudFrontFunction(this, 'SpaRewriteFunction', {
      code: FunctionCode.fromFile({ filePath: SPA_REWRITE_PATH }),
      runtime: FunctionRuntime.JS_2_0,
      comment: 'Rewrites SPA routes and /doc/* to /index.html on default behavior only',
    });

    const securityHeadersPolicy = createSecurityHeadersPolicy(this, config.envName);
    const webOrigin = S3BucketOrigin.withOriginAccessControl(asCdkBucketRef(webAssetsBucket));
    const corpusOrigin = S3BucketOrigin.withOriginAccessControl(asCdkBucketRef(corpusDataBucket));
    const apiDomain = Fn.select(2, Fn.split('/', httpApi.apiEndpoint));
    const apiOrigin = new HttpOrigin(apiDomain, {
      customHeaders: {
        'X-Origin-Verify': config.originVerifyHeaderValue,
      },
    });

    const hostedZone =
      config.hostedZoneId !== undefined && config.hostedZoneName !== undefined
        ? HostedZone.fromHostedZoneAttributes(this, 'SiteHostedZone', {
            hostedZoneId: config.hostedZoneId,
            zoneName: config.hostedZoneName,
          })
        : undefined;

    const certificate =
      config.domainName !== undefined && hostedZone !== undefined
        ? new Certificate(this, 'SiteCertificate', {
            domainName: config.domainName,
            validation: CertificateValidation.fromDns(hostedZone),
          })
        : undefined;

    // Zero distribution-wide `errorResponses`: honest 403/404 preserved for /api, /index, /corpus.
    this.distribution = new Distribution(this, 'PortalDistribution', {
      comment: `Inkling Research Portal single distribution (${config.envName})`,
      httpVersion: HttpVersion.HTTP2_AND_3,
      minimumProtocolVersion: SecurityPolicyProtocol.TLS_V1_2_2021,
      defaultRootObject: 'index.html',
      ...(config.domainName !== undefined && certificate !== undefined
        ? {
            domainNames: [config.domainName],
            certificate,
          }
        : {}),
      defaultBehavior: {
        origin: webOrigin,
        viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
        allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
        cachePolicy: CachePolicy.CACHING_OPTIMIZED,
        responseHeadersPolicy: securityHeadersPolicy,
        functionAssociations: [
          {
            eventType: FunctionEventType.VIEWER_REQUEST,
            function: spaRewriteFunction,
          },
        ],
      },
      additionalBehaviors: buildAdditionalBehaviors(
        this,
        config.envName,
        apiOrigin,
        corpusOrigin,
        corpusKeyGroup,
        securityHeadersPolicy,
      ),
    });

    this.distributionArn = formatDistributionArn(this, this.distribution.distributionId);
    this.publicDomainName = config.domainName ?? this.distribution.distributionDomainName;
    denyCloudFrontIndexState(corpusDataBucket);

    if (
      config.domainName !== undefined &&
      config.hostedZoneName !== undefined &&
      hostedZone !== undefined
    ) {
      const recordName =
        config.domainName === config.hostedZoneName ? undefined : config.domainName;
      const target = RecordTarget.fromAlias(new CloudFrontTarget(this.distribution));
      new ARecord(this, 'SiteAliasRecordA', {
        zone: hostedZone,
        ...(recordName !== undefined ? { recordName } : {}),
        target,
      });
      new AaaaRecord(this, 'SiteAliasRecordAAAA', {
        zone: hostedZone,
        ...(recordName !== undefined ? { recordName } : {}),
        target,
      });
    }
  }
}

function formatDistributionArn(scope: Construct, distributionId: string): string {
  const stack = Stack.of(scope);
  return stack.formatArn({
    service: 'cloudfront',
    region: '',
    account: stack.account,
    resource: 'distribution',
    resourceName: distributionId,
  });
}

function denyCloudFrontIndexState(corpusDataBucket: Bucket): void {
  // Paired defense-in-depth assertion (Spec 02): CloudFront OAC can NEVER read `index-state/*`.
  corpusDataBucket.addToResourcePolicy(
    new PolicyStatement({
      sid: 'DenyCloudFrontAccessToIndexState',
      effect: Effect.DENY,
      principals: [new ServicePrincipal('cloudfront.amazonaws.com')],
      actions: ['s3:GetObject'],
      resources: [corpusDataBucket.arnForObjects('index-state/*')],
    }),
  );
}

function buildAdditionalBehaviors(
  scope: Construct,
  envName: string,
  apiOrigin: IOrigin,
  corpusOrigin: IOrigin,
  corpusKeyGroup: KeyGroup,
  securityHeadersPolicy: ResponseHeadersPolicy,
): Record<string, BehaviorOptions> {
  return {
    '/api/*': {
      origin: apiOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_ALL,
      cachePolicy: CachePolicy.CACHING_DISABLED,
      originRequestPolicy: OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/index/manifest.osnm': {
      origin: corpusOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: createManifestCachePolicy(scope, envName),
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/index/*.osns': {
      origin: corpusOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: createShardCachePolicy(scope, envName),
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/corpus/*': {
      origin: corpusOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: createCorpusCachePolicy(scope, envName),
      trustedKeyGroups: [corpusKeyGroup],
      responseHeadersPolicy: securityHeadersPolicy,
    },
  };
}

function asCdkBucketRef(bucket: Bucket): IBucket {
  return bucket as unknown as IBucket;
}

function createSecurityHeadersPolicy(scope: Construct, envName: string): ResponseHeadersPolicy {
  return new ResponseHeadersPolicy(scope, 'SecurityHeadersPolicy', {
    responseHeadersPolicyName: `inkling-portal-security-headers-${envName}`,
    securityHeadersBehavior: {
      strictTransportSecurity: {
        accessControlMaxAge: Duration.seconds(63_072_000),
        includeSubdomains: true,
        override: true,
      },
      contentTypeOptions: { override: true },
      referrerPolicy: {
        referrerPolicy: HeadersReferrerPolicy.STRICT_ORIGIN_WHEN_CROSS_ORIGIN,
        override: true,
      },
      frameOptions: {
        frameOption: HeadersFrameOption.DENY,
        override: true,
      },
      contentSecurityPolicy: {
        // SvelteKit 3 static fallback `index.html` embeds a strict `<meta>` CSP locking inline
        // scripts exclusively to its build-time SHA-256 bootstrap hash; browsers enforce the
        // intersection of HTTP header + `<meta>`, so keeping `'unsafe-inline'` here lets the
        // hashed SvelteKit bootstrap boot without redeploying CloudFront on every SPA build
        // while still blocking all arbitrary inline scripts via `<meta>` and enforcing
        // `frame-ancestors 'none'` and `object-src 'none'` at the HTTP layer.
        contentSecurityPolicy: [
          "default-src 'self'",
          "script-src 'self' 'wasm-unsafe-eval' 'unsafe-inline'",
          "worker-src 'self'",
          "connect-src 'self'",
          "img-src 'self' data:",
          "style-src 'self' 'unsafe-inline'",
          "font-src 'self'",
          "object-src 'none'",
          "base-uri 'self'",
          "frame-ancestors 'none'",
        ].join('; '),
        override: true,
      },
    },
  });
}

function createManifestCachePolicy(scope: Construct, envName: string): CachePolicy {
  return new CachePolicy(scope, 'ManifestCachePolicy', {
    cachePolicyName: `inkling-manifest-cache-${envName}`,
    minTtl: Duration.seconds(0),
    defaultTtl: Duration.seconds(10),
    maxTtl: Duration.seconds(60),
    enableAcceptEncodingGzip: true,
    enableAcceptEncodingBrotli: true,
  });
}

function createShardCachePolicy(scope: Construct, envName: string): CachePolicy {
  return new CachePolicy(scope, 'ShardCachePolicy', {
    cachePolicyName: `inkling-shard-immutable-${envName}`,
    minTtl: Duration.seconds(86_400),
    defaultTtl: Duration.seconds(31_536_000),
    maxTtl: Duration.seconds(31_536_000),
    // `.osns` shards are already deflate-compressed; edge re-compression wastes CPU.
    enableAcceptEncodingGzip: false,
    enableAcceptEncodingBrotli: false,
  });
}

function createCorpusCachePolicy(scope: Construct, envName: string): CachePolicy {
  return new CachePolicy(scope, 'CorpusCachePolicy', {
    cachePolicyName: `inkling-corpus-signed-${envName}`,
    minTtl: Duration.seconds(0),
    defaultTtl: Duration.seconds(86_400),
    maxTtl: Duration.seconds(31_536_000),
    queryStringBehavior: CacheQueryStringBehavior.allowList('v'),
    enableAcceptEncodingGzip: true,
    enableAcceptEncodingBrotli: true,
  });
}
