//! Curated Inkling 2 Mini technique/feature/method taxonomy normalizer and corpus link resolver.

use std::collections::{BTreeSet, HashMap};

use portal_types::limits::{PROJECT_TAXONOMY_SCHEMA_VERSION, PROJECT_TAXONOMY_TERMS_MAX};
use portal_types::{CorpusPath, ProjectTaxonomy, TaxonomyKind, TaxonomyTerm};

use crate::CoreError;

const BUILTIN_TAXONOMY_JSON: &str = include_str!("../../../config/project-taxonomy.json");

/// Loaded curated taxonomy enabling deterministic alias normalization and corpus-note linking.
#[derive(Debug, Clone)]
pub struct TaxonomyCatalog {
    terms_by_key: HashMap<(TaxonomyKind, String), TaxonomyTerm>,
    aliases_by_key: HashMap<(TaxonomyKind, String), String>,
}

impl TaxonomyCatalog {
    /// Loads the built-in curated taxonomy checked in at `config/project-taxonomy.json`.
    pub fn builtin() -> Result<Self, CoreError> {
        Self::from_json_bytes(BUILTIN_TAXONOMY_JSON.as_bytes())
    }

    /// Parses and indexes a [`ProjectTaxonomy`] from UTF-8 JSON bytes.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, CoreError> {
        let parsed: ProjectTaxonomy =
            serde_json::from_slice(bytes).map_err(|err| CoreError::Internal {
                message: format!("invalid project taxonomy JSON: {err}"),
            })?;
        Self::from_taxonomy(parsed)
    }

    /// Validates and builds lookup indexes from a [`ProjectTaxonomy`].
    pub fn from_taxonomy(taxonomy: ProjectTaxonomy) -> Result<Self, CoreError> {
        if taxonomy.schema_version != PROJECT_TAXONOMY_SCHEMA_VERSION {
            return Err(CoreError::Internal {
                message: format!(
                    "unsupported project taxonomy schema_version {}",
                    taxonomy.schema_version
                ),
            });
        }
        if taxonomy.terms.len() > PROJECT_TAXONOMY_TERMS_MAX {
            return Err(CoreError::Internal {
                message: format!(
                    "project taxonomy exceeds {PROJECT_TAXONOMY_TERMS_MAX} terms limit"
                ),
            });
        }

        let mut terms_by_key = HashMap::with_capacity(taxonomy.terms.len());
        let mut aliases_by_key = HashMap::new();
        for term in taxonomy.terms {
            let canonical_id = normalize_raw_key(&term.id);
            if canonical_id.is_empty() || term.label.trim().is_empty() {
                return Err(CoreError::Internal {
                    message: "taxonomy term id and label must be non-empty".to_owned(),
                });
            }
            aliases_by_key.insert((term.kind, canonical_id.clone()), canonical_id.clone());
            aliases_by_key.insert(
                (term.kind, normalize_raw_key(&term.label)),
                canonical_id.clone(),
            );
            for alias in &term.aliases {
                let norm = normalize_raw_key(alias);
                if !norm.is_empty() {
                    aliases_by_key.insert((term.kind, norm), canonical_id.clone());
                }
            }
            terms_by_key.insert((term.kind, canonical_id), term);
        }

        assert!(terms_by_key.len() <= PROJECT_TAXONOMY_TERMS_MAX);
        assert!(aliases_by_key.len() >= terms_by_key.len());
        Ok(Self {
            terms_by_key,
            aliases_by_key,
        })
    }

    /// Normalizes a raw technique, feature, or method string against the curated vocabulary.
    ///
    /// Matches canonical IDs, labels, and declared aliases case-insensitively; novel terms
    /// fall back to normalized lowercase kebab-case.
    #[must_use]
    pub fn normalize_term(&self, kind: TaxonomyKind, raw: &str) -> Option<String> {
        let key = normalize_raw_key(raw);
        if key.is_empty() {
            return None;
        }
        if let Some(canonical) = self.aliases_by_key.get(&(kind, key.clone())) {
            return Some(canonical.clone());
        }
        Some(key)
    }

    /// Normalizes, deduplicates, sorts, and bounds a list of raw dimension tags.
    #[must_use]
    pub fn normalize_list(
        &self,
        kind: TaxonomyKind,
        raw_items: &[String],
        max_items: usize,
    ) -> Vec<String> {
        assert!(max_items >= 1);
        let mut set = BTreeSet::new();
        for raw in raw_items {
            if let Some(norm) = self.normalize_term(kind, raw) {
                set.insert(norm);
            }
        }
        let out: Vec<String> = set.into_iter().take(max_items).collect();
        assert!(out.len() <= max_items);
        out
    }

    /// Resolves a normalized dimension ID into `(display_label, optional_corpus_path)`.
    #[must_use]
    pub fn resolve_dimension(&self, kind: TaxonomyKind, id: &str) -> (String, Option<CorpusPath>) {
        let key = normalize_raw_key(id);
        if let Some(term) = self.terms_by_key.get(&(kind, key.clone())) {
            return (term.label.clone(), term.corpus_path.clone());
        }
        (humanize_kebab(&key), None)
    }
}

/// Converts arbitrary input text into lowercase kebab-case lookup keys.
#[must_use]
pub fn normalize_raw_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_hyphen = true;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
            prev_hyphen = false;
        } else if !prev_hyphen {
            out.push('-');
            prev_hyphen = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn humanize_kebab(key: &str) -> String {
    key.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_taxonomy_normalizes_aliases_and_resolves_corpus_links() {
        let catalog = TaxonomyCatalog::builtin().unwrap();
        assert_eq!(
            catalog.normalize_term(TaxonomyKind::Technique, "Walsh-Hadamard"),
            Some("sparse-kv-paging".to_owned())
        );
        assert_eq!(
            catalog.normalize_term(TaxonomyKind::Technique, "IKV"),
            Some("kv-cartridges".to_owned())
        );

        let (label, path) = catalog.resolve_dimension(TaxonomyKind::Technique, "sparse-kv-paging");
        assert_eq!(label, "Sparse KV Paging");
        assert_eq!(
            path.as_ref().map(CorpusPath::as_str),
            Some("notes/article/inkling-ikv.md")
        );

        let (novel_label, novel_path) =
            catalog.resolve_dimension(TaxonomyKind::Technique, "custom-speculative-decode");
        assert_eq!(novel_label, "Custom Speculative Decode");
        assert!(novel_path.is_none());
    }
}
