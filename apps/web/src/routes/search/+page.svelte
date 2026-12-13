<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import type {
    CountPrecision,
    QueryFilters,
    SearchItem,
    SearchRequest,
    Truncation,
  } from 'okf-search-wasm';
  import { MASCOT_VISOR_ALT, MASCOT_VISOR_L2A } from '#lib/banner/visor.ts';
  import FacetPanel, { type SearchFilterState } from '#lib/components/FacetPanel.svelte';
  import MascotArt from '#lib/components/MascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import ResultCard from '#lib/components/ResultCard.svelte';
  import SearchBar from '#lib/components/SearchBar.svelte';
  import { SEARCH_DEBOUNCE_MS, SEARCH_PAGE_RESULTS_DEFAULT } from '#lib/limits.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import { COLLECTION_SHORTCUTS, formatCountPrecision } from '#lib/search/helpers.ts';

  function parseGranularity(val: string | null): 'concept' | 'section' {
    return val === 'section' ? 'section' : 'concept';
  }

  function parseRanking(val: string | null): 'auto' | 'fusion' | 'metadata' | 'body' {
    if (val === 'fusion' || val === 'metadata' || val === 'body') {
      return val;
    }
    return 'auto';
  }

  function readUrlState(p: Pick<URLSearchParams, 'get'>): {
    query: string;
    filters: SearchFilterState;
  } {
    return {
      query: p.get('q') ?? '',
      filters: {
        pathGlob: p.get('path_glob') ?? '',
        conceptType: p.get('type') ?? '',
        trustTier: p.get('trust') ?? '',
        lifecycleStatus: p.get('lifecycle') ?? '',
        tag: p.get('tag') ?? '',
        granularity: parseGranularity(p.get('granularity')),
        ranking: parseRanking(p.get('ranking')),
      },
    };
  }

  let initial = readUrlState(page.url.searchParams);
  let query = $state(initial.query);
  let filters = $state<SearchFilterState>(initial.filters);
  interface ActiveFilterChip {
    readonly id: string;
    readonly key: string;
    readonly value: string;
    readonly clearPatch: Partial<SearchFilterState>;
  }

  let filtersCollapsed = $state(true);
  let activeFilterChips = $derived.by((): ActiveFilterChip[] => {
    const chips: ActiveFilterChip[] = [];
    if (filters.granularity !== 'concept') {
      chips.push({
        id: 'granularity',
        key: 'granularity',
        value: filters.granularity,
        clearPatch: { granularity: 'concept' },
      });
    }
    if (filters.ranking !== 'auto') {
      chips.push({
        id: 'ranking',
        key: 'ranking',
        value: filters.ranking,
        clearPatch: { ranking: 'auto' },
      });
    }
    if (filters.pathGlob.length > 0) {
      const matched = COLLECTION_SHORTCUTS.find((c) => c.pathGlob === filters.pathGlob);
      chips.push({
        id: 'pathGlob',
        key: 'collection',
        value: matched !== undefined ? matched.label : filters.pathGlob,
        clearPatch: { pathGlob: '' },
      });
    }
    if (filters.conceptType.length > 0) {
      chips.push({
        id: 'conceptType',
        key: 'type',
        value: filters.conceptType,
        clearPatch: { conceptType: '' },
      });
    }
    if (filters.trustTier.length > 0) {
      chips.push({
        id: 'trustTier',
        key: 'trust',
        value: filters.trustTier,
        clearPatch: { trustTier: '' },
      });
    }
    if (filters.lifecycleStatus.length > 0) {
      chips.push({
        id: 'lifecycleStatus',
        key: 'lifecycle',
        value: filters.lifecycleStatus,
        clearPatch: { lifecycleStatus: '' },
      });
    }
    if (filters.tag.length > 0) {
      chips.push({
        id: 'tag',
        key: 'tag',
        value: filters.tag,
        clearPatch: { tag: '' },
      });
    }
    return chips;
  });
  let activeFilterCount = $derived(activeFilterChips.length);

  let items = $state<readonly SearchItem[]>([]);
  let totalMatches = $state<CountPrecision | null>(null);
  let truncations = $state<readonly Truncation[]>([]);
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let requestSeq = 0;

  // Keep local controls synchronized with browser Back/Forward URL changes.
  $effect(() => {
    const fromUrl = readUrlState(page.url.searchParams);
    query = fromUrl.query;
    filters = fromUrl.filters;
  });

  function syncUrl(nextQuery: string, nextFilters: SearchFilterState): void {
    const params = new URLSearchParams();
    if (nextQuery.trim().length > 0) {
      params.set('q', nextQuery.trim());
    }
    if (nextFilters.pathGlob.length > 0) {
      params.set('path_glob', nextFilters.pathGlob);
    }
    if (nextFilters.conceptType.length > 0) {
      params.set('type', nextFilters.conceptType);
    }
    if (nextFilters.trustTier.length > 0) {
      params.set('trust', nextFilters.trustTier);
    }
    if (nextFilters.lifecycleStatus.length > 0) {
      params.set('lifecycle', nextFilters.lifecycleStatus);
    }
    if (nextFilters.tag.length > 0) {
      params.set('tag', nextFilters.tag);
    }
    if (nextFilters.granularity !== 'concept') {
      params.set('granularity', nextFilters.granularity);
    }
    if (nextFilters.ranking !== 'auto') {
      params.set('ranking', nextFilters.ranking);
    }
    const qs = params.toString();
    const target = qs.length > 0 ? `/search?${qs}` : '/search';
    if (`${page.url.pathname}${page.url.search}` !== target) {
      void goto(target, { replace: true, reset: false });
    }
  }

  function buildQueryFilters(state: SearchFilterState): QueryFilters | undefined {
    const trustValid =
      state.trustTier === 'unverified' ||
      state.trustTier === 'human_reviewed' ||
      state.trustTier === 'machine_confirmed' ||
      state.trustTier === 'invalid'
        ? state.trustTier
        : null;

    const out: {
      path_glob?: string;
      concept_types?: string[];
      trust_tiers?: ('unverified' | 'human_reviewed' | 'machine_confirmed' | 'invalid')[];
      lifecycle_statuses?: string[];
      tags_any?: string[];
    } = {};
    if (state.pathGlob.length > 0) {
      out.path_glob = state.pathGlob;
    }
    if (state.conceptType.length > 0) {
      out.concept_types = [state.conceptType];
    }
    if (trustValid !== null) {
      out.trust_tiers = [trustValid];
    }
    if (state.lifecycleStatus.length > 0) {
      out.lifecycle_statuses = [state.lifecycleStatus];
    }
    if (state.tag.length > 0) {
      out.tags_any = [state.tag];
    }
    return Object.keys(out).length > 0 ? out : undefined;
  }

  const BROWSE_METADATA_QUERY =
    'notes readme paper web expanded github quantization article kv cache';

  function buildSearchRequest(
    trimmedQuery: string,
    activeFilters: SearchFilterState,
    okfFilters: QueryFilters | undefined,
  ): SearchRequest {
    if (trimmedQuery.length === 0) {
      return {
        query: BROWSE_METADATA_QUERY,
        intent: 'terms',
        granularity: activeFilters.granularity,
        ...(okfFilters !== undefined ? { filters: okfFilters } : {}),
        options: { ranking: 'metadata', term_match: 'any' },
        limits: { limit: SEARCH_PAGE_RESULTS_DEFAULT },
      };
    }
    return {
      query: trimmedQuery,
      intent: 'auto',
      granularity: activeFilters.granularity,
      ...(okfFilters !== undefined ? { filters: okfFilters } : {}),
      options: {
        ranking: searchClient.stage === 'meta_ready' ? 'metadata' : activeFilters.ranking,
        normalization: 'combined',
      },
      limits: { limit: SEARCH_PAGE_RESULTS_DEFAULT },
    };
  }

  async function executeQuery(activeQuery: string, activeFilters: SearchFilterState): Promise<void> {
    if (searchClient.stage !== 'meta_ready' && searchClient.stage !== 'regions_ready') {
      return;
    }
    const seq = ++requestSeq;
    const okfFilters = buildQueryFilters(activeFilters);
    const req = buildSearchRequest(activeQuery.trim(), activeFilters, okfFilters);

    searching = true;
    searchError = null;
    const res = await searchClient.search(req);
    if (seq !== requestSeq) {
      return;
    }
    if (res.ok) {
      items = res.value.items;
      totalMatches = res.value.total_matches;
      truncations = res.value.truncations;
    } else {
      items = [];
      totalMatches = null;
      truncations = [];
      searchError = res.error.message;
    }
    searching = false;
  }

  // Re-run search automatically on query/filter changes and on Stage 1 -> Stage 2 upgrade.
  $effect(() => {
    const activeQuery = query;
    const activeFilters = filters;
    const stage = searchClient.stage;
    if (stage !== 'meta_ready' && stage !== 'regions_ready') {
      return;
    }
    const timer = setTimeout(() => {
      void executeQuery(activeQuery, activeFilters);
    }, SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  });

  function updateFilters(patch: Partial<SearchFilterState>): void {
    const next: SearchFilterState = { ...filters, ...patch };
    filters = next;
    syncUrl(query, next);
  }

  function resetAllFilters(): void {
    const cleared: SearchFilterState = {
      pathGlob: '',
      conceptType: '',
      trustTier: '',
      lifecycleStatus: '',
      tag: '',
      granularity: 'concept',
      ranking: 'auto',
    };
    filters = cleared;
    syncUrl(query, cleared);
  }
</script>

<OpenGraphHead
  preset="search"
  title={query.trim() ? `${query.trim()} — Search · inkytinky` : 'Search · inkytinky'}
/>

<div class="search-page">
  <div class="search-header">
    <h1 class="view-title">Search corpus</h1>
    <SearchBar
      value={query}
      inputId="workspace-search-input"
      onValueChange={(next) => {
        query = next;
        syncUrl(next, filters);
      }}
      onSubmit={(next) => {
        query = next;
        syncUrl(next, filters);
      }}
    />
  </div>

  <div class="workspace-grid" class:filters-collapsed={filtersCollapsed}>
    <FacetPanel
      {filters}
      collapsed={filtersCollapsed}
      onUpdate={updateFilters}
      onReset={resetAllFilters}
    />

    <section class="results-column" aria-label="Search results">
      <div class="status-strip">
        <div class="filter-controls-row">
          <button
            type="button"
            class="filters-toggle"
            aria-expanded={!filtersCollapsed}
            aria-controls="desktop-facet-rail"
            onclick={() => {
              filtersCollapsed = !filtersCollapsed;
            }}
          >
            <span class="toggle-chevron" class:is-collapsed={filtersCollapsed} aria-hidden="true"
              >‹</span
            >
            <span>{filtersCollapsed ? 'Show filters' : 'Hide filters'}</span>
            {#if activeFilterCount > 0}
              <span class="toggle-count">({activeFilterCount})</span>
            {/if}
          </button>

          {#each activeFilterChips as chip (chip.id)}
            <button
              type="button"
              class="applied-filter-tag"
              aria-label="Remove {chip.key} {chip.value} filter"
              onclick={() => updateFilters(chip.clearPatch)}
            >
              <span class="tag-key">{chip.key}:</span>
              <span class="tag-val">{chip.value}</span>
              <span class="tag-close" aria-hidden="true">×</span>
            </button>
          {/each}
        </div>

        <div class="status-message" role="status" aria-live="polite">
          {#if searchClient.stage === 'loading_manifest' || searchClient.stage === 'idle'}
            <span>Hydrating local okf-search-wasm shards…</span>
          {:else if searchClient.stage === 'error'}
            <span class="tone-danger">✕ Search index failed to hydrate: {searchClient.workerError}</span>
          {:else if searching}
            <span>Searching local index…</span>
          {:else if searchError !== null}
            <span class="tone-danger">✕ {searchError}</span>
          {:else if totalMatches !== null}
            <span>{formatCountPrecision(totalMatches, items.length)}</span>
            {#if searchClient.stage === 'meta_ready'}
              <span class="stage-note">▲ Stage 1 metadata results — refining when body regions finish</span>
            {/if}
          {:else}
            <span>Enter a query or pick a collection filter to explore the Tier 3/4 corpus.</span>
          {/if}
        </div>
      </div>

      {#if truncations.length > 0}
        <div class="truncation-banner" role="status">
          <strong>▲ Partial result window:</strong>
          {#each truncations as trunc, idx (idx)}
            <span>{trunc.message}</span>
          {/each}
        </div>
      {/if}

      {#if items.length > 0}
        <div class="results-list">
          {#each items as item (item.entity_id)}
            <ResultCard {item} />
          {/each}
        </div>
      {:else if !searching && (searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready')}
        <div class="empty-state">
          <p>No indexed documents matched the current query and filters.</p>
          <button type="button" class="reset-inline-btn" onclick={resetAllFilters}>
            Reset filters
          </button>
        </div>
      {/if}
    </section>

    <aside class="mascot-rail" aria-label="Search workspace mascot">
      <div class="mascot-card">
        <MascotArt
          art={MASCOT_VISOR_L2A}
          alt={MASCOT_VISOR_ALT}
          variant="compact"
          caption="OPTIC INSPECT · SEARCH"
        />
        <p class="mascot-meta">
          Local <code>okf-search-wasm</code> fusion across metadata &amp; body shards.
        </p>
      </div>
    </aside>
  </div>
</div>

<style>
  .search-page {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .search-header {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .view-title {
    margin: 0;
    font-size: clamp(1.5rem, 2.5vw, 2rem);
    font-weight: 700;
    letter-spacing: -0.022em;
  }

  .workspace-grid {
    display: grid;
    grid-template-columns: 280px minmax(0, 1fr) 312px;
    row-gap: 20px;
    column-gap: 0;
    align-items: start;
    transition: grid-template-columns 260ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .workspace-grid.filters-collapsed {
    grid-template-columns: 0px minmax(0, 1fr) 312px;
  }

  .mascot-rail {
    position: sticky;
    top: calc(var(--header-height) + 16px);
    padding-left: 20px;
    min-width: 0;
  }

  .mascot-card {
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .mascot-meta {
    margin: 0;
    padding: 12px 14px;
    background-color: var(--surface-panel);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    line-height: 1.5;
    color: var(--ink-muted);
  }

  .mascot-meta code {
    color: var(--accent-parchment);
  }

  .results-column {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .status-strip {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 2px 18px;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-secondary);
  }

  .filter-controls-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .status-message {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
    min-width: 0;
  }

  .filters-toggle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 2px 10px;
    background-color: transparent;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.76rem;
    color: var(--ink-secondary);
    cursor: pointer;
    transition:
      background-color 120ms ease-out,
      border-color 120ms ease-out,
      color 120ms ease-out;
  }

  .filters-toggle:hover {
    background-color: var(--surface-panel);
    border-color: var(--border-strong);
    color: var(--ink-primary);
  }

  .toggle-chevron {
    display: inline-block;
    font-size: 0.95rem;
    line-height: 1;
    transition: transform 240ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .toggle-chevron.is-collapsed {
    transform: rotate(180deg);
  }

  .toggle-count {
    color: var(--accent-primary);
  }

  .applied-filter-tag {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-height: 30px;
    padding: 2px 8px 2px 10px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-primary);
    cursor: pointer;
    transition:
      background-color 120ms ease-out,
      border-color 120ms ease-out,
      color 120ms ease-out;
  }

  .applied-filter-tag:hover {
    background-color: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .tag-key {
    color: var(--ink-muted);
  }

  .tag-val {
    color: var(--ink-primary);
  }

  .tag-close {
    margin-left: 2px;
    font-size: 0.9rem;
    line-height: 1;
    color: var(--ink-muted);
  }

  .applied-filter-tag:hover .tag-close {
    color: var(--accent-bright);
  }

  .stage-note {
    color: var(--status-warning);
  }

  .tone-danger {
    color: var(--status-danger);
  }

  .truncation-banner {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 14px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--status-warning);
  }

  .results-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .empty-state {
    padding: 28px 20px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    text-align: center;
    color: var(--ink-secondary);
  }

  .reset-inline-btn {
    margin-top: 10px;
    min-height: 40px;
    padding: 6px 16px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    cursor: pointer;
  }

  .reset-inline-btn:hover {
    background-color: var(--surface-hover);
  }

  @media (max-width: 1199px) {
    .workspace-grid {
      grid-template-columns: 260px minmax(0, 1fr);
    }

    .workspace-grid.filters-collapsed {
      grid-template-columns: 0px minmax(0, 1fr);
    }

    .mascot-rail {
      position: static;
      grid-column: 1 / -1;
      padding-left: 0;
      max-width: 340px;
    }
  }

  @media (max-width: 767px) {
    .workspace-grid,
    .workspace-grid.filters-collapsed {
      grid-template-columns: 1fr;
    }

    .filters-toggle {
      display: none;
    }

    .mascot-rail {
      max-width: 100%;
    }
  }
</style>
