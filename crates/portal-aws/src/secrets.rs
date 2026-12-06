//! Secrets Manager adapter with bounded 300-second in-memory caching for RSA keys and `X-Origin-Verify`.

use std::sync::Arc;

use async_trait::async_trait;
use aws_sdk_secretsmanager::Client;
use portal_core::CoreError;
use portal_core::ports::{Clock, SigningKeyMaterial, SigningKeyProvider};
use portal_types::limits::SECRETS_CACHE_TTL_SECONDS;
use tokio::sync::RwLock;

use crate::AwsError;

struct CachedEntry<V> {
    value: V,
    expires_unix_secs: i64,
}

/// Secrets Manager-backed [`SigningKeyProvider`] caching secrets in Lambda RAM for `SECRETS_CACHE_TTL_SECONDS`.
pub struct CachedSecretsProvider<T> {
    client: Client,
    clock: Arc<T>,
    key_pair_id: String,
    signing_key_secret_arn: String,
    origin_verify_secret_arn: String,
    signing_key_cache: RwLock<Option<CachedEntry<SigningKeyMaterial>>>,
    origin_secret_cache: RwLock<Option<CachedEntry<String>>>,
}

impl<T: Clock> CachedSecretsProvider<T> {
    /// Constructs a validated `CachedSecretsProvider`.
    pub fn new(
        client: Client,
        clock: Arc<T>,
        key_pair_id: impl Into<String>,
        signing_key_secret_arn: impl Into<String>,
        origin_verify_secret_arn: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let key_id = key_pair_id.into();
        let signing_arn = signing_key_secret_arn.into();
        let origin_arn = origin_verify_secret_arn.into();
        if key_id.trim().is_empty() || signing_arn.trim().is_empty() || origin_arn.trim().is_empty()
        {
            return Err(CoreError::InvalidRequest {
                message: "Secrets Manager ARNs and key_pair_id must be non-empty".to_owned(),
            });
        }
        const { assert!(SECRETS_CACHE_TTL_SECONDS >= 1) };
        assert_ne!(key_id.trim(), "");
        Ok(Self {
            client,
            clock,
            key_pair_id: key_id,
            signing_key_secret_arn: signing_arn,
            origin_verify_secret_arn: origin_arn,
            signing_key_cache: RwLock::new(None),
            origin_secret_cache: RwLock::new(None),
        })
    }

    async fn fetch_secret_string(&self, arn: &str, label: &str) -> Result<String, CoreError> {
        assert_ne!(arn.trim(), "");
        let output = self
            .client
            .get_secret_value()
            .secret_id(arn)
            .send()
            .await
            .map_err(|err| {
                let status = err.raw_response().map(|raw| raw.status().as_u16());
                if matches!(status, Some(429 | 503)) {
                    AwsError::Throttled {
                        message: format!("Secrets Manager GetSecretValue({label}) throttled"),
                    }
                } else {
                    AwsError::Upstream {
                        message: format!("Secrets Manager GetSecretValue({label}) failed: {err}"),
                    }
                }
            })?;
        let secret = output
            .secret_string()
            .map(str::to_owned)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| CoreError::Internal {
                message: format!("Secrets Manager secret '{label}' has empty SecretString"),
            })?;
        assert_ne!(secret.trim(), "");
        Ok(secret)
    }
}

#[async_trait]
impl<T: Clock + 'static> SigningKeyProvider for CachedSecretsProvider<T> {
    async fn signing_key(&self) -> Result<SigningKeyMaterial, CoreError> {
        let now_secs = self.clock.now_utc().unix_secs();
        {
            let guard = self.signing_key_cache.read().await;
            if let Some(entry) = guard.as_ref()
                && now_secs < entry.expires_unix_secs
            {
                return Ok(entry.value.clone());
            }
        }

        let pem = self
            .fetch_secret_string(&self.signing_key_secret_arn, "signing_key")
            .await?;
        let material = SigningKeyMaterial {
            key_pair_id: self.key_pair_id.clone(),
            private_key_pem: pem,
        };
        let ttl = i64::try_from(SECRETS_CACHE_TTL_SECONDS).unwrap_or(300);
        let expires_unix_secs = now_secs.saturating_add(ttl);
        {
            let mut guard = self.signing_key_cache.write().await;
            *guard = Some(CachedEntry {
                value: material.clone(),
                expires_unix_secs,
            });
        }
        assert_ne!(material.key_pair_id, "");
        Ok(material)
    }

    async fn origin_verify_secret(&self) -> Result<String, CoreError> {
        let now_secs = self.clock.now_utc().unix_secs();
        {
            let guard = self.origin_secret_cache.read().await;
            if let Some(entry) = guard.as_ref()
                && now_secs < entry.expires_unix_secs
            {
                return Ok(entry.value.clone());
            }
        }

        let secret = self
            .fetch_secret_string(&self.origin_verify_secret_arn, "origin_verify")
            .await?;
        let ttl = i64::try_from(SECRETS_CACHE_TTL_SECONDS).unwrap_or(300);
        let expires_unix_secs = now_secs.saturating_add(ttl);
        {
            let mut guard = self.origin_secret_cache.write().await;
            *guard = Some(CachedEntry {
                value: secret.clone(),
                expires_unix_secs,
            });
        }
        assert_ne!(secret.trim(), "");
        Ok(secret)
    }
}
