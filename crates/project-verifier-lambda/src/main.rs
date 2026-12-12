//! AWS Lambda composition root for Stage-1 non-LLM `project-verifier-lambda`.

use std::sync::Arc;

use aws_lambda_events::sqs::SqsEvent;
use lambda_runtime::{Error, LambdaEvent, service_fn};
use portal_aws::{AssessFifoGrouping, build_verifier_adapters};
use portal_core::project_verifier::ProjectVerifierService;
use project_verifier_lambda::config::VerifierConfig;
use project_verifier_lambda::git_http::GitSmartHttpInspector;
use project_verifier_lambda::handler::handle_sqs_batch;
use tracing::info;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    init_tracing();

    let cfg = VerifierConfig::from_env().map_err(|err| Error::from(err.to_string()))?;
    let assess_grouping = if cfg.project_assess_single_group {
        AssessFifoGrouping::SingleGroup
    } else {
        AssessFifoGrouping::PerProject
    };
    let adapters = build_verifier_adapters(
        &cfg.projects_table_name,
        &cfg.project_assess_queue_url,
        assess_grouping,
    )
    .await
    .map_err(|err| Error::from(err.to_string()))?;
    let inspector =
        Arc::new(GitSmartHttpInspector::new().map_err(|err| Error::from(err.to_string()))?);
    let service = Arc::new(ProjectVerifierService::new(
        adapters.projects,
        adapters.project_queue,
        inspector,
        adapters.clock,
    ));

    info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting Stage-1 non-LLM project-verifier-lambda"
    );

    lambda_runtime::run(service_fn(move |event: LambdaEvent<SqsEvent>| {
        let svc = Arc::clone(&service);
        async move { Ok::<_, Error>(handle_sqs_batch(&svc, event.payload).await) }
    }))
    .await
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,portal_core=info,project_verifier_lambda=info")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .json()
        .with_current_span(false)
        .init();
}
