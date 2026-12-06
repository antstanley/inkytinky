//! Local filesystem implementations of `CorpusStore` and `IndexStorage` for zero-AWS local development.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use async_trait::async_trait;
use portal_core::CoreError;
use portal_core::ports::{CorpusStore, IndexStorage, ManifestObject};
use portal_types::limits::DEFAULT_BUNDLE_KEY;
use portal_types::{
    BundleKey, ContentHash, CorpusDocumentMeta, CorpusPath, IncludePrefix, S3ObjectKey, Timestamp,
};

const MAX_DIR_DEPTH: usize = 16;

/// Local repository filesystem adapter implementing [`CorpusStore`] over `README.md` and `notes/`.
#[derive(Debug, Clone)]
pub struct FsCorpusStore {
    repo_root: PathBuf,
    bundle_key: BundleKey,
}

impl FsCorpusStore {
    /// Creates an [`FsCorpusStore`] anchored at `repo_root`.
    pub fn new(repo_root: PathBuf) -> Result<Self, CoreError> {
        if !repo_root.is_dir() {
            return Err(CoreError::InvalidRequest {
                message: format!("corpus root is not a directory: {}", repo_root.display()),
            });
        }
        let bundle_key = BundleKey::parse(DEFAULT_BUNDLE_KEY)?;
        assert!(repo_root.is_dir());
        Ok(Self {
            repo_root,
            bundle_key,
        })
    }

    fn resolve_path(&self, path: &CorpusPath) -> PathBuf {
        self.repo_root.join(path.as_str())
    }
}

#[async_trait]
impl CorpusStore for FsCorpusStore {
    async fn head_document(
        &self,
        path: &CorpusPath,
    ) -> Result<Option<CorpusDocumentMeta>, CoreError> {
        let full = self.resolve_path(path);
        let Ok(bytes) = fs::read(&full) else {
            return Ok(None);
        };
        let modified = file_mtime_utc(&full);
        let hex = blake3::hash(&bytes).to_hex().to_string();
        let etag = hex[..32].to_owned();
        let source_hash = ContentHash::parse(format!("blake3:{hex}"))?;
        Ok(Some(CorpusDocumentMeta {
            bundle_key: self.bundle_key.clone(),
            relative_path: path.clone(),
            s3_key: path.to_s3_corpus_key(),
            etag,
            byte_len: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            last_modified: modified,
            source_hash: Some(source_hash),
        }))
    }

    async fn get_document(&self, path: &CorpusPath) -> Result<Option<Vec<u8>>, CoreError> {
        let full = self.resolve_path(path);
        match fs::read(&full) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(CoreError::Internal {
                message: format!("failed reading {}: {err}", full.display()),
            }),
        }
    }

    async fn list_prefix(&self, prefix: &IncludePrefix) -> Result<Vec<CorpusPath>, CoreError> {
        let dir = self.repo_root.join(prefix.as_str());
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut found = BTreeSet::new();
        collect_md_files(&self.repo_root, &dir, 0, &mut found)?;
        let result: Vec<CorpusPath> = found.into_iter().collect();
        assert!(result.windows(2).all(|w| w[0] < w[1]));
        Ok(result)
    }
}

/// Local filesystem [`IndexStorage`] persisting `index/` and `index-state/` under `.dev-local/`.
#[derive(Debug, Clone)]
pub struct FsIndexStorage {
    state_root: PathBuf,
    scope_file: PathBuf,
}

impl FsIndexStorage {
    /// Creates an [`FsIndexStorage`] writing `index/` and `index-state/` under `state_root`.
    pub fn new(state_root: PathBuf, scope_file: PathBuf) -> Result<Self, CoreError> {
        fs::create_dir_all(state_root.join("index")).map_err(|err| CoreError::Internal {
            message: format!("failed creating local index dir: {err}"),
        })?;
        fs::create_dir_all(state_root.join("index-state")).map_err(|err| CoreError::Internal {
            message: format!("failed creating local index-state dir: {err}"),
        })?;
        assert!(state_root.join("index").is_dir());
        assert!(state_root.join("index-state").is_dir());
        Ok(Self {
            state_root,
            scope_file,
        })
    }
}

#[async_trait]
impl IndexStorage for FsIndexStorage {
    async fn get_scope(&self) -> Result<Vec<u8>, CoreError> {
        fs::read(&self.scope_file).map_err(|err| CoreError::IndexNotReady {
            message: format!(
                "failed reading scope file {}: {err}",
                self.scope_file.display()
            ),
        })
    }

    async fn get_manifest(&self, key: &S3ObjectKey) -> Result<Option<ManifestObject>, CoreError> {
        let path = self.state_root.join(key.as_str());
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(CoreError::Internal {
                    message: format!("failed reading manifest {}: {err}", path.display()),
                });
            }
        };
        let etag = blake3::hash(&bytes).to_hex()[..32].to_owned();
        let last_modified = file_mtime_utc(&path);
        let gen_path = self.state_root.join(format!("{}.gen", key.as_str()));
        let generation_id = fs::read_to_string(gen_path)
            .ok()
            .map(|s| s.trim().to_owned());
        Ok(Some(ManifestObject {
            bytes,
            etag,
            last_modified,
            generation_id,
        }))
    }

    async fn get_shard(&self, key: &S3ObjectKey) -> Result<Vec<u8>, CoreError> {
        let path = self.state_root.join(key.as_str());
        fs::read(&path).map_err(|err| CoreError::NotFound {
            path: format!("{}: {err}", path.display()),
        })
    }

    async fn put_shard(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        _immutable: bool,
    ) -> Result<(), CoreError> {
        let path = self.state_root.join(key.as_str());
        fs::write(&path, bytes).map_err(|err| CoreError::Internal {
            message: format!("failed writing shard {}: {err}", path.display()),
        })
    }

    async fn put_manifest_conditional(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        prior_etag: Option<&str>,
        _cache_control: &str,
        generation_id: &str,
    ) -> Result<String, CoreError> {
        let path = self.state_root.join(key.as_str());
        let existing_etag = fs::read(&path)
            .ok()
            .map(|b| blake3::hash(&b).to_hex()[..32].to_owned());
        if let Some(expected) = prior_etag {
            if existing_etag.as_deref() != Some(expected) {
                return Err(CoreError::Conflict {
                    message: format!("local manifest If-Match mismatch on {key}"),
                });
            }
        } else if existing_etag.is_some() {
            return Err(CoreError::Conflict {
                message: format!("local manifest If-None-Match failed on {key}"),
            });
        }
        let new_etag = blake3::hash(&bytes).to_hex()[..32].to_owned();
        fs::write(&path, bytes).map_err(|err| CoreError::Internal {
            message: format!("failed writing manifest {}: {err}", path.display()),
        })?;
        let gen_path = self.state_root.join(format!("{}.gen", key.as_str()));
        let _ = fs::write(gen_path, generation_id);
        Ok(new_etag)
    }

    async fn tag_shard_retired(&self, _key: &S3ObjectKey) -> Result<(), CoreError> {
        Ok(())
    }

    async fn clear_shard_retired_tag(&self, _key: &S3ObjectKey) -> Result<(), CoreError> {
        Ok(())
    }
}

fn collect_md_files(
    repo_root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut BTreeSet<CorpusPath>,
) -> Result<(), CoreError> {
    if depth >= MAX_DIR_DEPTH {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|err| CoreError::Internal {
        message: format!("failed reading dir {}: {err}", dir.display()),
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| CoreError::Internal {
            message: format!("failed reading dir entry: {err}"),
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_md_files(repo_root, &path, depth.saturating_add(1), out)?;
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(repo_root)
            && let Some(rel_str) = rel.to_str()
        {
            let posix = rel_str.replace('\\', "/");
            if let Ok(corpus_path) = CorpusPath::parse(posix) {
                out.insert(corpus_path);
            }
        }
    }
    Ok(())
}

fn file_mtime_utc(path: &Path) -> Timestamp {
    let secs = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    Timestamp::from_unix_secs(secs)
}
