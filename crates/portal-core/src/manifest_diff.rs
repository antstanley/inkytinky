//! Sharded `OSNM` manifest projection (public vs private) and content-addressed `.osns` shard diffing.

use std::collections::{BTreeMap, BTreeSet};

use okf_search::{ShardDescriptor, ShardManifest, ShardRole};
use portal_types::S3ObjectKey;

use crate::CoreError;

/// Result of comparing a previous `ShardManifest` against a newly exported `ShardManifest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardDiff {
    /// Descriptors in the new manifest that must be uploaded (file or BLAKE3 digest changed).
    pub to_upload: Vec<ShardDescriptor>,
    /// Number of descriptors in the new manifest that match the prior generation identically.
    pub reused_count: u64,
    /// S3 keys of shards present in the prior manifest that are no longer referenced in the new manifest.
    pub retired_keys: Vec<S3ObjectKey>,
}

/// Derives the public browser `index/manifest.osnm` by filtering strictly to `Meta` and `Regions`.
///
/// Guarantees `shard_count`, `counts`, `coverage`, `versions`, and every public shard descriptor
/// match `index-state/manifest.osnm` identically while excluding `Deps` and `Source` shards.
#[must_use]
pub fn project_public_manifest(private_manifest: &ShardManifest) -> ShardManifest {
    assert!(private_manifest.shard_count >= 1);
    assert!(private_manifest.shard_count.is_power_of_two());

    let public_shards: Vec<ShardDescriptor> = private_manifest
        .shards
        .iter()
        .filter(|d| matches!(d.role, ShardRole::Meta | ShardRole::Regions))
        .cloned()
        .collect();

    assert!(
        public_shards
            .iter()
            .all(|d| matches!(d.role, ShardRole::Meta | ShardRole::Regions))
    );

    ShardManifest {
        format_version: private_manifest.format_version,
        compression: private_manifest.compression,
        shard_count: private_manifest.shard_count,
        versions: private_manifest.versions.clone(),
        bundles: private_manifest.bundles.clone(),
        counts: private_manifest.counts.clone(),
        coverage: private_manifest.coverage.clone(),
        shards: public_shards,
    }
}

/// Maps a `ShardDescriptor` into its canonical S3 object key (`index/` for public, `index-state/` for `deps`).
pub fn shard_s3_key(descriptor: &ShardDescriptor) -> Result<S3ObjectKey, CoreError> {
    let file = descriptor.file.as_str();
    assert_ne!(file, "");
    let key = match descriptor.role {
        ShardRole::Meta | ShardRole::Regions => S3ObjectKey::for_index_file(file)?,
        ShardRole::Deps => S3ObjectKey::for_index_state_file(file)?,
        ShardRole::Source => {
            return Err(CoreError::Internal {
                message: "source shards are forbidden in online portal index exports".to_owned(),
            });
        }
    };
    assert!(key.as_str().ends_with(file));
    Ok(key)
}

/// Computes which `.osns` shards to upload, which to reuse, and which replaced shards to retire.
pub fn diff_shards(
    previous: Option<&ShardManifest>,
    next: &ShardManifest,
) -> Result<ShardDiff, CoreError> {
    assert!(next.shard_count >= 1);
    let mut prev_map: BTreeMap<(String, String), &ShardDescriptor> = BTreeMap::new();
    if let Some(prev) = previous {
        for desc in &prev.shards {
            let key = (
                desc.file.as_str().to_owned(),
                desc.blake3.as_str().to_owned(),
            );
            prev_map.insert(key, desc);
        }
    }

    let mut next_keys = BTreeSet::new();
    let mut to_upload = Vec::new();
    let mut reused_count: u64 = 0;

    for desc in &next.shards {
        let pair = (
            desc.file.as_str().to_owned(),
            desc.blake3.as_str().to_owned(),
        );
        next_keys.insert(pair.clone());
        if prev_map.contains_key(&pair) {
            reused_count = reused_count.saturating_add(1);
        } else {
            to_upload.push(desc.clone());
        }
    }

    let mut retired_keys = Vec::new();
    if let Some(prev) = previous {
        for desc in &prev.shards {
            let pair = (
                desc.file.as_str().to_owned(),
                desc.blake3.as_str().to_owned(),
            );
            if !next_keys.contains(&pair) {
                retired_keys.push(shard_s3_key(desc)?);
            }
        }
    }

    let uploaded_len = u64::try_from(to_upload.len()).unwrap_or(u64::MAX);
    let total_next = u64::try_from(next.shards.len()).unwrap_or(u64::MAX);
    assert_eq!(uploaded_len.saturating_add(reused_count), total_next);

    Ok(ShardDiff {
        to_upload,
        reused_count,
        retired_keys,
    })
}
