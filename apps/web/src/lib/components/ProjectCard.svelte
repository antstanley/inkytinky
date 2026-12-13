<script lang="ts">
  import ArchitectureBadge from '#lib/components/ArchitectureBadge.svelte';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import { FORGE_LABELS, PROJECT_STATUS_META, formatDimensionKey } from '#lib/projects/url.ts';
  import type { ProjectSummary } from '#lib/schemas.ts';
  import { encodeCorpusRoutePath } from '#lib/search/helpers.ts';

  interface Props {
    readonly project: ProjectSummary;
  }

  let { project }: Props = $props();

  let statusMeta = $derived(PROJECT_STATUS_META[project.status]);
  let previewTags = $derived(
    Array.from(new Set([...project.techniques, ...project.methods])).slice(0, 5),
  );
</script>

<article class="project-card tone-{statusMeta.tone}">
  <div class="card-head">
    <div class="card-head-main">
      <div class="card-top">
        <span class="forge-tag">{FORGE_LABELS[project.forge]}</span>
        <span class="status-badge tone-{statusMeta.tone}">
          <span aria-hidden="true">{statusMeta.glyph}</span>
          {statusMeta.label}
        </span>
        {#if project.primary_language !== undefined}
          <span class="lang-meta">{project.primary_language}</span>
        {/if}
      </div>

      <h3 class="card-title">
        <a href="/projects/{encodeURIComponent(project.slug)}">{project.display_name}</a>
      </h3>

      {#if project.architectures.length > 0}
        <div class="arch-row" aria-label="Target architectures">
          {#each project.architectures as arch (arch)}
            <ArchitectureBadge architecture={arch} />
          {/each}
        </div>
      {/if}
    </div>

    <div class="card-avatar">
      <AsyncMascotArt seed={project.slug} variant="avatar" hideCaption />
    </div>
  </div>

  <p class="card-summary">
    {project.summary ?? 'Queued for automated code analysis and OKF v0.2 project page generation.'}
  </p>

  {#if previewTags.length > 0}
    <div class="tag-row" aria-label="Normalized techniques and methods">
      {#each previewTags as tag (tag)}
        <span class="tech-pill">{formatDimensionKey(tag)}</span>
      {/each}
    </div>
  {/if}

  <div class="card-actions">
    <a href="/projects/{encodeURIComponent(project.slug)}">Project page →</a>
    <a href={project.canonical_repo_url} target="_blank" rel="noopener noreferrer">Source repo ↗</a>
    {#if project.corpus_path !== undefined}
      <a href="/doc/{encodeCorpusRoutePath(project.corpus_path)}">OKF note</a>
    {/if}
  </div>
</article>

<style>
  .project-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .card-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }

  .card-head-main {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .card-avatar {
    flex-shrink: 0;
  }

  .card-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.74rem;
  }

  .forge-tag {
    padding: 1px 7px;
    background-color: var(--surface-elevated);
    border-radius: var(--radius-sm);
    color: var(--accent-parchment);
  }

  .status-badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .status-badge.tone-verified {
    color: var(--status-verified);
  }

  .status-badge.tone-warning {
    color: var(--status-warning);
  }

  .status-badge.tone-danger {
    color: var(--status-danger);
  }

  .status-badge.tone-neutral {
    color: var(--ink-secondary);
  }

  .lang-meta {
    margin-left: auto;
    color: var(--ink-muted);
  }

  .card-title {
    margin: 0;
    font-size: 1rem;
    font-weight: 600;
  }

  .card-title a {
    color: var(--ink-primary);
    text-decoration: none;
  }

  .card-title a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .arch-row,
  .tag-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .card-summary {
    margin: 0;
    font-size: 0.9rem;
    line-height: 1.55;
    color: var(--ink-secondary);
    flex: 1;
  }

  .tech-pill {
    padding: 2px 7px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--ink-secondary);
  }

  .card-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    padding-top: 6px;
    font-family: var(--font-mono);
    font-size: 0.8rem;
  }

  .card-actions a {
    text-decoration: none;
  }

  .card-actions a:hover {
    text-decoration: underline;
  }
</style>
