import { App } from 'aws-cdk-lib';

import { parsePortalStackConfig } from '../lib/config.js';
import { PortalStack } from '../lib/portal-stack.js';

// Non-secret synth placeholder public key used only when offline `cdk synth` runs without context.
const SYNTH_PLACEHOLDER_PUBLIC_KEY_PEM = [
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

const app = new App();

const envName = (app.node.tryGetContext('envName') as string | undefined) ?? 'dev';
const config = parsePortalStackConfig({
  envName,
  signingPublicKeyPem:
    (app.node.tryGetContext('signingPublicKeyPem') as string | undefined) ??
    SYNTH_PLACEHOLDER_PUBLIC_KEY_PEM,
  signingKeySecretArn:
    (app.node.tryGetContext('signingKeySecretArn') as string | undefined) ??
    'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-portal-signing-key-placeholder',
  originVerifySecretArn:
    (app.node.tryGetContext('originVerifySecretArn') as string | undefined) ??
    'arn:aws:secretsmanager:us-east-1:000000000000:secret:inkling-portal-origin-verify-placeholder',
  originVerifyHeaderValue:
    (app.node.tryGetContext('originVerifyHeaderValue') as string | undefined) ??
    '{{resolve:secretsmanager:inkling-portal-origin-verify-placeholder}}',
  apiLambdaCodeDir: app.node.tryGetContext('apiLambdaCodeDir') as string | undefined,
  indexerLambdaCodeDir: app.node.tryGetContext('indexerLambdaCodeDir') as string | undefined,
});

new PortalStack(app, `InklingPortalStack-${config.envName}`, {
  config,
  description: 'Two-tier Inkling Research Portal (CloudFront + S3 OAC + Rust Lambdas + SQS FIFO)',
});
