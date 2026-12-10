//! Stage-3 scheduled daily upstream change watcher orchestrator.
//!
//! Sweeps active tracked projects from `DynamoDB` `GSI2` and enqueues staggered `daily_refresh`
//! verification messages to Stage-1 `inkling-project-verify` (never invoking Stage 2 directly).

use std::sync::Arc;

use portal_types::limits::{PROJECT_WATCHER_DELAY_SECONDS_MAX, PROJECT_WATCHER_SWEEP_MAX};
use portal_types::{AssessmentTrigger, ProjectStatus, ProjectVerifyMessage, Timestamp};
use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::ports::{Clock, ProjectQueue, ProjectStore};
use crate::project_service::build_run_id;

/// Structured audit summary emitted by `project-watcher-lambda` after each daily sweep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatcherReport {
    /// Total tracked projects loaded from `DynamoDB` `GSI2`.
    pub projects_scanned: u32,
    /// Total `daily_refresh` verification jobs enqueued to Stage 1.
    pub messages_enqueued: u32,
    /// Projects skipped because an unexpired assessment lease is already active.
    pub skipped_active_lease: u32,
    /// UTC timestamp when the sweep finished.
    pub completed_at: Timestamp,
}

/// Pure hexagonal daily refresh orchestrator.
pub struct ProjectWatcherService<P, Q, T> {
    store: Arc<P>,
    queue: Arc<Q>,
    clock: Arc<T>,
}

impl<P, Q, T> ProjectWatcherService<P, Q, T>
where
    P: ProjectStore,
    Q: ProjectQueue,
    T: Clock,
{
    /// Constructs a [`ProjectWatcherService`].
    #[must_use]
    pub fn new(store: Arc<P>, queue: Arc<Q>, clock: Arc<T>) -> Self {
        Self {
            store,
            queue,
            clock,
        }
    }

    /// Queries up to `PROJECT_WATCHER_SWEEP_MAX` ready projects and enqueues staggered
    /// `daily_refresh` checks onto Stage-1 `inkling-project-verify`.
    pub async fn run_daily_sweep(&self) -> Result<WatcherReport, CoreError> {
        let now = self.clock.now_utc();
        let projects = self
            .store
            .list_projects_by_status(ProjectStatus::Ready, PROJECT_WATCHER_SWEEP_MAX)
            .await?;
        let total = projects.len();
        assert!(total <= PROJECT_WATCHER_SWEEP_MAX);

        let mut enqueued: u32 = 0;
        let mut skipped: u32 = 0;

        for (idx, project) in projects.iter().enumerate() {
            if project
                .assessment_lease_expires_at
                .as_ref()
                .is_some_and(|exp| exp > &now)
            {
                skipped = skipped.saturating_add(1);
                continue;
            }
            let delay_seconds = compute_stagger_delay(idx, total);
            let run_id = build_run_id(&project.slug, &now, "daily");
            let msg = ProjectVerifyMessage {
                run_id,
                slug: project.slug.clone(),
                canonical_repo_url: project.canonical_repo_url.clone(),
                clone_url: project.clone_url.clone(),
                forge: project.forge,
                trigger: AssessmentTrigger::DailyRefresh,
                enqueued_at: now.clone(),
            };
            self.queue.enqueue_verify(&msg, delay_seconds).await?;
            enqueued = enqueued.saturating_add(1);
        }

        let projects_scanned = u32::try_from(total).unwrap_or(u32::MAX);
        assert_eq!(enqueued.saturating_add(skipped), projects_scanned);
        Ok(WatcherReport {
            projects_scanned,
            messages_enqueued: enqueued,
            skipped_active_lease: skipped,
            completed_at: self.clock.now_utc(),
        })
    }
}

fn compute_stagger_delay(idx: usize, total: usize) -> u32 {
    if total <= 1 {
        return 0;
    }
    let idx_u64 = u64::try_from(idx).unwrap_or(0);
    let total_u64 = u64::try_from(total).unwrap_or(1);
    let max_u64 = u64::from(PROJECT_WATCHER_DELAY_SECONDS_MAX);
    let scaled = idx_u64.saturating_mul(max_u64).div_euclid(total_u64);
    let clamped = u32::try_from(scaled).unwrap_or(PROJECT_WATCHER_DELAY_SECONDS_MAX);
    assert!(clamped <= PROJECT_WATCHER_DELAY_SECONDS_MAX);
    clamped
}
