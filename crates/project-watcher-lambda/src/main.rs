//! Stage-3 daily upstream change watcher Lambda composition root.

use std::collections::BTreeMap;
use std::sync::Arc;

use lambda_runtime::{Error, LambdaEvent, service_fn};
use portal_aws::build_watcher_adapters;
use portal_core::CoreError;
use portal_core::project_watcher::ProjectWatcherService;
use serde_json::Value;
use tracing::info;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    init_tracing();

    let env: BTreeMap<String, String> = std::env::vars().collect();
    let table_name =
        require_env(&env, "PROJECTS_TABLE_NAME").map_err(|err| Error::from(err.to_string()))?;
    let verify_queue_url = require_env(&env, "PROJECT_VERIFY_QUEUE_URL")
        .map_err(|err| Error::from(err.to_string()))?;
    let adapters = build_watcher_adapters(&table_name, &verify_queue_url)
        .await
        .map_err(|err| Error::from(err.to_string()))?;
    let service = Arc::new(ProjectWatcherService::new(
        adapters.projects,
        adapters.project_queue,
        adapters.clock,
    ));

    info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting Stage-3 daily project-watcher-lambda"
    );

    lambda_runtime::run(service_fn(move |_event: LambdaEvent<Value>| {
        let svc = Arc::clone(&service);
        async move {
            let report = svc
                .run_daily_sweep()
                .await
                .map_err(|err| Error::from(err.to_string()))?;
            info!(
                scanned = report.projects_scanned,
                enqueued = report.messages_enqueued,
                skipped = report.skipped_active_lease,
                "completed daily project refresh sweep"
            );
            Ok::<_, Error>(report)
        }
    }))
    .await
}

fn require_env(env: &BTreeMap<String, String>, key: &str) -> Result<String, CoreError> {
    env.get(key)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| CoreError::InvalidRequest {
            message: format!("missing required environment variable '{key}'"),
        })
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,portal_core=info,project_watcher_lambda=info")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .json()
        .with_current_span(false)
        .init();
}
