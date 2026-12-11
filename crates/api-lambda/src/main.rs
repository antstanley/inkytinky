//! AWS Lambda HTTP API composition root for the Inkling Research Portal.
//!
//! Wires `portal-aws` driven adapters into `portal-core` services and runs `lambda_http`.

use std::sync::Arc;

use api_lambda::config::ApiConfig;
use api_lambda::router::ApiRouter;
use lambda_http::{Error, Request, RequestExt, service_fn};
use portal_aws::build_api_adapters;
use portal_core::presign_service::PresignService;
use portal_core::project_service::ProjectService;
use portal_core::status_service::StatusService;
use portal_core::taxonomy::TaxonomyCatalog;
use tracing::info;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    init_tracing();

    let cfg = ApiConfig::from_env().map_err(|err| Error::from(err.to_string()))?;
    let adapters = build_api_adapters(
        &cfg.corpus_bucket_name,
        &cfg.cloudfront_key_pair_id,
        &cfg.signing_key_secret_arn,
        &cfg.origin_verify_secret_arn,
        &cfg.projects_table_name,
        &cfg.project_verify_queue_url,
    )
    .await
    .map_err(|err| Error::from(err.to_string()))?;

    let presign = PresignService::new(
        adapters.corpus,
        Arc::clone(&adapters.keys),
        Arc::clone(&adapters.clock),
        cfg.cloudfront_domain.clone(),
        cfg.signed_url_ttl_seconds,
    )
    .map_err(|err| Error::from(err.to_string()))?;
    let status = StatusService::new(adapters.index_storage, Arc::clone(&adapters.clock));
    let taxonomy =
        Arc::new(TaxonomyCatalog::builtin().map_err(|err| Error::from(err.to_string()))?);
    let projects = ProjectService::new(
        adapters.projects,
        adapters.project_queue,
        Arc::clone(&adapters.clock),
        taxonomy,
        cfg.project_rate_limits,
    )
    .map_err(|err| Error::from(err.to_string()))?;
    let router = Arc::new(ApiRouter::new(
        presign,
        status,
        projects,
        adapters.keys,
        adapters.clock,
        env!("CARGO_PKG_VERSION"),
    ));

    info!(
        version = env!("CARGO_PKG_VERSION"),
        ttl_seconds = cfg.signed_url_ttl_seconds,
        "starting inkling portal api-lambda"
    );

    lambda_http::run(service_fn(move |req: Request| {
        let router = Arc::clone(&router);
        async move {
            let request_id = req.lambda_context().request_id;
            Ok::<_, Error>(router.handle(&req, &request_id).await)
        }
    }))
    .await
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,portal_core=info,api_lambda=info")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .json()
        .with_current_span(false)
        .init();
}
