import { Duration, Fn, Stack } from 'aws-cdk-lib';
import type { HttpApi } from 'aws-cdk-lib/aws-apigatewayv2';
import { Certificate, CertificateValidation } from 'aws-cdk-lib/aws-certificatemanager';
import {
  AllowedMethods,
  type BehaviorOptions,
  CachePolicy,
  CacheQueryStringBehavior,
  CfnOriginAccessControl,
  Distribution,
  Function as CloudFrontFunction,
  FunctionCode,
  FunctionEventType,
  FunctionRuntime,
  HeadersFrameOption,
  HeadersReferrerPolicy,
  HttpVersion,
  KeyGroup,
  OriginProtocolPolicy,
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

/** Props for [`CdnConstruct`]. */
export interface CdnConstructProps {
  readonly config: PortalStackConfig;
  readonly webAssetsBucket: Bucket;
  readonly corpusDataBucket: Bucket;
  readonly httpApi: HttpApi;
  readonly webFunctionEndpointDomainName: string;
}

/**
 * Provisions the single Amazon CloudFront distribution unifying:
 * - `/*` -> AWS Lambda Web Function (SvelteKit 3 SSR + client hydration) via SigV4 Lambda OAC
 * - `/_app/immutable/*`, `/fonts/*`, `/og/*`, `/service-worker.js` -> S3 `WebAssetsBucket` (OAC)
 * - `/api/*` -> API Gateway HTTP API v2 (`X-Origin-Verify` -> Rust `api-lambda`)
 * - `/index/manifest.osnm`, `/index/*.osns`, `/corpus/*` (Trusted Key Group) -> S3 `CorpusDataBucket`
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
    const { config, webAssetsBucket, corpusDataBucket, httpApi, webFunctionEndpointDomainName } =
      props;

    const publicKey = new PublicKey(this, 'CorpusSigningPublicKey', {
      encodedKey: config.signingPublicKeyPem,
      comment: `Inkling portal /corpus/* RSA-2048 signing public key (${config.envName})`,
    });
    this.keyPairId = publicKey.publicKeyId;

    const corpusKeyGroup = new KeyGroup(this, 'CorpusTrustedKeyGroup', {
      items: [publicKey],
      comment: `Restricts /corpus/* viewer access to api-lambda signed URLs (${config.envName})`,
    });

    const webFunctionOac = new CfnOriginAccessControl(this, 'WebFunctionOac', {
      originAccessControlConfig: {
        name: `inkling-web-ssr-oac-${config.envName}`,
        description: `SigV4 OAC for Inkling SSR Lambda Web Function (${config.envName})`,
        originAccessControlOriginType: 'lambda',
        signingBehavior: 'always-amz-auth',
        signingProtocol: 'sigv4',
      },
    });

    const ssrSecurityHeadersPolicy = createSsrSecurityHeadersPolicy(this, config.envName);
    const staticSecurityHeadersPolicy = createStaticSecurityHeadersPolicy(this, config.envName);
    const ssrCachePolicy = createSsrCachePolicy(this, config.envName);
    const ssrOgImageCachePolicy = createSsrOgImageCachePolicy(this, config.envName);

    const webSsrOrigin = new HttpOrigin(webFunctionEndpointDomainName, {
      protocolPolicy: OriginProtocolPolicy.HTTPS_ONLY,
      originAccessControlId: webFunctionOac.attrId,
    });
    const webAssetsOrigin = S3BucketOrigin.withOriginAccessControl(asCdkBucketRef(webAssetsBucket));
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

    // When a custom domain is configured (`staging`/`prod`), the Lambda Web Function pins
    // `ORIGIN=https://<domainName>` directly so zero CloudFront Functions are needed.
    // For bare `*.cloudfront.net` dev stacks without a custom domain, CloudFront SigV4 OAC
    // rewrites `Host` to `*.lambda-web.<region>.on.aws`, so forward the viewer `Host` in
    // `x-forwarded-host` for SvelteKit's `HOST_HEADER` origin resolution.
    const forwardHostFunction =
      config.domainName === undefined
        ? new CloudFrontFunction(this, 'ForwardViewerHostFunction', {
            functionName: `inkling-forward-host-${config.envName}`,
            runtime: FunctionRuntime.JS_2_0,
            code: FunctionCode.fromInline(
              "function handler(e){var r=e.request;if(r.headers.host&&r.headers.host.value){r.headers['x-forwarded-host']={value:r.headers.host.value};}else{delete r.headers['x-forwarded-host'];}return r;}",
            ),
            comment:
              'Forwards public CloudFront Host in x-forwarded-host when no custom domain ORIGIN is configured',
          })
        : undefined;

    // Zero distribution-wide `errorResponses` and zero `defaultRootObject`:
    // SSR routes (including `/`) hit the Lambda Web Function directly and preserve honest 403/404s.
    this.distribution = new Distribution(this, 'PortalDistribution', {
      comment: `Inkling Research Portal single distribution (${config.envName})`,
      httpVersion: HttpVersion.HTTP2_AND_3,
      minimumProtocolVersion: SecurityPolicyProtocol.TLS_V1_2_2021,
      ...(config.domainName !== undefined && certificate !== undefined
        ? {
            domainNames: [config.domainName],
            certificate,
          }
        : {}),
      defaultBehavior: {
        origin: webSsrOrigin,
        viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
        allowedMethods: AllowedMethods.ALLOW_GET_HEAD_OPTIONS,
        cachePolicy: ssrCachePolicy,
        originRequestPolicy: OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
        responseHeadersPolicy: ssrSecurityHeadersPolicy,
        ...(forwardHostFunction !== undefined
          ? {
              functionAssociations: [
                {
                  function: forwardHostFunction,
                  eventType: FunctionEventType.VIEWER_REQUEST,
                },
              ],
            }
          : {}),
      },
      additionalBehaviors: buildAdditionalBehaviors(
        this,
        config.envName,
        webSsrOrigin,
        webAssetsOrigin,
        apiOrigin,
        corpusOrigin,
        corpusKeyGroup,
        ssrOgImageCachePolicy,
        staticSecurityHeadersPolicy,
        forwardHostFunction,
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
  webSsrOrigin: IOrigin,
  webAssetsOrigin: IOrigin,
  apiOrigin: IOrigin,
  corpusOrigin: IOrigin,
  corpusKeyGroup: KeyGroup,
  ssrOgImageCachePolicy: CachePolicy,
  securityHeadersPolicy: ResponseHeadersPolicy,
  forwardHostFunction: CloudFrontFunction | undefined,
): Record<string, BehaviorOptions> {
  const ssrViewerRequestFunctions =
    forwardHostFunction !== undefined
      ? {
          functionAssociations: [
            {
              function: forwardHostFunction,
              eventType: FunctionEventType.VIEWER_REQUEST,
            },
          ],
        }
      : {};
  return {
    '/_app/immutable/*': {
      origin: webAssetsOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: CachePolicy.CACHING_OPTIMIZED,
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/fonts/*': {
      origin: webAssetsOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: CachePolicy.CACHING_OPTIMIZED,
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/og/projects/*': {
      origin: webSsrOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: ssrOgImageCachePolicy,
      originRequestPolicy: OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
      responseHeadersPolicy: securityHeadersPolicy,
      ...ssrViewerRequestFunctions,
    },
    '/og/doc/*': {
      origin: webSsrOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: ssrOgImageCachePolicy,
      originRequestPolicy: OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
      responseHeadersPolicy: securityHeadersPolicy,
      ...ssrViewerRequestFunctions,
    },
    '/og/*': {
      origin: webAssetsOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: CachePolicy.CACHING_OPTIMIZED,
      responseHeadersPolicy: securityHeadersPolicy,
    },
    '/service-worker.js': {
      origin: webAssetsOrigin,
      viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
      allowedMethods: AllowedMethods.ALLOW_GET_HEAD,
      cachePolicy: CachePolicy.CACHING_DISABLED,
      responseHeadersPolicy: securityHeadersPolicy,
    },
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

const STRICT_FALLBACK_CSP = [
  "default-src 'self'",
  "script-src 'self' 'wasm-unsafe-eval'",
  "worker-src 'self'",
  "connect-src 'self'",
  "img-src 'self' data:",
  "style-src 'self' 'unsafe-inline'",
  "font-src 'self'",
  "object-src 'none'",
  "base-uri 'self'",
  "frame-ancestors 'none'",
].join('; ');

/**
 * Security headers policy for SSR responses: preserves SvelteKit's per-response hash-locked
 * `Content-Security-Policy` header (`override: false`) while enforcing HSTS, nosniff, and DENY.
 */
function createSsrSecurityHeadersPolicy(scope: Construct, envName: string): ResponseHeadersPolicy {
  return new ResponseHeadersPolicy(scope, 'SsrSecurityHeadersPolicy', {
    responseHeadersPolicyName: `inkling-portal-ssr-headers-${envName}`,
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
        contentSecurityPolicy: STRICT_FALLBACK_CSP,
        override: false,
      },
    },
  });
}

function createStaticSecurityHeadersPolicy(
  scope: Construct,
  envName: string,
): ResponseHeadersPolicy {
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
        contentSecurityPolicy: STRICT_FALLBACK_CSP,
        override: true,
      },
    },
  });
}

function createSsrCachePolicy(scope: Construct, envName: string): CachePolicy {
  return new CachePolicy(scope, 'SsrCachePolicy', {
    cachePolicyName: `inkling-ssr-cache-${envName}`,
    comment: 'Origin-driven short edge caching for SvelteKit SSR HTML and __data.json payloads',
    minTtl: Duration.seconds(0),
    defaultTtl: Duration.seconds(0),
    maxTtl: Duration.seconds(300),
    queryStringBehavior: CacheQueryStringBehavior.all(),
    enableAcceptEncodingGzip: true,
    enableAcceptEncodingBrotli: true,
  });
}

function createSsrOgImageCachePolicy(scope: Construct, envName: string): CachePolicy {
  return new CachePolicy(scope, 'SsrOgImageCachePolicy', {
    cachePolicyName: `inkling-ssr-og-image-${envName}`,
    comment:
      'Origin-driven edge caching for dynamically rendered 1200x630 project & note OG PNGs keyed solely on ?v=',
    minTtl: Duration.seconds(0),
    defaultTtl: Duration.seconds(0),
    maxTtl: Duration.seconds(86_400),
    queryStringBehavior: CacheQueryStringBehavior.allowList('v'),
    // PNGs are already deflate-compressed; edge re-compression wastes CPU.
    enableAcceptEncodingGzip: false,
    enableAcceptEncodingBrotli: false,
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
