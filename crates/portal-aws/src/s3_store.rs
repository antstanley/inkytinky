//! S3 adapters implementing `CorpusStore` and `IndexStorage` with conditional `If-Match` commits.

use async_trait::async_trait;
use aws_sdk_s3::Client;
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{Tag, Tagging};
use portal_core::CoreError;
use portal_core::event_decode::normalize_etag;
use portal_core::ports::{CorpusStore, IndexStorage, ManifestObject};
use portal_types::limits::{CORPUS_DOCUMENT_BYTES_MAX, DEFAULT_BUNDLE_KEY, INDEX_SCOPE_BYTES_MAX};
use portal_types::{
    BundleKey, ContentHash, CorpusDocumentMeta, CorpusPath, IncludePrefix, S3ObjectKey, Timestamp,
};
use tracing::warn;

use crate::AwsError;

const GENERATION_METADATA_KEY: &str = "generation-id";
const BLAKE3_METADATA_KEY: &str = "blake3";
const LIST_OBJECTS_PAGES_MAX: usize = 500;

/// S3-backed read-only [`CorpusStore`] over the private `corpus/` prefix.
#[derive(Clone)]
pub struct S3CorpusStore {
    client: Client,
    bucket: String,
    bundle_key: BundleKey,
}

impl S3CorpusStore {
    /// Constructs an `S3CorpusStore` targeting `bucket` under `DEFAULT_BUNDLE_KEY`.
    pub fn new(client: Client, bucket: impl Into<String>) -> Result<Self, CoreError> {
        let bucket_name = bucket.into();
        if bucket_name.trim().is_empty() {
            return Err(CoreError::InvalidRequest {
                message: "S3 bucket name must be non-empty".to_owned(),
            });
        }
        let bundle_key = BundleKey::parse(DEFAULT_BUNDLE_KEY)?;
        assert_ne!(bucket_name.trim(), "");
        Ok(Self {
            client,
            bucket: bucket_name,
            bundle_key,
        })
    }
}

#[async_trait]
impl CorpusStore for S3CorpusStore {
    async fn head_document(
        &self,
        path: &CorpusPath,
    ) -> Result<Option<CorpusDocumentMeta>, CoreError> {
        let s3_key = path.to_s3_corpus_key();
        let result = self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(s3_key.as_str())
            .send()
            .await;

        let output = match result {
            Ok(out) => out,
            Err(err) => {
                if is_s3_not_found(&err) {
                    return Ok(None);
                }
                return Err(map_s3_error("HeadObject", &err).into());
            }
        };

        let etag = output
            .e_tag()
            .map(normalize_etag)
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "unknown".to_owned());
        let byte_len = u64::try_from(output.content_length().unwrap_or(0).max(0)).unwrap_or(0);
        let last_modified = output.last_modified().map_or_else(
            || Timestamp::from_unix_secs(0),
            |dt| Timestamp::from_unix_secs(dt.secs()),
        );
        let source_hash = output
            .metadata()
            .and_then(|m| m.get(BLAKE3_METADATA_KEY))
            .and_then(|v| ContentHash::parse(v).ok());

        assert_eq!(s3_key.as_str(), path.to_s3_corpus_key().as_str());
        Ok(Some(CorpusDocumentMeta {
            bundle_key: self.bundle_key.clone(),
            relative_path: path.clone(),
            s3_key,
            etag,
            byte_len,
            last_modified,
            source_hash,
        }))
    }

    async fn get_document(&self, path: &CorpusPath) -> Result<Option<Vec<u8>>, CoreError> {
        let s3_key = path.to_s3_corpus_key();
        let result = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(s3_key.as_str())
            .send()
            .await;

        let output = match result {
            Ok(out) => out,
            Err(err) => {
                if is_s3_not_found(&err) {
                    return Ok(None);
                }
                return Err(map_s3_error("GetObject", &err).into());
            }
        };

        let declared_len = u64::try_from(output.content_length().unwrap_or(0).max(0)).unwrap_or(0);
        if declared_len > CORPUS_DOCUMENT_BYTES_MAX {
            // Return an explicit oversized sentinel buffer so caller's admission policy excludes it cleanly.
            let oversized_len = usize::try_from(CORPUS_DOCUMENT_BYTES_MAX)
                .unwrap_or(4_194_304)
                .saturating_add(1);
            return Ok(Some(vec![b' '; oversized_len]));
        }

        let collected = output
            .body
            .collect()
            .await
            .map_err(|err| AwsError::Upstream {
                message: format!("failed reading S3 GetObject body for {s3_key}: {err}"),
            })?;
        let bytes = collected.into_bytes().to_vec();
        assert_eq!(s3_key.as_str(), path.to_s3_corpus_key().as_str());
        Ok(Some(bytes))
    }

    async fn list_prefix(&self, prefix: &IncludePrefix) -> Result<Vec<CorpusPath>, CoreError> {
        let s3_prefix = format!("corpus/{}", prefix.as_str());
        let mut paths = Vec::new();
        let mut continuation: Option<String> = None;
        let mut pages: usize = 0;

        while pages < LIST_OBJECTS_PAGES_MAX {
            pages = pages.saturating_add(1);
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(&s3_prefix);
            if let Some(token) = &continuation {
                req = req.continuation_token(token);
            }
            let out = req
                .send()
                .await
                .map_err(|err| CoreError::from(map_s3_error("ListObjectsV2", &err)))?;

            for obj in out.contents() {
                if let Some(key) = obj.key()
                    && let Some(rel) = key.strip_prefix("corpus/")
                    && let Ok(corpus_path) = CorpusPath::parse(rel)
                {
                    paths.push(corpus_path);
                }
            }

            if out.is_truncated() == Some(true) {
                continuation = out.next_continuation_token().map(str::to_owned);
                if continuation.is_none() {
                    break;
                }
            } else {
                continuation = None;
                break;
            }
        }
        if continuation.is_some() {
            return Err(CoreError::Internal {
                message: format!(
                    "S3 ListObjectsV2({s3_prefix}) exceeded LIST_OBJECTS_PAGES_MAX ({LIST_OBJECTS_PAGES_MAX}) without completing"
                ),
            });
        }
        paths.sort();
        paths.dedup();
        assert!(pages <= LIST_OBJECTS_PAGES_MAX);
        Ok(paths)
    }
}

/// S3-backed [`IndexStorage`] over `index/` and `index-state/` with `If-Match` manifest commits.
#[derive(Clone)]
pub struct S3IndexStorage {
    client: Client,
    bucket: String,
}

impl S3IndexStorage {
    /// Constructs an `S3IndexStorage` targeting `bucket`.
    pub fn new(client: Client, bucket: impl Into<String>) -> Result<Self, CoreError> {
        let bucket_name = bucket.into();
        if bucket_name.trim().is_empty() {
            return Err(CoreError::InvalidRequest {
                message: "S3 bucket name must be non-empty".to_owned(),
            });
        }
        assert_ne!(bucket_name.trim(), "");
        Ok(Self {
            client,
            bucket: bucket_name,
        })
    }
}

#[async_trait]
impl IndexStorage for S3IndexStorage {
    async fn get_scope(&self) -> Result<Vec<u8>, CoreError> {
        let key = S3ObjectKey::for_index_state_file("scope.json")?;
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key.as_str())
            .send()
            .await
            .map_err(|err| {
                if is_s3_not_found(&err) {
                    CoreError::IndexNotReady {
                        message: "index-state/scope.json missing from corpus bucket".to_owned(),
                    }
                } else {
                    map_s3_error("GetObject(scope.json)", &err).into()
                }
            })?;
        let declared_len = u64::try_from(output.content_length().unwrap_or(0).max(0)).unwrap_or(0);
        let scope_max = u64::try_from(INDEX_SCOPE_BYTES_MAX).unwrap_or(1_048_576);
        if declared_len > scope_max {
            return Err(CoreError::InvalidRequest {
                message: format!(
                    "index-state/scope.json content_length {declared_len} exceeds INDEX_SCOPE_BYTES_MAX ({INDEX_SCOPE_BYTES_MAX})"
                ),
            });
        }
        let collected = output
            .body
            .collect()
            .await
            .map_err(|err| AwsError::Upstream {
                message: format!("failed reading index-state/scope.json body: {err}"),
            })?;
        let bytes = collected.into_bytes().to_vec();
        Ok(bytes)
    }

    async fn get_manifest(&self, key: &S3ObjectKey) -> Result<Option<ManifestObject>, CoreError> {
        let result = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key.as_str())
            .send()
            .await;

        let output = match result {
            Ok(out) => out,
            Err(err) => {
                if is_s3_not_found(&err) {
                    return Ok(None);
                }
                return Err(map_s3_error("GetObject(manifest)", &err).into());
            }
        };

        let etag = output
            .e_tag()
            .map(normalize_etag)
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "unknown".to_owned());
        let last_modified = output.last_modified().map_or_else(
            || Timestamp::from_unix_secs(0),
            |dt| Timestamp::from_unix_secs(dt.secs()),
        );
        let generation_id = output
            .metadata()
            .and_then(|m| m.get(GENERATION_METADATA_KEY))
            .cloned();
        let collected = output
            .body
            .collect()
            .await
            .map_err(|err| AwsError::Upstream {
                message: format!("failed reading manifest body for {key}: {err}"),
            })?;
        let bytes = collected.into_bytes().to_vec();
        assert_ne!(etag, "");
        Ok(Some(ManifestObject {
            bytes,
            etag,
            last_modified,
            generation_id,
        }))
    }

    async fn get_shard(&self, key: &S3ObjectKey) -> Result<Vec<u8>, CoreError> {
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key.as_str())
            .send()
            .await
            .map_err(|err| {
                if is_s3_not_found(&err) {
                    CoreError::NotFound {
                        path: key.as_str().to_owned(),
                    }
                } else {
                    map_s3_error("GetObject(shard)", &err).into()
                }
            })?;
        let collected = output
            .body
            .collect()
            .await
            .map_err(|err| AwsError::Upstream {
                message: format!("failed reading shard body for {key}: {err}"),
            })?;
        let bytes = collected.into_bytes().to_vec();
        Ok(bytes)
    }

    async fn put_shard(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        immutable: bool,
    ) -> Result<(), CoreError> {
        assert_ne!(bytes.len(), 0);
        let cache_control = if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        };
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key.as_str())
            .content_type("application/octet-stream")
            .cache_control(cache_control)
            .body(ByteStream::from(bytes))
            .send()
            .await
            .map_err(|err| CoreError::from(map_s3_error("PutObject(shard)", &err)))?;
        Ok(())
    }

    async fn put_manifest_conditional(
        &self,
        key: &S3ObjectKey,
        bytes: Vec<u8>,
        prior_etag: Option<&str>,
        cache_control: &str,
        generation_id: &str,
    ) -> Result<String, CoreError> {
        assert_ne!(bytes.len(), 0);
        assert_ne!(generation_id.trim(), "");

        let mut req = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key.as_str())
            .content_type("application/json; charset=utf-8")
            .cache_control(cache_control)
            .metadata(GENERATION_METADATA_KEY, generation_id)
            .body(ByteStream::from(bytes));

        req = match prior_etag {
            Some(etag) => req.if_match(format!("\"{}\"", normalize_etag(etag))),
            None => req.if_none_match("*"),
        };

        let output = req
            .send()
            .await
            .map_err(|err| CoreError::from(map_s3_error("PutObject(manifest)", &err)))?;
        let new_etag = output
            .e_tag()
            .map(normalize_etag)
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "committed".to_owned());
        assert_ne!(new_etag, "");
        Ok(new_etag)
    }

    async fn tag_shard_retired(&self, key: &S3ObjectKey) -> Result<(), CoreError> {
        let tag = Tag::builder()
            .key("retired")
            .value("true")
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed building S3 retired tag: {err}"),
            })?;
        let tagging =
            Tagging::builder()
                .tag_set(tag)
                .build()
                .map_err(|err| CoreError::Internal {
                    message: format!("failed building S3 tagging payload: {err}"),
                })?;
        self.client
            .put_object_tagging()
            .bucket(&self.bucket)
            .key(key.as_str())
            .tagging(tagging)
            .send()
            .await
            .map_err(|err| CoreError::from(map_s3_error("PutObjectTagging", &err)))?;
        Ok(())
    }

    async fn clear_shard_retired_tag(&self, key: &S3ObjectKey) -> Result<(), CoreError> {
        let result = self
            .client
            .delete_object_tagging()
            .bucket(&self.bucket)
            .key(key.as_str())
            .send()
            .await;
        if let Err(err) = result
            && !is_s3_not_found(&err)
        {
            let mapped = map_s3_error("DeleteObjectTagging", &err);
            warn!(key = %key, error = %mapped, "failed clearing S3 retired tag on re-uploaded shard");
        }
        Ok(())
    }
}

fn is_s3_not_found<E: ProvideErrorMetadata>(err: &SdkError<E>) -> bool {
    let code = err.as_service_error().and_then(ProvideErrorMetadata::code);
    if matches!(code, Some("NoSuchKey" | "NotFound")) {
        return true;
    }
    if code.is_some() {
        // Other named 404 service errors (for example, `NoSuchBucket`) indicate infrastructure
        // misconfiguration rather than an absent object key and must surface as upstream errors.
        return false;
    }
    // `HeadObject` 404 responses carry no XML error body, so the service error code may be `None`.
    err.raw_response()
        .is_some_and(|raw| raw.status().as_u16() == 404)
}

fn map_s3_error<E: ProvideErrorMetadata + std::fmt::Display>(
    op: &str,
    err: &SdkError<E>,
) -> AwsError {
    let status = err.raw_response().map(|raw| raw.status().as_u16());
    let code = err.as_service_error().and_then(ProvideErrorMetadata::code);
    let detail = match (status, code) {
        (Some(s), Some(c)) => format!(" (HTTP {s}, {c})"),
        (Some(s), None) => format!(" (HTTP {s})"),
        (None, Some(c)) => format!(" ({c})"),
        (None, None) => String::new(),
    };
    match (status, code) {
        (Some(412 | 409), _) | (_, Some("PreconditionFailed" | "ConditionalRequestConflict")) => {
            AwsError::PreconditionFailed {
                message: format!("S3 {op} conditional precondition failed{detail}"),
            }
        }
        (Some(429 | 503), _) | (_, Some("SlowDown" | "ServiceUnavailable")) => {
            AwsError::Throttled {
                message: format!("S3 {op} throttled or unavailable{detail}"),
            }
        }
        _ => AwsError::Upstream {
            message: format!("S3 {op} failed{detail}: {err}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use aws_sdk_s3::config::http::HttpResponse;
    use aws_sdk_s3::error::{ErrorMetadata, SdkError};
    use aws_sdk_s3::operation::get_object::GetObjectError;
    use aws_sdk_s3::operation::head_object::HeadObjectError;
    use aws_sdk_s3::operation::put_object::PutObjectError;
    use aws_sdk_s3::primitives::SdkBody;
    use aws_sdk_s3::types::error::{NoSuchKey, NotFound};

    use super::*;

    #[test]
    fn treats_404_and_no_such_key_or_not_found_as_not_found() {
        let status_404 = 404_u16.try_into().expect("valid HTTP status code");
        let get_err = SdkError::service_error(
            GetObjectError::NoSuchKey(
                NoSuchKey::builder()
                    .message("missing")
                    .meta(
                        ErrorMetadata::builder()
                            .code("NoSuchKey")
                            .message("The specified key does not exist.")
                            .build(),
                    )
                    .build(),
            ),
            HttpResponse::new(status_404, SdkBody::empty()),
        );
        assert!(is_s3_not_found(&get_err));

        // HeadObject 404 carries no XML body, so ErrorMetadata::code() may be None.
        let head_err_no_code = SdkError::service_error(
            HeadObjectError::NotFound(NotFound::builder().build()),
            HttpResponse::new(status_404, SdkBody::empty()),
        );
        assert!(is_s3_not_found(&head_err_no_code));

        // Code branch works independently even without an HTTP 404 status.
        let status_400 = 400_u16.try_into().expect("valid HTTP status code");
        let code_only_err = SdkError::service_error(
            GetObjectError::generic(ErrorMetadata::builder().code("NoSuchKey").build()),
            HttpResponse::new(status_400, SdkBody::empty()),
        );
        assert!(is_s3_not_found(&code_only_err));
    }

    #[test]
    fn does_not_treat_404_no_such_bucket_as_missing_object() {
        let status_404 = 404_u16.try_into().expect("valid HTTP status code");
        let err = SdkError::service_error(
            GetObjectError::generic(
                ErrorMetadata::builder()
                    .code("NoSuchBucket")
                    .message("The specified bucket does not exist")
                    .build(),
            ),
            HttpResponse::new(status_404, SdkBody::empty()),
        );
        assert!(!is_s3_not_found(&err));
        match map_s3_error("GetObject(manifest)", &err) {
            AwsError::Upstream { message } => {
                assert!(message.contains("HTTP 404"));
                assert!(message.contains("NoSuchBucket"));
            }
            other => panic!("expected AwsError::Upstream, got {other:?}"),
        }
    }

    #[test]
    fn does_not_treat_403_access_denied_as_not_found_and_preserves_diagnostics() {
        let status = 403_u16.try_into().expect("valid HTTP status code");
        let err = SdkError::service_error(
            GetObjectError::generic(
                ErrorMetadata::builder()
                    .code("AccessDenied")
                    .message("Access Denied")
                    .build(),
            ),
            HttpResponse::new(status, SdkBody::empty()),
        );
        assert!(!is_s3_not_found(&err));
        let mapped = map_s3_error("GetObject(manifest)", &err);
        match mapped {
            AwsError::Upstream { message } => {
                assert!(message.contains("HTTP 403"));
                assert!(message.contains("AccessDenied"));
            }
            other => panic!("expected AwsError::Upstream, got {other:?}"),
        }
    }

    #[test]
    fn maps_precondition_409_412_throttling_and_transport_errors_accurately() {
        let status_409 = 409_u16.try_into().expect("valid HTTP status code");
        let err_409 = SdkError::service_error(
            PutObjectError::generic(
                ErrorMetadata::builder()
                    .code("ConditionalRequestConflict")
                    .build(),
            ),
            HttpResponse::new(status_409, SdkBody::empty()),
        );
        match map_s3_error("PutObject(manifest)", &err_409) {
            AwsError::PreconditionFailed { message } => {
                assert!(message.contains("HTTP 409"));
                assert!(!message.contains("HTTP 412"));
                assert!(message.contains("ConditionalRequestConflict"));
            }
            other => panic!("expected AwsError::PreconditionFailed, got {other:?}"),
        }

        let status_412 = 412_u16.try_into().expect("valid HTTP status code");
        let err_412 = SdkError::service_error(
            PutObjectError::generic(ErrorMetadata::builder().code("PreconditionFailed").build()),
            HttpResponse::new(status_412, SdkBody::empty()),
        );
        match map_s3_error("PutObject(manifest)", &err_412) {
            AwsError::PreconditionFailed { message } => {
                assert!(message.contains("HTTP 412"));
                assert!(message.contains("PreconditionFailed"));
            }
            other => panic!("expected AwsError::PreconditionFailed, got {other:?}"),
        }

        let status_503 = 503_u16.try_into().expect("valid HTTP status code");
        let err_503 = SdkError::service_error(
            GetObjectError::generic(ErrorMetadata::builder().code("SlowDown").build()),
            HttpResponse::new(status_503, SdkBody::empty()),
        );
        match map_s3_error("GetObject", &err_503) {
            AwsError::Throttled { message } => {
                assert!(message.contains("HTTP 503"));
                assert!(message.contains("SlowDown"));
            }
            other => panic!("expected AwsError::Throttled, got {other:?}"),
        }

        let timeout_err: SdkError<GetObjectError> = SdkError::timeout_error("timed out");
        assert!(!is_s3_not_found(&timeout_err));
        match map_s3_error("GetObject(manifest)", &timeout_err) {
            AwsError::Upstream { message } => {
                assert!(!message.contains("()"));
                assert!(message.starts_with("S3 GetObject(manifest) failed: "));
            }
            other => panic!("expected AwsError::Upstream, got {other:?}"),
        }
    }
}
