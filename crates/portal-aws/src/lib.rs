//! Driven AWS SDK adapters implementing `portal-core` ports.
//!
//! `portal-aws` is the sole crate permitted to depend on `aws-sdk-*` and `aws-config`.
//! All AWS SDK errors are translated into typed [`portal_core::CoreError`] variants.

pub mod clock;
pub mod cloudfront;
pub mod dynamo_projects;
pub mod s3_store;
pub mod secrets;
pub mod sqs_projects;

use portal_core::CoreError;
use thiserror::Error;

pub use clock::SystemClock;
pub use cloudfront::CloudFrontInvalidator;
pub use dynamo_projects::DynamoProjectStore;
pub use s3_store::{S3CorpusStore, S3IndexStorage};
pub use secrets::CachedSecretsProvider;
pub use sqs_projects::{AssessFifoGrouping, SqsProjectQueue};

use std::sync::Arc;

/// Loads default AWS SDK configuration from Lambda execution environment credentials and region.
pub async fn load_sdk_config() -> aws_config::SdkConfig {
    aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await
}

/// Constructed driven AWS adapters for `api-lambda`.
pub struct ApiAwsAdapters {
    /// S3 corpus store over `corpus/`.
    pub corpus: Arc<S3CorpusStore>,
    /// S3 index storage over `index/`.
    pub index_storage: Arc<S3IndexStorage>,
    /// Cached Secrets Manager provider for RSA private key and `X-Origin-Verify`.
    pub keys: Arc<CachedSecretsProvider<SystemClock>>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
    /// `DynamoDB` project directory and rate-limit store.
    pub projects: Arc<DynamoProjectStore>,
    /// SQS queue dispatching Stage-1 verification jobs.
    pub project_queue: Arc<SqsProjectQueue>,
}

/// Builds all AWS SDK adapters required by `api-lambda` without exposing `aws-sdk-*` to callers.
#[allow(clippy::too_many_arguments)]
pub async fn build_api_adapters(
    corpus_bucket_name: &str,
    cloudfront_key_pair_id: &str,
    signing_key_secret_arn: &str,
    origin_verify_secret_arn: &str,
    projects_table_name: &str,
    project_verify_queue_url: &str,
) -> Result<ApiAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let s3_client = aws_sdk_s3::Client::new(&sdk);
    let secrets_client = aws_sdk_secretsmanager::Client::new(&sdk);
    let dynamo_client = aws_sdk_dynamodb::Client::new(&sdk);
    let sqs_client = aws_sdk_sqs::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let corpus = Arc::new(S3CorpusStore::new(s3_client.clone(), corpus_bucket_name)?);
    let index_storage = Arc::new(S3IndexStorage::new(s3_client, corpus_bucket_name)?);
    let keys = Arc::new(CachedSecretsProvider::new(
        secrets_client,
        Arc::clone(&clock),
        cloudfront_key_pair_id,
        signing_key_secret_arn,
        origin_verify_secret_arn,
    )?);
    let projects = Arc::new(DynamoProjectStore::new(dynamo_client, projects_table_name)?);
    let project_queue = Arc::new(SqsProjectQueue::new(
        sqs_client,
        Some(project_verify_queue_url.to_owned()),
        None,
    )?);
    Ok(ApiAwsAdapters {
        corpus,
        index_storage,
        keys,
        clock,
        projects,
        project_queue,
    })
}

/// Constructed driven AWS adapters for `project-verifier-lambda` (Stage 1, no LLM).
pub struct VerifierAwsAdapters {
    /// `DynamoDB` project store for status transitions and atomic assessment leases.
    pub projects: Arc<DynamoProjectStore>,
    /// SQS FIFO queue dispatching verified jobs to Stage 2.
    pub project_queue: Arc<SqsProjectQueue>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
}

/// Builds all AWS SDK adapters required by `project-verifier-lambda`.
pub async fn build_verifier_adapters(
    projects_table_name: &str,
    project_assess_queue_url: &str,
    assess_grouping: AssessFifoGrouping,
) -> Result<VerifierAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let dynamo_client = aws_sdk_dynamodb::Client::new(&sdk);
    let sqs_client = aws_sdk_sqs::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let projects = Arc::new(DynamoProjectStore::new(dynamo_client, projects_table_name)?);
    let project_queue = Arc::new(
        SqsProjectQueue::new(sqs_client, None, Some(project_assess_queue_url.to_owned()))?
            .with_assess_grouping(assess_grouping),
    );
    Ok(VerifierAwsAdapters {
        projects,
        project_queue,
        clock,
    })
}

/// Constructed driven AWS adapters for `project-watcher-lambda` (Stage 3 daily sweep).
pub struct WatcherAwsAdapters {
    /// `DynamoDB` project store (`GSI2` ready-project sweep).
    pub projects: Arc<DynamoProjectStore>,
    /// SQS queue dispatching staggered `daily_refresh` messages to Stage 1.
    pub project_queue: Arc<SqsProjectQueue>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
}

/// Builds all AWS SDK adapters required by `project-watcher-lambda`.
pub async fn build_watcher_adapters(
    projects_table_name: &str,
    project_verify_queue_url: &str,
) -> Result<WatcherAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let dynamo_client = aws_sdk_dynamodb::Client::new(&sdk);
    let sqs_client = aws_sdk_sqs::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let projects = Arc::new(DynamoProjectStore::new(dynamo_client, projects_table_name)?);
    let project_queue = Arc::new(SqsProjectQueue::new(
        sqs_client,
        Some(project_verify_queue_url.to_owned()),
        None,
    )?);
    Ok(WatcherAwsAdapters {
        projects,
        project_queue,
        clock,
    })
}

/// Constructed driven AWS adapters for `indexer-lambda`.
pub struct IndexerAwsAdapters {
    /// S3 corpus store over `corpus/`.
    pub corpus: Arc<S3CorpusStore>,
    /// S3 index storage over `index/` and `index-state/`.
    pub index_storage: Arc<S3IndexStorage>,
    /// CloudFront invalidation adapter for `/index/manifest.osnm`.
    pub invalidator: Arc<CloudFrontInvalidator<SystemClock>>,
    /// Production UTC wall clock.
    pub clock: Arc<SystemClock>,
}

/// Builds all AWS SDK adapters required by `indexer-lambda` without exposing `aws-sdk-*` to callers.
pub async fn build_indexer_adapters(
    corpus_bucket_name: &str,
    cloudfront_distribution_id: &str,
) -> Result<IndexerAwsAdapters, CoreError> {
    let sdk = load_sdk_config().await;
    let s3_client = aws_sdk_s3::Client::new(&sdk);
    let cf_client = aws_sdk_cloudfront::Client::new(&sdk);
    let clock = Arc::new(SystemClock::new());
    let corpus = Arc::new(S3CorpusStore::new(s3_client.clone(), corpus_bucket_name)?);
    let index_storage = Arc::new(S3IndexStorage::new(s3_client, corpus_bucket_name)?);
    let invalidator = Arc::new(CloudFrontInvalidator::new(
        cf_client,
        cloudfront_distribution_id,
        Arc::clone(&clock),
    )?);
    Ok(IndexerAwsAdapters {
        corpus,
        index_storage,
        invalidator,
        clock,
    })
}

/// Adapter-layer error enum wrapping AWS SDK operational failures.
#[derive(Debug, Error)]
pub enum AwsError {
    /// Conditional S3 write precondition (`If-Match` / `If-None-Match`) returned HTTP 412.
    #[error("S3 precondition failed: {message}")]
    PreconditionFailed {
        /// Safe diagnostic summary.
        message: String,
    },
    /// Upstream AWS API throttled the request (HTTP 429 / 503 `SlowDown`).
    #[error("AWS request throttled: {message}")]
    Throttled {
        /// Safe diagnostic summary.
        message: String,
    },
    /// Upstream S3, Secrets Manager, or CloudFront operation failed.
    #[error("AWS upstream error: {message}")]
    Upstream {
        /// Safe diagnostic summary without secret material.
        message: String,
    },
}

impl From<AwsError> for CoreError {
    fn from(err: AwsError) -> Self {
        match err {
            AwsError::PreconditionFailed { message } => Self::Conflict { message },
            AwsError::Throttled { message } => Self::RateLimited { message },
            AwsError::Upstream { message } => Self::Upstream { message },
        }
    }
}
