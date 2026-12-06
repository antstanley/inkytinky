<script lang="ts">
  import { page } from '$app/state';
  import ProvenanceCard from '#lib/components/ProvenanceCard.svelte';
  import RelationRail from '#lib/components/RelationRail.svelte';
  import { documentLoader, type LoadedDocument } from '#lib/markdown/loader.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import {
    encodeCorpusRoutePath,
    normalizeRelationEdges,
    type NormalizedRelationEdge,
  } from '#lib/search/helpers.ts';
  import type { AppError } from '#lib/schemas.ts';

  let rawPath = $derived(page.params.path ?? '');
  let loaded = $state<LoadedDocument | null>(null);
  let loadError = $state<AppError | null>(null);
  let loading = $state(false);
  let incoming = $state<readonly NormalizedRelationEdge[]>([]);
  let outgoing = $state<readonly NormalizedRelationEdge[]>([]);
  let reloadTick = $state(0);

  let isIndexHydrated = $derived(
    searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready',
  );

  $effect(() => {
    const targetPath = rawPath;
    const stage = searchClient.stage;
    const hydrated = isIndexHydrated;
    const _tick = reloadTick;
    void _tick;

    if (targetPath.length === 0) {
      loaded = null;
      loadError = { code: 'invalid_path', message: 'No corpus document path specified.' };
      return;
    }

    // Wait while the manifest & Stage-1 meta shards are actively hydrating so we avoid a
    // redundant unverified presign before `source_hash` becomes available.
    if (stage === 'loading_manifest') {
      loading = true;
      return;
    }

    const controller = new AbortController();
    loading = true;
    loadError = null;
    incoming = [];
    outgoing = [];

    void (async () => {
      const res = await documentLoader.load(targetPath, {
        signal: controller.signal,
        ...(hydrated
          ? {
              lookupByPath: (corpusPath) =>
                searchClient.lookup({ by: 'path', value: corpusPath, limit: 5 }),
              searchMetadata: (req) => searchClient.search(req),
            }
          : {}),
      });
      if (controller.signal.aborted) {
        return;
      }
      if (!res.ok) {
        loaded = null;
        loadError = res.error;
        loading = false;
        return;
      }
      loaded = res.value;
      loading = false;

      if (hydrated && res.value.entityId !== null) {
        const relRes = await searchClient.relations({
          seed_id: res.value.entityId,
          direction: 'both',
          depth: 2,
        });
        if (!controller.signal.aborted && relRes.ok) {
          const edges = normalizeRelationEdges(relRes.value, res.value.entityId, res.value.path);
          incoming = edges.incoming;
          outgoing = edges.outgoing;
        }
      }
    })();

    return () => {
      controller.abort();
    };
  });

  async function handleReloadIndex(): Promise<void> {
    documentLoader.clearCache();
    await searchClient.initIndex(undefined, true);
    reloadTick += 1;
  }

  let displayTitle = $derived(
    loaded?.frontmatter?.title ?? loaded?.lookupItem?.title ?? rawPath,
  );
</script>

<svelte:head>
  <title>{displayTitle} · Inkling Research Graph</title>
</svelte:head>

{#if loading && loaded === null}
  <div class="state-card" role="status" aria-live="polite">
    <p>Fetching signed Markdown document and verifying BLAKE3 digest…</p>
  </div>
{:else if loadError !== null}
  <section class="state-card state-error" role="alert">
    <h1>
      {#if loadError.code === 'not_found'}
        Document not found in corpus
      {:else if loadError.code === 'invalid_path'}
        Invalid corpus document path
      {:else}
        Unable to load document
      {/if}
    </h1>
    <p class="error-path">{rawPath}</p>
    <p>{loadError.message}</p>
    <div class="error-actions">
      <a class="action-btn" href="/search">Return to search</a>
      <button type="button" class="action-btn" onclick={() => (reloadTick += 1)}>Retry</button>
    </div>
  </section>
{:else if loaded !== null}
  <div class="reader-layout">
    <article class="reading-column">
      <header class="doc-header">
        <p class="doc-path">{loaded.path}</p>
        {#if loaded.frontmatter?.title}
          <h1 class="doc-title">{loaded.frontmatter.title}</h1>
        {:else if !loaded.headings.some((h) => h.level === 1)}
          <h1 class="doc-title">{loaded.lookupItem?.title ?? loaded.path}</h1>
        {/if}
        {#if loaded.frontmatter?.description}
          <p class="doc-desc">{loaded.frontmatter.description}</p>
        {/if}
      </header>

      {#if loaded.verification.status === 'mismatch' || loaded.html === null}
        <section class="withheld-card" role="alert">
          <h2>✕ Digest mismatch · prose withheld</h2>
          <p>
            The downloaded Markdown file did not match the BLAKE3 digest recorded in your active
            browser search index. Prose is withheld to prevent displaying unverified or stale
            content.
          </p>
          <p class="hash-compare">
            Expected: {loaded.verification.expected_hash ?? 'invalid'}<br />
            Computed: {loaded.verification.computed_hash}
          </p>
          <button type="button" class="action-btn" onclick={handleReloadIndex}>
            Reload index and retry
          </button>
        </section>
      {:else}
        <!-- Sanitized strictly by DOMPurify inside #lib/markdown/render.ts -->
        <div class="prose">
          {@html loaded.html}
        </div>
      {/if}
    </article>

    <aside class="reader-rail" aria-label="Document metadata and navigation">
      <ProvenanceCard
        path={loaded.path}
        frontmatter={loaded.frontmatter}
        verification={loaded.verification}
        contentLength={loaded.contentLength}
        etag={loaded.etag}
        onReloadIndex={handleReloadIndex}
      />

      {#if loaded.headings.length > 0}
        <nav class="toc-card" aria-label="On this page">
          <h2 class="toc-heading">Contents</h2>
          <ul class="toc-list">
            {#each loaded.headings as heading (heading.id)}
              <li class="toc-level-{heading.level}">
                <a href="#{heading.id}">{heading.text}</a>
              </li>
            {/each}
          </ul>
        </nav>
      {/if}

      <RelationRail currentPath={loaded.path} {incoming} {outgoing} />

      <div class="rail-footer-links">
        <a href="/relations/{encodeCorpusRoutePath(loaded.path)}">Full 3-pane relations</a>
        <a href="/search">Back to search</a>
      </div>
    </aside>
  </div>
{/if}

<style>
  .reader-layout {
    display: grid;
    grid-template-columns: minmax(0, 70ch) 300px;
    justify-content: center;
    gap: 32px;
    align-items: start;
  }

  .reading-column {
    min-width: 0;
  }

  .doc-header {
    padding-bottom: 16px;
    margin-bottom: 20px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .doc-path {
    margin: 0 0 8px;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--accent-primary);
    overflow-wrap: anywhere;
    font-variant-ligatures: none;
  }

  .doc-title {
    margin: 0 0 10px;
    font-size: clamp(1.5rem, 2.5vw, 2.125rem);
    font-weight: 700;
    line-height: 1.18;
    letter-spacing: -0.022em;
  }

  .doc-desc {
    margin: 0;
    font-size: 1rem;
    color: var(--ink-secondary);
  }

  .reader-rail {
    position: sticky;
    top: calc(var(--header-height) + 16px);
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }

  .toc-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 14px;
  }

  .toc-heading {
    margin: 0 0 8px;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }

  .toc-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .toc-list a {
    display: block;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    line-height: 1.4;
    color: var(--ink-secondary);
    text-decoration: none;
  }

  .toc-list a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .toc-level-3 {
    padding-left: 12px;
  }

  .toc-level-4 {
    padding-left: 22px;
  }

  .rail-footer-links {
    display: flex;
    justify-content: space-between;
    font-family: var(--font-mono);
    font-size: 0.78rem;
  }

  .state-card,
  .withheld-card {
    max-width: 68ch;
    margin: 24px auto;
    padding: 20px 24px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }

  .state-error,
  .withheld-card {
    border-left: 3px solid var(--status-danger);
  }

  .error-path,
  .hash-compare {
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  .error-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 14px;
  }

  .action-btn {
    display: inline-flex;
    align-items: center;
    min-height: 40px;
    padding: 6px 14px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    color: var(--ink-primary);
    text-decoration: none;
    cursor: pointer;
  }

  .action-btn:hover {
    background-color: var(--surface-hover);
  }

  @media (max-width: 1079px) {
    .reader-layout {
      grid-template-columns: minmax(0, 1fr);
      gap: 24px;
    }

    .reader-rail {
      position: static;
    }
  }
</style>
