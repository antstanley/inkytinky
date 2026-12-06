//! AWS Lambda S3/SQS index rebuilder composition root for the Inkling Research Portal.

use std::sync::Arc;

use indexer_lambda::config::IndexerConfig;
use indexer_lambda::handler::IndexerHandler;
use lambda_runtime::{Error, LambdaEvent, service_fn};
use portal_aws::build_indexer_adapters;
use portal_core::indexer::RebuildOrchestrator;
use serde_json::Value;
use tracing::info;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    init_tracing();

    let cfg = IndexerConfig::from_env().map_err(|err| Error::from(err.to_string()))?;
    let adapters = build_indexer_adapters(&cfg.corpus_bucket_name, &cfg.cloudfront_distribution_id)
        .await
        .map_err(|err| Error::from(err.to_string()))?;

    let orchestrator = RebuildOrchestrator::new(
        adapters.corpus,
        adapters.index_storage,
        adapters.invalidator,
        adapters.clock,
        cfg.settings.clone(),
    )
    .map_err(|err| Error::from(err.to_string()))?;
    let handler = Arc::new(IndexerHandler::new(orchestrator));

    info!(
        version = env!("CARGO_PKG_VERSION"),
        bucket = %cfg.corpus_bucket_name,
        "starting inkling portal indexer-lambda"
    );

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let handler = Arc::clone(&handler);
        async move {
            let (payload, ctx) = event.into_parts();
            handler
                .handle_payload(payload, &ctx.request_id)
                .await
                .map_err(|err| Error::from(err.to_string()))
        }
    }))
    .await
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,portal_core=info,indexer_lambda=info")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .json()
        .with_current_span(false)
        .init();
}
