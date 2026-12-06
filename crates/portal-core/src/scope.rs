//! `CorpusIndexScope` loading, admission filtering, and cardinality bounds enforcement.

use std::collections::BTreeSet;

use portal_types::limits::{INDEX_SCOPE_BYTES_MAX, INDEX_SCOPE_DOCS_MAX};
use portal_types::{CorpusIndexScope, CorpusPath};

use crate::CoreError;

/// Compiled admission filter evaluating `CorpusIndexScope` deterministically.
#[derive(Debug, Clone)]
pub struct ScopeFilter {
    scope: CorpusIndexScope,
    include_set: BTreeSet<String>,
    exclude_set: BTreeSet<String>,
}

impl ScopeFilter {
    /// Parses and validates `index-state/scope.json` bytes against `INDEX_SCOPE_BYTES_MAX`.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, CoreError> {
        if bytes.is_empty() || bytes.len() > INDEX_SCOPE_BYTES_MAX {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "scope.json size {} outside 1..={INDEX_SCOPE_BYTES_MAX} bytes",
                    bytes.len()
                ),
            });
        }
        let scope: CorpusIndexScope =
            serde_json::from_slice(bytes).map_err(|err| CoreError::InvalidRequest {
                message: format!("malformed CorpusIndexScope JSON: {err}"),
            })?;
        Self::new(scope)
    }

    /// Constructs a validated `ScopeFilter` from a `CorpusIndexScope`.
    pub fn new(scope: CorpusIndexScope) -> Result<Self, CoreError> {
        scope.validate()?;
        let include_set: BTreeSet<String> = scope
            .include_paths
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        let exclude_set: BTreeSet<String> = scope
            .exclude_paths
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        assert!(include_set.len() <= INDEX_SCOPE_DOCS_MAX);
        assert_eq!(scope.schema_version, 1);
        Ok(Self {
            scope,
            include_set,
            exclude_set,
        })
    }

    /// Returns a reference to the underlying validated `CorpusIndexScope`.
    #[must_use]
    pub fn scope(&self) -> &CorpusIndexScope {
        assert_eq!(self.scope.schema_version, 1);
        &self.scope
    }

    /// Evaluates whether `path` is admitted into the browser search index.
    ///
    /// Precedence is deterministic: `exclude_paths` strictly overrides `include_prefixes` and `include_paths`.
    #[must_use]
    pub fn admits(&self, path: &CorpusPath) -> bool {
        let raw = path.as_str();
        assert_ne!(raw, "");
        if self.exclude_set.contains(raw) {
            return false;
        }
        if self.include_set.contains(raw) {
            return true;
        }
        let by_prefix = self
            .scope
            .include_prefixes
            .iter()
            .any(|prefix| raw.starts_with(prefix.as_str()));
        if by_prefix {
            assert!(!self.exclude_set.contains(raw));
        }
        by_prefix
    }

    /// Merges enumerated prefix paths with explicit `include_paths`, applies `admits()`,
    /// deduplicates deterministically, and enforces `INDEX_SCOPE_DOCS_MAX`.
    pub fn collect_admitted_paths(
        &self,
        enumerated: &[CorpusPath],
    ) -> Result<Vec<CorpusPath>, CoreError> {
        let mut unique = BTreeSet::new();
        for path in enumerated {
            if self.admits(path) {
                unique.insert(path.clone());
            }
        }
        for path in &self.scope.include_paths {
            if self.admits(path) {
                unique.insert(path.clone());
            }
        }
        if unique.len() > INDEX_SCOPE_DOCS_MAX {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "admitted corpus document count {} exceeds INDEX_SCOPE_DOCS_MAX ({INDEX_SCOPE_DOCS_MAX})",
                    unique.len()
                ),
            });
        }
        let result: Vec<CorpusPath> = unique.into_iter().collect();
        assert!(result.len() <= INDEX_SCOPE_DOCS_MAX);
        assert!(result.iter().all(|p| self.admits(p)));
        Ok(result)
    }
}
