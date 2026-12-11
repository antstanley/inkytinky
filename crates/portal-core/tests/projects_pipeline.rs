//! End-to-end hexagonal tests for project submission, curated taxonomy matrix building,
//! Stage-1 deduplication/lease protection, and Stage-3 daily watcher sweeps.

#![cfg(test)]

use std::sync::Arc;

use portal_core::CoreError;
use portal_core::fakes::{
    FakeRepoInspector, FixedClock, InMemoryProjectQueue, InMemoryProjectStore,
};
use portal_core::ports::{Clock, ProjectStore, RepoInspectResult};
use portal_core::project_service::{ProjectListQuery, ProjectRateLimits, ProjectService};
use portal_core::project_verifier::{ProjectVerifierService, VerifyOutcome};
use portal_core::project_watcher::ProjectWatcherService;
use portal_core::taxonomy::TaxonomyCatalog;
use portal_types::{
    AssessmentTrigger, GitCommitSha, MatrixDimensionKind, ProjectArchitecture, ProjectStatus,
    SubmitProjectRequest, Timestamp,
};

struct TestHarness {
    svc: ProjectService<InMemoryProjectStore, InMemoryProjectQueue, FixedClock>,
    store: Arc<InMemoryProjectStore>,
    queue: Arc<InMemoryProjectQueue>,
    clock: Arc<FixedClock>,
}

fn build_service() -> TestHarness {
    let store = Arc::new(InMemoryProjectStore::new());
    let queue = Arc::new(InMemoryProjectQueue::new());
    let clock = Arc::new(FixedClock::new(
        Timestamp::parse("2026-12-10T10:00:00Z").unwrap(),
    ));
    let taxonomy = Arc::new(TaxonomyCatalog::builtin().unwrap());
    let svc = ProjectService::new(
        Arc::clone(&store),
        Arc::clone(&queue),
        Arc::clone(&clock),
        taxonomy,
        ProjectRateLimits::default(),
    )
    .unwrap();
    TestHarness {
        svc,
        store,
        queue,
        clock,
    }
}

#[tokio::test]
async fn submit_deduplicates_and_enqueues_stage_one() {
    let TestHarness { svc, queue, .. } = build_service();
    let req = SubmitProjectRequest {
        repo_url: "https://github.com/antstanley/inky-lambda/".to_owned(),
    };
    let created = svc.submit_project(&req, "client-hash-1").await.unwrap();
    assert!(!created.already_existed);
    assert_eq!(
        created.project.slug.as_str(),
        "github-antstanley-inky-lambda"
    );
    assert_eq!(created.project.status, ProjectStatus::Queued);
    assert_eq!(queue.verify_messages().len(), 1);

    let dup = svc.submit_project(&req, "client-hash-2").await;
    match dup {
        Err(CoreError::ProjectAlreadyExists { slug }) => {
            assert_eq!(slug.as_str(), "github-antstanley-inky-lambda");
        }
        other => panic!("expected ProjectAlreadyExists, got {other:?}"),
    }
    assert_eq!(queue.verify_messages().len(), 1);
}

#[tokio::test]
async fn matrix_normalizes_taxonomy_and_filters_by_architecture() {
    let TestHarness {
        svc, store, clock, ..
    } = build_service();
    store.seed_from_builtin_manifest(&clock.now_utc()).unwrap();

    let all_matrix = svc.get_matrix(&[]).await.unwrap();
    assert_eq!(all_matrix.projects.len(), 5);
    assert!(
        all_matrix
            .dimensions
            .iter()
            .any(|d| d.kind == MatrixDimensionKind::Technique && d.corpus_path.is_some()),
        "curated techniques must link back to corpus notes"
    );

    let metal_only = svc.get_matrix(&[ProjectArchitecture::Metal]).await.unwrap();
    assert_eq!(metal_only.projects.len(), 3);
    assert!(
        metal_only
            .projects
            .iter()
            .all(|p| p.architectures.contains(&ProjectArchitecture::Metal))
    );
    // Architecture counts stay full-ecosystem so filter chips remain accurate.
    assert!(
        metal_only
            .architectures
            .iter()
            .any(|c| c.architecture == ProjectArchitecture::Cuda && c.count == 2)
    );

    let listed = svc
        .list_projects(&ProjectListQuery {
            architectures: vec![ProjectArchitecture::Cuda],
            ..ProjectListQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.projects.len(), 2);
}

#[tokio::test]
async fn stage_one_verifier_deduplicates_inflight_and_short_circuits_unchanged() {
    let TestHarness {
        svc,
        store,
        queue,
        clock,
    } = build_service();
    let inspector = Arc::new(FakeRepoInspector::new());
    let sha1 = GitCommitSha::parse("1".repeat(40)).unwrap();
    inspector.set_response(
        "https://github.com/antstanley/inky-lambda.git",
        RepoInspectResult::Reachable {
            default_branch: "main".to_owned(),
            head_commit: sha1.clone(),
            repo_bytes: Some(1_048_576),
        },
    );

    let submitted = svc
        .submit_project(
            &SubmitProjectRequest {
                repo_url: "https://github.com/antstanley/inky-lambda".to_owned(),
            },
            "client-1",
        )
        .await
        .unwrap();
    let verify_msg = queue.verify_messages().pop().unwrap().0;

    let verifier = ProjectVerifierService::new(
        Arc::clone(&store),
        Arc::clone(&queue),
        Arc::clone(&inspector),
        Arc::clone(&clock),
    );
    let outcome = verifier.verify_project(&verify_msg).await.unwrap();
    assert_eq!(
        outcome,
        VerifyOutcome::EnqueuedAssessment {
            slug: submitted.project.slug.clone(),
            commit_sha: sha1.clone(),
        }
    );
    assert_eq!(queue.assess_messages().len(), 1);

    // Duplicate/concurrent Stage-1 message with different run_id must be deduplicated without
    // spinning up a second Stage-2 microVM!
    let mut dup_msg = verify_msg.clone();
    dup_msg.run_id = "sub-duplicate-run".to_owned();
    let dup_outcome = verifier.verify_project(&dup_msg).await.unwrap();
    assert_eq!(
        dup_outcome,
        VerifyOutcome::SkippedDuplicateInFlight {
            slug: submitted.project.slug.clone(),
        }
    );
    assert_eq!(queue.assess_messages().len(), 1);

    // Mark Ready at sha1, then run a daily refresh check -> must short-circuit as Unchanged!
    let mut rec = store
        .get_project(&submitted.project.slug)
        .await
        .unwrap()
        .unwrap();
    rec.status = ProjectStatus::Ready;
    rec.last_assessed_commit = Some(sha1.clone());
    rec.assessment_lease_run_id = None;
    rec.assessment_lease_expires_at = None;
    store.insert_direct(rec);

    let watcher =
        ProjectWatcherService::new(Arc::clone(&store), Arc::clone(&queue), Arc::clone(&clock));
    let report = watcher.run_daily_sweep().await.unwrap();
    assert_eq!(report.messages_enqueued, 1);
    let daily_msg = queue.verify_messages().pop().unwrap().0;
    assert_eq!(daily_msg.trigger, AssessmentTrigger::DailyRefresh);

    let daily_outcome = verifier.verify_project(&daily_msg).await.unwrap();
    assert_eq!(
        daily_outcome,
        VerifyOutcome::Unchanged {
            slug: submitted.project.slug.clone(),
            commit_sha: sha1,
        }
    );
    // Still only 1 assess message total — LLM microVM was NOT invoked for unchanged commit!
    assert_eq!(queue.assess_messages().len(), 1);
}

#[tokio::test]
async fn submit_deduplicates_case_variant_repo_urls_and_counts_arches_once_per_project() {
    let TestHarness {
        svc, store, clock, ..
    } = build_service();
    let first = svc
        .submit_project(
            &SubmitProjectRequest {
                repo_url: "https://github.com/AntStanley/Inky-Case".to_owned(),
            },
            "client-1",
        )
        .await
        .unwrap();
    let dup = svc
        .submit_project(
            &SubmitProjectRequest {
                repo_url: "https://github.com/antstanley/inky-case".to_owned(),
            },
            "client-2",
        )
        .await;
    assert!(matches!(
        dup,
        Err(CoreError::ProjectAlreadyExists { ref slug }) if slug == &first.project.slug
    ));

    let mut rec = store
        .get_project(&first.project.slug)
        .await
        .unwrap()
        .unwrap();
    rec.status = ProjectStatus::Ready;
    rec.architectures = vec![ProjectArchitecture::Cuda, ProjectArchitecture::Cuda];
    rec.updated_at = clock.now_utc();
    store.insert_direct(rec);

    let matrix = svc.get_matrix(&[]).await.unwrap();
    let cuda_count = matrix
        .architectures
        .iter()
        .find(|a| a.architecture == ProjectArchitecture::Cuda)
        .map(|a| a.count);
    assert_eq!(cuda_count, Some(1));
}
