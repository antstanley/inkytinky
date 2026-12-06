//! Validated path, key, hash, URL, and prefix newtypes making invalid boundary strings unrepresentable.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::TypeError;
use crate::limits::{
    BUNDLE_KEY_BYTES_MAX, CONTENT_HASH_BYTES_LEN, CORPUS_PATH_BYTES_MAX,
    INDEX_SCOPE_PREFIX_BYTES_MAX, INDEX_SCOPE_PREFIX_BYTES_MIN, S3_OBJECT_KEY_BYTES_MAX,
    S3_OBJECT_KEY_BYTES_MIN, VERSION_HINT_HEX_LEN,
};

/// Stable caller-assigned OKF bundle namespace (`^[a-z0-9][a-z0-9._-]{0,127}$`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BundleKey(String);

impl BundleKey {
    /// Parses and validates a lowercase `BundleKey`.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        let bytes = s.as_bytes();
        if bytes.is_empty() || bytes.len() > BUNDLE_KEY_BYTES_MAX {
            return Err(TypeError::InvalidBundleKey {
                reason: "length must be between 1 and 128 bytes",
            });
        }
        if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
            return Err(TypeError::InvalidBundleKey {
                reason: "first byte must be lowercase ASCII alphanumeric",
            });
        }
        for &b in &bytes[1..] {
            if !(b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')) {
                return Err(TypeError::InvalidBundleKey {
                    reason: "characters must be lowercase ASCII alphanumeric or '.', '_', '-'",
                });
            }
        }
        assert_ne!(s, "");
        assert!(s.len() <= BUNDLE_KEY_BYTES_MAX);
        Ok(Self(s))
    }

    /// Returns the underlying bundle key slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert_ne!(self.0, "");
        assert!(self.0.len() <= BUNDLE_KEY_BYTES_MAX);
        &self.0
    }
}

impl fmt::Display for BundleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for BundleKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for BundleKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Validated normalized POSIX relative path to one `.md` corpus document.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CorpusPath(String);

impl CorpusPath {
    /// Parses and validates a `CorpusPath` rejecting traversal, smuggling, control bytes, and non-`.md` files.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        validate_relative_path_str(&s, CORPUS_PATH_BYTES_MAX)?;
        // Spec 01 mandates a strictly lowercase `.md` extension with a non-empty filename stem.
        if !s.as_bytes().ends_with(b".md") || s.rsplit('/').next() == Some(".md") {
            return Err(TypeError::InvalidCorpusPath {
                reason: "corpus path must end with lowercase '.md' and have a non-empty filename stem",
            });
        }
        if contains_encoded_traversal(&s) {
            return Err(TypeError::InvalidCorpusPath {
                reason: "corpus path must not contain percent-encoded traversal or separators",
            });
        }
        assert_ne!(s, "");
        assert!(s.len() <= CORPUS_PATH_BYTES_MAX);
        assert!(s.as_bytes().ends_with(b".md"));
        Ok(Self(s))
    }

    /// Returns the underlying normalized POSIX path slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert_ne!(self.0, "");
        assert!(self.0.as_bytes().ends_with(b".md"));
        &self.0
    }

    /// Converts this `CorpusPath` into its canonical S3 `corpus/<path>` object key.
    #[must_use]
    pub fn to_s3_corpus_key(&self) -> S3ObjectKey {
        let key = format!("corpus/{}", self.0);
        assert!(key.starts_with("corpus/"));
        assert!(key.len() <= S3_OBJECT_KEY_BYTES_MAX);
        S3ObjectKey(key)
    }
}

impl fmt::Display for CorpusPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for CorpusPath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CorpusPath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Managed S3 prefix inside the private `CorpusDataBucket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum S3Prefix {
    /// Raw Markdown archive (`corpus/`).
    Corpus,
    /// Public sharded `okf-search` index (`index/`).
    Index,
    /// Private indexer state (`index-state/`).
    IndexState,
}

impl S3Prefix {
    /// Returns the literal prefix string including trailing slash.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Corpus => "corpus/",
            Self::Index => "index/",
            Self::IndexState => "index-state/",
        }
    }
}

/// Canonical S3 object key scoped strictly to `corpus/`, `index/`, or `index-state/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct S3ObjectKey(String);

impl S3ObjectKey {
    /// Parses and validates an S3 key inside one of the three managed corpus-bucket prefixes.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        if s.len() < S3_OBJECT_KEY_BYTES_MIN || s.len() > S3_OBJECT_KEY_BYTES_MAX {
            return Err(TypeError::InvalidS3ObjectKey {
                reason: "S3 key length outside 7..=1040 bytes",
            });
        }
        let rest = if let Some(r) = s.strip_prefix("corpus/") {
            r
        } else if let Some(r) = s.strip_prefix("index/") {
            r
        } else if let Some(r) = s.strip_prefix("index-state/") {
            r
        } else {
            return Err(TypeError::InvalidS3ObjectKey {
                reason: "S3 key must start with 'corpus/', 'index/', or 'index-state/'",
            });
        };
        validate_relative_path_str(rest, CORPUS_PATH_BYTES_MAX).map_err(|_| {
            TypeError::InvalidS3ObjectKey {
                reason: "S3 key suffix contains traversal, control bytes, or empty segments",
            }
        })?;
        assert!(s.len() >= S3_OBJECT_KEY_BYTES_MIN);
        assert!(s.len() <= S3_OBJECT_KEY_BYTES_MAX);
        Ok(Self(s))
    }

    /// Constructs a validated S3 key under the `index/` prefix.
    pub fn for_index_file(file_name: &str) -> Result<Self, TypeError> {
        Self::parse(format!("index/{file_name}"))
    }

    /// Constructs a validated S3 key under the `index-state/` prefix.
    pub fn for_index_state_file(file_name: &str) -> Result<Self, TypeError> {
        Self::parse(format!("index-state/{file_name}"))
    }

    /// Returns the managed prefix owning this S3 key.
    #[must_use]
    pub fn prefix(&self) -> S3Prefix {
        if self.0.starts_with("corpus/") {
            S3Prefix::Corpus
        } else if self.0.starts_with("index/") {
            S3Prefix::Index
        } else {
            assert!(self.0.starts_with("index-state/"));
            S3Prefix::IndexState
        }
    }

    /// Extracts a validated `CorpusPath` when this key points to a `.md` file under `corpus/`.
    pub fn strip_corpus_path(&self) -> Result<CorpusPath, TypeError> {
        let Some(relative) = self.0.strip_prefix("corpus/") else {
            return Err(TypeError::InvalidCorpusPath {
                reason: "S3 key is not under 'corpus/' prefix",
            });
        };
        let path = CorpusPath::parse(relative)?;
        assert_eq!(path.to_s3_corpus_key().as_str(), self.as_str());
        Ok(path)
    }

    /// Returns the underlying S3 object key string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert!(self.0.len() >= S3_OBJECT_KEY_BYTES_MIN);
        assert!(self.0.len() <= S3_OBJECT_KEY_BYTES_MAX);
        &self.0
    }
}

impl fmt::Display for S3ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for S3ObjectKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for S3ObjectKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// 16-character lowercase hexadecimal prefix of a BLAKE3 `ContentHash`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VersionHint(String);

impl VersionHint {
    /// Parses and validates a 16-character lowercase hexadecimal version hint.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        if s.len() != VERSION_HINT_HEX_LEN {
            return Err(TypeError::InvalidVersionHint {
                reason: "version hint must be exactly 16 lowercase hex characters",
            });
        }
        if !s.bytes().all(is_lowercase_hex) {
            return Err(TypeError::InvalidVersionHint {
                reason: "version hint must contain only lowercase hex digits [0-9a-f]",
            });
        }
        assert_eq!(s.len(), VERSION_HINT_HEX_LEN);
        assert!(s.bytes().all(is_lowercase_hex));
        Ok(Self(s))
    }

    /// Returns the underlying 16-character lowercase hex slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert_eq!(self.0.len(), VERSION_HINT_HEX_LEN);
        &self.0
    }
}

impl fmt::Display for VersionHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for VersionHint {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for VersionHint {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Algorithm-qualified BLAKE3 digest (`blake3:<64-lowercase-hex>`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentHash(String);

impl ContentHash {
    /// Parses and validates a `blake3:<64-lowercase-hex>` content hash string.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        if s.len() != CONTENT_HASH_BYTES_LEN {
            return Err(TypeError::InvalidContentHash {
                reason: "content hash must be 'blake3:' followed by 64 lowercase hex characters",
            });
        }
        let Some(hex) = s.strip_prefix("blake3:") else {
            return Err(TypeError::InvalidContentHash {
                reason: "content hash must start with 'blake3:'",
            });
        };
        if !hex.bytes().all(is_lowercase_hex) {
            return Err(TypeError::InvalidContentHash {
                reason: "content hash digest must contain only lowercase hex digits [0-9a-f]",
            });
        }
        assert_eq!(s.len(), CONTENT_HASH_BYTES_LEN);
        assert!(s.starts_with("blake3:"));
        Ok(Self(s))
    }

    /// Extracts the 16-hex `VersionHint` prefix for CloudFront cache busting.
    #[must_use]
    pub fn to_version_hint(&self) -> VersionHint {
        let prefix = &self.0[7..23];
        assert_eq!(prefix.len(), VERSION_HINT_HEX_LEN);
        assert!(prefix.bytes().all(is_lowercase_hex));
        VersionHint(prefix.to_owned())
    }

    /// Returns the underlying `blake3:<hex>` slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert_eq!(self.0.len(), CONTENT_HASH_BYTES_LEN);
        &self.0
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for ContentHash {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ContentHash {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Validated absolute URI with an explicit lowercase RFC 3986 scheme (`^[a-z][a-z0-9+.-]*://`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AbsoluteUrl(String);

impl AbsoluteUrl {
    /// Parses and validates an absolute URL with an explicit scheme and no control bytes or whitespace.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        let Some((scheme, rest)) = s.split_once("://") else {
            return Err(TypeError::InvalidUrl {
                reason: "URL must include explicit '://' scheme delimiter",
            });
        };
        if scheme.is_empty() || rest.is_empty() {
            return Err(TypeError::InvalidUrl {
                reason: "URL scheme and authority must be non-empty",
            });
        }
        let sbytes = scheme.as_bytes();
        if !sbytes[0].is_ascii_lowercase()
            || !sbytes[1..].iter().all(|&b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'.' | b'-')
            })
        {
            return Err(TypeError::InvalidUrl {
                reason: "URL scheme must match ^[a-z][a-z0-9+.-]*$",
            });
        }
        if s.bytes().any(|b| b <= 0x20 || b == 0x7f) {
            return Err(TypeError::InvalidUrl {
                reason: "URL must not contain control bytes or whitespace",
            });
        }
        assert!(s.contains("://"));
        assert_ne!(rest, "");
        Ok(Self(s))
    }

    /// Returns the underlying URL string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert!(self.0.contains("://"));
        &self.0
    }
}

impl fmt::Display for AbsoluteUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for AbsoluteUrl {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for AbsoluteUrl {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

/// Validated normalized directory prefix inside `CorpusIndexScope.include_prefixes`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IncludePrefix(String);

impl IncludePrefix {
    /// Parses a directory prefix (`2..=256` bytes, trailing `/`, no leading `/`, no traversal).
    pub fn parse(raw: impl Into<String>) -> Result<Self, TypeError> {
        let s = raw.into();
        if s.len() < INDEX_SCOPE_PREFIX_BYTES_MIN || s.len() > INDEX_SCOPE_PREFIX_BYTES_MAX {
            return Err(TypeError::InvalidIncludePrefix {
                reason: "include prefix length outside 2..=256 bytes",
            });
        }
        let Some(without_trailing) = s.strip_suffix('/') else {
            return Err(TypeError::InvalidIncludePrefix {
                reason: "include prefix must end with '/'",
            });
        };
        validate_relative_path_str(without_trailing, INDEX_SCOPE_PREFIX_BYTES_MAX).map_err(
            |_| TypeError::InvalidIncludePrefix {
                reason: "include prefix contains leading slash, traversal, or invalid characters",
            },
        )?;
        assert!(s.ends_with('/'));
        assert!(!s.starts_with('/'));
        Ok(Self(s))
    }

    /// Returns the directory prefix slice including its trailing `/`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        assert!(self.0.ends_with('/'));
        &self.0
    }
}

impl fmt::Display for IncludePrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for IncludePrefix {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for IncludePrefix {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

fn validate_relative_path_str(s: &str, max_bytes: usize) -> Result<(), TypeError> {
    if s.is_empty() || s.len() > max_bytes {
        return Err(TypeError::InvalidCorpusPath {
            reason: "path length outside allowed bounds",
        });
    }
    if s.starts_with('/') || s.ends_with('/') {
        return Err(TypeError::InvalidCorpusPath {
            reason: "path must not start or end with '/'",
        });
    }
    if s.contains('\\') || s.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(TypeError::InvalidCorpusPath {
            reason: "path must not contain backslashes or ASCII control bytes",
        });
    }
    for segment in s.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(TypeError::InvalidCorpusPath {
                reason: "path must not contain empty, '.', or '..' segments",
            });
        }
    }
    assert_ne!(s, "");
    assert!(!s.starts_with('/'));
    Ok(())
}

fn contains_encoded_traversal(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut idx: usize = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' {
            let Some(rest) = bytes.get(idx.saturating_add(1)..idx.saturating_add(3)) else {
                idx = idx.saturating_add(1);
                continue;
            };
            let hi = rest[0].to_ascii_lowercase();
            let lo = rest[1].to_ascii_lowercase();
            // Reject percent-encoded '.', '/', '\', or NUL bytes to prevent path smuggling.
            if matches!((hi, lo), (b'2', b'e' | b'f') | (b'5', b'c') | (b'0', b'0')) {
                return true;
            }
        }
        idx = idx.saturating_add(1);
    }
    false
}

const fn is_lowercase_hex(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'a'..=b'f')
}
