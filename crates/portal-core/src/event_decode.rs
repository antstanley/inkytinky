//! EventBridge S3 notification decoding, prefix/suffix filtering, and deterministic batch coalescing.

use std::collections::BTreeMap;

use portal_types::{CorpusChangeEvent, CorpusChangeKind, CorpusPath, S3ObjectKey, Timestamp};
use serde::Deserialize;

use crate::CoreError;

/// Raw SQS record body paired with its SQS message identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSqsRecord {
    /// SQS message ID used as fallback correlation sequence ID and partial-failure handle.
    pub message_id: String,
    /// Raw UTF-8 EventBridge S3 JSON payload.
    pub body: String,
}

/// Classified outcome of decoding one EventBridge S3 notification record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedS3Record {
    /// `index-state/scope.json` was created or updated, promoting the batch to a scoped full rebuild.
    ScopeChanged {
        /// EventBridge or SQS correlation ID.
        sequence_id: String,
    },
    /// One valid `corpus/**/*.md` upsert or deletion.
    CorpusChange(CorpusChangeEvent),
    /// Non-corpus prefix, non-`.md` suffix, or unsupported EventBridge event type ignored cleanly.
    Ignored {
        /// Structured reason for warning/debug logging.
        reason: String,
    },
}

#[derive(Deserialize)]
struct EventBridgeEnvelope {
    #[serde(default)]
    id: Option<String>,
    source: String,
    #[serde(rename = "detail-type")]
    detail_type: String,
    time: String,
    detail: S3EventDetail,
}

#[derive(Deserialize)]
struct S3EventDetail {
    bucket: S3BucketDetail,
    object: S3ObjectDetail,
}

#[derive(Deserialize)]
struct S3BucketDetail {
    name: String,
}

#[derive(Deserialize)]
struct S3ObjectDetail {
    key: String,
    #[serde(default)]
    etag: Option<String>,
}

/// Decodes one EventBridge S3 notification JSON record, verifying `expected_bucket` and managed prefixes.
pub fn decode_eventbridge_record(
    record: &RawSqsRecord,
    expected_bucket: &str,
) -> Result<DecodedS3Record, CoreError> {
    assert_ne!(record.message_id.trim(), "");
    assert_ne!(expected_bucket.trim(), "");

    let envelope: EventBridgeEnvelope =
        serde_json::from_str(&record.body).map_err(|err| CoreError::InvalidRequest {
            message: format!("malformed EventBridge S3 JSON payload: {err}"),
        })?;

    if envelope.source != "aws.s3" {
        return Ok(DecodedS3Record::Ignored {
            reason: format!("ignoring non-S3 event source '{}'", envelope.source),
        });
    }
    if envelope.detail.bucket.name != expected_bucket {
        return Ok(DecodedS3Record::Ignored {
            reason: format!(
                "ignoring event for unrelated bucket '{}'",
                envelope.detail.bucket.name
            ),
        });
    }

    let kind = match envelope.detail_type.as_str() {
        "Object Created" => CorpusChangeKind::Upsert,
        "Object Deleted" => CorpusChangeKind::Remove,
        other => {
            return Ok(DecodedS3Record::Ignored {
                reason: format!("ignoring unsupported S3 detail-type '{other}'"),
            });
        }
    };

    let sequence_id = envelope
        .id
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| record.message_id.clone());

    if envelope.detail.object.key == "index-state/scope.json" {
        return Ok(DecodedS3Record::ScopeChanged { sequence_id });
    }
    build_corpus_change_event(envelope.detail.object, &envelope.time, kind, sequence_id)
}

fn build_corpus_change_event(
    object: S3ObjectDetail,
    raw_time: &str,
    kind: CorpusChangeKind,
    sequence_id: String,
) -> Result<DecodedS3Record, CoreError> {
    let Some(relative_raw) = object.key.strip_prefix("corpus/") else {
        return Ok(DecodedS3Record::Ignored {
            reason: "ignoring S3 key outside 'corpus/' prefix".to_owned(),
        });
    };

    let Ok(relative_path) = CorpusPath::parse(relative_raw) else {
        return Ok(DecodedS3Record::Ignored {
            reason: "ignoring non-.md or invalid corpus path key".to_owned(),
        });
    };

    let event_time = Timestamp::parse(raw_time)?;
    let s3_key = S3ObjectKey::parse(object.key)?;
    let etag = if kind == CorpusChangeKind::Upsert {
        object
            .etag
            .map(|e| normalize_etag(&e))
            .filter(|e| !e.is_empty())
    } else {
        None
    };

    assert_eq!(s3_key.as_str(), relative_path.to_s3_corpus_key().as_str());
    Ok(DecodedS3Record::CorpusChange(CorpusChangeEvent {
        kind,
        s3_key,
        relative_path,
        etag,
        event_time,
        sequence_id,
    }))
}

/// Coalesces multiple events targeting the same `CorpusPath` to the latest `(event_time, sequence_id)`.
///
/// Output is deterministically sorted by `CorpusPath`.
#[must_use]
pub fn coalesce_events(events: Vec<CorpusChangeEvent>) -> Vec<CorpusChangeEvent> {
    let input_len = events.len();
    let mut latest: BTreeMap<CorpusPath, CorpusChangeEvent> = BTreeMap::new();
    for event in events {
        let key = event.relative_path.clone();
        match latest.get(&key) {
            Some(existing)
                if (&existing.event_time, existing.sequence_id.as_str())
                    > (&event.event_time, event.sequence_id.as_str()) => {}
            _ => {
                latest.insert(key, event);
            }
        }
    }
    let coalesced: Vec<CorpusChangeEvent> = latest.into_values().collect();
    assert!(coalesced.len() <= input_len);
    assert!(
        coalesced
            .windows(2)
            .all(|w| w[0].relative_path < w[1].relative_path)
    );
    coalesced
}

/// Strips optional surrounding double quotes from an S3 `ETag`.
#[must_use]
pub fn normalize_etag(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').to_owned();
    assert!(!trimmed.starts_with('"'));
    assert!(!trimmed.ends_with('"'));
    trimmed
}
