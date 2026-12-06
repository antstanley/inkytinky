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
  import FacetPanel, { type SearchFilterState } from '#lib/components/FacetPanel.svelte';
  import ResultCard from '#lib/components/ResultCard.svelte';
  import SearchBar from '#lib/components/SearchBar.svelte';
  import { SEARCH_DEBOUNCE_MS, SEARCH_PAGE_RESULTS_DEFAULT } from '#lib/limits.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import { formatCountPrecision } from '#lib/search/helpers.ts';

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

  async function executeQuery(activeQuery: string, activeFilters: SearchFilterState): Promise<void> {
    const seq = ++requestSeq;
    const trimmed = activeQuery.trim();
    const okfFilters = buildQueryFilters(activeFilters);

    if (searchClient.stage !== 'meta_ready' && searchClient.stage !== 'regions_ready') {
      return;
    }

    searching = true;
    searchError = null;

    if (trimmed.length === 0) {
      // Browse mode over hydrated meta shards using prefix lookup on corpus notes.
      const res = await searchClient.lookup({
        by: 'title_prefix',
        value: ' ',
        ...(okfFilters !== undefined ? { filters: okfFilters } : {}),
        limit: SEARCH_PAGE_RESULTS_DEFAULT,
      });
      if (seq !== requestSeq) {
        return;
      }
      if (res.ok && res.value.items.length > 0) {
        items = res.value.items;
        totalMatches = res.value.total_matches;
        truncations = res.value.truncations;
      } else {
        // Fallback ranked query when title_prefix ' ' returns empty so filtered collections display cleanly.
        const fallback = await searchClient.search({
          query: 'a OR e OR i OR o OR u',
          intent: 'terms',
          granularity: activeFilters.granularity,
          ...(okfFilters !== undefined ? { filters: okfFilters } : {}),
          options: { ranking: 'metadata', term_match: 'any' },
          limits: { limit: SEARCH_PAGE_RESULTS_DEFAULT },
        });
        if (seq !== requestSeq) {
          return;
        }
        if (fallback.ok) {
          items = fallback.value.items;
          totalMatches = fallback.value.total_matches;
          truncations = fallback.value.truncations;
        } else {
          items = [];
          totalMatches = null;
          truncations = [];
          searchError = fallback.error.message;
        }
      }
      searching = false;
      return;
    }

    const req: SearchRequest = {
      query: trimmed,
      intent: 'auto',
      granularity: activeFilters.granularity,
      ...(okfFilters !== undefined ? { filters: okfFilters } : {}),
      options: {
        ranking: searchClient.stage === 'meta_ready' ? 'metadata' : activeFilters.ranking,
        normalization: 'combined',
      },
      limits: { limit: SEARCH_PAGE_RESULTS_DEFAULT },
    };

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

<svelte:head>
  <title>{query.trim() ? `${query.trim()} — Search · Inkling` : 'Search · Inkling Research Graph'}</title>
</svelte:head>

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

  <div class="workspace-grid">
    <FacetPanel {filters} onUpdate={updateFilters} onReset={resetAllFilters} />

    <section class="results-column" aria-label="Search results">
      <div class="status-strip" role="status" aria-live="polite">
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
    grid-template-columns: 260px minmax(0, 820px);
    gap: 20px;
    align-items: start;
  }

  .results-column {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .status-strip {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 8px 16px;
    padding: 10px 14px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-secondary);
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
    border-left: 3px solid var(--status-warning);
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

  @media (max-width: 1023px) {
    .workspace-grid {
      grid-template-columns: 240px minmax(0, 1fr);
    }
  }

  @media (max-width: 767px) {
    .workspace-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
