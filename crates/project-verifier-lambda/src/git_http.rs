//! Git Smart HTTP (`/info/refs?service=git-upload-pack`) repository inspector with DNS/IP SSRF
//! protection and bounded redirect verification.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use async_trait::async_trait;
use portal_core::CoreError;
use portal_core::ports::{RepoInspectResult, RepoInspector};
use portal_types::{AbsoluteUrl, GitCommitSha, ProjectForge};

const PROBE_TIMEOUT_SECONDS: u64 = 12;
const MAX_REDIRECT_HOPS: usize = 3;
const MAX_REFS_BODY_BYTES: usize = 524_288;
const NULL_GIT_OID: &str = "0000000000000000000000000000000000000000";
const USER_AGENT: &str = "inkytinky-verifier/0.1 (git-smart-http)";

/// Production non-LLM [`RepoInspector`] probing public repositories via Git Smart HTTP only.
#[derive(Debug, Default)]
pub struct GitSmartHttpInspector;

impl GitSmartHttpInspector {
    /// Constructs a hardened [`GitSmartHttpInspector`].
    pub fn new() -> Result<Self, CoreError> {
        Ok(Self)
    }

    fn build_pinned_client(host: &str, addrs: &[SocketAddr]) -> Result<reqwest::Client, CoreError> {
        assert_ne!(host, "");
        assert_ne!(addrs, []);
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(PROBE_TIMEOUT_SECONDS))
            .user_agent(USER_AGENT)
            .resolve_to_addrs(host, addrs)
            .build()
            .map_err(|err| CoreError::Internal {
                message: format!("failed constructing pinned HTTP probe client: {err}"),
            })
    }
}

#[async_trait]
impl RepoInspector for GitSmartHttpInspector {
    async fn inspect_remote(
        &self,
        clone_url: &AbsoluteUrl,
        forge: ProjectForge,
    ) -> Result<RepoInspectResult, CoreError> {
        let mut current_url = format!(
            "{}/info/refs?service=git-upload-pack",
            clone_url.as_str().trim_end_matches('/')
        );

        let mut hops: usize = 0;
        loop {
            let Some(host) = extract_https_host(&current_url) else {
                return Ok(RepoInspectResult::Rejected {
                    reason: "redirect escaped https:// scheme".to_owned(),
                });
            };
            if !is_allowed_probe_host(&host, forge) {
                return Ok(RepoInspectResult::Rejected {
                    reason: format!(
                        "host '{host}' is not permitted for forge {}",
                        forge.as_str()
                    ),
                });
            }
            let verified_addrs = match verify_host_public_ips(&host).await {
                Ok(addrs) => addrs,
                Err(reason) => return Ok(RepoInspectResult::Rejected { reason }),
            };
            let pinned_client = Self::build_pinned_client(&host, &verified_addrs)?;

            let mut resp = pinned_client
                .get(&current_url)
                .send()
                .await
                .map_err(|err| CoreError::Upstream {
                    message: format!("git smart HTTP probe failed: {err}"),
                })?;

            let status = resp.status();
            if status.is_redirection() {
                if hops >= MAX_REDIRECT_HOPS {
                    return Ok(RepoInspectResult::Rejected {
                        reason: "exceeded maximum HTTPS redirect hops".to_owned(),
                    });
                }
                let Some(loc) = resp.headers().get(reqwest::header::LOCATION) else {
                    return Ok(RepoInspectResult::Rejected {
                        reason: "redirect response missing Location header".to_owned(),
                    });
                };
                let Ok(raw_loc) = loc.to_str() else {
                    return Ok(RepoInspectResult::Rejected {
                        reason: "invalid redirect Location header".to_owned(),
                    });
                };
                let Some(next_url) = resolve_redirect_url(&current_url, raw_loc) else {
                    return Ok(RepoInspectResult::Rejected {
                        reason: "redirect target failed HTTPS URL validation".to_owned(),
                    });
                };
                current_url = next_url;
                hops = hops.saturating_add(1);
                continue;
            }

            if status.as_u16() == 401 || status.as_u16() == 403 || status.as_u16() == 404 {
                return Ok(RepoInspectResult::Rejected {
                    reason: format!(
                        "repository is private or unavailable over Git Smart HTTP (HTTP {})",
                        status.as_u16()
                    ),
                });
            }
            if !status.is_success() {
                return Err(CoreError::Upstream {
                    message: format!(
                        "unexpected HTTP {} from Git Smart HTTP endpoint",
                        status.as_u16()
                    ),
                });
            }

            let bounded = read_bounded_body(&mut resp, MAX_REFS_BODY_BYTES).await?;
            return Ok(parse_git_smart_http_refs(&bounded));
        }
    }
}

async fn read_bounded_body(
    resp: &mut reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, CoreError> {
    assert!(max_bytes > 0);
    let mut buf: Vec<u8> = Vec::with_capacity(max_bytes.min(16_384));
    while buf.len() < max_bytes {
        let Some(chunk) = resp.chunk().await.map_err(|err| CoreError::Upstream {
            message: format!("failed streaming Git Smart HTTP response body: {err}"),
        })?
        else {
            break;
        };
        let remaining = max_bytes.saturating_sub(buf.len());
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if take < chunk.len() {
            break;
        }
    }
    assert!(buf.len() <= max_bytes);
    Ok(buf)
}

/// Parses a Git Smart HTTP `git-upload-pack` pkt-line advertisement into `HEAD` commit SHA
/// and default branch name.
#[must_use]
pub fn parse_git_smart_http_refs(body: &[u8]) -> RepoInspectResult {
    let mut head_sha: Option<String> = None;
    let mut symref_branch: Option<String> = None;
    let mut branch_refs: Vec<(String, String)> = Vec::new();

    let mut cursor: usize = 0;
    while cursor.saturating_add(4) <= body.len() {
        let len_hex = &body[cursor..cursor.saturating_add(4)];
        let Ok(len_str) = std::str::from_utf8(len_hex) else {
            break;
        };
        let Ok(pkt_len) = usize::from_str_radix(len_str, 16) else {
            break;
        };
        if pkt_len == 0 {
            cursor = cursor.saturating_add(4);
            continue;
        }
        if pkt_len < 4 || cursor.saturating_add(pkt_len) > body.len() {
            break;
        }
        let payload = &body[cursor.saturating_add(4)..cursor.saturating_add(pkt_len)];
        cursor = cursor.saturating_add(pkt_len);

        let Ok(line) = std::str::from_utf8(payload) else {
            continue;
        };
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        let (ref_part, caps_part) = match trimmed.split_once('\0') {
            Some((left, right)) => (left, Some(right)),
            None => (trimmed, None),
        };
        if let Some(caps) = caps_part {
            for token in caps.split_whitespace() {
                if let Some(target) = token.strip_prefix("symref=HEAD:refs/heads/")
                    && !target.is_empty()
                {
                    symref_branch = Some(target.to_owned());
                }
            }
        }
        let Some((sha, ref_name)) = ref_part.split_once(' ') else {
            continue;
        };
        if ref_name == "HEAD" && sha.len() == 40 {
            head_sha = Some(sha.to_ascii_lowercase());
        } else if let Some(branch) = ref_name.strip_prefix("refs/heads/")
            && sha.len() == 40
        {
            branch_refs.push((branch.to_owned(), sha.to_ascii_lowercase()));
        }
    }

    let resolved_sha = head_sha.or_else(|| {
        symref_branch
            .as_deref()
            .and_then(|sym| branch_refs.iter().find(|(b, _)| b == sym))
            .or_else(|| {
                branch_refs
                    .iter()
                    .find(|(b, _)| b == "main" || b == "master")
            })
            .or_else(|| branch_refs.first())
            .map(|(_, sha)| sha.clone())
    });

    let Some(raw_sha) = resolved_sha else {
        return RepoInspectResult::Rejected {
            reason:
                "repository has no commits or did not return a valid Git Smart HTTP advertisement"
                    .to_owned(),
        };
    };
    if raw_sha == NULL_GIT_OID {
        return RepoInspectResult::Rejected {
            reason: "repository HEAD points to the null Git OID (no commits)".to_owned(),
        };
    }
    let Ok(commit_sha) = GitCommitSha::parse(raw_sha) else {
        return RepoInspectResult::Rejected {
            reason: "repository returned a malformed HEAD commit SHA".to_owned(),
        };
    };

    let default_branch = symref_branch
        .or_else(|| {
            branch_refs
                .iter()
                .find(|(_, sha)| sha == commit_sha.as_str())
                .map(|(b, _)| b.clone())
        })
        .unwrap_or_else(|| "main".to_owned());

    assert_eq!(commit_sha.as_str().len(), 40);
    assert_ne!(default_branch, "");
    RepoInspectResult::Reachable {
        default_branch,
        head_commit: commit_sha,
        repo_bytes: None,
    }
}

fn resolve_redirect_url(current_url: &str, location: &str) -> Option<String> {
    let base = reqwest::Url::parse(current_url).ok()?;
    let joined = base.join(location.trim()).ok()?;
    if joined.scheme() != "https" || !joined.username().is_empty() || joined.password().is_some() {
        return None;
    }
    if joined.port().is_some() {
        return None;
    }
    Some(joined.into())
}

fn extract_https_host(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.port().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return None;
    }
    Some(host)
}

fn is_allowed_probe_host(host: &str, forge: ProjectForge) -> bool {
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    match forge {
        ProjectForge::Github => host == "github.com",
        ProjectForge::Gitlab => host == "gitlab.com",
        ProjectForge::Bitbucket => host == "bitbucket.org",
        // Tangled redirects git smart HTTP from tangled.org / tangled.sh to public knot hosts.
        ProjectForge::Tangled => {
            host == "tangled.org"
                || host == "tangled.sh"
                || host.ends_with(".tangled.sh")
                || host.ends_with(".tangled.org")
        }
    }
}

async fn verify_host_public_ips(host: &str) -> Result<Vec<SocketAddr>, String> {
    let addrs = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| format!("DNS lookup failed for host '{host}'"))?;
    let mut verified: Vec<SocketAddr> = Vec::new();
    for sock in addrs {
        if !is_public_ip(sock.ip()) {
            return Err(format!("blocked non-public resolved IP for host '{host}'"));
        }
        verified.push(sock);
    }
    if verified.is_empty() {
        return Err(format!("host '{host}' resolved to zero IP addresses"));
    }
    Ok(verified)
}

/// Returns `true` strictly for globally routable public IPv4/IPv6 addresses (SSRF guard).
#[must_use]
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let is_this_network = a == 0;
    let is_cgnat = a == 100 && (64..=127).contains(&b);
    let is_ietf_protocol = a == 192 && b == 0 && c == 0;
    let is_benchmark = a == 198 && (18..=19).contains(&b);
    let is_reserved_high = a >= 240;
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_this_network
        || is_cgnat
        || is_ietf_protocol
        || is_benchmark
        || is_reserved_high)
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    let hextets = ip.segments();
    let first = hextets[0];
    let second = hextets[1];
    let is_unique_local = (first & 0xfe00) == 0xfc00;
    let is_link_local = (first & 0xffc0) == 0xfe80;
    let is_documentation = first == 0x2001 && second == 0x0db8;
    let is_teredo = first == 0x2001 && second == 0x0000;
    let is_6to4 = first == 0x2002;
    let is_nat64 = first == 0x0064
        && second == 0xff9b
        && hextets[2] == 0
        && hextets[3] == 0
        && hextets[4] == 0
        && hextets[5] == 0;
    let is_ipv4_compat = first == 0
        && second == 0
        && hextets[2] == 0
        && hextets[3] == 0
        && hextets[4] == 0
        && hextets[5] == 0;
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_unique_local
        || is_link_local
        || is_documentation
        || is_teredo
        || is_6to4
        || is_nat64
        || is_ipv4_compat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(line: &str) -> String {
        format!("{:04x}{line}", line.len().saturating_add(4))
    }

    #[test]
    fn parses_git_smart_http_pkt_lines() {
        let sha = "abcdef0123456789abcdef0123456789abcdef01";
        let payload = format!(
            "{}0000{}{}0000",
            pkt("# service=git-upload-pack\n"),
            pkt(&format!(
                "{sha} HEAD\0multi_ack symref=HEAD:refs/heads/main agent=git/2.45\n"
            )),
            pkt(&format!("{sha} refs/heads/main\n")),
        );
        let parsed = parse_git_smart_http_refs(payload.as_bytes());
        assert_eq!(
            parsed,
            RepoInspectResult::Reachable {
                default_branch: "main".to_owned(),
                head_commit: GitCommitSha::parse(sha).unwrap(),
                repo_bytes: None,
            }
        );
    }

    #[test]
    fn rejects_empty_advertisement_and_private_ssrf_ips() {
        let empty = format!("{}00000000", pkt("# service=git-upload-pack\n"));
        assert!(matches!(
            parse_git_smart_http_refs(empty.as_bytes()),
            RepoInspectResult::Rejected { .. }
        ));

        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(0, 1, 2, 3))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(240, 0, 0, 1))));
        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(140, 82, 121, 4))));

        // IPv4-mapped IPv6, ULA, NAT64, documentation, and IPv4-compatible must be blocked.
        let mapped_meta: Ipv6Addr = "::ffff:169.254.169.254".parse().unwrap();
        let mapped_pub: Ipv6Addr = "::ffff:140.82.121.4".parse().unwrap();
        let ula: Ipv6Addr = "fd00::1".parse().unwrap();
        let doc_v6: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let nat64: Ipv6Addr = "64:ff9b::10.0.0.1".parse().unwrap();
        assert!(!is_public_ip(IpAddr::V6(mapped_meta)));
        assert!(is_public_ip(IpAddr::V6(mapped_pub)));
        assert!(!is_public_ip(IpAddr::V6(ula)));
        assert!(!is_public_ip(IpAddr::V6(doc_v6)));
        assert!(!is_public_ip(IpAddr::V6(nat64)));
    }

    #[test]
    fn resolves_relative_redirects_and_rejects_null_oid_and_leading_dot_hosts() {
        let base = "https://github.com/org/old.git/info/refs?service=git-upload-pack";
        assert_eq!(
            resolve_redirect_url(base, "/org/new.git/info/refs?service=git-upload-pack").as_deref(),
            Some("https://github.com/org/new.git/info/refs?service=git-upload-pack")
        );
        assert!(resolve_redirect_url(base, "http://github.com/org/new.git").is_none());
        assert!(resolve_redirect_url(base, "https://github.com:8443/org/new.git").is_none());
        assert!(extract_https_host("https://.tangled.org/foo").is_none());
        assert!(!is_allowed_probe_host(
            ".tangled.org",
            ProjectForge::Tangled
        ));

        let null_head = format!(
            "{}0000{}0000",
            pkt("# service=git-upload-pack\n"),
            pkt(&format!("{NULL_GIT_OID} HEAD\n")),
        );
        assert!(matches!(
            parse_git_smart_http_refs(null_head.as_bytes()),
            RepoInspectResult::Rejected { .. }
        ));
    }
}
