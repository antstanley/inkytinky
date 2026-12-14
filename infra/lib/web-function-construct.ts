import { RemovalPolicy } from 'aws-cdk-lib';
import type { HttpApi } from 'aws-cdk-lib/aws-apigatewayv2';
import {
  Effect,
  ManagedPolicy,
  PolicyStatement,
  Role,
  ServicePrincipal,
} from 'aws-cdk-lib/aws-iam';
import {
  CfnResourcePolicy,
  CfnWebFunction,
  CfnWebFunctionEndpoint,
  CfnWebFunctionRevision,
} from 'aws-cdk-lib/aws-lambda';
import { LogGroup, RetentionDays } from 'aws-cdk-lib/aws-logs';
import { Construct } from 'constructs';

import {
  WEB_SSR_LAMBDA_MAX_CONCURRENCY,
  WEB_SSR_LAMBDA_TIMEOUT_SECONDS,
  type PortalStackConfig,
} from './config.js';

const PLACEHOLDER_S3_BUCKET = 'inkling-web-ssr-artifacts-placeholder';
const PLACEHOLDER_S3_KEY = 'web-ssr/placeholder/web-ssr-placeholder.zip';

/** Props for [`WebFunctionConstruct`]. */
export interface WebFunctionConstructProps {
  readonly config: PortalStackConfig;
  readonly httpApi: HttpApi;
}

/**
 * Provisions the AWS Lambda Web Function (`nodejs24.x`, arm64) serving SvelteKit 3 SSR HTML
 * behind CloudFront Origin Access Control (`AuthType: IamAuth`).
 *
 * Immutable `WebFunctionRevision` snapshots reference a content-hashed `.zip` in the dedicated
 * SSE-S3 (`AES256`) versioned artifacts bucket (which grants `lambda.amazonaws.com`
 * `s3:GetObject` + `s3:GetObjectVersion` without KMS key policy conflicts) so CloudFormation
 * performs zero-downtime Create-Before-Delete rollouts via `RevisionWeights`.
 */
export class WebFunctionConstruct extends Construct {
  /** Top-level Lambda Web Function container (`AWS::Lambda::WebFunction`). */
  public readonly webFunction: CfnWebFunction;
  /** Immutable code + configuration revision (`AWS::Lambda::WebFunctionRevision`). */
  public readonly revision: CfnWebFunctionRevision;
  /** Regional IAM-authenticated HTTPS endpoint (`AWS::Lambda::WebFunctionEndpoint`). */
  public readonly endpoint: CfnWebFunctionEndpoint;
  /** Least-privilege IAM execution role (CloudWatch Logs + `X-Origin-Verify` secret read only). */
  public readonly executionRole: Role;
  /** Endpoint hostname (`*.lambda-web.<region>.on.aws`) bound as CloudFront's default `/*` origin. */
  public readonly endpointDomainName: string;

  constructor(scope: Construct, id: string, props: WebFunctionConstructProps) {
    super(scope, id);
    const { config, httpApi } = props;

    const removalPolicy = config.envName === 'prod' ? RemovalPolicy.RETAIN : RemovalPolicy.DESTROY;
    const functionName = `inkling-portal-web-ssr-${config.envName}`;

    this.executionRole = new Role(this, 'WebSsrExecutionRole', {
      assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
      managedPolicies: [
        ManagedPolicy.fromAwsManagedPolicyName('service-role/AWSLambdaBasicExecutionRole'),
      ],
    });
    this.executionRole.addToPolicy(
      new PolicyStatement({
        effect: Effect.ALLOW,
        actions: ['secretsmanager:GetSecretValue'],
        resources: [config.originVerifySecretArn],
      }),
    );

    const logGroup = new LogGroup(this, 'WebSsrLogGroup', {
      logGroupName: `/aws/lambda/${functionName}`,
      retention: RetentionDays.ONE_MONTH,
      removalPolicy,
    });

    const s3Bucket = config.webFunctionS3Bucket ?? PLACEHOLDER_S3_BUCKET;
    const s3Key = config.webFunctionS3Key ?? PLACEHOLDER_S3_KEY;

    this.webFunction = new CfnWebFunction(this, 'WebSsrFunction', {
      functionName,
    });

    const environmentVariables: Record<string, string> = {
      API_ORIGIN: httpApi.apiEndpoint,
      ORIGIN_VERIFY_SECRET_ARN: config.originVerifySecretArn,
      AWS_LAMBDA_NODEJS_ENTRYPOINT: 'index.js',
      // CloudFront enforces ViewerProtocolPolicy.REDIRECT_TO_HTTPS, so omitting PROTOCOL_HEADER
      // makes adapter-node unconditionally resolve `https` (preventing viewer protocol spoofing
      // and SSR cache poisoning). Custom-domain stacks pin ORIGIN directly; bare dev stacks read
      // the viewer Host stamped into x-forwarded-host by ForwardViewerHostFunction.
      ...(config.domainName !== undefined
        ? { ORIGIN: `https://${config.domainName}` }
        : { HOST_HEADER: 'x-forwarded-host' }),
    };

    this.revision = new CfnWebFunctionRevision(this, 'WebSsrRevision', {
      functionName: this.webFunction.functionName,
      description: `SvelteKit 3 SSR bundle (${s3Key.split('/').pop() ?? s3Key})`,
      buildConfig: {
        codeConfig: {
          s3Object: {
            bucket: s3Bucket,
            key: s3Key,
          },
        },
        runtimeConfig: {
          runtime: 'nodejs24.x',
        },
      },
      serviceConfig: {
        executionRoleArn: this.executionRole.roleArn,
        timeoutSeconds: WEB_SSR_LAMBDA_TIMEOUT_SECONDS,
        maxConcurrencyPerEnvironment: WEB_SSR_LAMBDA_MAX_CONCURRENCY,
        environmentVariables,
        telemetryConfig: {
          loggingConfig: {
            logGroup: logGroup.logGroupName,
            applicationLogLevel: 'INFO',
            systemLogLevel: 'WARN',
          },
        },
      },
    });
    this.revision.node.addDependency(this.webFunction);
    this.revision.node.addDependency(logGroup);
    this.revision.node.addDependency(this.executionRole);

    this.endpoint = new CfnWebFunctionEndpoint(this, 'WebSsrEndpoint', {
      functionName: this.webFunction.functionName,
      endpointName: `portal-${config.envName}`,
      endpointType: 'HomeRegion',
      authType: 'IamAuth',
      description: `CloudFront OAC-protected SvelteKit SSR endpoint (${config.envName})`,
      revisionWeights: [
        {
          revisionId: this.revision.attrRevisionId,
          weight: 100,
        },
      ],
    });
    this.endpoint.node.addDependency(this.revision);

    this.endpointDomainName = this.endpoint.attrDomainName;
  }

  /**
   * Grants the owning CloudFront distribution (`AWS:SourceArn`) SigV4 OAC invoke access to the
   * IAM-authenticated Lambda Web Function Endpoint.
   */
  public bindDistribution(distributionArn: string): void {
    if (distributionArn.trim().length === 0) {
      throw new Error('distributionArn must be non-empty');
    }
    const policy = new CfnResourcePolicy(this, 'WebSsrEndpointCloudFrontPolicy', {
      resourceArn: this.webFunction.attrFunctionArn,
      policyDocument: {
        Version: '2012-10-17',
        Statement: [
          {
            Sid: 'AllowCloudFrontOacInvoke',
            Effect: 'Allow',
            Principal: {
              Service: 'cloudfront.amazonaws.com',
            },
            Action: 'lambda:InvokeWebFunctionEndpoint',
            Resource: this.endpoint.attrEndpointArn,
            Condition: {
              StringEquals: {
                'AWS:SourceArn': distributionArn,
              },
            },
          },
        ],
      },
    });
    policy.node.addDependency(this.webFunction);
    policy.node.addDependency(this.endpoint);
  }
}
