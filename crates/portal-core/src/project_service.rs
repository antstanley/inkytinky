//! Pure hexagonal service for the Projects directory, Home ecosystem comparison matrix,
//! per-project detail lookup, and rate-limited public repository submission.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use portal_types::limits::{
    PROJECT_RECENT_RUNS_MAX, PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT, PROJECT_SUBMIT_CLIENT_DAILY_MAX,
    PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT, PROJECT_SUBMIT_GLOBAL_HOURLY_MAX, PROJECTS_LIST_MAX,
};
use portal_types::{
    ArchitectureCount, AssessmentTrigger, MatrixCell, MatrixDimension, MatrixDimensionKind,
    ProjectArchitecture, ProjectDetailResponse, ProjectForge, ProjectListResponse,
    ProjectMatrixResponse, ProjectRecord, ProjectSlug, ProjectStatus, ProjectSummary,
    ProjectVerifyMessage, SubmitProjectRequest, SubmitProjectResponse, TaxonomyKind,
};

use crate::CoreError;
use crate::ports::{Clock, CreateProjectOutcome, ProjectQueue, ProjectStore};
use crate::repo_url::parse_repo_url;
use crate::taxonomy::TaxonomyCatalog;

const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;

/// Filter parameters for `GET /api/v1/projects`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectListQuery {
    /// Optional architecture filters (matches if project supports any listed architecture).
    pub architectures: Vec<ProjectArchitecture>,
    /// Optional source forge filter.
    pub forge: Option<ProjectForge>,
    /// Optional lifecycle status filter.
    pub status: Option<ProjectStatus>,
    /// Optional case-insensitive substring query across name, summary, slug, and tags.
    pub q: Option<String>,
}

/// Configurable submission rate limits validated within declared bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectRateLimits {
    /// Maximum submissions allowed globally per UTC hour.
    pub global_hourly_max: u32,
    /// Maximum submissions allowed per hashed client identifier per UTC day.
    pub client_daily_max: u32,
}

impl Default for ProjectRateLimits {
    fn default() -> Self {
        Self {
            global_hourly_max: PROJECT_SUBMIT_GLOBAL_HOURLY_DEFAULT,
            client_daily_max: PROJECT_SUBMIT_CLIENT_DAILY_DEFAULT,
        }
    }
}

/// Pure domain service orchestrating project reads, Home matrix aggregation, and submissions.
pub struct ProjectService<P, Q, T> {
    store: Arc<P>,
    queue: Arc<Q>,
    clock: Arc<T>,
    taxonomy: Arc<TaxonomyCatalog>,
    rate_limits: ProjectRateLimits,
}

impl<P, Q, T> ProjectService<P, Q, T>
where
    P: ProjectStore,
    Q: ProjectQueue,
    T: Clock,
{
    /// Constructs a [`ProjectService`] enforcing declared rate-limit bounds.
    pub fn new(
        store: Arc<P>,
        queue: Arc<Q>,
        clock: Arc<T>,
        taxonomy: Arc<TaxonomyCatalog>,
        rate_limits: ProjectRateLimits,
    ) -> Result<Self, CoreError> {
        if rate_limits.global_hourly_max == 0
            || rate_limits.global_hourly_max > PROJECT_SUBMIT_GLOBAL_HOURLY_MAX
        {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "global_hourly_max must be within 1..={PROJECT_SUBMIT_GLOBAL_HOURLY_MAX}"
                ),
            });
        }
        if rate_limits.client_daily_max == 0
            || rate_limits.client_daily_max > PROJECT_SUBMIT_CLIENT_DAILY_MAX
        {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "client_daily_max must be within 1..={PROJECT_SUBMIT_CLIENT_DAILY_MAX}"
                ),
            });
        }
        assert!(rate_limits.global_hourly_max <= PROJECT_SUBMIT_GLOBAL_HOURLY_MAX);
        assert!(rate_limits.client_daily_max <= PROJECT_SUBMIT_CLIENT_DAILY_MAX);
        Ok(Self {
            store,
            queue,
            clock,
            taxonomy,
            rate_limits,
        })
    }

    /// Lists tracked projects with optional architecture, forge, status, and text filters.
    pub async fn list_projects(
        &self,
        query: &ProjectListQuery,
    ) -> Result<ProjectListResponse, CoreError> {
        let all_records = self.store.list_projects(PROJECTS_LIST_MAX).await?;
        let architectures = compute_architecture_counts(&all_records);
        let q_lower = query
            .q
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let mut filtered: Vec<ProjectSummary> = Vec::new();
        for record in &all_records {
            if matches_query(record, query, q_lower.as_deref()) {
                filtered.push(ProjectSummary::from(record));
            }
        }
        let total_count = u32::try_from(filtered.len()).unwrap_or(u32::MAX);
        assert!(filtered.len() <= PROJECTS_LIST_MAX);
        assert_eq!(usize::try_from(total_count).unwrap_or(0), filtered.len());

        Ok(ProjectListResponse {
            projects: filtered,
            total_count,
            architectures,
            generated_at: self.clock.now_utc(),
        })
    }

    /// Builds the Home-page 2D Inkling Ecosystem Matrix across all `ready` projects.
    pub async fn get_matrix(
        &self,
        selected_architectures: &[ProjectArchitecture],
    ) -> Result<ProjectMatrixResponse, CoreError> {
        let all_ready = self
            .store
            .list_projects_by_status(ProjectStatus::Ready, PROJECTS_LIST_MAX)
            .await?;
        let architectures = compute_architecture_counts(&all_ready);
        let selected_set: BTreeSet<ProjectArchitecture> =
            selected_architectures.iter().copied().collect();

        let mut visible: Vec<ProjectRecord> = all_ready
            .into_iter()
            .filter(|rec| {
                selected_set.is_empty()
                    || rec.architectures.iter().any(|a| selected_set.contains(a))
            })
            .collect();
        visible.sort_by_key(|a| a.display_name.to_lowercase());

        let (dimensions, cells) = build_matrix_dimensions_and_cells(&visible, &self.taxonomy);
        let projects: Vec<ProjectSummary> = visible.iter().map(ProjectSummary::from).collect();
        assert!(projects.len() <= PROJECTS_LIST_MAX);
        assert!(cells.len() >= dimensions.len() || dimensions.is_empty());

        Ok(ProjectMatrixResponse {
            projects,
            architectures,
            dimensions,
            cells,
            selected_architectures: selected_set.into_iter().collect(),
            generated_at: self.clock.now_utc(),
        })
    }

    /// Fetches a single project's full `DynamoDB` record and recent assessment run audit trail.
    pub async fn get_project(
        &self,
        slug: &ProjectSlug,
    ) -> Result<ProjectDetailResponse, CoreError> {
        assert_ne!(slug.as_str(), "");
        let Some(project) = self.store.get_project(slug).await? else {
            return Err(CoreError::NotFound {
                path: format!("projects/{}", slug.as_str()),
            });
        };
        let recent_runs = self
            .store
            .list_recent_runs(slug, PROJECT_RECENT_RUNS_MAX)
            .await?;
        assert!(recent_runs.len() <= PROJECT_RECENT_RUNS_MAX);
        Ok(ProjectDetailResponse {
            project,
            recent_runs,
        })
    }

    /// Validates, rate-limits, deduplicates, registers, and enqueues Stage-1 verification
    /// for a newly submitted repository URL.
    pub async fn submit_project(
        &self,
        req: &SubmitProjectRequest,
        client_key_hash: &str,
    ) -> Result<SubmitProjectResponse, CoreError> {
        let parsed = parse_repo_url(&req.repo_url)?;
        let now = self.clock.now_utc();
        self.enforce_rate_limits(client_key_hash, now.unix_secs())
            .await?;

        let record = ProjectRecord {
            slug: parsed.slug.clone(),
            display_name: parsed.initial_display_name,
            summary: None,
            forge: parsed.forge,
            canonical_repo_url: parsed.canonical_repo_url.clone(),
            clone_url: parsed.clone_url.clone(),
            default_branch: None,
            last_assessed_commit: None,
            latest_seen_commit: None,
            corpus_path: None,
            source_hash: None,
            status: ProjectStatus::Queued,
            status_reason: None,
            assessment_lease_run_id: None,
            assessment_lease_expires_at: None,
            architectures: Vec::new(),
            techniques: Vec::new(),
            features: Vec::new(),
            methods: Vec::new(),
            research_refs: Vec::new(),
            primary_language: None,
            license: None,
            submitted_at: now.clone(),
            last_checked_at: None,
            last_assessed_at: None,
            updated_at: now.clone(),
            assessment_count: 0,
        };

        match self.store.create_project_if_absent(&record).await? {
            CreateProjectOutcome::AlreadyExists(existing_slug) => {
                Err(CoreError::ProjectAlreadyExists {
                    slug: existing_slug,
                })
            }
            CreateProjectOutcome::Created(created) => {
                let created = *created;
                let run_id = build_run_id(&created.slug, &now, "sub");
                let msg = ProjectVerifyMessage {
                    run_id,
                    slug: created.slug.clone(),
                    canonical_repo_url: created.canonical_repo_url.clone(),
                    clone_url: created.clone_url.clone(),
                    forge: created.forge,
                    trigger: AssessmentTrigger::Submission,
                    enqueued_at: now,
                };
                self.queue.enqueue_verify(&msg, 0).await?;
                assert_eq!(created.status, ProjectStatus::Queued);
                assert_eq!(created.slug, parsed.slug);
                Ok(SubmitProjectResponse {
                    project: created,
                    already_existed: false,
                })
            }
        }
    }

    async fn enforce_rate_limits(
        &self,
        client_key_hash: &str,
        now_unix_secs: i64,
    ) -> Result<(), CoreError> {
        let hour_bucket = now_unix_secs.div_euclid(SECONDS_PER_HOUR);
        let day_bucket = now_unix_secs.div_euclid(SECONDS_PER_DAY);
        let hour_ttl = u64::try_from(
            hour_bucket
                .saturating_add(2)
                .saturating_mul(SECONDS_PER_HOUR),
        )
        .unwrap_or(0);
        let day_ttl = u64::try_from(day_bucket.saturating_add(2).saturating_mul(SECONDS_PER_DAY))
            .unwrap_or(0);

        let global_key = format!("GLOBAL#H{hour_bucket}");
        let global_count = self
            .store
            .increment_rate_limit(&global_key, hour_ttl)
            .await?;
        if global_count > self.rate_limits.global_hourly_max {
            return Err(CoreError::RateLimited {
                message: "global hourly project submission limit exceeded".to_owned(),
            });
        }

        let client_tag = if client_key_hash.trim().is_empty() {
            "anonymous"
        } else {
            client_key_hash.trim()
        };
        let client_key = format!("CLIENT#{client_tag}#D{day_bucket}");
        let client_count = self
            .store
            .increment_rate_limit(&client_key, day_ttl)
            .await?;
        if client_count > self.rate_limits.client_daily_max {
            return Err(CoreError::RateLimited {
                message: "daily submission limit exceeded for this client".to_owned(),
            });
        }
        assert!(global_count <= self.rate_limits.global_hourly_max);
        assert!(client_count <= self.rate_limits.client_daily_max);
        Ok(())
    }
}

/// Builds a deterministic correlation run ID from slug, timestamp, and trigger prefix.
#[must_use]
pub fn build_run_id(slug: &ProjectSlug, now: &portal_types::Timestamp, prefix: &str) -> String {
    let raw = format!("{prefix}:{}:{}", slug.as_str(), now.as_str());
    let digest = blake3::hash(raw.as_bytes()).to_hex();
    let run_id = format!("{prefix}-{}-{}", now.unix_secs(), &digest.as_str()[..12]);
    assert!(run_id.starts_with(prefix));
    assert!(run_id.len() <= 64);
    run_id
}

fn matches_query(record: &ProjectRecord, query: &ProjectListQuery, q_lower: Option<&str>) -> bool {
    if let Some(forge) = query.forge
        && record.forge != forge
    {
        return false;
    }
    if let Some(status) = query.status
        && record.status != status
    {
        return false;
    }
    if !query.architectures.is_empty()
        && !record
            .architectures
            .iter()
            .any(|arch| query.architectures.contains(arch))
    {
        return false;
    }
    if let Some(needle) = q_lower {
        let in_name = record.display_name.to_ascii_lowercase().contains(needle);
        let in_slug = record.slug.as_str().contains(needle);
        let in_summary = record
            .summary
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains(needle));
        let in_tags = record
            .techniques
            .iter()
            .chain(record.features.iter())
            .chain(record.methods.iter())
            .any(|t| t.to_ascii_lowercase().contains(needle));
        if !(in_name || in_slug || in_summary || in_tags) {
            return false;
        }
    }
    true
}

fn compute_architecture_counts(records: &[ProjectRecord]) -> Vec<ArchitectureCount> {
    let mut counts: BTreeMap<ProjectArchitecture, u32> = BTreeMap::new();
    for rec in records {
        let mut seen_for_project: BTreeSet<ProjectArchitecture> = BTreeSet::new();
        for &arch in &rec.architectures {
            if seen_for_project.insert(arch) {
                let entry = counts.entry(arch).or_insert(0);
                *entry = entry.saturating_add(1);
            }
        }
    }
    let mut out: Vec<ArchitectureCount> = ProjectArchitecture::ALL
        .iter()
        .filter_map(|&arch| {
            counts
                .get(&arch)
                .copied()
                .filter(|&c| c > 0)
                .map(|count| ArchitectureCount {
                    architecture: arch,
                    count,
                })
        })
        .collect();
    out.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.architecture.cmp(&b.architecture))
    });
    assert!(out.len() <= ProjectArchitecture::ALL.len());
    out
}

fn build_matrix_dimensions_and_cells(
    projects: &[ProjectRecord],
    taxonomy: &TaxonomyCatalog,
) -> (Vec<MatrixDimension>, Vec<MatrixCell>) {
    let mut dim_map: BTreeMap<String, MatrixDimension> = BTreeMap::new();
    let mut cell_keys: BTreeSet<(ProjectSlug, String)> = BTreeSet::new();

    for project in projects {
        add_taxonomy_dims(
            project,
            TaxonomyKind::Technique,
            &project.techniques,
            taxonomy,
            &mut dim_map,
            &mut cell_keys,
        );
        add_taxonomy_dims(
            project,
            TaxonomyKind::Feature,
            &project.features,
            taxonomy,
            &mut dim_map,
            &mut cell_keys,
        );
        add_taxonomy_dims(
            project,
            TaxonomyKind::Method,
            &project.methods,
            taxonomy,
            &mut dim_map,
            &mut cell_keys,
        );
        for research_path in &project.research_refs {
            let dim_id = format!("research:{}", research_path.as_str());
            if cell_keys.insert((project.slug.clone(), dim_id.clone())) {
                let entry = dim_map
                    .entry(dim_id.clone())
                    .or_insert_with(|| MatrixDimension {
                        id: dim_id,
                        kind: MatrixDimensionKind::Research,
                        label: format_corpus_path_label(research_path.as_str()),
                        corpus_path: Some(research_path.clone()),
                        project_count: 0,
                    });
                entry.project_count = entry.project_count.saturating_add(1);
            }
        }
    }

    let mut dimensions: Vec<MatrixDimension> = dim_map.into_values().collect();
    dimensions.sort_by(|a, b| {
        b.project_count
            .cmp(&a.project_count)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    let cells: Vec<MatrixCell> = cell_keys
        .into_iter()
        .map(|(project_slug, dimension_id)| MatrixCell {
            project_slug,
            dimension_id,
        })
        .collect();
    assert!(dimensions.iter().all(|d| d.project_count >= 1));
    (dimensions, cells)
}

fn add_taxonomy_dims(
    project: &ProjectRecord,
    kind: TaxonomyKind,
    raw_items: &[String],
    taxonomy: &TaxonomyCatalog,
    dim_map: &mut BTreeMap<String, MatrixDimension>,
    cell_keys: &mut BTreeSet<(ProjectSlug, String)>,
) {
    let matrix_kind = kind.into_matrix_kind();
    for raw in raw_items {
        let Some(norm) = taxonomy.normalize_term(kind, raw) else {
            continue;
        };
        let dim_id = format!("{}:{norm}", matrix_kind.as_str());
        if cell_keys.insert((project.slug.clone(), dim_id.clone())) {
            let (label, corpus_path) = taxonomy.resolve_dimension(kind, &norm);
            let entry = dim_map
                .entry(dim_id.clone())
                .or_insert_with(|| MatrixDimension {
                    id: dim_id,
                    kind: matrix_kind,
                    label,
                    corpus_path,
                    project_count: 0,
                });
            entry.project_count = entry.project_count.saturating_add(1);
        }
    }
}

fn format_corpus_path_label(path: &str) -> String {
    let trimmed = path.strip_suffix(".md").unwrap_or(path);
    let stem = trimmed.rsplit('/').next().unwrap_or(trimmed);
    stem.replace(['-', '_'], " ")
}
