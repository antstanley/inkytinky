//! Pure-Rust CloudFront custom-policy RSA-2048 SHA-256 URL signer and verifier.
//!
//! Follows `.specs/portal/specs/03-api-service.md` strictly with `#![forbid(unsafe_code)]`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use portal_types::limits::{SIGNED_URL_TTL_SECONDS_MAX, SIGNED_URL_TTL_SECONDS_MIN};
use portal_types::{AbsoluteUrl, CorpusPath, Timestamp, VersionHint};
use rsa::pkcs1v15::{Signature, SigningKey, VerifyingKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde::Deserialize;
use sha2::Sha256;

use crate::CoreError;

/// RFC 3986 unreserved characters (`ALPHA / DIGIT / "-" / "." / "_" / "~"`) remain unescaped.
const RFC3986_SEGMENT_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Pure-Rust CloudFront custom-policy RSA-SHA256 signer.
#[derive(Clone)]
pub struct CloudFrontSigner {
    distribution_host: String,
    key_pair_id: String,
    signing_key: SigningKey<Sha256>,
}

/// Output of signing one corpus document URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedUrlOutput {
    /// Complete signed CloudFront HTTPS URL.
    pub url: AbsoluteUrl,
    /// Expiration timestamp encoded into `AWS:EpochTime`.
    pub expires_at: Timestamp,
    /// Granted TTL in seconds.
    pub ttl_seconds: u64,
}

impl CloudFrontSigner {
    /// Builds a `CloudFrontSigner` from a distribution hostname, key-pair ID, and PKCS#8 RSA PEM.
    pub fn from_pkcs8_pem(
        distribution_host: impl Into<String>,
        key_pair_id: impl Into<String>,
        private_key_pem: &str,
    ) -> Result<Self, CoreError> {
        let host = distribution_host.into();
        let key_id = key_pair_id.into();
        validate_distribution_host(&host)?;
        if key_id.trim().is_empty() || key_id.bytes().any(|b| b <= 0x20 || b == b'&' || b == b'=') {
            return Err(CoreError::InvalidRequest {
                message: "CloudFront key_pair_id must be a non-empty token".to_owned(),
            });
        }
        let private_key =
            RsaPrivateKey::from_pkcs8_pem(private_key_pem).map_err(|err| CoreError::Internal {
                message: format!("failed to parse RSA PKCS#8 private key: {err}"),
            })?;
        let signing_key = SigningKey::<Sha256>::new(private_key);
        assert_ne!(host, "");
        assert_ne!(key_id, "");
        Ok(Self {
            distribution_host: host,
            key_pair_id: key_id,
            signing_key,
        })
    }

    /// Signs one `CorpusPath` (with optional `?v=<version_hint>`) using a custom SHA-256 policy.
    pub fn sign_corpus_url(
        &self,
        path: &CorpusPath,
        version_hint: Option<&VersionHint>,
        now_utc: &Timestamp,
        ttl_seconds: u64,
    ) -> Result<SignedUrlOutput, CoreError> {
        assert!((SIGNED_URL_TTL_SECONDS_MIN..=SIGNED_URL_TTL_SECONDS_MAX).contains(&ttl_seconds));
        assert_ne!(self.distribution_host, "");
        assert_ne!(self.key_pair_id, "");

        let expires_at = now_utc.checked_add_seconds(ttl_seconds)?;
        let expires_unix = expires_at.unix_secs();
        let resource_url = build_resource_url(&self.distribution_host, path, version_hint);
        let policy_json = build_custom_policy_json(&resource_url, expires_unix)?;
        let policy_b64 = cf_base64_encode(policy_json.as_bytes());
        let signature = self.signing_key.sign(policy_json.as_bytes());
        let signature_b64 = cf_base64_encode(signature.to_bytes().as_ref());

        assert!(!contains_unsafe_cf_b64_chars(&policy_b64));
        assert!(!contains_unsafe_cf_b64_chars(&signature_b64));

        let sep = if version_hint.is_some() { '&' } else { '?' };
        let signed_raw = format!(
            "{resource_url}{sep}Policy={policy_b64}&Signature={signature_b64}&Key-Pair-Id={}&Hash-Algorithm=SHA256",
            self.key_pair_id
        );
        let url = AbsoluteUrl::parse(signed_raw)?;

        let expected_prefix = format!("https://{}/corpus/", self.distribution_host);
        assert!(url.as_str().starts_with(&expected_prefix));
        assert!(url.as_str().contains("Hash-Algorithm=SHA256"));
        Ok(SignedUrlOutput {
            url,
            expires_at,
            ttl_seconds,
        })
    }
}

/// Verifies a CloudFront custom-policy RSA-SHA256 signed URL against a SPKI PEM public key.
///
/// Used both in cryptographic unit/property tests and by the local dev `/corpus/*` handler.
pub fn verify_signed_url(
    signed_url: &str,
    public_key_pem: &str,
    expected_key_pair_id: &str,
    now_utc: &Timestamp,
) -> Result<String, CoreError> {
    assert_ne!(expected_key_pair_id, "");
    assert_ne!(now_utc.as_str(), "");

    let (base_with_v, params) = split_signed_query(signed_url)?;
    if params.key_pair_id != expected_key_pair_id {
        return Err(CoreError::Forbidden {
            message: "CloudFront Key-Pair-Id mismatch".to_owned(),
        });
    }
    if params.hash_algorithm != "SHA256" {
        return Err(CoreError::Forbidden {
            message: "CloudFront Hash-Algorithm must be SHA256".to_owned(),
        });
    }
    let policy_bytes = cf_base64_decode(&params.policy)?;
    let sig_bytes = cf_base64_decode(&params.signature)?;
    let public_key =
        RsaPublicKey::from_public_key_pem(public_key_pem).map_err(|err| CoreError::Internal {
            message: format!("failed to parse RSA SPKI public key: {err}"),
        })?;
    let verifying_key = VerifyingKey::<Sha256>::new(public_key);
    let signature =
        Signature::try_from(sig_bytes.as_slice()).map_err(|_| CoreError::Forbidden {
            message: "malformed RSA signature bytes".to_owned(),
        })?;
    verifying_key
        .verify(&policy_bytes, &signature)
        .map_err(|_| CoreError::Forbidden {
            message: "CloudFront RSA-SHA256 signature verification failed".to_owned(),
        })?;

    let stmt = parse_and_check_policy(&policy_bytes, &base_with_v, now_utc)?;
    assert_eq!(stmt, base_with_v);
    Ok(stmt)
}

/// Encodes raw bytes using CloudFront URL-safe base64 (`+` → `-`, `=` → `_`, `/` → `~`).
#[must_use]
pub fn cf_base64_encode(bytes: &[u8]) -> String {
    let encoded: String = STANDARD
        .encode(bytes)
        .chars()
        .map(|c| match c {
            '+' => '-',
            '=' => '_',
            '/' => '~',
            other => other,
        })
        .collect();
    assert!(!contains_unsafe_cf_b64_chars(&encoded));
    encoded
}

/// Decodes CloudFront URL-safe base64 (`-` → `+`, `_` → `=`, `~` → `/`).
pub fn cf_base64_decode(encoded: &str) -> Result<Vec<u8>, CoreError> {
    if encoded.is_empty() || contains_unsafe_cf_b64_chars(encoded) {
        return Err(CoreError::Forbidden {
            message: "invalid CloudFront base64 parameter".to_owned(),
        });
    }
    let standard: String = encoded
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '=',
            '~' => '/',
            other => other,
        })
        .collect();
    let decoded = STANDARD
        .decode(standard)
        .map_err(|_| CoreError::Forbidden {
            message: "failed to decode CloudFront base64 payload".to_owned(),
        })?;
    assert_ne!(decoded.len(), 0);
    Ok(decoded)
}

/// Percent-encodes each path segment per RFC 3986 while preserving `/` separators.
#[must_use]
pub fn encode_corpus_path_segments(path: &CorpusPath) -> String {
    let encoded: String = path
        .as_str()
        .split('/')
        .map(|seg| utf8_percent_encode(seg, RFC3986_SEGMENT_ENCODE_SET).to_string())
        .collect::<Vec<_>>()
        .join("/");
    assert_ne!(encoded, "");
    assert!(!encoded.starts_with('/'));
    encoded
}

fn build_resource_url(
    distribution_host: &str,
    path: &CorpusPath,
    version_hint: Option<&VersionHint>,
) -> String {
    let encoded_path = encode_corpus_path_segments(path);
    let url = match version_hint {
        Some(v) => format!("https://{distribution_host}/corpus/{encoded_path}?v={v}"),
        None => format!("https://{distribution_host}/corpus/{encoded_path}"),
    };
    assert!(url.starts_with("https://"));
    assert!(url.contains("/corpus/"));
    url
}

fn build_custom_policy_json(resource_url: &str, expires_unix: i64) -> Result<String, CoreError> {
    let escaped_resource =
        serde_json::to_string(resource_url).map_err(|err| CoreError::Internal {
            message: format!("failed serializing CloudFront policy resource: {err}"),
        })?;
    let json = format!(
        r#"{{"Statement":[{{"Resource":{escaped_resource},"Condition":{{"DateLessThan":{{"AWS:EpochTime":{expires_unix}}}}}}}]}}"#
    );
    assert!(json.starts_with(r#"{"Statement":[{"Resource":"#));
    assert!(!json.contains('\n'));
    Ok(json)
}

/// Validates that `host` is a bare CloudFront distribution hostname without scheme, path, query, or control bytes.
pub fn validate_distribution_host(host: &str) -> Result<(), CoreError> {
    if host.is_empty()
        || host.contains("://")
        || host.contains('/')
        || host.contains('?')
        || host.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(CoreError::InvalidRequest {
            message: "CLOUDFRONT_DOMAIN must be a bare hostname without scheme or path".to_owned(),
        });
    }
    assert_ne!(host, "");
    assert!(!host.contains('/'));
    Ok(())
}

fn contains_unsafe_cf_b64_chars(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b'+' | b'=' | b'/'))
}

struct SignedQueryParams {
    policy: String,
    signature: String,
    key_pair_id: String,
    hash_algorithm: String,
}

fn set_unique_nonempty_param(
    slot: &mut Option<String>,
    name: &'static str,
    value: &str,
) -> Result<(), CoreError> {
    if value.is_empty() {
        return Err(CoreError::Forbidden {
            message: format!("empty {name} query parameter in signed URL"),
        });
    }
    if slot.is_some() {
        return Err(CoreError::Forbidden {
            message: format!("duplicate {name} query parameter in signed URL"),
        });
    }
    *slot = Some(value.to_owned());
    Ok(())
}

fn split_signed_query(signed_url: &str) -> Result<(String, SignedQueryParams), CoreError> {
    let Some((base, query)) = signed_url.split_once('?') else {
        return Err(CoreError::Forbidden {
            message: "missing CloudFront signature query parameters".to_owned(),
        });
    };
    if base.is_empty() {
        return Err(CoreError::Forbidden {
            message: "signed URL base path must be non-empty".to_owned(),
        });
    }
    let mut version_param: Option<String> = None;
    let mut policy: Option<String> = None;
    let mut signature: Option<String> = None;
    let mut key_pair_id: Option<String> = None;
    let mut hash_algorithm: Option<String> = None;

    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            return Err(CoreError::Forbidden {
                message: "malformed query parameter in signed URL".to_owned(),
            });
        };
        match k {
            "v" => set_unique_nonempty_param(&mut version_param, "v", v)?,
            "Policy" => set_unique_nonempty_param(&mut policy, "Policy", v)?,
            "Signature" => set_unique_nonempty_param(&mut signature, "Signature", v)?,
            "Key-Pair-Id" => set_unique_nonempty_param(&mut key_pair_id, "Key-Pair-Id", v)?,
            "Hash-Algorithm" => {
                set_unique_nonempty_param(&mut hash_algorithm, "Hash-Algorithm", v)?;
            }
            _ => {
                return Err(CoreError::Forbidden {
                    message: "unexpected query parameter in signed URL".to_owned(),
                });
            }
        }
    }

    let base_with_v = match version_param {
        Some(v) => format!("{base}?v={v}"),
        None => base.to_owned(),
    };
    let params = SignedQueryParams {
        policy: policy.ok_or_else(|| CoreError::Forbidden {
            message: "missing Policy query parameter".to_owned(),
        })?,
        signature: signature.ok_or_else(|| CoreError::Forbidden {
            message: "missing Signature query parameter".to_owned(),
        })?,
        key_pair_id: key_pair_id.ok_or_else(|| CoreError::Forbidden {
            message: "missing Key-Pair-Id query parameter".to_owned(),
        })?,
        hash_algorithm: hash_algorithm.ok_or_else(|| CoreError::Forbidden {
            message: "missing Hash-Algorithm query parameter".to_owned(),
        })?,
    };
    assert_ne!(base_with_v, "");
    assert_ne!(params.policy, "");
    Ok((base_with_v, params))
}

#[derive(Deserialize)]
struct PolicyDocument {
    #[serde(rename = "Statement")]
    statement: Vec<PolicyStatement>,
}

#[derive(Deserialize)]
struct PolicyStatement {
    #[serde(rename = "Resource")]
    resource: String,
    #[serde(rename = "Condition")]
    condition: PolicyCondition,
}

#[derive(Deserialize)]
struct PolicyCondition {
    #[serde(rename = "DateLessThan")]
    date_less_than: DateLessThan,
}

#[derive(Deserialize)]
struct DateLessThan {
    #[serde(rename = "AWS:EpochTime")]
    aws_epoch_time: i64,
}

fn parse_and_check_policy(
    policy_bytes: &[u8],
    expected_resource: &str,
    now_utc: &Timestamp,
) -> Result<String, CoreError> {
    let doc: PolicyDocument =
        serde_json::from_slice(policy_bytes).map_err(|_| CoreError::Forbidden {
            message: "malformed CloudFront policy JSON".to_owned(),
        })?;
    if doc.statement.len() != 1 {
        return Err(CoreError::Forbidden {
            message: "CloudFront policy must contain exactly one Statement".to_owned(),
        });
    }
    let stmt = &doc.statement[0];
    if stmt.resource != expected_resource {
        return Err(CoreError::Forbidden {
            message: "CloudFront policy Resource does not match requested URL".to_owned(),
        });
    }
    if now_utc.unix_secs() >= stmt.condition.date_less_than.aws_epoch_time {
        return Err(CoreError::Forbidden {
            message: "CloudFront signed URL has expired".to_owned(),
        });
    }
    assert_eq!(stmt.resource, expected_resource);
    assert!(now_utc.unix_secs() < stmt.condition.date_less_than.aws_epoch_time);
    Ok(stmt.resource.clone())
}
