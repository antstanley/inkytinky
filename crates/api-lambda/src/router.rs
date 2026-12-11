//! Thin HTTP router driving `portal-core` services with constant-time `X-Origin-Verify` checks.

use std::sync::Arc;

use http::{Method, StatusCode};
use lambda_http::{Body, Request, Response};
use percent_encoding::percent_decode_str;
use portal_core::ports::{
    Clock, CorpusStore, IndexStorage, ProjectQueue, ProjectStore, SigningKeyProvider,
};
use portal_core::presign_service::PresignService;
use portal_core::project_service::{ProjectListQuery, ProjectService};
use portal_core::status_service::StatusService;
use portal_core::{CoreError, constant_time_eq};
use portal_types::limits::{API_REQUEST_BODY_BYTES_MAX, PROJECT_SUBMIT_BODY_BYTES_MAX};
use portal_types::{
    CorpusPath, ErrorCode, ErrorEnvelope, HealthResponse, PresignRequest, ProjectArchitecture,
    ProjectForge, ProjectSlug, ProjectStatus, RawBatchPresignRequest, SubmitProjectRequest,
    VersionHint,
};
use serde::Serialize;
use tracing::{error, info, warn};

const ORIGIN_VERIFY_HEADER: &str = "x-origin-verify";
const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";
const NO_STORE_CACHE_CONTROL: &str = "no-store";

/// HTTP router wiring CloudFront origin verification, input parsing, and `portal-core` services.
pub struct ApiRouter<C, I, K, T, P, Q> {
    presign: PresignService<C, K, T>,
    status: StatusService<I, T>,
    projects: ProjectService<P, Q, T>,
    keys: Arc<K>,
    clock: Arc<T>,
    service_version: String,
}

impl<C, I, K, T, P, Q> ApiRouter<C, I, K, T, P, Q>
where
    C: CorpusStore + 'static,
    I: IndexStorage + 'static,
    K: SigningKeyProvider + 'static,
    T: Clock + 'static,
    P: ProjectStore + 'static,
    Q: ProjectQueue + 'static,
{
    /// Constructs an [`ApiRouter`] over injected hexagonal services.
    #[must_use]
    pub fn new(
        presign: PresignService<C, K, T>,
        status: StatusService<I, T>,
        projects: ProjectService<P, Q, T>,
        keys: Arc<K>,
        clock: Arc<T>,
        service_version: impl Into<String>,
    ) -> Self {
        let ver = service_version.into();
        assert_ne!(ver.trim(), "");
        Self {
            presign,
            status,
            projects,
            keys,
            clock,
            service_version: ver,
        }
    }

    /// Handles one inbound API Gateway HTTP API v2 request and returns a canonical JSON response.
    pub async fn handle(&self, req: &Request, request_id: &str) -> Response<Body> {
        let method = req.method().clone();
        let path = req.uri().path().to_owned();
        if let Err(err) = self.verify_origin_header(req).await {
            if matches!(err, CoreError::Forbidden { .. }) {
                warn!(request_id = %request_id, path = %path, "rejected request failing X-Origin-Verify");
            } else {
                error!(
                    request_id = %request_id,
                    path = %path,
                    code = %err.code().as_str(),
                    error = %err,
                    "origin verification dependency failed"
                );
            }
            return error_response(&err.to_envelope(), request_id);
        }

        if body_byte_len(req.body()) > API_REQUEST_BODY_BYTES_MAX {
            let env = ErrorEnvelope::new(
                ErrorCode::PayloadTooLarge,
                format!("request body exceeds {API_REQUEST_BODY_BYTES_MAX} byte limit"),
            );
            return error_response(&env, request_id);
        }

        let response = self.dispatch(req, &method, &path, request_id).await;
        info!(
            request_id = %request_id,
            method = %method,
            path = %path,
            status = response.status().as_u16(),
            "handled portal API request"
        );
        response
    }

    async fn dispatch(
        &self,
        req: &Request,
        method: &Method,
        path: &str,
        request_id: &str,
    ) -> Response<Body> {
        match path {
            "/api/v1/health" => self.route_health(method, request_id),
            "/api/v1/index/status" => self.route_status(method, request_id).await,
            "/api/v1/documents/presign" => self.route_presign(req, method, request_id).await,
            "/api/v1/projects" => self.route_projects(req, method, request_id).await,
            "/api/v1/projects/matrix" => self.route_projects_matrix(req, method, request_id).await,
            _ => {
                if let Some(raw_slug) = path.strip_prefix("/api/v1/projects/")
                    && !raw_slug.is_empty()
                    && !raw_slug.contains('/')
                {
                    return self
                        .route_project_detail(raw_slug, method, request_id)
                        .await;
                }
                let env = ErrorEnvelope::new(ErrorCode::NotFound, format!("unknown route: {path}"));
                error_response(&env, request_id)
            }
        }
    }

    async fn verify_origin_header(&self, req: &Request) -> Result<(), CoreError> {
        let expected = self.keys.origin_verify_secret().await?;
        let mut header_iter = req.headers().get_all(ORIGIN_VERIFY_HEADER).iter();
        let Some(raw_header) = header_iter.next() else {
            return Err(CoreError::Forbidden {
                message: "missing X-Origin-Verify header".to_owned(),
            });
        };
        if header_iter.next().is_some() {
            return Err(CoreError::Forbidden {
                message: "multiple X-Origin-Verify headers are forbidden".to_owned(),
            });
        }
        let Ok(provided) = raw_header.to_str() else {
            return Err(CoreError::Forbidden {
                message: "invalid X-Origin-Verify header encoding".to_owned(),
            });
        };
        if provided.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
            return Err(CoreError::Forbidden {
                message: "invalid X-Origin-Verify header".to_owned(),
            });
        }
        assert_ne!(provided, "");
        Ok(())
    }

    fn route_health(&self, method: &Method, request_id: &str) -> Response<Body> {
        if method != Method::GET {
            return method_not_allowed(method, request_id);
        }
        let body = HealthResponse::ok(self.service_version.clone(), self.clock.now_utc());
        json_response(StatusCode::OK, &body)
    }

    async fn route_status(&self, method: &Method, request_id: &str) -> Response<Body> {
        if method != Method::GET {
            return method_not_allowed(method, request_id);
        }
        match self.status.get_status().await {
            Ok(status) => json_response(StatusCode::OK, &status),
            Err(err) => core_error_response(&err, request_id, method, "/api/v1/index/status"),
        }
    }

    async fn route_presign(
        &self,
        req: &Request,
        method: &Method,
        request_id: &str,
    ) -> Response<Body> {
        match *method {
            Method::GET => self.handle_presign_get(req, request_id).await,
            Method::POST => self.handle_presign_post(req, request_id).await,
            _ => method_not_allowed(method, request_id),
        }
    }

    async fn route_projects(
        &self,
        req: &Request,
        method: &Method,
        request_id: &str,
    ) -> Response<Body> {
        match *method {
            Method::GET => self.handle_projects_list(req, request_id).await,
            Method::POST => self.handle_projects_submit(req, request_id).await,
            _ => method_not_allowed(method, request_id),
        }
    }

    async fn handle_projects_list(&self, req: &Request, request_id: &str) -> Response<Body> {
        let query = match parse_projects_query(req.uri().query()) {
            Ok(parsed) => parsed,
            Err(err) => {
                return core_error_response(&err, request_id, &Method::GET, "/api/v1/projects");
            }
        };
        match self.projects.list_projects(&query).await {
            Ok(resp) => json_response(StatusCode::OK, &resp),
            Err(err) => core_error_response(&err, request_id, &Method::GET, "/api/v1/projects"),
        }
    }

    async fn handle_projects_submit(&self, req: &Request, request_id: &str) -> Response<Body> {
        let raw_bytes = body_as_bytes(req.body());
        if raw_bytes.len() > PROJECT_SUBMIT_BODY_BYTES_MAX {
            let env = ErrorEnvelope::new(
                ErrorCode::PayloadTooLarge,
                format!(
                    "project submission body exceeds {PROJECT_SUBMIT_BODY_BYTES_MAX} byte limit"
                ),
            );
            return error_response(&env, request_id);
        }
        if raw_bytes.is_empty() {
            let env = ErrorEnvelope::new(ErrorCode::InvalidRequest, "empty JSON request body");
            return error_response(&env, request_id);
        }
        let submit_req: SubmitProjectRequest = match serde_json::from_slice(raw_bytes) {
            Ok(parsed) => parsed,
            Err(err) => {
                let env = ErrorEnvelope::new(
                    ErrorCode::InvalidRequest,
                    format!("malformed SubmitProjectRequest JSON: {err}"),
                );
                return error_response(&env, request_id);
            }
        };
        let client_hash = extract_hashed_client_id(req);
        match self
            .projects
            .submit_project(&submit_req, &client_hash)
            .await
        {
            Ok(resp) => json_response(StatusCode::ACCEPTED, &resp),
            Err(err) => core_error_response(&err, request_id, &Method::POST, "/api/v1/projects"),
        }
    }

    async fn route_projects_matrix(
        &self,
        req: &Request,
        method: &Method,
        request_id: &str,
    ) -> Response<Body> {
        if method != Method::GET {
            return method_not_allowed(method, request_id);
        }
        let arches = match parse_matrix_arch_query(req.uri().query()) {
            Ok(parsed) => parsed,
            Err(err) => {
                return core_error_response(&err, request_id, method, "/api/v1/projects/matrix");
            }
        };
        match self.projects.get_matrix(&arches).await {
            Ok(resp) => json_response(StatusCode::OK, &resp),
            Err(err) => core_error_response(&err, request_id, method, "/api/v1/projects/matrix"),
        }
    }

    async fn route_project_detail(
        &self,
        raw_slug: &str,
        method: &Method,
        request_id: &str,
    ) -> Response<Body> {
        if method != Method::GET {
            return method_not_allowed(method, request_id);
        }
        let decoded = match decode_path_segment(raw_slug) {
            Ok(val) => val,
            Err(err) => {
                return core_error_response(&err, request_id, method, "/api/v1/projects/{slug}");
            }
        };
        let slug = match ProjectSlug::parse(decoded) {
            Ok(parsed) => parsed,
            Err(err) => {
                let core_err = CoreError::from(err);
                return core_error_response(
                    &core_err,
                    request_id,
                    method,
                    "/api/v1/projects/{slug}",
                );
            }
        };
        match self.projects.get_project(&slug).await {
            Ok(resp) => json_response(StatusCode::OK, &resp),
            Err(err) => core_error_response(&err, request_id, method, "/api/v1/projects/{slug}"),
        }
    }

    async fn handle_presign_get(&self, req: &Request, request_id: &str) -> Response<Body> {
        let parsed = match parse_presign_query(req.uri().query()) {
            Ok(p) => p,
            Err(err) => {
                return core_error_response(
                    &err,
                    request_id,
                    &Method::GET,
                    "/api/v1/documents/presign",
                );
            }
        };
        match self.presign.presign_one(&parsed).await {
            Ok(resp) => json_response(StatusCode::OK, &resp),
            Err(err) => {
                core_error_response(&err, request_id, &Method::GET, "/api/v1/documents/presign")
            }
        }
    }

    async fn handle_presign_post(&self, req: &Request, request_id: &str) -> Response<Body> {
        let raw_bytes = body_as_bytes(req.body());
        if raw_bytes.is_empty() {
            let env = ErrorEnvelope::new(ErrorCode::InvalidRequest, "empty JSON request body");
            return error_response(&env, request_id);
        }
        let batch_req: RawBatchPresignRequest = match serde_json::from_slice(raw_bytes) {
            Ok(parsed) => parsed,
            Err(err) => {
                let env = ErrorEnvelope::new(
                    ErrorCode::InvalidRequest,
                    format!("malformed BatchPresignRequest JSON: {err}"),
                );
                return error_response(&env, request_id);
            }
        };
        match self.presign.presign_batch(&batch_req).await {
            Ok(resp) => json_response(StatusCode::OK, &resp),
            Err(err) => {
                core_error_response(&err, request_id, &Method::POST, "/api/v1/documents/presign")
            }
        }
    }
}

fn parse_projects_query(query: Option<&str>) -> Result<ProjectListQuery, CoreError> {
    let mut out = ProjectListQuery::default();
    let Some(raw_query) = query.filter(|q| !q.is_empty()) else {
        return Ok(out);
    };
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_query_component(raw_k)?;
        let val = decode_query_component(raw_v)?;
        match key.as_str() {
            "arch" => {
                out.architectures.extend(parse_arch_list(&val)?);
            }
            "forge" if !val.trim().is_empty() => {
                let forge =
                    ProjectForge::parse_str(&val).ok_or_else(|| CoreError::InvalidRequest {
                        message: format!("unsupported forge filter '{val}'"),
                    })?;
                out.forge = Some(forge);
            }
            "status" if !val.trim().is_empty() => {
                let status =
                    ProjectStatus::parse_str(&val).ok_or_else(|| CoreError::InvalidRequest {
                        message: format!("unsupported status filter '{val}'"),
                    })?;
                out.status = Some(status);
            }
            "q" => {
                if !val.trim().is_empty() {
                    out.q = Some(val);
                }
            }
            "forge" | "status" => {}
            other => {
                return Err(CoreError::InvalidRequest {
                    message: format!("unsupported query parameter '{other}'"),
                });
            }
        }
    }
    Ok(out)
}

fn parse_matrix_arch_query(query: Option<&str>) -> Result<Vec<ProjectArchitecture>, CoreError> {
    let mut arches = Vec::new();
    let Some(raw_query) = query.filter(|q| !q.is_empty()) else {
        return Ok(arches);
    };
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_query_component(raw_k)?;
        let val = decode_query_component(raw_v)?;
        if key == "arch" {
            arches.extend(parse_arch_list(&val)?);
        } else {
            return Err(CoreError::InvalidRequest {
                message: format!("unsupported query parameter '{key}'"),
            });
        }
    }
    Ok(arches)
}

fn parse_arch_list(raw: &str) -> Result<Vec<ProjectArchitecture>, CoreError> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let arch =
            ProjectArchitecture::parse_str(trimmed).ok_or_else(|| CoreError::InvalidRequest {
                message: format!("unsupported architecture filter '{trimmed}'"),
            })?;
        out.push(arch);
    }
    Ok(out)
}

fn extract_hashed_client_id(req: &Request) -> String {
    let viewer_ip = extract_cloudfront_viewer_ip(req)
        .or_else(|| extract_xff_viewer_ip(req))
        .unwrap_or("unknown-client");
    let digest = blake3::hash(viewer_ip.as_bytes()).to_hex();
    let short = digest.as_str()[..16].to_owned();
    assert_eq!(short.len(), 16);
    short
}

fn extract_cloudfront_viewer_ip(req: &Request) -> Option<&str> {
    let raw = req
        .headers()
        .get("cloudfront-viewer-address")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    // CloudFront formats IPv4 as `1.2.3.4:12345` and IPv6 as `[2001:db8::1]:12345` or `2001:db8::1:12345`.
    if let Some(bracketed) = raw.strip_prefix('[')
        && let Some((host, _)) = bracketed.split_once(']')
        && !host.is_empty()
    {
        return Some(host);
    }
    if let Some((host, port)) = raw.rsplit_once(':')
        && !host.is_empty()
        && !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(host);
    }
    Some(raw)
}

fn extract_xff_viewer_ip(req: &Request) -> Option<&str> {
    // Behind CloudFront -> API Gateway HTTP API v2, CloudFront appends the true viewer IP and API
    // Gateway appends CloudFront's edge IP. Taking the second-to-last entry resists client-spoofed
    // leading X-Forwarded-For values while still honoring single-entry local/test headers.
    let raw = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())?;
    let hops: Vec<&str> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    match hops.len() {
        0 => None,
        1 => Some(hops[0]),
        len => Some(hops[len.saturating_sub(2)]),
    }
}

fn parse_presign_query(query: Option<&str>) -> Result<PresignRequest, CoreError> {
    let Some(raw_query) = query.filter(|q| !q.is_empty()) else {
        return Err(CoreError::InvalidRequest {
            message: "missing required query parameter 'path'".to_owned(),
        });
    };
    let mut path_raw: Option<String> = None;
    let mut version_raw: Option<String> = None;

    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_query_component(raw_k)?;
        let val = decode_query_component(raw_v)?;
        match key.as_str() {
            "path" => {
                if path_raw.is_some() {
                    return Err(CoreError::InvalidRequest {
                        message: "duplicate query parameter 'path'".to_owned(),
                    });
                }
                path_raw = Some(val);
            }
            "v" => {
                if version_raw.is_some() {
                    return Err(CoreError::InvalidRequest {
                        message: "duplicate query parameter 'v'".to_owned(),
                    });
                }
                version_raw = Some(val);
            }
            other => {
                return Err(CoreError::InvalidRequest {
                    message: format!("unsupported query parameter '{other}'"),
                });
            }
        }
    }

    let path_str = path_raw.ok_or_else(|| CoreError::InvalidRequest {
        message: "missing required query parameter 'path'".to_owned(),
    })?;
    let path = CorpusPath::parse(path_str)?;
    let version_hint = match version_raw {
        Some(v) if !v.is_empty() => Some(VersionHint::parse(v)?),
        _ => None,
    };
    assert_ne!(path.as_str(), "");
    Ok(PresignRequest { path, version_hint })
}

fn decode_path_segment(raw: &str) -> Result<String, CoreError> {
    percent_decode_str(raw)
        .decode_utf8()
        .map(std::borrow::Cow::into_owned)
        .map_err(|_| CoreError::InvalidRequest {
            message: "path segment contains invalid UTF-8 percent-encoding".to_owned(),
        })
}

fn decode_query_component(raw: &str) -> Result<String, CoreError> {
    let replaced = raw.replace('+', " ");
    percent_decode_str(&replaced)
        .decode_utf8()
        .map(std::borrow::Cow::into_owned)
        .map_err(|_| CoreError::InvalidRequest {
            message: "query parameter contains invalid UTF-8 percent-encoding".to_owned(),
        })
}

fn body_as_bytes(body: &Body) -> &[u8] {
    match body {
        Body::Empty => &[][..],
        Body::Text(s) => s.as_bytes(),
        Body::Binary(b) => b.as_slice(),
    }
}

fn body_byte_len(body: &Body) -> usize {
    body_as_bytes(body).len()
}

fn method_not_allowed(method: &Method, request_id: &str) -> Response<Body> {
    let env = ErrorEnvelope::new(
        ErrorCode::MethodNotAllowed,
        format!("HTTP method {method} not allowed on this route"),
    );
    error_response(&env, request_id)
}

fn core_error_response(
    err: &CoreError,
    request_id: &str,
    method: &Method,
    path: &str,
) -> Response<Body> {
    match err {
        CoreError::Upstream { .. } | CoreError::Internal { .. } => {
            error!(
                request_id = %request_id,
                method = %method,
                path = %path,
                code = %err.code().as_str(),
                error = %err,
                "portal API request failed with server or upstream error"
            );
        }
        CoreError::RateLimited { .. } | CoreError::Conflict { .. } => {
            warn!(
                request_id = %request_id,
                method = %method,
                path = %path,
                code = %err.code().as_str(),
                error = %err,
                "portal API request failed with transient upstream condition"
            );
        }
        CoreError::InvalidRequest { .. }
        | CoreError::InvalidPath { .. }
        | CoreError::NotFound { .. }
        | CoreError::Forbidden { .. }
        | CoreError::IndexNotReady { .. }
        | CoreError::ProjectAlreadyExists { .. } => {}
    }
    error_response(&err.to_envelope(), request_id)
}

fn error_response(envelope: &ErrorEnvelope, request_id: &str) -> Response<Body> {
    let status = StatusCode::from_u16(envelope.code.http_status())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let with_id = envelope.clone().with_request_id(request_id);
    assert_eq!(with_id.code, envelope.code);
    json_response(status, &with_id)
}

fn json_response<T: Serialize>(status: StatusCode, payload: &T) -> Response<Body> {
    let body = serde_json::to_string(payload).unwrap_or_else(|_| {
        r#"{"code":"internal_error","message":"failed serializing response"}"#.to_owned()
    });
    assert_ne!(body, "");
    Response::builder()
        .status(status)
        .header("content-type", JSON_CONTENT_TYPE)
        .header("cache-control", NO_STORE_CACHE_CONTROL)
        .body(Body::Text(body))
        .unwrap_or_else(|_| Response::new(Body::Empty))
}
