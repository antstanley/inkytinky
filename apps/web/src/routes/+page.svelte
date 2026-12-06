<script lang="ts">
  import { goto } from '$app/navigation';
  import InklingBanner from '#lib/components/InklingBanner.svelte';
  import SearchBar from '#lib/components/SearchBar.svelte';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import {
    COLLECTION_SHORTCUTS,
    SEED_DOCUMENTS,
    encodeCorpusRoutePath,
  } from '#lib/search/helpers.ts';

  let query = $state('');

  function submitSearch(raw: string): void {
    const trimmed = raw.trim();
    const target = trimmed.length > 0 ? `/search?q=${encodeURIComponent(trimmed)}` : '/search';
    void goto(target);
  }
</script>

<svelte:head>
  <title>Inkling Research Graph — OKF v0.2 Research Portal</title>
</svelte:head>

<div class="home-stack">
  <InklingBanner />

  <section class="search-dock" aria-label="Search the research graph">
    <SearchBar
      value={query}
      inputId="home-search-input"
      onValueChange={(next) => {
        query = next;
      }}
      onSubmit={submitSearch}
    />

    <div class="strip-row">
      <div class="stage-indicator" aria-live="polite">
        {#if searchClient.stage === 'regions_ready'}
          <span class="tone-verified">✓ Stage 2: regions ready (full body + metadata search)</span>
        {:else if searchClient.stage === 'meta_ready'}
          <span class="tone-warning">▲ Stage 1: meta ready (hydrating body regions…)</span>
        {:else if searchClient.stage === 'error'}
          <span class="tone-danger">✕ Search index error: {searchClient.workerError ?? 'failed to load'}</span>
        {:else}
          <span class="tone-neutral">▲ Hydrating browser OKF index…</span>
        {/if}
      </div>

      <nav class="collections-strip" aria-label="Collection filter shortcuts">
        {#each COLLECTION_SHORTCUTS as col (col.id)}
          <a
            class="collection-chip"
            href="/search?path_glob={encodeURIComponent(col.pathGlob)}"
            title={col.description}
          >
            {col.label}
          </a>
        {/each}
      </nav>
    </div>
  </section>

  <section class="seeds-section" aria-labelledby="seeds-heading">
    <div class="section-header">
      <h2 id="seeds-heading" class="section-title">Corpus entry points</h2>
      <a class="section-link" href="/search">Browse all indexed notes →</a>
    </div>

    <div class="seed-grid">
      {#each SEED_DOCUMENTS as seed (seed.path)}
        <article class="seed-card">
          <div class="seed-meta">
            <span class="seed-tag">{seed.tag}</span>
            <span class="seed-path">{seed.path}</span>
          </div>
          <h3 class="seed-title">
            <a href="/doc/{encodeCorpusRoutePath(seed.path)}">{seed.title}</a>
          </h3>
          <p class="seed-summary">{seed.summary}</p>
          <div class="seed-actions">
            <a href="/doc/{encodeCorpusRoutePath(seed.path)}">Read document →</a>
            <a href="/relations/{encodeCorpusRoutePath(seed.path)}">Inspect relations</a>
          </div>
        </article>
      {/each}
    </div>
  </section>
</div>

<style>
  .home-stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .search-dock {
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .strip-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px 16px;
  }

  .stage-indicator {
    font-family: var(--font-mono);
    font-size: 0.78rem;
  }

  .tone-verified {
    color: var(--status-verified);
  }

  .tone-warning {
    color: var(--status-warning);
  }

  .tone-danger {
    color: var(--status-danger);
  }

  .tone-neutral {
    color: var(--ink-secondary);
  }

  .collections-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .collection-chip {
    display: inline-flex;
    align-items: center;
    min-height: 36px;
    padding: 4px 12px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--ink-primary);
    text-decoration: none;
    transition: background-color 120ms ease-out, color 120ms ease-out;
  }

  .collection-chip:hover {
    background-color: var(--surface-hover);
    color: var(--accent-bright);
  }

  .seeds-section {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-top: 8px;
  }

  .section-header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }

  .section-title {
    margin: 0;
    font-size: 1.125rem;
    font-weight: 600;
  }

  .section-link {
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    text-decoration: none;
  }

  .section-link:hover {
    text-decoration: underline;
  }

  .seed-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 14px;
  }

  .seed-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-top: 2px solid var(--accent-primary);
    border-radius: var(--radius-sm);
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .seed-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.75rem;
  }

  .seed-tag {
    padding: 1px 7px;
    background-color: var(--surface-elevated);
    border-radius: var(--radius-sm);
    color: var(--accent-parchment);
  }

  .seed-path {
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  .seed-title {
    margin: 0;
    font-size: 0.95rem;
    font-weight: 600;
  }

  .seed-title a {
    color: var(--ink-primary);
    text-decoration: none;
  }

  .seed-title a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .seed-summary {
    margin: 0;
    font-size: 0.9rem;
    line-height: 1.55;
    color: var(--ink-secondary);
    flex: 1;
  }

  .seed-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    padding-top: 8px;
    border-top: 1px solid var(--border-subtle);
    font-family: var(--font-mono);
    font-size: 0.8rem;
  }

  .seed-actions a {
    text-decoration: none;
  }

  .seed-actions a:hover {
    text-decoration: underline;
  }

  @media (max-width: 959px) {
    .seed-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
