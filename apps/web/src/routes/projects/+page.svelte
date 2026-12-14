<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import * as v from 'valibot';
  import { listProjects } from '#lib/api/client.ts';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import ProjectCard from '#lib/components/ProjectCard.svelte';
  import { ARCHITECTURE_LABELS, FORGE_LABELS } from '#lib/projects/url.ts';
  import {
    type ProjectArchitecture,
    ProjectArchitectureSchema,
    type ProjectForge,
    ProjectForgeSchema,
    type ProjectListResponse,
    type ProjectStatus,
    ProjectStatusSchema,
  } from '#lib/schemas.ts';
  import type { PageProps } from './$types';

  let { data }: PageProps = $props();

  const FORGES: readonly ProjectForge[] = ['github', 'gitlab', 'bitbucket', 'tangled'];
  const STATUSES: readonly ProjectStatus[] = [
    'ready',
    'assessing',
    'verifying',
    'queued',
    'rejected',
    'failed',
  ];

  let clientResponse = $state<ProjectListResponse | null>(null);
  let clientFilterKey = $state<string | null>(null);
  let clientError = $state<string | null>(null);
  let loading = $state(false);
  let searchDraft = $state('');

  let selectedArch = $derived.by((): ProjectArchitecture | null => {
    const raw = page.url.searchParams.get('arch');
    if (raw === null) {
      return null;
    }
    const parsed = v.safeParse(ProjectArchitectureSchema, raw.trim().toLowerCase());
    return parsed.success ? parsed.output : null;
  });

  let selectedForge = $derived.by((): ProjectForge | null => {
    const raw = page.url.searchParams.get('forge');
    if (raw === null) {
      return null;
    }
    const parsed = v.safeParse(ProjectForgeSchema, raw.trim().toLowerCase());
    return parsed.success ? parsed.output : null;
  });

  let selectedStatus = $derived.by((): ProjectStatus | null => {
    const raw = page.url.searchParams.get('status');
    if (raw === null) {
      return null;
    }
    const parsed = v.safeParse(ProjectStatusSchema, raw.trim().toLowerCase());
    return parsed.success ? parsed.output : null;
  });

  let activeQuery = $derived((page.url.searchParams.get('q') ?? '').trim());
  let filterKey = $derived(
    [selectedArch ?? '', selectedForge ?? '', selectedStatus ?? '', activeQuery].join('|'),
  );

  let response = $derived(
    clientResponse !== null && clientFilterKey === filterKey
      ? clientResponse
      : filterKey === data.initialFilterKey
        ? data.initialResponse
        : clientResponse,
  );
  let errorMessage = $derived(
    clientError !== null
      ? clientError
      : filterKey === data.initialFilterKey
        ? data.initialError
        : null,
  );

  $effect(() => {
    searchDraft = activeQuery;
  });

  $effect(() => {
    const currentKey = filterKey;
    if (
      currentKey === data.initialFilterKey &&
      (data.initialResponse !== null || data.initialError !== null)
    ) {
      clientError = null;
      loading = false;
      return;
    }

    const controller = new AbortController();
    loading = true;
    clientError = null;

    const filters = {
      ...(selectedArch !== null ? { architectures: [selectedArch] } : {}),
      ...(selectedForge !== null ? { forge: selectedForge } : {}),
      ...(selectedStatus !== null ? { status: selectedStatus } : {}),
      ...(activeQuery.length > 0 ? { q: activeQuery } : {}),
    };

    void listProjects(filters, { signal: controller.signal }).then((res) => {
      if (controller.signal.aborted) {
        return;
      }
      if (res.ok) {
        clientResponse = res.value;
        clientFilterKey = currentKey;
        clientError = null;
      } else {
        clientError = res.error.message;
      }
      loading = false;
    });

    return () => {
      controller.abort();
    };
  });

  function updateParam(key: string, value: string | null): void {
    const url = new URL(page.url.href);
    if (value === null || value.trim().length === 0) {
      url.searchParams.delete(key);
    } else {
      url.searchParams.set(key, value.trim());
    }
    void goto(`${url.pathname}${url.search}`, { replaceState: true });
  }

  function handleSearchSubmit(event: SubmitEvent): void {
    event.preventDefault();
    updateParam('q', searchDraft);
  }

  function resetFilters(): void {
    searchDraft = '';
    void goto('/projects', { replaceState: true });
  }
</script>

<OpenGraphHead preset="projects" />

<div class="projects-page">
  <header class="page-header">
    <div class="header-copy">
      <div>
        <p class="eyebrow" aria-hidden="true">├─ INKLING 2 MINI ECOSYSTEM DIRECTORY</p>
        <h1 class="page-title">Projects</h1>
        <p class="page-subtitle">
          Inference engines, kernel optimizations, KV-cache runtimes, and tools built for Inkling 2
          Mini — automatically assessed with <code>nanus</code> into OKF v0.2 corpus notes.
        </p>
      </div>
      <div class="header-actions">
        <a class="add-btn" href="/projects/new">+ Add project</a>
      </div>
    </div>
    <div class="header-art">
      <AsyncMascotArt mascotId="lagos" variant="compact" />
    </div>
  </header>

  <section class="filter-panel" aria-label="Filter projects">
    <form class="filter-search" onsubmit={handleSearchSubmit}>
      <label class="sr-only" for="projects-filter-input">Filter projects by name or technique</label>
      <input
        id="projects-filter-input"
        type="search"
        bind:value={searchDraft}
        placeholder="Filter by name, summary, technique, or method…"
      />
      <button type="submit" class="search-btn">Filter</button>
    </form>

    <div class="filter-row">
      <div class="chip-group" role="group" aria-label="Architecture filter">
        <span class="group-label">Architecture:</span>
        <button
          type="button"
          class="chip"
          aria-pressed={selectedArch === null}
          onclick={() => updateParam('arch', null)}
        >
          All
        </button>
        {#if response !== null}
          {#each response.architectures as entry (entry.architecture)}
            <button
              type="button"
              class="chip"
              aria-pressed={selectedArch === entry.architecture}
              onclick={() => updateParam('arch', entry.architecture)}
            >
              {ARCHITECTURE_LABELS[entry.architecture]}
              <span class="chip-count">{entry.count}</span>
            </button>
          {/each}
        {/if}
      </div>

      <div class="select-group">
        <label class="select-label">
          <span>Forge</span>
          <select
            value={selectedForge ?? ''}
            onchange={(e) => updateParam('forge', e.currentTarget.value || null)}
          >
            <option value="">All forges</option>
            {#each FORGES as forge (forge)}
              <option value={forge}>{FORGE_LABELS[forge]}</option>
            {/each}
          </select>
        </label>

        <label class="select-label">
          <span>Status</span>
          <select
            value={selectedStatus ?? ''}
            onchange={(e) => updateParam('status', e.currentTarget.value || null)}
          >
            <option value="">All statuses</option>
            {#each STATUSES as status (status)}
              <option value={status}>{status}</option>
            {/each}
          </select>
        </label>
      </div>
    </div>
  </section>

  {#if loading && response === null}
    <div class="status-box" role="status" aria-live="polite">Loading tracked projects…</div>
  {:else if errorMessage !== null}
    <div class="status-box error" role="alert">
      Failed to load projects: {errorMessage}
    </div>
  {:else if response === null || response.projects.length === 0}
    <div class="status-box">
      <p>No projects match the current filters.</p>
      <div class="empty-actions">
        <button type="button" class="chip" onclick={resetFilters}>Reset filters</button>
        <a class="add-btn" href="/projects/new">+ Add a project</a>
      </div>
    </div>
  {:else}
    <div class="results-meta" aria-live="polite">
      Showing <strong>{response.projects.length}</strong> project{response.projects.length === 1 ? '' : 's'}
      · <a href="/{selectedArch !== null ? `?arch=${selectedArch}` : ''}">View ecosystem matrix →</a>
    </div>

    <div class="projects-grid">
      {#each response.projects as project (project.slug)}
        <ProjectCard {project} />
      {/each}
    </div>
  {/if}
</div>

<style>
  .projects-page {
    display: flex;
    flex-direction: column;
    gap: 24px;
  }

  .page-header {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 18px 24px;
    align-items: center;
  }

  .header-copy {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }

  .header-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .header-art {
    justify-self: end;
  }

  @media (max-width: 820px) {
    .page-header {
      grid-template-columns: 1fr;
    }

    .header-art {
      justify-self: center;
    }
  }

  .eyebrow {
    margin: 0 0 6px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    letter-spacing: 0.1em;
    color: var(--accent-primary);
  }

  .page-title {
    margin: 0;
    font-size: clamp(1.5rem, 2.5vw, 2.125rem);
    font-weight: 700;
  }

  .page-subtitle {
    margin: 8px 0 0;
    max-width: 70ch;
    color: var(--ink-secondary);
    font-size: 0.95rem;
  }

  .add-btn {
    display: inline-flex;
    align-items: center;
    min-height: 40px;
    padding: 6px 14px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.84rem;
    font-weight: 500;
    color: var(--ink-primary);
    text-decoration: none;
    white-space: nowrap;
  }

  .add-btn:hover {
    background-color: var(--surface-hover);
    color: var(--accent-bright);
  }

  .filter-panel {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .filter-search {
    display: flex;
    gap: 8px;
  }

  .filter-search input {
    flex: 1;
    min-height: 40px;
    padding: 6px 12px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
  }

  .search-btn {
    min-height: 40px;
    padding: 6px 14px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }

  .search-btn:hover {
    background-color: var(--surface-hover);
  }

  .filter-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .chip-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .group-label {
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-muted);
    margin-right: 4px;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 34px;
    padding: 3px 10px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-secondary);
    cursor: pointer;
  }

  .chip[aria-pressed='true'] {
    background-color: var(--surface-accent-subtle);
    border-color: var(--accent-primary);
    color: var(--ink-primary);
  }

  .chip-count {
    font-size: 0.7rem;
    color: var(--ink-muted);
  }

  .select-group {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .select-label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-muted);
  }

  .select-label select {
    min-height: 34px;
    padding: 3px 8px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
  }

  .results-meta {
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-secondary);
  }

  .projects-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 14px;
  }

  .status-box {
    padding: 18px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.85rem;
    color: var(--ink-secondary);
  }

  .status-box.error {
    color: var(--status-danger);
  }

  .empty-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 10px;
  }

  @media (max-width: 1024px) {
    .projects-grid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  @media (max-width: 680px) {
    .projects-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
