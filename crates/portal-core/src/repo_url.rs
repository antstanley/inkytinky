//! Strict HTTPS repository URL parsing, forge canonicalization, and deterministic
//! [`ProjectSlug`] derivation for `GitHub`, `GitLab`, Bitbucket, and Tangled.

use portal_types::limits::{PROJECT_SLUG_BYTES_MAX, PROJECT_SLUG_BYTES_MIN, PROJECT_URL_BYTES_MAX};
use portal_types::{AbsoluteUrl, ProjectForge, ProjectSlug};

use crate::CoreError;

const GITLAB_PATH_SEGMENTS_MAX: usize = 5;
const SLUG_HASH_HEX_LEN: usize = 8;

/// Validated and canonicalized repository target derived from a submitted URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRepoUrl {
    /// Allowlisted Git hosting forge.
    pub forge: ProjectForge,
    /// Normalized owner or nested group path (preserving Tangled `@` prefix when present).
    pub owner_path: String,
    /// Repository name without `.git` suffix.
    pub repo_name: String,
    /// Canonical HTTPS forge repository URL without trailing slash or `.git`.
    pub canonical_repo_url: AbsoluteUrl,
    /// Canonical HTTPS Git Smart HTTP clone URL.
    pub clone_url: AbsoluteUrl,
    /// Deterministic URL-safe project slug.
    pub slug: ProjectSlug,
    /// Initial human-readable display name (`<repo_name>`).
    pub initial_display_name: String,
}

/// Parses and canonicalizes an untrusted repository URL restricted to `GitHub`, `GitLab`,
/// Bitbucket, and Tangled over HTTPS.
pub fn parse_repo_url(raw: &str) -> Result<ParsedRepoUrl, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > PROJECT_URL_BYTES_MAX {
        return Err(invalid_url(
            "repository URL must be between 1 and 512 bytes",
        ));
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(invalid_url(
            "repository URL must not contain whitespace or control characters",
        ));
    }
    let Some(after_scheme) = trimmed.strip_prefix("https://") else {
        return Err(invalid_url("repository URL must use the https:// scheme"));
    };
    if after_scheme.contains('?') || after_scheme.contains('#') || after_scheme.contains('\\') {
        return Err(invalid_url(
            "repository URL must not include query strings, fragments, or backslashes",
        ));
    }

    let Some((authority, raw_path)) = after_scheme.split_once('/') else {
        return Err(invalid_url(
            "repository URL must include an owner and repository path",
        ));
    };
    if authority.contains('@') || authority.contains(':') {
        return Err(invalid_url(
            "repository URL authority must not contain credentials or explicit ports",
        ));
    }
    let host_lower = authority.to_ascii_lowercase();
    let (forge, canonical_host) = match host_lower.as_str() {
        "github.com" => (ProjectForge::Github, "github.com"),
        "gitlab.com" => (ProjectForge::Gitlab, "gitlab.com"),
        "bitbucket.org" => (ProjectForge::Bitbucket, "bitbucket.org"),
        "tangled.org" | "tangled.sh" => (ProjectForge::Tangled, "tangled.org"),
        _ => {
            return Err(invalid_url(
                "unsupported host; allowed hosts are github.com, gitlab.com, bitbucket.org, tangled.org, and tangled.sh",
            ));
        }
    };

    let segments = parse_path_segments(raw_path, forge)?;
    let (owner_path, repo_name) = split_owner_and_repo(&segments, forge)?;
    let canonical_str = format!("https://{canonical_host}/{owner_path}/{repo_name}");
    let clone_str = match forge {
        ProjectForge::Tangled => canonical_str.clone(),
        ProjectForge::Github | ProjectForge::Gitlab | ProjectForge::Bitbucket => {
            format!("{canonical_str}.git")
        }
    };

    let canonical_repo_url = AbsoluteUrl::parse(canonical_str)?;
    let clone_url = AbsoluteUrl::parse(clone_str)?;
    let slug = derive_project_slug(forge, &owner_path, &repo_name)?;

    assert!(canonical_repo_url.as_str().starts_with("https://"));
    assert!(slug.as_str().len() >= PROJECT_SLUG_BYTES_MIN);
    Ok(ParsedRepoUrl {
        forge,
        owner_path,
        initial_display_name: repo_name.clone(),
        repo_name,
        canonical_repo_url,
        clone_url,
        slug,
    })
}

fn parse_path_segments(raw_path: &str, forge: ProjectForge) -> Result<Vec<String>, CoreError> {
    let trimmed = raw_path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains("//") {
        return Err(invalid_url(
            "repository path must not be empty or contain empty segments",
        ));
    }
    let mut segments: Vec<String> = Vec::new();
    for raw_seg in trimmed.split('/') {
        if raw_seg.is_empty() || raw_seg == "." || raw_seg == ".." {
            return Err(invalid_url(
                "repository path contains invalid traversal segment",
            ));
        }
        segments.push(raw_seg.to_owned());
    }

    let valid_count = match forge {
        ProjectForge::Github | ProjectForge::Bitbucket | ProjectForge::Tangled => {
            segments.len() == 2
        }
        ProjectForge::Gitlab => segments.len() >= 2 && segments.len() <= GITLAB_PATH_SEGMENTS_MAX,
    };
    if !valid_count {
        return Err(invalid_url(
            "repository URL must point directly to a repository root (owner/repo)",
        ));
    }

    if let Some(last) = segments.last_mut()
        && let Some(stripped) = last.strip_suffix(".git")
    {
        *last = stripped.to_owned();
    }
    for (idx, seg) in segments.iter().enumerate() {
        let is_tangled_owner = forge == ProjectForge::Tangled && idx == 0;
        validate_segment(seg, is_tangled_owner)?;
    }
    assert!(segments.len() >= 2);
    assert_ne!(segments[0], "");
    Ok(segments)
}

fn validate_segment(seg: &str, allow_tangled_prefix: bool) -> Result<(), CoreError> {
    if seg.is_empty() || seg.len() > 100 || seg == "." || seg == ".." {
        return Err(invalid_url("repository path segment is empty or too long"));
    }
    let check_slice = if allow_tangled_prefix {
        seg.strip_prefix('@').unwrap_or(seg)
    } else {
        seg
    };
    if check_slice.is_empty() {
        return Err(invalid_url("repository owner handle must not be empty"));
    }
    let allowed = check_slice.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || b == b'-'
            || b == b'_'
            || b == b'.'
            || (allow_tangled_prefix && b == b':')
    });
    if !allowed {
        return Err(invalid_url(
            "repository path contains unsupported characters",
        ));
    }
    Ok(())
}

fn split_owner_and_repo(
    segments: &[String],
    forge: ProjectForge,
) -> Result<(String, String), CoreError> {
    assert!(segments.len() >= 2);
    let last_idx = segments.len().saturating_sub(1);
    let repo_name = segments[last_idx].clone();
    let owner_parts = &segments[..last_idx];
    let owner_path = match forge {
        ProjectForge::Tangled => {
            let raw_owner = owner_parts[0].to_ascii_lowercase();
            if raw_owner.starts_with("did:") || raw_owner.starts_with('@') {
                raw_owner
            } else {
                format!("@{raw_owner}")
            }
        }
        ProjectForge::Github | ProjectForge::Gitlab | ProjectForge::Bitbucket => owner_parts
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join("/"),
    };
    if owner_path.is_empty() || repo_name.is_empty() {
        return Err(invalid_url("owner and repository name must be non-empty"));
    }
    assert_ne!(owner_path, "");
    assert_ne!(repo_name, "");
    Ok((owner_path, repo_name))
}

fn derive_project_slug(
    forge: ProjectForge,
    owner_path: &str,
    repo_name: &str,
) -> Result<ProjectSlug, CoreError> {
    let raw = format!(
        "{}-{}-{}",
        forge.as_str(),
        sanitize_slug_part(owner_path),
        sanitize_slug_part(repo_name)
    );
    let collapsed = collapse_hyphens(&raw);
    let candidate = if collapsed.len() <= PROJECT_SLUG_BYTES_MAX {
        collapsed
    } else {
        let digest = blake3::hash(
            format!(
                "{}/{}/{}",
                forge.as_str(),
                owner_path,
                repo_name.to_ascii_lowercase()
            )
            .as_bytes(),
        )
        .to_hex();
        let hash_suffix = &digest.as_str()[..SLUG_HASH_HEX_LEN];
        let prefix_cap = PROJECT_SLUG_BYTES_MAX
            .saturating_sub(SLUG_HASH_HEX_LEN)
            .saturating_sub(1);
        let prefix = collapsed[..prefix_cap].trim_end_matches('-');
        format!("{prefix}-{hash_suffix}")
    };
    let slug = ProjectSlug::parse(candidate)?;
    assert!(slug.as_str().starts_with(forge.as_str()));
    assert!(slug.as_str().len() <= PROJECT_SLUG_BYTES_MAX);
    Ok(slug)
}

fn sanitize_slug_part(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
        } else {
            out.push('-');
        }
    }
    out
}

fn collapse_hyphens(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_hyphen = true;
    for ch in raw.chars() {
        if ch == '-' {
            if !prev_hyphen {
                out.push('-');
                prev_hyphen = true;
            }
        } else {
            out.push(ch);
            prev_hyphen = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn invalid_url(msg: &str) -> CoreError {
    CoreError::InvalidRequest {
        message: msg.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_all_four_allowlisted_forges() {
        let gh = parse_repo_url("https://github.com/antstanley/inky-lambda/").unwrap();
        assert_eq!(gh.forge, ProjectForge::Github);
        assert_eq!(
            gh.canonical_repo_url.as_str(),
            "https://github.com/antstanley/inky-lambda"
        );
        assert_eq!(
            gh.clone_url.as_str(),
            "https://github.com/antstanley/inky-lambda.git"
        );
        assert_eq!(gh.slug.as_str(), "github-antstanley-inky-lambda");

        let gl = parse_repo_url("https://gitlab.com/group/sub/Inkling.git").unwrap();
        assert_eq!(gl.forge, ProjectForge::Gitlab);
        assert_eq!(
            gl.canonical_repo_url.as_str(),
            "https://gitlab.com/group/sub/Inkling"
        );
        assert_eq!(gl.slug.as_str(), "gitlab-group-sub-inkling");

        let bb = parse_repo_url("https://bitbucket.org/Team/Inky-Kernel.git").unwrap();
        assert_eq!(bb.forge, ProjectForge::Bitbucket);
        assert_eq!(bb.slug.as_str(), "bitbucket-team-inky-kernel");

        let tg_sh = parse_repo_url("https://tangled.sh/@alice.bsky.social/inky-metal").unwrap();
        let tg_org = parse_repo_url("https://tangled.org/@alice.bsky.social/inky-metal").unwrap();
        assert_eq!(tg_sh.forge, ProjectForge::Tangled);
        assert_eq!(tg_sh.canonical_repo_url, tg_org.canonical_repo_url);
        assert_eq!(
            tg_sh.clone_url.as_str(),
            "https://tangled.org/@alice.bsky.social/inky-metal"
        );
        assert_eq!(tg_sh.slug, tg_org.slug);
    }

    #[test]
    fn long_slugs_are_case_insensitive_for_repo_dedup() {
        let long_owner = "a".repeat(60);
        let long_repo_upper = format!("Inkling-{}", "B".repeat(70));
        let long_repo_lower = long_repo_upper.to_ascii_lowercase();
        let upper = parse_repo_url(&format!(
            "https://github.com/{long_owner}/{long_repo_upper}"
        ))
        .unwrap();
        let lower = parse_repo_url(&format!(
            "https://github.com/{long_owner}/{long_repo_lower}"
        ))
        .unwrap();
        assert_eq!(upper.slug, lower.slug);
        assert!(upper.slug.as_str().len() <= PROJECT_SLUG_BYTES_MAX);
    }

    #[test]
    fn rejects_unsafe_or_disallowed_urls() {
        for bad in [
            "",
            "http://github.com/antstanley/inky-lambda",
            "ssh://git@github.com/antstanley/inky-lambda.git",
            "git@github.com:antstanley/inky-lambda.git",
            "file:///etc/passwd",
            "https://user:pass@github.com/antstanley/inky-lambda",
            "https://github.com:443/antstanley/inky-lambda",
            "https://github.com.evil.com/antstanley/inky-lambda",
            "https://github.com/antstanley/inky-lambda?tab=readme",
            "https://github.com/antstanley/inky-lambda#section",
            "https://github.com/antstanley/inky-lambda/tree/main",
            "https://github.com/antstanley/../secret",
            "https://github.com/onlyowner",
            "https://example.com/foo/bar",
        ] {
            assert!(parse_repo_url(bad).is_err(), "should reject: {bad}");
        }
    }

    proptest! {
        #[test]
        fn slug_is_always_valid_and_bounded(
            owner in "[a-zA-Z0-9][a-zA-Z0-9._-]{1,40}",
            repo in "[a-zA-Z0-9][a-zA-Z0-9._-]{1,60}",
        ) {
            let url = format!("https://github.com/{owner}/{repo}");
            if let Ok(parsed) = parse_repo_url(&url) {
                prop_assert!(parsed.slug.as_str().len() >= PROJECT_SLUG_BYTES_MIN);
                prop_assert!(parsed.slug.as_str().len() <= PROJECT_SLUG_BYTES_MAX);
                prop_assert!(parsed.canonical_repo_url.as_str().starts_with("https://github.com/"));
            }
        }
    }
}
