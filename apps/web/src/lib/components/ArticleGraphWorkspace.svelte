<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import DependencyGraphSidebar from '#lib/components/DependencyGraphSidebar.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import ProvenanceCard from '#lib/components/ProvenanceCard.svelte';
  import RelationRail from '#lib/components/RelationRail.svelte';
  import {
    type DependencyGraph,
    type GraphDirection,
    buildDependencyGraph,
    clampGraphDepth,
    parseGraphDirection,
  } from '#lib/graph/dependents.ts';
  import { GRAPH_DEPTH_DEFAULT } from '#lib/limits.ts';
  import { documentLoader, type LoadedDocument } from '#lib/markdown/loader.ts';
  import type { AppError } from '#lib/schemas.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import {
    encodeCorpusRoutePath,
    normalizeRelationEdges,
    type NormalizedRelationEdge,
  } from '#lib/search/helpers.ts';
  import { pickDiverseMascotMeta } from '#lib/banner/pick.ts';
  import { buildNoteOgImagePath, resolveNoteMascotSeed } from '#lib/seo/og.ts';

  interface Props {
    corpusPath: string;
    routePrefix: '/doc' | '/graph';
    initialDoc?: LoadedDocument | null;
    initialError?: AppError | null;
  }

  let { corpusPath, routePrefix, initialDoc = null, initialError = null }: Props = $props();

  let depth = $state<number>(GRAPH_DEPTH_DEFAULT);
  let direction = $state<GraphDirection>('dependents');
  let clientLoaded = $state<LoadedDocument | null>(null);
  let clientLoadedPath = $state<string | null>(null);
  let clientLoadError = $state<AppError | null>(null);
  let loadingDoc = $state(false);
  let incoming = $state<readonly NormalizedRelationEdge[]>([]);
  let outgoing = $state<readonly NormalizedRelationEdge[]>([]);

  let graph = $state<DependencyGraph | null>(null);
  let loadingGraph = $state(false);
  let graphError = $state<string | null>(null);
  let reloadTick = $state(0);
  let navHistory = $state<readonly { readonly path: string; readonly title: string }[]>([]);

  let isIndexHydrated = $derived(
    searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready',
  );
  let loaded = $derived(
    clientLoaded !== null && clientLoadedPath === corpusPath
      ? clientLoaded
      : initialDoc !== null && initialDoc.path === corpusPath
        ? initialDoc
        : null,
  );
  let loadError = $derived(
    loaded !== null
      ? null
      : clientLoadError !== null
        ? clientLoadError
        : initialDoc === null
          ? initialError
          : null,
  );

  // Sync depth & direction controls from URL search params.
  $effect(() => {
    const rawDepth = page.url.searchParams.get('depth');
    depth = rawDepth !== null ? clampGraphDepth(Number(rawDepth)) : GRAPH_DEPTH_DEFAULT;
    direction = parseGraphDirection(page.url.searchParams.get('dir'));
  });

  function buildRouteUrl(targetPath: string, nextDepth: number, nextDir: GraphDirection): string {
    const params = new URLSearchParams();
    if (nextDepth !== GRAPH_DEPTH_DEFAULT) {
      params.set('depth', String(nextDepth));
    }
    if (nextDir !== 'dependents') {
      params.set('dir', nextDir);
    }
    const qs = params.toString();
    const base = `${routePrefix}/${encodeCorpusRoutePath(targetPath)}`;
    return qs.length > 0 ? `${base}?${qs}` : base;
  }

  function handleSelectArticle(nextPath: string): void {
    if (nextPath === corpusPath) {
      return;
    }
    const existingIdx = navHistory.findIndex((entry) => entry.path === nextPath);
    if (existingIdx !== -1) {
      navHistory = navHistory.slice(0, existingIdx);
    } else if (corpusPath.length > 0) {
      navHistory = [...navHistory, { path: corpusPath, title: displayTitle }];
    }
    void goto(buildRouteUrl(nextPath, depth, direction));
  }

  function handleDepthChange(nextDepth: number): void {
    const clamped = clampGraphDepth(nextDepth);
    depth = clamped;
    if (corpusPath.length > 0) {
      void goto(buildRouteUrl(corpusPath, clamped, direction), { replace: true, reset: false });
    }
  }

  function handleDirectionChange(nextDirection: GraphDirection): void {
    direction = nextDirection;
    if (corpusPath.length > 0) {
      void goto(buildRouteUrl(corpusPath, depth, nextDirection), { replace: true, reset: false });
    }
  }

  // Load and BLAKE3-verify the active Markdown article for the right-hand 2/3 pane.
  $effect(() => {
    const targetPath = corpusPath;
    const stage = searchClient.stage;
    const hydrated = isIndexHydrated;
    const tick = reloadTick;
    const hasSsrDoc = initialDoc !== null && initialDoc.path === targetPath;

    if (targetPath.length === 0) {
      clientLoaded = null;
      clientLoadedPath = null;
      clientLoadError = { code: 'invalid_path', message: 'No corpus document path specified.' };
      return;
    }

    // Keep the SSR-rendered article visible until the Web Worker index finishes hydrating
    // (unless the user explicitly triggered a reload).
    if (hasSsrDoc && !hydrated && tick === 0) {
      clientLoadError = null;
      loadingDoc = false;
      return;
    }

    if (stage === 'loading_manifest' && !hasSsrDoc) {
      clientLoadError = null;
      loadingDoc = true;
      return;
    }

    const controller = new AbortController();
    if (!hasSsrDoc) {
      loadingDoc = true;
    }
    clientLoadError = null;
    incoming = [];
    outgoing = [];

    void (async () => {
      const res = await documentLoader.load(targetPath, {
        signal: controller.signal,
        ...(hydrated
          ? {
              lookupByPath: (path) => searchClient.lookup({ by: 'path', value: path, limit: 5 }),
              searchMetadata: (req) => searchClient.search(req),
            }
          : {}),
      });
      if (controller.signal.aborted) {
        return;
      }
      if (!res.ok) {
        if (!hasSsrDoc) {
          clientLoaded = null;
          clientLoadedPath = null;
          clientLoadError = res.error;
        }
        loadingDoc = false;
        return;
      }
      clientLoaded = res.value;
      clientLoadedPath = targetPath;
      clientLoadError = null;
      loadingDoc = false;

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

  // Traverse multi-hop dependents graph for the left-hand 1/3 sidebar.
  $effect(() => {
    const targetPath = corpusPath;
    const activeDepth = depth;
    const activeDirection = direction;
    const hydrated = isIndexHydrated;
    const _tick = reloadTick;
    void _tick;

    if (targetPath.length === 0 || !hydrated) {
      return;
    }

    const controller = new AbortController();
    loadingGraph = true;
    graphError = null;

    void (async () => {
      const built = await buildDependencyGraph(
        targetPath,
        {
          depth: activeDepth,
          direction: activeDirection,
          signal: controller.signal,
        },
        {
          lookupByPath: (path) => searchClient.lookup({ by: 'path', value: path, limit: 5 }),
          getRelations: (req) => searchClient.relations(req),
        },
      );
      if (controller.signal.aborted) {
        return;
      }
      loadingGraph = false;
      if (built === null) {
        graph = null;
        graphError = `Document '${targetPath}' is outside the indexed citation graph.`;
        return;
      }
      graph = built;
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
    loaded?.frontmatter?.title ?? loaded?.lookupItem?.title ?? corpusPath,
  );
  let parentArticle = $derived(
    navHistory.length > 0 ? (navHistory[navHistory.length - 1] ?? null) : null,
  );
  let shortHash = $derived(loaded !== null ? loaded.verification.computed_hash.slice(0, 19) : '');
  let mascotSeed = $derived(resolveNoteMascotSeed(loaded?.path ?? corpusPath));
  let ogImagePath = $derived.by(() => {
    const target = loaded?.path ?? corpusPath;
    if (target.length === 0) {
      return undefined;
    }
    const hashVersion = loaded?.verification.computed_hash.replace(/^blake3:/, '').slice(0, 10);
    return buildNoteOgImagePath(target, hashVersion);
  });
  let ogImageAlt = $derived.by(() => {
    if (displayTitle.length === 0) {
      return undefined;
    }
    const mascot = pickDiverseMascotMeta(mascotSeed);
    return `${displayTitle} — inkytinky research note preview card featuring the ${mascot.name} cyberpunk ASCII mascot`;
  });
</script>

<OpenGraphHead
  preset={routePrefix === '/graph' ? 'graph' : 'doc'}
  title={routePrefix === '/graph'
    ? `Graph: ${displayTitle} · inkytinky`
    : `${displayTitle} · inkytinky`}
  description={loaded?.frontmatter?.description ??
    loaded?.lookupItem?.description ??
    loaded?.ogExcerpt ??
    undefined}
  imagePath={ogImagePath}
  imageAlt={ogImageAlt}
/>

<div class="split-workspace">
  <div class="sidebar-col">
    <DependencyGraphSidebar
      rootPath={corpusPath}
      {graph}
      {parentArticle}
      {depth}
      {direction}
      loading={loadingGraph}
      hydrated={isIndexHydrated}
      errorMessage={graphError}
      onSelectArticle={handleSelectArticle}
      onDepthChange={handleDepthChange}
      onDirectionChange={handleDirectionChange}
    />
  </div>

  <div class="article-col">
    {#if loadingDoc && loaded === null}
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
        <p class="error-path">{corpusPath}</p>
        <p>{loadError.message}</p>
        <div class="error-actions">
          <a class="action-btn" href="/search">Return to search</a>
          <button type="button" class="action-btn" onclick={() => (reloadTick += 1)}>Retry</button>
        </div>
      </section>
    {:else if loaded !== null}
      <article class="reading-article">
        <header class="doc-header">
          <div class="doc-header-main">
            <div class="doc-header-copy">
              <div class="doc-eyebrow-row">
                <p class="doc-path">{loaded.path}</p>
                <span
                  class="verify-chip"
                  class:is-verified={loaded.verification.status === 'verified'}
                  class:is-warn={loaded.verification.status === 'archival_unindexed'}
                  class:is-danger={loaded.verification.status === 'mismatch'}
                >
                  {#if loaded.verification.status === 'verified'}
                    ✓ Verified · {shortHash}…
                  {:else if loaded.verification.status === 'archival_unindexed'}
                    ▲ Archival
                  {:else}
                    ✕ Digest mismatch
                  {/if}
                </span>
              </div>

              {#if loaded.frontmatter?.title}
                <h1 class="doc-title">{loaded.frontmatter.title}</h1>
              {:else if !loaded.headings.some((h) => h.level === 1)}
                <h1 class="doc-title">{loaded.lookupItem?.title ?? loaded.path}</h1>
              {/if}

              {#if loaded.frontmatter?.description}
                <p class="doc-desc">{loaded.frontmatter.description}</p>
              {/if}
            </div>

            <div class="doc-header-avatar">
              <AsyncMascotArt seed={mascotSeed} variant="avatar" />
            </div>
          </div>

          <div class="doc-tools-strip">
            <details class="meta-disclosure">
              <summary>Provenance &amp; metadata</summary>
              <div class="disclosure-panel">
                <ProvenanceCard
                  path={loaded.path}
                  frontmatter={loaded.frontmatter}
                  verification={loaded.verification}
                  contentLength={loaded.contentLength}
                  etag={loaded.etag}
                  onReloadIndex={handleReloadIndex}
                />
              </div>
            </details>

            {#if loaded.headings.length > 0}
              <details class="meta-disclosure">
                <summary>Contents ({loaded.headings.length})</summary>
                <nav class="disclosure-panel toc-panel" aria-label="On this page">
                  <ul class="toc-list">
                    {#each loaded.headings as heading (heading.id)}
                      <li class="toc-level-{heading.level}">
                        <a href="#{heading.id}">{heading.text}</a>
                      </li>
                    {/each}
                  </ul>
                </nav>
              </details>
            {/if}

            <details class="meta-disclosure">
              <summary>Relations ({incoming.length} in · {outgoing.length} out)</summary>
              <div class="disclosure-panel">
                <RelationRail currentPath={loaded.path} {incoming} {outgoing} />
              </div>
            </details>

            <a class="strip-link" href="/relations/{encodeCorpusRoutePath(loaded.path)}">
              3-pane relations →
            </a>
          </div>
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
    {/if}
  </div>
</div>

<style>
  /* Canonical 1/3 left graph sidebar, 2/3 right article reader split */
  .split-workspace {
    display: grid;
    grid-template-columns: 460px minmax(0, 1fr);
    gap: 36px;
    align-items: start;
  }

  .sidebar-col,
  .article-col {
    min-width: 0;
  }

  .reading-article {
    min-width: 0;
  }

  .doc-header {
    margin-bottom: 28px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .doc-header-main {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 16px;
  }

  .doc-header-copy {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .doc-header-avatar {
    flex-shrink: 0;
  }

  .doc-eyebrow-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
  }

  .doc-path {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--accent-primary);
    overflow-wrap: anywhere;
    font-variant-ligatures: none;
  }

  .verify-chip {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    padding: 2px 8px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    white-space: nowrap;
  }

  .verify-chip.is-verified {
    color: var(--status-verified);
  }

  .verify-chip.is-warn {
    color: var(--status-warning);
  }

  .verify-chip.is-danger {
    color: var(--status-danger);
  }

  .doc-title {
    margin: 0;
    font-size: clamp(1.45rem, 2.3vw, 2.05rem);
    font-weight: 700;
    line-height: 1.18;
    letter-spacing: -0.022em;
  }

  .doc-desc {
    margin: 0;
    font-size: 0.98rem;
    color: var(--ink-secondary);
  }

  .doc-tools-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: 8px 10px;
    padding-top: 4px;
  }

  .meta-disclosure {
    flex: 0 1 auto;
    max-width: 100%;
  }

  .meta-disclosure summary {
    list-style: none;
    display: inline-flex;
    align-items: center;
    min-height: 32px;
    padding: 4px 10px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-secondary);
    cursor: pointer;
    user-select: none;
  }

  .meta-disclosure summary:hover,
  .meta-disclosure[open] summary {
    border-color: var(--border-strong);
    color: var(--ink-primary);
    background-color: var(--surface-elevated);
  }

  .disclosure-panel {
    margin-top: 8px;
    width: min(520px, 100%);
  }

  .toc-panel {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 12px 14px;
  }

  .toc-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 5px;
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

  .strip-link {
    display: inline-flex;
    align-items: center;
    min-height: 32px;
    padding: 4px 10px;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--link-default);
    text-decoration: none;
  }

  .strip-link:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .state-card,
  .withheld-card {
    padding: 20px 24px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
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

  @media (max-width: 1099px) {
    .split-workspace {
      grid-template-columns: 380px minmax(0, 1fr);
      gap: 24px;
    }
  }

  @media (max-width: 959px) {
    .split-workspace {
      grid-template-columns: minmax(0, 1fr);
      gap: 18px;
    }
  }
</style>
