<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import * as v from 'valibot';
  import { getProjectMatrix } from '#lib/api/client.ts';
  import ArchitectureBadge from '#lib/components/ArchitectureBadge.svelte';
  import { ARCHITECTURE_LABELS } from '#lib/projects/url.ts';
  import {
    type MatrixDimensionKind,
    type ProjectArchitecture,
    ProjectArchitectureSchema,
    type ProjectMatrixResponse,
  } from '#lib/schemas.ts';
  import { encodeCorpusRoutePath } from '#lib/search/helpers.ts';

  type CategoryFilter = 'all' | MatrixDimensionKind;

  const CATEGORY_TABS: readonly { readonly id: CategoryFilter; readonly label: string }[] = [
    { id: 'all', label: 'All dimensions' },
    { id: 'technique', label: 'Techniques' },
    { id: 'method', label: 'Methods' },
    { id: 'feature', label: 'Features' },
    { id: 'research', label: 'Corpus research' },
  ];

  const KIND_LABELS: Readonly<Record<MatrixDimensionKind, string>> = {
    technique: 'TECH',
    feature: 'FEAT',
    method: 'METHOD',
    research: 'CORPUS',
  };

  interface Props {
    initialMatrix?: ProjectMatrixResponse | null;
    initialMatrixArch?: ProjectArchitecture | null;
    initialMatrixError?: string | null;
  }

  let { initialMatrix = null, initialMatrixArch = null, initialMatrixError = null }: Props =
    $props();

  let clientMatrix = $state<ProjectMatrixResponse | null>(null);
  let clientMatrixArch = $state<ProjectArchitecture | null | undefined>(undefined);
  let clientError = $state<string | null>(null);
  let loading = $state(false);
  let activeCategory = $state<CategoryFilter>('all');

  let selectedArch = $derived.by((): ProjectArchitecture | null => {
    const raw = page.url.searchParams.get('arch');
    if (raw === null || raw.trim().length === 0) {
      return null;
    }
    const parsed = v.safeParse(ProjectArchitectureSchema, raw.trim().toLowerCase());
    return parsed.success ? parsed.output : null;
  });

  let matrix = $derived(
    clientMatrix !== null && clientMatrixArch === selectedArch
      ? clientMatrix
      : selectedArch === initialMatrixArch
        ? initialMatrix
        : clientMatrix,
  );
  let errorMessage = $derived(
    clientError !== null
      ? clientError
      : selectedArch === initialMatrixArch
        ? initialMatrixError
        : null,
  );

  $effect(() => {
    const targetArch = selectedArch;
    // Skip redundant initial fetch when SSR already provided data for the active architecture filter.
    if (targetArch === initialMatrixArch && (initialMatrix !== null || initialMatrixError !== null)) {
      clientError = null;
      loading = false;
      return;
    }

    const archFilter = targetArch !== null ? [targetArch] : [];
    const controller = new AbortController();
    loading = true;
    clientError = null;

    void getProjectMatrix(archFilter, { signal: controller.signal }).then((res) => {
      if (controller.signal.aborted) {
        return;
      }
      if (res.ok) {
        clientMatrix = res.value;
        clientMatrixArch = targetArch;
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

  let cellLookup = $derived.by(() => {
    const set = new Set<string>();
    if (matrix !== null) {
      for (const cell of matrix.cells) {
        set.add(`${cell.project_slug}|${cell.dimension_id}`);
      }
    }
    return set;
  });

  let visibleDimensions = $derived.by(() => {
    if (matrix === null) {
      return [];
    }
    if (activeCategory === 'all') {
      return matrix.dimensions;
    }
    return matrix.dimensions.filter((d) => d.kind === activeCategory);
  });

  let researchRefCount = $derived(
    matrix?.dimensions.filter((d) => d.kind === 'research').length ?? 0,
  );

  function selectArchitecture(arch: ProjectArchitecture | null): void {
    const url = new URL(page.url.href);
    if (arch === null) {
      url.searchParams.delete('arch');
    } else {
      url.searchParams.set('arch', arch);
    }
    void goto(`${url.pathname}${url.search}`, { replaceState: true });
  }
</script>

<section class="dashboard-section" aria-labelledby="ecosystem-dashboard-heading">
  <div class="dashboard-header">
    <div>
      <p class="eyebrow" aria-hidden="true">├─ INKLING 2 MINI ECOSYSTEM</p>
      <h2 id="ecosystem-dashboard-heading" class="section-title">
        Projects &amp; Techniques Matrix
      </h2>
    </div>
    <div class="header-actions">
      <a class="action-link" href="/projects">All projects →</a>
      <a class="submit-cta" href="/projects/new">+ Add project</a>
    </div>
  </div>

  <div class="controls-bar">
    <div class="arch-filter-group" role="group" aria-label="Filter projects by architecture">
      <span class="filter-label">Architecture:</span>
      <button
        type="button"
        class="filter-chip"
        aria-pressed={selectedArch === null}
        onclick={() => selectArchitecture(null)}
      >
        All
      </button>
      {#if matrix !== null}
        {#each matrix.architectures as entry (entry.architecture)}
          <button
            type="button"
            class="filter-chip"
            aria-pressed={selectedArch === entry.architecture}
            onclick={() => selectArchitecture(entry.architecture)}
          >
            {ARCHITECTURE_LABELS[entry.architecture]}
            <span class="chip-count">{entry.count}</span>
          </button>
        {/each}
      {/if}
    </div>

    <div class="category-tabs" role="tablist" aria-label="Matrix axis category">
      {#each CATEGORY_TABS as tab (tab.id)}
        <button
          type="button"
          role="tab"
          class="cat-tab"
          aria-selected={activeCategory === tab.id}
          onclick={() => {
            activeCategory = tab.id;
          }}
        >
          {tab.label}
        </button>
      {/each}
    </div>
  </div>

  {#if matrix !== null}
    <div class="kpi-strip">
      <span><strong>{matrix.projects.length}</strong> assessed project{matrix.projects.length === 1 ? '' : 's'}</span>
      <span aria-hidden="true">·</span>
      <span><strong>{matrix.architectures.length}</strong> architecture{matrix.architectures.length === 1 ? '' : 's'}</span>
      <span aria-hidden="true">·</span>
      <span><strong>{visibleDimensions.length}</strong> matrix row{visibleDimensions.length === 1 ? '' : 's'}</span>
      <span aria-hidden="true">·</span>
      <span><strong>{researchRefCount}</strong> corpus note{researchRefCount === 1 ? '' : 's'} cited</span>
    </div>
  {/if}

  {#if errorMessage !== null && matrix !== null}
    <div class="state-box error" role="alert">
      Unable to refresh project matrix: {errorMessage}
    </div>
  {/if}

  {#if loading && matrix === null}
    <div class="state-box" role="status" aria-live="polite">
      Loading Inkling 2 Mini ecosystem matrix…
    </div>
  {:else if errorMessage !== null && matrix === null}
    <div class="state-box error" role="alert">
      <p>Unable to load project matrix: {errorMessage}</p>
      <a href="/projects/new">Submit a project repository →</a>
    </div>
  {:else if matrix === null || matrix.projects.length === 0}
    <div class="state-box">
      <p>
        {#if selectedArch !== null}
          No assessed projects match architecture <strong>{ARCHITECTURE_LABELS[selectedArch]}</strong>.
        {:else}
          No assessed projects indexed yet.
        {/if}
      </p>
      <div class="empty-actions">
        {#if selectedArch !== null}
          <button type="button" class="filter-chip" onclick={() => selectArchitecture(null)}>
            Show all architectures
          </button>
        {/if}
        <a class="submit-cta" href="/projects/new">+ Submit first project</a>
      </div>
    </div>
  {:else}
    <div
      class="table-wrap matrix-wrap"
      role="region"
      aria-label="Projects by techniques, features, methods, and corpus research matrix"
    >
      <table class="matrix-table" style="--project-count: {matrix.projects.length};">
        <colgroup>
          <col class="axis-col" />
          {#each matrix.projects as project (project.slug)}
            <col class="project-col" />
          {/each}
        </colgroup>
        <thead>
          <tr>
            <th scope="col" class="axis-corner">Technique / Method / Research</th>
            {#each matrix.projects as project (project.slug)}
              <th scope="col" class="project-col-header">
                <a class="col-project-link" href="/projects/{encodeURIComponent(project.slug)}">
                  {project.display_name}
                </a>
                <div class="col-arch-badges">
                  {#each project.architectures as arch (arch)}
                    <ArchitectureBadge architecture={arch} compact />
                  {/each}
                </div>
              </th>
            {/each}
          </tr>
        </thead>
        <tbody>
          {#if visibleDimensions.length === 0}
            <tr>
              <td class="matrix-empty-row" colspan={matrix.projects.length + 1}>
                No dimensions recorded in this category for the selected projects.
              </td>
            </tr>
          {:else}
            {#each visibleDimensions as dim (dim.id)}
              <tr>
                <th scope="row" class="dim-row-header">
                  <span class="kind-tag kind-{dim.kind}">{KIND_LABELS[dim.kind]}</span>
                  {#if dim.corpus_path !== undefined}
                    <a
                      class="dim-corpus-link"
                      href="/doc/{encodeCorpusRoutePath(dim.corpus_path)}"
                      title="Open corpus note {dim.corpus_path}"
                    >
                      {dim.label}
                    </a>
                  {:else}
                    <span class="dim-label">{dim.label}</span>
                  {/if}
                </th>
                {#each matrix.projects as project (project.slug)}
                  {@const present = cellLookup.has(`${project.slug}|${dim.id}`)}
                  <td class="matrix-cell" class:present>
                    {#if present}
                      <a
                        class="cell-mark"
                        href="/projects/{encodeURIComponent(project.slug)}"
                        aria-label="{project.display_name} uses {dim.label}"
                        title="{project.display_name}: {dim.label}"
                      >
                        ●
                      </a>
                    {:else}
                      <span class="cell-empty" aria-label="Not listed">·</span>
                    {/if}
                  </td>
                {/each}
              </tr>
            {/each}
          {/if}
        </tbody>
      </table>
    </div>
  {/if}
</section>

<style>
  .dashboard-section {
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .dashboard-header {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    justify-content: space-between;
    gap: 12px 16px;
  }

  .eyebrow {
    margin: 0 0 4px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 500;
    letter-spacing: 0.1em;
    color: var(--accent-primary);
  }

  .section-title {
    margin: 0;
    font-size: 1.2rem;
    font-weight: 600;
  }

  .header-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }

  .action-link {
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    text-decoration: none;
  }

  .action-link:hover {
    text-decoration: underline;
  }

  .submit-cta {
    display: inline-flex;
    align-items: center;
    min-height: 36px;
    padding: 4px 12px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8rem;
    font-weight: 500;
    color: var(--ink-primary);
    text-decoration: none;
    transition: background-color 120ms ease-out;
  }

  .submit-cta:hover {
    background-color: var(--surface-hover);
    color: var(--accent-bright);
  }

  .controls-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px 16px;
  }

  .arch-filter-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .filter-label {
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-muted);
    margin-right: 4px;
  }

  .filter-chip {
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
    transition: background-color 120ms ease-out, color 120ms ease-out;
  }

  .filter-chip:hover {
    background-color: var(--surface-hover);
    color: var(--ink-primary);
  }

  .filter-chip[aria-pressed='true'] {
    background-color: var(--surface-accent-subtle);
    border-color: var(--accent-primary);
    color: var(--ink-primary);
  }

  .chip-count {
    font-size: 0.7rem;
    color: var(--ink-muted);
  }

  .category-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .cat-tab {
    min-height: 34px;
    padding: 3px 10px;
    background-color: transparent;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-secondary);
    cursor: pointer;
  }

  .cat-tab:hover {
    color: var(--ink-primary);
    background-color: var(--surface-panel);
  }

  .cat-tab[aria-selected='true'] {
    color: var(--ink-primary);
    border-color: var(--accent-primary);
    background-color: var(--surface-accent-subtle);
  }

  .kpi-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--ink-muted);
  }

  .kpi-strip strong {
    color: var(--ink-primary);
  }

  .matrix-wrap {
    margin: 0;
    background-color: var(--surface-canvas);
  }

  .matrix-table {
    width: max(100%, calc(280px + var(--project-count, 1) * 150px));
    table-layout: fixed;
    border-collapse: separate;
    border-spacing: 0;
    font-size: 0.84rem;
  }

  .axis-col {
    width: 280px;
  }

  .axis-corner {
    position: sticky;
    left: 0;
    z-index: 3;
    width: 280px;
    background-color: var(--surface-panel);
    border-right: 1px solid var(--border-divider);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-secondary);
  }

  .project-col-header {
    background-color: var(--surface-panel);
    vertical-align: top;
    text-align: left;
  }

  .col-project-link {
    display: block;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    font-weight: 600;
    line-height: 1.35;
    white-space: normal;
    overflow-wrap: anywhere;
    word-break: break-word;
    color: var(--ink-primary);
    text-decoration: none;
    margin-bottom: 6px;
  }

  .col-project-link:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .col-arch-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .dim-row-header {
    position: sticky;
    left: 0;
    z-index: 2;
    background-color: var(--surface-banner);
    border-right: 1px solid var(--border-divider);
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 400;
  }

  .kind-tag {
    display: inline-block;
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background-color: var(--surface-elevated);
    font-family: var(--font-mono);
    font-size: 0.65rem;
    letter-spacing: 0.04em;
    flex-shrink: 0;
  }

  .kind-technique {
    color: var(--accent-primary);
  }

  .kind-method {
    color: var(--accent-parchment);
  }

  .kind-feature {
    color: var(--accent-gold);
  }

  .kind-research {
    color: var(--status-verified);
  }

  .dim-corpus-link {
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--link-default);
    text-decoration: none;
  }

  .dim-corpus-link:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .dim-label {
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--ink-primary);
  }

  .matrix-cell {
    text-align: center;
    vertical-align: middle;
    background-color: var(--surface-canvas);
  }

  .matrix-cell.present {
    background-color: var(--surface-accent-subtle);
  }

  .cell-mark {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 28px;
    min-height: 28px;
    color: var(--status-verified);
    font-size: 0.95rem;
    text-decoration: none;
  }

  .cell-mark:hover {
    color: var(--accent-bright);
  }

  .cell-empty {
    color: var(--border-strong);
    font-family: var(--font-mono);
  }

  .matrix-empty-row {
    padding: 14px 16px;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-muted);
    background-color: var(--surface-canvas);
  }

  .state-box {
    padding: 18px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.85rem;
    color: var(--ink-secondary);
  }

  .state-box.error {
    color: var(--status-danger);
  }

  .empty-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 10px;
  }
</style>
