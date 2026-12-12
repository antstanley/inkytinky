//! AWS Lambda composition root for Stage-2 `project-assessor-lambda` container microVM.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use aws_config::BehaviorVersion;
use aws_config::retry::RetryConfig;
use aws_config::timeout::TimeoutConfig;
use aws_lambda_events::sqs::SqsEvent;
use aws_sdk_dynamodb::Client as DynamoClient;
use aws_sdk_lambda::Client as LambdaClient;
use aws_sdk_s3::Client as S3Client;
use aws_sdk_secretsmanager::Client as SecretsClient;
use aws_sdk_sqs::Client as SqsClient;
use lambda_runtime::{Error, LambdaEvent, service_fn};
use project_assessor_lambda::handler::{
    AssessorDeps, handle_sqs_batch, lambda_deadline_to_instant, parse_max_receive_count,
};
use project_assessor_lambda::lambda_proxy::{
    AwsLambdaInvoker, INFERENCE_PROXY_READ_TIMEOUT_SECONDS, LambdaInvoker,
};
use tracing::info;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Error> {
    init_tracing();

    let table_name = std::env::var("PROJECTS_TABLE_NAME")
        .map_err(|_| Error::from("PROJECTS_TABLE_NAME env var is required"))?;
    let corpus_bucket = std::env::var("CORPUS_BUCKET_NAME")
        .map_err(|_| Error::from("CORPUS_BUCKET_NAME env var is required"))?;
    let llm_secret_arn = std::env::var("NANUS_LLM_SECRET_ARN").unwrap_or_default();
    let release_queue_url = std::env::var("PROJECT_ASSESS_RELEASE_QUEUE_URL")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let max_receive_count =
        parse_max_receive_count(std::env::var("SQS_MAX_RECEIVE_COUNT").ok().as_deref());
    let task_root = std::env::var("LAMBDA_TASK_ROOT").unwrap_or_else(|_| "/var/task".to_owned());
    let config_dir = PathBuf::from(task_root).join("config");

    let shared_cfg = aws_config::defaults(BehaviorVersion::latest()).load().await;
    let dynamo = DynamoClient::new(&shared_cfg);
    let s3 = S3Client::new(&shared_cfg);
    let secrets = if llm_secret_arn.trim().is_empty() {
        None
    } else {
        Some(SecretsClient::new(&shared_cfg))
    };
    let sqs = if release_queue_url.is_empty() {
        None
    } else {
        Some(SqsClient::new(&shared_cfg))
    };

    let has_gpu_arn =
        std::env::var("NANUS_INFERENCE_LAMBDA_ARN").is_ok_and(|v| !v.trim().is_empty());
    let lambda_invoker: Option<Arc<dyn LambdaInvoker>> = if has_gpu_arn {
        // Disable hidden SDK retries: LambdaOpenAiProxy owns cold-wake 429 retry backoff.
        let lambda_cfg = aws_config::defaults(BehaviorVersion::latest())
            .retry_config(RetryConfig::disabled())
            .timeout_config(
                TimeoutConfig::builder()
                    .read_timeout(Duration::from_secs(INFERENCE_PROXY_READ_TIMEOUT_SECONDS))
                    .build(),
            )
            .load()
            .await;
        Some(Arc::new(AwsLambdaInvoker::new(LambdaClient::new(
            &lambda_cfg,
        ))))
    } else {
        None
    };

    let deps = Arc::new(AssessorDeps {
        dynamo,
        s3,
        secrets,
        sqs,
        lambda_invoker,
        table_name,
        corpus_bucket,
        llm_secret_arn,
        release_queue_url,
        max_receive_count,
        config_dir,
    });

    info!(
        version = env!("CARGO_PKG_VERSION"),
        gpu_proxy = has_gpu_arn,
        "starting Stage-2 Rust project-assessor-lambda"
    );

    lambda_runtime::run(service_fn(move |event: LambdaEvent<SqsEvent>| {
        let deps = Arc::clone(&deps);
        async move {
            let deadline = lambda_deadline_to_instant(event.context.deadline);
            Ok::<_, Error>(handle_sqs_batch(&deps, event.payload, deadline).await)
        }
    }))
    .await
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,project_assessor_lambda=info")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .json()
        .with_current_span(false)
        .init();
}
