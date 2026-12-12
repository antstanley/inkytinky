import { CfnOutput, RemovalPolicy, Stack, type StackProps, Token } from 'aws-cdk-lib';
import {
  CfnEgressOnlyInternetGateway,
  GatewayVpcEndpointAwsService,
  type IVpc,
  IpAddresses,
  IpProtocol,
  Peer,
  Port,
  RouterType,
  SecurityGroup,
  Subnet,
  SubnetType,
  Vpc,
} from 'aws-cdk-lib/aws-ec2';
import {
  Effect,
  ManagedPolicy,
  PolicyStatement,
  Role,
  ServicePrincipal,
} from 'aws-cdk-lib/aws-iam';
import { LogGroup, RetentionDays } from 'aws-cdk-lib/aws-logs';
import { EC2_REQUIRE_PRIVATE_SUBNETS_FOR_EGRESSONLYINTERNETGATEWAY } from 'aws-cdk-lib/cx-api';
import type { Construct } from 'constructs';

import {
  INFERENCE_LOGS_IPV6_CIDR,
  INFERENCE_LOGS_IPV6_REGION,
  type PortalStackConfig,
} from './config.js';

/** Props for [`InferenceNetworkStack`]. */
export interface InferenceNetworkStackProps extends StackProps {
  readonly config: PortalStackConfig;
}

function createInferenceExecutionRole(scope: Construct, modelBucketName: string): Role {
  // Explicit execution role: vpc is attached to CapacityProvider (not DockerImageFunction), so
  // AWSLambdaVPCAccessExecutionRole must be attached explicitly alongside exact-bucket read-only S3.
  const executionRole = new Role(scope, 'InferenceExecutionRole', {
    assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
    managedPolicies: [
      ManagedPolicy.fromAwsManagedPolicyName('service-role/AWSLambdaBasicExecutionRole'),
      ManagedPolicy.fromAwsManagedPolicyName('service-role/AWSLambdaVPCAccessExecutionRole'),
    ],
  });
  const modelBucketArn = `arn:aws:s3:::${modelBucketName}`;
  executionRole.addToPolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:ListBucket'],
      resources: [modelBucketArn],
    }),
  );
  executionRole.addToPolicy(
    new PolicyStatement({
      effect: Effect.ALLOW,
      actions: ['s3:GetObject'],
      resources: [`${modelBucketArn}/*`],
    }),
  );
  return executionRole;
}

/**
 * Durable networking & IAM foundation for AWS Lambda Managed Instances (GPU) inference.
 *
 * Deployed independently of [`InferenceGpuStack`] and [`PortalStack`] so transient EC2 GPU
 * capacity shortages never tear down or roll back the VPC, S3 Gateway Endpoint, IPv6 logs
 * egress, or IAM roles.
 */
export class InferenceNetworkStack extends Stack {
  public readonly vpc: Vpc;
  public readonly securityGroup: SecurityGroup;
  public readonly operatorRole: Role;
  public readonly cpLogGroup: LogGroup;
  public readonly executionRole: Role;

  constructor(scope: Construct, id: string, props: InferenceNetworkStackProps) {
    super(scope, id, props);
    const { config } = props;

    // Require an explicit region: an environment-agnostic stack resolves `this.region` to a
    // CloudFormation token and could later be deployed outside the region INFERENCE_LOGS_IPV6_CIDR covers.
    if (Token.isUnresolved(this.region)) {
      throw new Error(
        `InferenceNetworkStack needs an explicit stack env in ${INFERENCE_LOGS_IPV6_REGION} (got environment-agnostic stack)`,
      );
    }
    if (this.region !== INFERENCE_LOGS_IPV6_REGION) {
      throw new Error(
        `InferenceNetworkStack supports only ${INFERENCE_LOGS_IPV6_REGION} (got ${this.region}): update INFERENCE_LOGS_IPV6_CIDR for other regions`,
      );
    }

    const removalPolicy = config.envName === 'prod' ? RemovalPolicy.RETAIN : RemovalPolicy.DESTROY;

    // Dedicated zero-inbound VPC with S3 VPC Gateway Endpoint ($0.00/GB) spanning all 4 us-east-1
    // AZs offering g6e GPUs (us-east-1a..d) so Lambda Managed Instances can route around single-AZ
    // InsufficientInstanceCapacity. Subnets are isolated over IPv4; their only other route is the
    // narrow outbound IPv6 one added below. The flag stops CDK creating a second, unused
    // egress-only gateway for a VPC without PRIVATE_WITH_EGRESS subnets.
    this.node.setContext(EC2_REQUIRE_PRIVATE_SUBNETS_FOR_EGRESSONLYINTERNETGATEWAY, true);
    this.vpc = new Vpc(this, 'InferenceVpc', {
      vpcName: `inkytinky-lmi-gpu-${config.envName}`,
      ipAddresses: IpAddresses.cidr('10.78.0.0/16'),
      ipProtocol: IpProtocol.DUAL_STACK,
      availabilityZones: ['us-east-1a', 'us-east-1b', 'us-east-1c', 'us-east-1d'],
      natGateways: 0,
      subnetConfiguration: [
        {
          name: 'isolated',
          subnetType: SubnetType.PRIVATE_ISOLATED,
          cidrMask: 24,
          ipv6AssignAddressOnCreation: true,
        },
      ],
    });
    this.vpc.addGatewayEndpoint('S3GatewayEndpoint', {
      service: GatewayVpcEndpointAwsService.S3,
    });

    this.securityGroup = new SecurityGroup(this, 'InferenceSecurityGroup', {
      // aws-cdk-lib Vpc declares `vpnGatewayId: string | undefined` vs IVpc's optional property
      // under `exactOptionalPropertyTypes: true`.
      vpc: this.vpc as unknown as IVpc,
      description: 'Zero-inbound security group for Lambda Managed Instances GPU inference',
      allowAllOutbound: true,
    });

    // Managed Instances ship function logs through this VPC. An egress-only internet gateway has no
    // hourly charge, unlike an interface endpoint. The route and security group rule admit only the
    // AWS block holding the Logs endpoint, so there is no general internet egress.
    const egressOnlyGateway = new CfnEgressOnlyInternetGateway(this, 'EgressOnlyInternetGateway', {
      vpcId: this.vpc.vpcId,
    });
    for (const subnet of this.vpc.isolatedSubnets) {
      (subnet as Subnet).addRoute('LogsIpv6Route', {
        routerType: RouterType.EGRESS_ONLY_INTERNET_GATEWAY,
        routerId: egressOnlyGateway.ref,
        destinationIpv6CidrBlock: INFERENCE_LOGS_IPV6_CIDR,
      });
    }
    this.securityGroup.addEgressRule(
      Peer.ipv6(INFERENCE_LOGS_IPV6_CIDR),
      Port.tcp(443),
      'HTTPS over IPv6 to CloudWatch Logs',
    );

    this.operatorRole = new Role(this, 'CapacityProviderOperatorRole', {
      roleName: `inky-lambda-cp-operator-${config.envName}`,
      assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
      managedPolicies: [
        ManagedPolicy.fromAwsManagedPolicyName('AWSLambdaManagedEC2ResourceOperator'),
      ],
    });

    this.cpLogGroup = new LogGroup(this, 'CapacityProviderLogGroup', {
      retention: RetentionDays.TWO_WEEKS,
      removalPolicy,
    });

    this.executionRole = createInferenceExecutionRole(this, config.inferenceModelBucketName);

    new CfnOutput(this, 'InferenceVpcId', {
      value: this.vpc.vpcId,
      description: 'Dedicated IPv4-isolated dual-stack VPC for Lambda Managed Instances GPU',
    });
    new CfnOutput(this, 'InferenceSecurityGroupId', {
      value: this.securityGroup.securityGroupId,
      description: 'Zero-inbound security group for GPU CapacityProvider',
    });
    new CfnOutput(this, 'InferenceOperatorRoleArn', {
      value: this.operatorRole.roleArn,
      description: 'IAM operator role for AWS Lambda Managed Instances CapacityProvider',
    });
    new CfnOutput(this, 'InferenceExecutionRoleArn', {
      value: this.executionRole.roleArn,
      description: 'Read-only S3 + VPC execution role for GPU inference Lambda',
    });
  }
}
