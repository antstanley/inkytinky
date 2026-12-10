<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { documentLoader } from '#lib/markdown/loader.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';

  let headerQuery = $state('');
  let reloading = $state(false);

  let pathname = $derived(page.url.pathname);
  let isHome = $derived(pathname === '/');

  function stageLabel(): { readonly text: string; readonly tone: 'verified' | 'warning' | 'danger' | 'neutral' } {
    switch (searchClient.stage) {
      case 'regions_ready':
        return { text: 'Stage 2: regions ready', tone: 'verified' };
      case 'meta_ready':
        return { text: 'Stage 1: meta ready', tone: 'warning' };
      case 'loading_manifest':
        return {
          text:
            searchClient.totalShards > 0
              ? `Hydrating ${searchClient.loadedShards}/${searchClient.totalShards}`
              : 'Loading manifest…',
          tone: 'neutral',
        };
      case 'error':
        return { text: 'Index unavailable', tone: 'danger' };
      case 'idle':
        return { text: 'Initializing index…', tone: 'neutral' };
    }
  }

  let badge = $derived(stageLabel());

  function isNavActive(prefix: string): boolean {
    return pathname === prefix || pathname.startsWith(`${prefix}/`);
  }

  function handleHeaderSearch(event: SubmitEvent): void {
    event.preventDefault();
    const trimmed = headerQuery.trim();
    const target = trimmed.length > 0 ? `/search?q=${encodeURIComponent(trimmed)}` : '/search';
    void goto(target);
  }

  async function handleReloadIndex(): Promise<void> {
    if (reloading) {
      return;
    }
    reloading = true;
    documentLoader.clearCache();
    await searchClient.initIndex(undefined, true);
    reloading = false;
  }

  function handleGlobalShortcut(event: KeyboardEvent): void {
    if (event.key !== '/' || event.metaKey || event.ctrlKey || event.altKey) {
      return;
    }
    const target = event.target;
    if (
      target instanceof HTMLElement &&
      (target.tagName === 'INPUT' ||
        target.tagName === 'TEXTAREA' ||
        target.tagName === 'SELECT' ||
        target.isContentEditable)
    ) {
      return;
    }
    const searchInput = document.querySelector<HTMLInputElement>('input[type="search"]');
    if (searchInput !== null) {
      event.preventDefault();
      searchInput.focus();
      searchInput.select();
    }
  }
</script>

<svelte:window onkeydown={handleGlobalShortcut} />

<header class="site-header">
  <div class="header-inner">
    <a class="wordmark" href="/" aria-label="inkytinky Home">
      inkytinky<span class="wordmark-accent" aria-hidden="true">_</span>
    </a>

    <nav class="primary-nav" aria-label="Primary navigation">
      <a
        class="nav-link"
        href="/projects"
        aria-current={isNavActive('/projects') ? 'page' : undefined}
      >
        Projects
      </a>
      <a
        class="nav-link"
        href="/search"
        aria-current={isNavActive('/search') ? 'page' : undefined}
      >
        Search
      </a>
      <a
        class="nav-link"
        href="/graph"
        aria-current={isNavActive('/graph') ? 'page' : undefined}
      >
        Graph
      </a>
      <a
        class="nav-link"
        href="/relations"
        aria-current={isNavActive('/relations') ? 'page' : undefined}
      >
        Relations
      </a>
      <a
        class="nav-link"
        href="/status"
        aria-current={isNavActive('/status') ? 'page' : undefined}
      >
        Status
      </a>
    </nav>

    {#if !isHome}
      <form class="header-search" role="search" onsubmit={handleHeaderSearch}>
        <label class="sr-only" for="header-search-input">Search research corpus</label>
        <input
          id="header-search-input"
          type="search"
          bind:value={headerQuery}
          placeholder="Search corpus… (/)"
          autocomplete="off"
        />
      </form>
    {/if}

    <a
      class="hydration-pill tone-{badge.tone}"
      href="/status"
      aria-live="polite"
      title="View search index status and diagnostics"
    >
      <span class="pill-glyph" aria-hidden="true">
        {#if badge.tone === 'verified'}✓{:else if badge.tone === 'danger'}✕{:else}▲{/if}
      </span>
      <span class="pill-text">{badge.text}</span>
    </a>
  </div>
</header>

{#if searchClient.updateAvailable}
  <div class="update-banner" role="status" aria-live="polite">
    <span>New research index available.</span>
    <button
      type="button"
      class="reload-btn"
      disabled={reloading}
      onclick={handleReloadIndex}
    >
      {reloading ? 'Reloading…' : 'Reload index'}
    </button>
  </div>
{/if}

<style>
  .site-header {
    position: sticky;
    top: 0;
    z-index: 100;
    min-height: var(--header-height);
    background-color: var(--surface-banner);
    border-bottom: 1px solid var(--border-subtle);
  }

  .header-inner {
    max-width: var(--max-width-portal);
    min-height: var(--header-height);
    margin: 0 auto;
    padding: 6px 20px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 20px;
  }

  .wordmark {
    font-family: var(--font-mono);
    font-size: 1rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    color: var(--ink-primary);
    text-decoration: none;
    white-space: nowrap;
  }

  .wordmark-accent {
    color: var(--accent-primary);
  }

  .primary-nav {
    display: flex;
    align-items: center;
    gap: 16px;
  }

  .nav-link {
    display: inline-flex;
    align-items: center;
    min-height: 40px;
    padding: 0 4px;
    font-family: var(--font-mono);
    font-size: 0.875rem;
    color: var(--ink-secondary);
    text-decoration: none;
    border-bottom: 2px solid transparent;
    transition: color 120ms ease-out, border-color 120ms ease-out;
  }

  .nav-link:hover {
    color: var(--ink-primary);
  }

  .nav-link[aria-current='page'] {
    color: var(--ink-primary);
    border-bottom-color: var(--accent-primary);
  }

  .header-search {
    flex: 1 1 200px;
    max-width: 340px;
  }

  .header-search input {
    width: 100%;
    min-height: 36px;
    padding: 4px 10px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
  }

  .header-search input::placeholder {
    color: var(--ink-muted);
  }

  .hydration-pill {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 4px 10px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    text-decoration: none;
    white-space: nowrap;
  }

  .hydration-pill.tone-verified {
    color: var(--status-verified);
  }

  .hydration-pill.tone-warning {
    color: var(--status-warning);
  }

  .hydration-pill.tone-danger {
    color: var(--status-danger);
  }

  .hydration-pill.tone-neutral {
    color: var(--ink-secondary);
  }

  .update-banner {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 14px;
    padding: 8px 20px;
    background-color: var(--surface-elevated);
    border-bottom: 1px solid var(--border-strong);
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    color: var(--accent-parchment);
  }

  .reload-btn {
    min-height: 32px;
    padding: 4px 12px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    cursor: pointer;
  }

  .reload-btn:hover:not(:disabled) {
    background-color: var(--surface-hover);
  }

  @media (max-width: 640px) {
    .header-inner {
      padding: 8px 14px;
      gap: 8px 12px;
    }

    .hydration-pill {
      margin-left: 0;
    }
  }
</style>
