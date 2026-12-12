//! Stage-1 non-LLM project URL verification, repo hygiene gating, `HEAD` commit diffing,
//! and atomic `DynamoDB` lease deduplication before engaging the Stage-2 `nanus` microVM.

use std::sync::Arc;

use portal_types::limits::{PROJECT_ASSESS_LEASE_SECONDS, PROJECT_REPO_BYTES_MAX};
use portal_types::{
    AssessmentRunSummary, AssessmentTrigger, ErrorCode, GitCommitSha, ProjectAssessMessage,
    ProjectSlug, ProjectStatus, ProjectVerifyMessage,
};

use crate::CoreError;
use crate::ports::{
    Clock, LeaseOutcome, ProjectQueue, ProjectStore, RepoInspectResult, RepoInspector,
};
use crate::repo_url::parse_repo_url;

/// Deterministic outcome emitted by Stage-1 non-LLM verification for one SQS message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// Verified public repo with new/changed commit; lease acquired and Stage-2 job enqueued.
    EnqueuedAssessment {
        /// Project slug.
        slug: ProjectSlug,
        /// Verified remote `HEAD` SHA dispatched to Stage 2.
        commit_sha: GitCommitSha,
    },
    /// Upstream `HEAD` matches `last_assessed_commit`; updated `last_checked_at` without LLM run.
    Unchanged {
        /// Project slug.
        slug: ProjectSlug,
        /// Unchanged `HEAD` SHA.
        commit_sha: GitCommitSha,
    },
    /// Duplicate or concurrent request skipped because an unexpired assessment lease is active.
    SkippedDuplicateInFlight {
        /// Project slug.
        slug: ProjectSlug,
    },
    /// Failed reachability, SSRF, empty-repo, or size hygiene checks; Stage 2 not invoked.
    Rejected {
        /// Project slug.
        slug: ProjectSlug,
        /// Safe diagnostic rejection reason.
        reason: String,
    },
    /// Project record no longer exists in `DynamoDB`.
    NotFound {
        /// Project slug.
        slug: ProjectSlug,
    },
}

/// Pure hexagonal Stage-1 verification and deduplication orchestrator (zero LLM dependencies).
pub struct ProjectVerifierService<P, Q, R, T> {
    store: Arc<P>,
    queue: Arc<Q>,
    inspector: Arc<R>,
    clock: Arc<T>,
}

impl<P, Q, R, T> ProjectVerifierService<P, Q, R, T>
where
    P: ProjectStore,
    Q: ProjectQueue,
    R: RepoInspector,
    T: Clock,
{
    /// Constructs a [`ProjectVerifierService`].
    #[must_use]
    pub fn new(store: Arc<P>, queue: Arc<Q>, inspector: Arc<R>, clock: Arc<T>) -> Self {
        Self {
            store,
            queue,
            inspector,
            clock,
        }
    }

    /// Processes one [`ProjectVerifyMessage`] through URL re-validation, in-flight deduplication,
    /// Git Smart HTTP inspection, commit diffing, lease acquisition, and Stage-2 dispatch.
    pub async fn verify_project(
        &self,
        msg: &ProjectVerifyMessage,
    ) -> Result<VerifyOutcome, CoreError> {
        assert_ne!(msg.run_id.trim(), "");
        let now = self.clock.now_utc();
        let Some(project) = self.store.get_project(&msg.slug).await? else {
            return Ok(VerifyOutcome::NotFound {
                slug: msg.slug.clone(),
            });
        };

        // Fast-path Stage-1 deduplication: skip remote probe if another active run holds an
        // unexpired assessment lease for this project.
        if has_active_other_lease(&project, &msg.run_id, &now) {
            return Ok(VerifyOutcome::SkippedDuplicateInFlight {
                slug: msg.slug.clone(),
            });
        }

        // Defense-in-depth URL re-validation before any outbound network call.
        if let Err(err) = parse_repo_url(msg.canonical_repo_url.as_str()) {
            let reason = format!("URL failed hygiene policy: {err}");
            return self.reject_project(msg, &reason, &now).await;
        }

        if project.status == ProjectStatus::Queued {
            self.store
                .update_project_status(&msg.slug, ProjectStatus::Verifying, None, &now, false)
                .await?;
        }

        let inspected = self
            .inspector
            .inspect_remote(&msg.clone_url, msg.forge)
            .await?;

        match inspected {
            RepoInspectResult::Rejected { reason } => self.reject_project(msg, &reason, &now).await,
            RepoInspectResult::Reachable {
                default_branch,
                head_commit,
                repo_bytes,
            } => {
                let info = ReachableInfo {
                    default_branch,
                    head_commit,
                    repo_bytes,
                };
                self.handle_reachable(msg, &project, info, &now).await
            }
        }
    }

    async fn handle_reachable(
        &self,
        msg: &ProjectVerifyMessage,
        project: &portal_types::ProjectRecord,
        info: ReachableInfo,
        now: &portal_types::Timestamp,
    ) -> Result<VerifyOutcome, CoreError> {
        let ReachableInfo {
            default_branch,
            head_commit,
            repo_bytes,
        } = info;
        if let Some(size) = repo_bytes
            && size > PROJECT_REPO_BYTES_MAX
        {
            let reason = format!(
                "repository size ({size} bytes) exceeds maximum limit ({PROJECT_REPO_BYTES_MAX} bytes)"
            );
            return self.reject_project(msg, &reason, now).await;
        }

        if msg.trigger != AssessmentTrigger::Manual
            && project.status == ProjectStatus::Ready
            && project.last_assessed_commit.as_ref() == Some(&head_commit)
        {
            self.store
                .update_project_status(&msg.slug, ProjectStatus::Ready, None, now, false)
                .await?;
            return Ok(VerifyOutcome::Unchanged {
                slug: msg.slug.clone(),
                commit_sha: head_commit,
            });
        }

        let lease_expires_at = now.checked_add_seconds(PROJECT_ASSESS_LEASE_SECONDS)?;
        let lease = self
            .store
            .try_acquire_assessment_lease(
                &msg.slug,
                &msg.run_id,
                &lease_expires_at,
                &head_commit,
                &default_branch,
                now,
            )
            .await?;

        if lease == LeaseOutcome::AlreadyLeased {
            return Ok(VerifyOutcome::SkippedDuplicateInFlight {
                slug: msg.slug.clone(),
            });
        }

        let assess_msg = ProjectAssessMessage {
            run_id: msg.run_id.clone(),
            slug: msg.slug.clone(),
            canonical_repo_url: msg.canonical_repo_url.clone(),
            clone_url: msg.clone_url.clone(),
            forge: msg.forge,
            default_branch,
            commit_sha: head_commit.clone(),
            trigger: msg.trigger,
            enqueued_at: now.clone(),
        };
        self.queue.enqueue_assess(&assess_msg).await?;
        let run = AssessmentRunSummary {
            run_id: msg.run_id.clone(),
            slug: msg.slug.clone(),
            trigger: msg.trigger,
            status: ProjectStatus::Assessing,
            commit_sha: Some(head_commit.clone()),
            duration_ms: None,
            error_code: None,
            message: Some("verified public repository; dispatched to Stage-2 microVM".to_owned()),
            started_at: now.clone(),
            completed_at: None,
            inference_telemetry: None,
        };
        self.store.record_assessment_run(&run).await?;
        assert_eq!(assess_msg.commit_sha, head_commit);
        Ok(VerifyOutcome::EnqueuedAssessment {
            slug: msg.slug.clone(),
            commit_sha: head_commit,
        })
    }

    async fn reject_project(
        &self,
        msg: &ProjectVerifyMessage,
        reason: &str,
        now: &portal_types::Timestamp,
    ) -> Result<VerifyOutcome, CoreError> {
        assert_ne!(reason.trim(), "");
        self.store
            .update_project_status(&msg.slug, ProjectStatus::Rejected, Some(reason), now, true)
            .await?;
        let run = AssessmentRunSummary {
            run_id: msg.run_id.clone(),
            slug: msg.slug.clone(),
            trigger: msg.trigger,
            status: ProjectStatus::Rejected,
            commit_sha: None,
            duration_ms: None,
            error_code: Some(ErrorCode::InvalidRequest),
            message: Some(reason.to_owned()),
            started_at: now.clone(),
            completed_at: Some(now.clone()),
            inference_telemetry: None,
        };
        self.store.record_assessment_run(&run).await?;
        Ok(VerifyOutcome::Rejected {
            slug: msg.slug.clone(),
            reason: reason.to_owned(),
        })
    }
}

struct ReachableInfo {
    default_branch: String,
    head_commit: GitCommitSha,
    repo_bytes: Option<u64>,
}

fn has_active_other_lease(
    project: &portal_types::ProjectRecord,
    run_id: &str,
    now: &portal_types::Timestamp,
) -> bool {
    let Some(expires_at) = project.assessment_lease_expires_at.as_ref() else {
        return false;
    };
    if expires_at <= now {
        return false;
    }
    project.assessment_lease_run_id.as_deref() != Some(run_id)
}
