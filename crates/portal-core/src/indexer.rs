//! S3 change-driven incremental and scoped full `okf-search` sharded index rebuilder.
//!
//! Realizes `.specs/portal/specs/04-index-rebuilder.md` strictly over pure hexagonal ports.

use std::collections::BTreeMap;
use std::sync::Arc;

use futures::stream::{self, StreamExt};
use okf_search::{
    BundleKey as OkfBundleKey, BundleRegistration, DocumentInput, MemoryIndex, MutationOp,
    RelativePath as OkfRelativePath, ShardManifest, ShardRole, ShardedFile, ShardedSnapshotBundle,
    ShardedSnapshotOptions, SnapshotCompression, Timestamp as OkfTimestamp,
};
use portal_types::limits::{
    CORPUS_DOCUMENT_BYTES_MAX, FULL_REBUILD_BATCH_THRESHOLD_MAX, FULL_REBUILD_BATCH_THRESHOLD_MIN,
    S3_FETCH_CONCURRENCY_MAX, S3_FETCH_CONCURRENCY_MIN, S3_UPLOAD_CONCURRENCY_MAX,
    S3_UPLOAD_CONCURRENCY_MIN, SHARD_TARGET_RAW_BYTES,
};
use portal_types::{
    CorpusChangeEvent, CorpusChangeKind, CorpusPath, ManualRebuildRequest, RebuildMode,
    RebuildReport, S3ObjectKey, Timestamp,
};
use tracing::{error, info, warn};

use crate::CoreError;
use crate::event_decode::{
    DecodedS3Record, RawSqsRecord, coalesce_events, decode_eventbridge_record,
};
use crate::manifest_diff::{diff_shards, project_public_manifest, shard_s3_key};
use crate::ports::{CacheInvalidator, Clock, CorpusStore, IndexStorage, ManifestObject};
use crate::scope::ScopeFilter;

const PUBLIC_MANIFEST_CACHE_CONTROL: &str = "no-cache, must-revalidate";
const PRIVATE_MANIFEST_CACHE_CONTROL: &str = "no-store";

/// Validated runtime tuning parameters for [`RebuildOrchestrator`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerSettings {
    /// Expected S3 corpus bucket name verified against EventBridge records.
    pub corpus_bucket_name: String,
    /// Coalesced in-scope event count above which incremental updates promote to full rebuild.
    pub full_rebuild_batch_threshold: usize,
    /// Bounded parallel S3 `GetObject` fan-out.
    pub s3_fetch_concurrency: usize,
    /// Bounded parallel S3 `PutObject` fan-out for changed shards.
    pub s3_upload_concurrency: usize,
}

impl IndexerSettings {
    /// Validates all concurrency and threshold bounds against Spec 06 limits.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.corpus_bucket_name.trim().is_empty() {
            return Err(CoreError::InvalidRequest {
                message: "CORPUS_BUCKET_NAME must be non-empty".to_owned(),
            });
        }
        if !(FULL_REBUILD_BATCH_THRESHOLD_MIN..=FULL_REBUILD_BATCH_THRESHOLD_MAX)
            .contains(&self.full_rebuild_batch_threshold)
        {
            return Err(CoreError::InvalidRequest {
                message: "FULL_REBUILD_BATCH_THRESHOLD outside 1..=1000".to_owned(),
            });
        }
        if !(S3_FETCH_CONCURRENCY_MIN..=S3_FETCH_CONCURRENCY_MAX)
            .contains(&self.s3_fetch_concurrency)
        {
            return Err(CoreError::InvalidRequest {
                message: "S3_FETCH_CONCURRENCY outside 1..=64".to_owned(),
            });
        }
        if !(S3_UPLOAD_CONCURRENCY_MIN..=S3_UPLOAD_CONCURRENCY_MAX)
            .contains(&self.s3_upload_concurrency)
        {
            return Err(CoreError::InvalidRequest {
                message: "S3_UPLOAD_CONCURRENCY outside 1..=32".to_owned(),
            });
        }
        assert!(self.s3_fetch_concurrency >= 1);
        assert!(self.s3_upload_concurrency >= 1);
        Ok(())
    }
}

/// Pure domain orchestrator rebuilding `OSNM`/`OSNS` shards from S3 corpus events or manual invokes.
pub struct RebuildOrchestrator<C, I, V, T> {
    corpus: Arc<C>,
    storage: Arc<I>,
    invalidator: Arc<V>,
    clock: Arc<T>,
    settings: IndexerSettings,
}

struct BatchClassification {
    scope_changed: bool,
    in_scope_events: Vec<CorpusChangeEvent>,
    events_skipped_out_of_scope: u64,
}

struct BuildOutput {
    mode: RebuildMode,
    generation_id: String,
    bundle: ShardedSnapshotBundle,
    documents_upserted: u64,
    documents_removed: u64,
}

struct PriorManifests {
    private_obj: Option<ManifestObject>,
    private_manifest: Option<ShardManifest>,
    public_etag: Option<String>,
}

struct PublishContext<'a> {
    prior: &'a PriorManifests,
    events_received: u64,
    events_skipped_out_of_scope: u64,
    prune_retired_shards: bool,
    start: &'a Timestamp,
}

impl<C, I, V, T> RebuildOrchestrator<C, I, V, T>
where
    C: CorpusStore + 'static,
    I: IndexStorage + 'static,
    V: CacheInvalidator + 'static,
    T: Clock + 'static,
{
    /// Constructs a validated `RebuildOrchestrator`.
    pub fn new(
        corpus: Arc<C>,
        storage: Arc<I>,
        invalidator: Arc<V>,
        clock: Arc<T>,
        settings: IndexerSettings,
    ) -> Result<Self, CoreError> {
        settings.validate()?;
        assert_ne!(settings.corpus_bucket_name.trim(), "");
        Ok(Self {
            corpus,
            storage,
            invalidator,
            clock,
            settings,
        })
    }

    /// Processes a batch of `1..=10` EventBridge-over-SQS FIFO records atomically.
    pub async fn run_sqs_batch(
        &self,
        records: &[RawSqsRecord],
    ) -> Result<RebuildReport, CoreError> {
        let start = self.clock.now_utc();
        let scope = self.load_scope().await?;
        let classified = self.classify_sqs_records(records, &scope)?;
        let events_received = u64::try_from(records.len()).unwrap_or(u64::MAX);

        if !classified.scope_changed && classified.in_scope_events.is_empty() {
            return self
                .noop_report(events_received, classified.events_skipped_out_of_scope)
                .await;
        }

        let prior = self.load_prior_manifests().await?;
        let force_full = classified.scope_changed
            || classified.in_scope_events.len() > self.settings.full_rebuild_batch_threshold
            || prior.private_manifest.is_none();

        let build = if force_full {
            self.execute_full_rebuild(&scope, &start).await?
        } else {
            self.execute_incremental_or_fallback(
                &scope,
                &prior,
                &classified.in_scope_events,
                &start,
            )
            .await?
        };

        self.publish_and_report(
            build,
            &PublishContext {
                prior: &prior,
                events_received,
                events_skipped_out_of_scope: classified.events_skipped_out_of_scope,
                prune_retired_shards: true,
                start: &start,
            },
        )
        .await
    }

    /// Executes an operator-triggered [`ManualRebuildRequest`].
    pub async fn run_manual_rebuild(
        &self,
        request: &ManualRebuildRequest,
    ) -> Result<RebuildReport, CoreError> {
        request.validate()?;
        let start = self.clock.now_utc();
        let scope = self.load_scope().await?;
        let prior = self.load_prior_manifests().await?;

        info!(
            mode = ?request.mode,
            reason = %request.reason,
            prune_retired_shards = request.prune_retired_shards,
            "starting manual portal index rebuild"
        );

        let build = match request.mode {
            RebuildMode::Full => self.execute_full_rebuild(&scope, &start).await?,
            RebuildMode::Incremental => {
                if prior.private_manifest.is_some() {
                    self.execute_incremental_or_fallback(&scope, &prior, &[], &start)
                        .await?
                } else {
                    self.execute_full_rebuild(&scope, &start).await?
                }
            }
        };

        self.publish_and_report(
            build,
            &PublishContext {
                prior: &prior,
                events_received: 0,
                events_skipped_out_of_scope: 0,
                prune_retired_shards: request.prune_retired_shards,
                start: &start,
            },
        )
        .await
    }

    async fn load_scope(&self) -> Result<ScopeFilter, CoreError> {
        let bytes = self.storage.get_scope().await?;
        let filter = ScopeFilter::from_json_bytes(&bytes)?;
        assert_eq!(filter.scope().schema_version, 1);
        Ok(filter)
    }

    fn classify_sqs_records(
        &self,
        records: &[RawSqsRecord],
        scope: &ScopeFilter,
    ) -> Result<BatchClassification, CoreError> {
        let mut scope_changed = false;
        let mut admitted = Vec::new();
        let mut skipped_out_of_scope: u64 = 0;

        for record in records {
            match decode_eventbridge_record(record, &self.settings.corpus_bucket_name)? {
                DecodedS3Record::ScopeChanged { sequence_id } => {
                    info!(sequence_id = %sequence_id, "index-state/scope.json changed; promoting to full rebuild");
                    scope_changed = true;
                }
                DecodedS3Record::CorpusChange(event) => {
                    if scope.admits(&event.relative_path) {
                        admitted.push(event);
                    } else {
                        skipped_out_of_scope = skipped_out_of_scope.saturating_add(1);
                    }
                }
                DecodedS3Record::Ignored { reason } => {
                    warn!(message_id = %record.message_id, reason = %reason, "skipping non-corpus S3 event");
                }
            }
        }

        let in_scope_events = coalesce_events(admitted);
        assert!(skipped_out_of_scope <= u64::try_from(records.len()).unwrap_or(u64::MAX));
        Ok(BatchClassification {
            scope_changed,
            in_scope_events,
            events_skipped_out_of_scope: skipped_out_of_scope,
        })
    }

    async fn load_prior_manifests(&self) -> Result<PriorManifests, CoreError> {
        let private_key = S3ObjectKey::for_index_state_file("manifest.osnm")?;
        let public_key = S3ObjectKey::for_index_file("manifest.osnm")?;
        let private_obj = self.storage.get_manifest(&private_key).await?;
        let public_obj = self.storage.get_manifest(&public_key).await?;

        let private_manifest = match &private_obj {
            Some(obj) => match serde_json::from_slice::<ShardManifest>(&obj.bytes) {
                Ok(parsed) => Some(parsed),
                Err(err) => {
                    warn!(error = %err, "prior index-state/manifest.osnm unreadable; falling back to full rebuild");
                    None
                }
            },
            None => None,
        };

        Ok(PriorManifests {
            private_obj,
            private_manifest,
            public_etag: public_obj.map(|o| o.etag),
        })
    }

    async fn execute_incremental_or_fallback(
        &self,
        scope: &ScopeFilter,
        prior: &PriorManifests,
        events: &[CorpusChangeEvent],
        now: &Timestamp,
    ) -> Result<BuildOutput, CoreError> {
        let Some(prior_obj) = &prior.private_obj else {
            return self.execute_full_rebuild(scope, now).await;
        };
        let Some(prior_manifest) = &prior.private_manifest else {
            return self.execute_full_rebuild(scope, now).await;
        };

        let mut index = match self.hydrate_prior_index(prior_obj, prior_manifest).await {
            Ok(idx) => idx,
            Err(err @ (CoreError::RateLimited { .. } | CoreError::Upstream { .. })) => {
                // Propagate transient AWS errors so SQS FIFO retries cleanly instead of
                // amplifying S3 throttling into a full corpus scan.
                return Err(err);
            }
            Err(err) => {
                warn!(error = %err, "prior generation absent or incompatible; falling back to scoped full rebuild");
                return self.execute_full_rebuild(scope, now).await;
            }
        };

        let okf_ts = to_okf_timestamp(now)?;
        index.set_clock(okf_ts);
        let okf_bundle = OkfBundleKey::parse(scope.scope().bundle_key.as_str()).map_err(|e| {
            CoreError::InvalidRequest {
                message: e.to_string(),
            }
        })?;

        let (ops, upserted, removed) = self.build_mutation_ops(&okf_bundle, events).await?;
        let generation_id = if ops.is_empty() {
            prior_obj
                .generation_id
                .clone()
                .unwrap_or_else(|| format!("g-{}", now.unix_secs()))
        } else {
            let report = index.apply_batch(ops).map_err(|err| CoreError::Internal {
                message: format!("okf-search incremental apply_batch failed: {err}"),
            })?;
            report.generation_id.as_str().to_owned()
        };

        let bundle = export_portal_sharded(&index)?;
        assert_ne!(generation_id, "");
        Ok(BuildOutput {
            mode: RebuildMode::Incremental,
            generation_id,
            bundle,
            documents_upserted: upserted,
            documents_removed: removed,
        })
    }

    async fn hydrate_prior_index(
        &self,
        prior_obj: &ManifestObject,
        prior_manifest: &ShardManifest,
    ) -> Result<MemoryIndex, CoreError> {
        let mut index = MemoryIndex::from_shard_manifest(&prior_obj.bytes).map_err(|err| {
            CoreError::Internal {
                message: format!("prior manifest incompatible or corrupt: {err}"),
            }
        })?;

        let keys: Vec<S3ObjectKey> = prior_manifest
            .shards
            .iter()
            .map(shard_s3_key)
            .collect::<Result<Vec<_>, _>>()?;

        let fetched: Vec<Vec<u8>> = stream::iter(keys)
            .map(|key| {
                let storage = Arc::clone(&self.storage);
                async move { storage.get_shard(&key).await }
            })
            .buffered(self.settings.s3_fetch_concurrency)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;

        assert_eq!(fetched.len(), prior_manifest.shards.len());
        for frame in &fetched {
            index.load_shard(frame).map_err(|err| CoreError::Internal {
                message: format!("failed loading prior shard frame: {err}"),
            })?;
        }
        Ok(index)
    }

    async fn build_mutation_ops(
        &self,
        bundle_key: &OkfBundleKey,
        events: &[CorpusChangeEvent],
    ) -> Result<(Vec<MutationOp>, u64, u64), CoreError> {
        let fetched = stream::iter(events.iter().cloned())
            .map(|ev| {
                let corpus = Arc::clone(&self.corpus);
                async move {
                    let bytes = match ev.kind {
                        CorpusChangeKind::Upsert => corpus.get_document(&ev.relative_path).await?,
                        CorpusChangeKind::Remove => None,
                    };
                    Ok::<(CorpusChangeEvent, Option<Vec<u8>>), CoreError>((ev, bytes))
                }
            })
            .buffered(self.settings.s3_fetch_concurrency)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;

        let mut ops = Vec::with_capacity(fetched.len());
        let mut upserted: u64 = 0;
        let mut removed: u64 = 0;

        for (ev, live_bytes) in fetched {
            let okf_path = OkfRelativePath::parse(ev.relative_path.as_str()).map_err(|e| {
                CoreError::InvalidPath {
                    message: e.to_string(),
                }
            })?;
            match (ev.kind, live_bytes) {
                (CorpusChangeKind::Upsert, Some(raw)) => {
                    if let Some(content) = validate_markdown_bytes(&ev.relative_path, raw) {
                        ops.push(MutationOp::UpsertDocument {
                            bundle_key: bundle_key.clone(),
                            relative_path: okf_path,
                            content,
                        });
                        upserted = upserted.saturating_add(1);
                    } else {
                        ops.push(MutationOp::RemoveDocument {
                            bundle_key: bundle_key.clone(),
                            relative_path: okf_path,
                        });
                        removed = removed.saturating_add(1);
                    }
                }
                (CorpusChangeKind::Upsert, None) | (CorpusChangeKind::Remove, _) => {
                    // Missing live S3 object on Upsert converts cleanly into Remove per Spec 04.
                    ops.push(MutationOp::RemoveDocument {
                        bundle_key: bundle_key.clone(),
                        relative_path: okf_path,
                    });
                    removed = removed.saturating_add(1);
                }
            }
        }
        assert_eq!(
            upserted.saturating_add(removed),
            u64::try_from(ops.len()).unwrap_or(u64::MAX)
        );
        Ok((ops, upserted, removed))
    }

    async fn execute_full_rebuild(
        &self,
        scope: &ScopeFilter,
        now: &Timestamp,
    ) -> Result<BuildOutput, CoreError> {
        let inputs = self.fetch_scoped_documents(scope).await?;
        let upserted = u64::try_from(inputs.len()).unwrap_or(u64::MAX);
        let okf_ts = to_okf_timestamp(now)?;
        let okf_bundle = OkfBundleKey::parse(scope.scope().bundle_key.as_str()).map_err(|e| {
            CoreError::InvalidRequest {
                message: e.to_string(),
            }
        })?;

        let mut index = MemoryIndex::with_clock(okf_ts);
        index
            .register_bundle(BundleRegistration::with_defaults(okf_bundle.clone()))
            .map_err(|err| CoreError::Internal {
                message: format!("failed registering bundle in MemoryIndex: {err}"),
            })?;
        let report =
            index
                .replace_bundle(&okf_bundle, inputs)
                .map_err(|err| CoreError::Internal {
                    message: format!("okf-search replace_bundle failed: {err}"),
                })?;

        let bundle = export_portal_sharded(&index)?;
        let generation_id = report.generation_id.as_str().to_owned();
        assert_ne!(generation_id, "");
        Ok(BuildOutput {
            mode: RebuildMode::Full,
            generation_id,
            bundle,
            documents_upserted: upserted,
            documents_removed: 0,
        })
    }

    async fn fetch_scoped_documents(
        &self,
        scope: &ScopeFilter,
    ) -> Result<Vec<DocumentInput>, CoreError> {
        let mut enumerated = Vec::new();
        for prefix in &scope.scope().include_prefixes {
            let mut found = self.corpus.list_prefix(prefix).await?;
            enumerated.append(&mut found);
        }
        let admitted = scope.collect_admitted_paths(&enumerated)?;
        let admitted_count = admitted.len();

        let docs_fetched = stream::iter(admitted)
            .map(|path| {
                let corpus = Arc::clone(&self.corpus);
                async move {
                    let bytes = corpus.get_document(&path).await?;
                    Ok::<(CorpusPath, Option<Vec<u8>>), CoreError>((path, bytes))
                }
            })
            .buffered(self.settings.s3_fetch_concurrency)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;

        let mut inputs = Vec::with_capacity(docs_fetched.len());
        for (path, maybe_bytes) in docs_fetched {
            let Some(raw) = maybe_bytes else {
                warn!(path = %path, "admitted include_path absent in S3 during full rebuild; skipping");
                continue;
            };
            if let Some(content) = validate_markdown_bytes(&path, raw) {
                let relative_path =
                    OkfRelativePath::parse(path.as_str()).map_err(|e| CoreError::InvalidPath {
                        message: e.to_string(),
                    })?;
                inputs.push(DocumentInput {
                    relative_path,
                    content,
                });
            }
        }
        assert!(inputs.len() <= admitted_count);
        Ok(inputs)
    }

    async fn publish_and_report(
        &self,
        build: BuildOutput,
        ctx: &PublishContext<'_>,
    ) -> Result<RebuildReport, CoreError> {
        let diff = diff_shards(ctx.prior.private_manifest.as_ref(), &build.bundle.manifest)?;
        let shards_written = self
            .upload_changed_shards(&build.bundle, &diff.to_upload)
            .await?;
        let previous_manifest_etag = ctx.prior.private_obj.as_ref().map(|o| o.etag.clone());
        let new_manifest_etag = self
            .commit_manifests(&build, ctx.prior, previous_manifest_etag.as_deref())
            .await?;

        if let Err(err) = self
            .invalidator
            .invalidate_path("/index/manifest.osnm")
            .await
        {
            warn!(error = %err, "CloudFront invalidation failed; committed generation preserved");
        }

        let shards_retired = if ctx.prune_retired_shards {
            self.retire_shards(&diff.retired_keys).await
        } else {
            0
        };
        let completed_at = self.clock.now_utc();
        assert_ne!(new_manifest_etag, "");
        assert!(shards_retired <= u64::try_from(diff.retired_keys.len()).unwrap_or(u64::MAX));
        Ok(RebuildReport {
            mode: build.mode,
            generation_id: build.generation_id,
            previous_manifest_etag,
            new_manifest_etag,
            events_received: ctx.events_received,
            events_skipped_out_of_scope: ctx.events_skipped_out_of_scope,
            documents_upserted: build.documents_upserted,
            documents_removed: build.documents_removed,
            shards_written,
            shards_reused: diff.reused_count,
            shards_retired,
            document_count: build.bundle.manifest.counts.documents,
            duration_ms: elapsed_millis(ctx.start, &completed_at),
            completed_at,
        })
    }

    async fn upload_changed_shards(
        &self,
        bundle: &ShardedSnapshotBundle,
        to_upload: &[okf_search::ShardDescriptor],
    ) -> Result<u64, CoreError> {
        let shard_bytes_by_file: BTreeMap<&str, &ShardedFile> = bundle
            .shards
            .iter()
            .map(|sf| (sf.descriptor.file.as_str(), sf))
            .collect();

        // Upload every new or changed shard BEFORE updating either manifest pointer.
        let uploads: Vec<(S3ObjectKey, Vec<u8>, bool)> = to_upload
            .iter()
            .map(|desc| {
                let sf = shard_bytes_by_file.get(desc.file.as_str()).ok_or_else(|| {
                    CoreError::Internal {
                        message: format!("missing exported shard bytes for {}", desc.file),
                    }
                })?;
                let key = shard_s3_key(desc)?;
                let immutable = matches!(desc.role, ShardRole::Meta | ShardRole::Regions);
                Ok((key, sf.bytes.clone(), immutable))
            })
            .collect::<Result<Vec<_>, CoreError>>()?;

        let count = u64::try_from(uploads.len()).unwrap_or(u64::MAX);
        stream::iter(uploads)
            .map(|(key, bytes, immutable)| {
                let storage = Arc::clone(&self.storage);
                async move {
                    storage.put_shard(&key, bytes, immutable).await?;
                    // Clear any historical retired=true tag if a reverted file revived this hash.
                    storage.clear_shard_retired_tag(&key).await?;
                    Ok::<(), CoreError>(())
                }
            })
            .buffer_unordered(self.settings.s3_upload_concurrency)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(count, u64::try_from(to_upload.len()).unwrap_or(u64::MAX));
        Ok(count)
    }

    async fn commit_manifests(
        &self,
        build: &BuildOutput,
        prior: &PriorManifests,
        previous_private_etag: Option<&str>,
    ) -> Result<String, CoreError> {
        let private_key = S3ObjectKey::for_index_state_file("manifest.osnm")?;
        let public_key = S3ObjectKey::for_index_file("manifest.osnm")?;

        let _private_etag = self
            .storage
            .put_manifest_conditional(
                &private_key,
                build.bundle.manifest_bytes.clone(),
                previous_private_etag,
                PRIVATE_MANIFEST_CACHE_CONTROL,
                &build.generation_id,
            )
            .await?;

        let public_manifest = project_public_manifest(&build.bundle.manifest);
        let public_bytes =
            serde_json::to_vec(&public_manifest).map_err(|err| CoreError::Internal {
                message: format!("failed serializing public index/manifest.osnm: {err}"),
            })?;
        let new_etag = self
            .storage
            .put_manifest_conditional(
                &public_key,
                public_bytes,
                prior.public_etag.as_deref(),
                PUBLIC_MANIFEST_CACHE_CONTROL,
                &build.generation_id,
            )
            .await?;
        assert_ne!(new_etag, "");
        Ok(new_etag)
    }

    async fn retire_shards(&self, retired_keys: &[S3ObjectKey]) -> u64 {
        let mut count: u64 = 0;
        for retired_key in retired_keys {
            if let Err(err) = self.storage.tag_shard_retired(retired_key).await {
                warn!(key = %retired_key, error = %err, "failed tagging retired shard; continuing");
            } else {
                count = count.saturating_add(1);
            }
        }
        assert!(count <= u64::try_from(retired_keys.len()).unwrap_or(u64::MAX));
        count
    }

    async fn noop_report(
        &self,
        events_received: u64,
        events_skipped_out_of_scope: u64,
    ) -> Result<RebuildReport, CoreError> {
        let public_key = S3ObjectKey::for_index_file("manifest.osnm")?;
        let current = self.storage.get_manifest(&public_key).await?;
        let (previous_etag, new_etag, generation_id, doc_count) = match current {
            Some(obj) => {
                let docs = serde_json::from_slice::<ShardManifest>(&obj.bytes)
                    .map_or(0, |m| m.counts.documents);
                let gen_id = obj
                    .generation_id
                    .unwrap_or_else(|| "noop-unchanged".to_owned());
                (Some(obj.etag.clone()), obj.etag, gen_id, docs)
            }
            None => (None, "none".to_owned(), "noop-empty".to_owned(), 0),
        };
        let now = self.clock.now_utc();
        assert!(events_skipped_out_of_scope <= events_received);
        assert_ne!(new_etag, "");
        Ok(RebuildReport {
            mode: RebuildMode::Incremental,
            generation_id,
            previous_manifest_etag: previous_etag,
            new_manifest_etag: new_etag,
            events_received,
            events_skipped_out_of_scope,
            documents_upserted: 0,
            documents_removed: 0,
            shards_written: 0,
            shards_reused: 0,
            shards_retired: 0,
            document_count: doc_count,
            duration_ms: 0,
            completed_at: now,
        })
    }
}

fn export_portal_sharded(index: &MemoryIndex) -> Result<ShardedSnapshotBundle, CoreError> {
    let options = ShardedSnapshotOptions {
        compression: SnapshotCompression::Deflate,
        include_source_text: false,
        include_deps: true,
        target_shard_raw_bytes: SHARD_TARGET_RAW_BYTES,
    };
    let bundle = index
        .export_sharded_snapshot(options)
        .map_err(|err| CoreError::Internal {
            message: format!("okf-search sharded snapshot export failed: {err}"),
        })?;
    // Pair invariant: raw source shards must NEVER be emitted in online portal exports.
    assert!(
        bundle
            .manifest
            .shards
            .iter()
            .all(|d| d.role != ShardRole::Source)
    );
    assert_eq!(bundle.manifest.shards.len(), bundle.shards.len());
    Ok(bundle)
}

fn validate_markdown_bytes(path: &CorpusPath, raw: Vec<u8>) -> Option<String> {
    let len = u64::try_from(raw.len()).unwrap_or(u64::MAX);
    if len > CORPUS_DOCUMENT_BYTES_MAX {
        error!(
            path = %path,
            byte_len = len,
            limit = CORPUS_DOCUMENT_BYTES_MAX,
            "excluding corpus document exceeding CORPUS_DOCUMENT_BYTES_MAX"
        );
        return None;
    }
    match String::from_utf8(raw) {
        Ok(text) => Some(text),
        Err(err) => {
            error!(
                path = %path,
                error = %err,
                "excluding corpus document with invalid UTF-8"
            );
            None
        }
    }
}

fn to_okf_timestamp(ts: &Timestamp) -> Result<OkfTimestamp, CoreError> {
    OkfTimestamp::parse(ts.as_str()).map_err(|err| CoreError::Internal {
        message: format!("failed converting timestamp to okf-search Timestamp: {err}"),
    })
}

fn elapsed_millis(start: &Timestamp, end: &Timestamp) -> u64 {
    let delta_secs = end.unix_secs().saturating_sub(start.unix_secs());
    let non_neg = u64::try_from(delta_secs.max(0)).unwrap_or(0);
    non_neg.saturating_mul(1_000)
}
