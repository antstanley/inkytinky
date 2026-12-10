/**
 * Pure client-side repository URL validation, forge metadata, and architecture display labels
 * mirroring `portal-core::repo_url` for instant feedback on `/projects/new` and project views.
 */

import { PROJECT_URL_BYTES_MAX } from '#lib/limits.ts';
import type { ProjectArchitecture, ProjectForge, ProjectStatus } from '#lib/schemas.ts';

/** Human-readable display labels for hardware platforms / compute architectures. */
export const ARCHITECTURE_LABELS: Readonly<Record<ProjectArchitecture, string>> = {
  cuda: 'CUDA',
  metal: 'Metal',
  cpu: 'CPU',
  vulkan: 'Vulkan',
  webgpu: 'WebGPU',
  rocm: 'ROCm',
  tpu: 'TPU',
  mlx: 'MLX',
  other: 'Other',
};

/** Human-readable display labels for supported Git hosting forges. */
export const FORGE_LABELS: Readonly<Record<ProjectForge, string>> = {
  github: 'GitHub',
  gitlab: 'GitLab',
  bitbucket: 'Bitbucket',
  tangled: 'Tangled',
};

/** Status presentation metadata pairing explicit icons, labels, and semantic tone. */
export const PROJECT_STATUS_META: Readonly<
  Record<
    ProjectStatus,
    {
      readonly glyph: string;
      readonly label: string;
      readonly tone: 'verified' | 'warning' | 'danger' | 'neutral';
    }
  >
> = {
  queued: { glyph: '▲', label: 'Queued for Stage-1 check', tone: 'warning' },
  verifying: { glyph: '▲', label: 'Verifying repo & hygiene', tone: 'warning' },
  assessing: { glyph: '▲', label: 'Assessing with nanus', tone: 'warning' },
  ready: { glyph: '✓', label: 'Assessed', tone: 'verified' },
  rejected: { glyph: '✕', label: 'Rejected', tone: 'danger' },
  failed: { glyph: '✕', label: 'Assessment failed', tone: 'danger' },
};

/** Parsed preview returned by [`parseClientRepoUrl`]. */
interface ClientRepoPreview {
  readonly forge: ProjectForge;
  readonly ownerPath: string;
  readonly repoName: string;
  readonly canonicalUrl: string;
  readonly slugPreview: string;
}

/** Result of client-side forge URL validation. */
export type RepoUrlValidation =
  | { readonly ok: true; readonly preview: ClientRepoPreview }
  | { readonly ok: false; readonly reason: string };

const GITLAB_SEGMENTS_MAX = 5;

/** Parses and validates a submitted HTTPS GitHub, GitLab, Bitbucket, or Tangled repository URL. */
export function parseClientRepoUrl(raw: string): RepoUrlValidation {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return { ok: false, reason: 'Enter an HTTPS repository URL.' };
  }
  if (trimmed.length > PROJECT_URL_BYTES_MAX) {
    return { ok: false, reason: `URL exceeds ${PROJECT_URL_BYTES_MAX} characters.` };
  }
  if (!trimmed.startsWith('https://')) {
    return { ok: false, reason: 'Repository URL must start with https://' };
  }
  if (/[?#\\\s]/.test(trimmed)) {
    return { ok: false, reason: 'Remove query strings, fragments, or spaces from the URL.' };
  }
  const rest = trimmed.slice('https://'.length);
  const slashIdx = rest.indexOf('/');
  if (slashIdx <= 0) {
    return { ok: false, reason: 'Include both owner/handle and repository name in the URL.' };
  }
  const authority = rest.slice(0, slashIdx).toLowerCase();
  if (authority.includes('@') || authority.includes(':')) {
    return { ok: false, reason: 'Do not include credentials or port numbers in the URL.' };
  }

  const resolvedForge = resolveForgeHost(authority);
  if (resolvedForge === null) {
    return {
      ok: false,
      reason:
        'Supported hosts: github.com, gitlab.com, bitbucket.org, tangled.org, and tangled.sh.',
    };
  }

  const rawPath = rest.slice(slashIdx + 1).replace(/\/+$/, '');
  const segments = rawPath.split('/').filter((s) => s.length > 0);
  if (rawPath.includes('//') || segments.some((s) => s === '.' || s === '..')) {
    return { ok: false, reason: 'Repository path contains invalid segments.' };
  }
  const validLen =
    resolvedForge.forge === 'gitlab'
      ? segments.length >= 2 && segments.length <= GITLAB_SEGMENTS_MAX
      : segments.length === 2;
  if (!validLen) {
    return { ok: false, reason: 'Point directly to the repository root (owner/repo).' };
  }

  const lastRaw = segments.at(-1) ?? '';
  const repoName = lastRaw.endsWith('.git') ? lastRaw.slice(0, -4) : lastRaw;
  if (repoName.length === 0) {
    return { ok: false, reason: 'Repository name cannot be empty.' };
  }
  const ownerParts = segments.slice(0, -1).map((s) => s.toLowerCase());
  const firstOwner = ownerParts[0] ?? '';
  const ownerPath =
    resolvedForge.forge === 'tangled'
      ? firstOwner.startsWith('@') || firstOwner.startsWith('did:')
        ? firstOwner
        : `@${firstOwner}`
      : ownerParts.join('/');

  const canonicalUrl = `https://${resolvedForge.host}/${ownerPath}/${repoName}`;
  const slugPreview = `${resolvedForge.forge}-${ownerPath}-${repoName}`
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');

  return {
    ok: true,
    preview: {
      forge: resolvedForge.forge,
      ownerPath,
      repoName,
      canonicalUrl,
      slugPreview,
    },
  };
}

function resolveForgeHost(
  host: string,
): { readonly forge: ProjectForge; readonly host: string } | null {
  switch (host) {
    case 'github.com':
      return { forge: 'github', host: 'github.com' };
    case 'gitlab.com':
      return { forge: 'gitlab', host: 'gitlab.com' };
    case 'bitbucket.org':
      return { forge: 'bitbucket', host: 'bitbucket.org' };
    case 'tangled.org':
    case 'tangled.sh':
      return { forge: 'tangled', host: 'tangled.org' };
    default:
      return null;
  }
}

/** Returns `true` when a project is still progressing through Stage 1 or Stage 2. */
export function isProjectInProgress(status: ProjectStatus): boolean {
  return status === 'queued' || status === 'verifying' || status === 'assessing';
}

/** Formats a curated kebab-case dimension key into a readable title when needed. */
export function formatDimensionKey(raw: string): string {
  return raw
    .split('-')
    .filter((part) => part.length > 0)
    .map((part) => `${part.slice(0, 1).toUpperCase()}${part.slice(1)}`)
    .join(' ');
}
