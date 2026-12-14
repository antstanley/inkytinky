<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import type { SearchItem } from 'okf-search-wasm';
  import * as v from 'valibot';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import { RELATIONS_PAGE_SIZE } from '#lib/limits.ts';
  import { CorpusPathSchema } from '#lib/schemas.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import {
    encodeCorpusRoutePath,
    extractRecordLabel,
    normalizeRelationEdges,
    type NormalizedRelationEdge,
  } from '#lib/search/helpers.ts';
  import { pickDiverseMascotMeta } from '#lib/banner/pick.ts';
  import { buildNoteOgImagePath, resolveNoteMascotSeed } from '#lib/seo/og.ts';
  import type { PageProps } from './$types';

  let { data }: PageProps = $props();

  type EdgeKindFilter = 'all' | 'links_to' | 'cites' | 'field_ref';
  type TargetStateFilter = 'all' | 'resolved' | 'external' | 'unresolved';

  let corpusPath = $derived(page.params.path ?? '');
  let kindFilter = $state<EdgeKindFilter>('all');
  let stateFilter = $state<TargetStateFilter>('all');

  let selectedItem = $state<SearchItem | null>(null);
  let incomingAll = $state<readonly NormalizedRelationEdge[]>([]);
  let outgoingAll = $state<readonly NormalizedRelationEdge[]>([]);
  let incomingVisible = $state(RELATIONS_PAGE_SIZE);
  let outgoingVisible = $state(RELATIONS_PAGE_SIZE);
  let loading = $state(false);
  let relationError = $state<string | null>(null);

  let isHydrated = $derived(
    searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready',
  );

  $effect(() => {
    const rawKind = page.url.searchParams.get('kind');
    kindFilter =
      rawKind === 'links_to' || rawKind === 'cites' || rawKind === 'field_ref' ? rawKind : 'all';
    const rawState = page.url.searchParams.get('state');
    stateFilter =
      rawState === 'resolved' || rawState === 'external' || rawState === 'unresolved'
        ? rawState
        : 'all';
  });

  function updateFilterUrl(nextKind: EdgeKindFilter, nextState: TargetStateFilter): void {
    const params = new URLSearchParams();
    if (nextKind !== 'all') {
      params.set('kind', nextKind);
    }
    if (nextState !== 'all') {
      params.set('state', nextState);
    }
    const qs = params.toString();
    const base = `/relations/${encodeCorpusRoutePath(corpusPath)}`;
    void goto(qs.length > 0 ? `${base}?${qs}` : base, { replace: true, reset: false });
  }

  $effect(() => {
    const targetPath = corpusPath;
    const hydrated = isHydrated;
    if (targetPath.length === 0) {
      return;
    }
    const checkedPath = v.safeParse(CorpusPathSchema, targetPath);
    if (!checkedPath.success) {
      selectedItem = null;
      incomingAll = [];
      outgoingAll = [];
      relationError = `Invalid corpus document path: '${targetPath}'.`;
      loading = false;
      return;
    }
    if (!hydrated) {
      selectedItem = null;
      return;
    }

    let cancelled = false;
    selectedItem = null;
    loading = true;
    relationError = null;
    incomingVisible = RELATIONS_PAGE_SIZE;
    outgoingVisible = RELATIONS_PAGE_SIZE;

    void (async () => {
      const lookupRes = await searchClient.lookup({ by: 'path', value: targetPath, limit: 5 });
      if (cancelled) {
        return;
      }
      if (!lookupRes.ok) {
        selectedItem = null;
        incomingAll = [];
        outgoingAll = [];
        relationError = lookupRes.error.message;
        loading = false;
        return;
      }

      const item = lookupRes.value.items.find((entry) => entry.relative_path === targetPath) ?? null;
      selectedItem = item;
      if (item === null) {
        incomingAll = [];
        outgoingAll = [];
        relationError = `Document '${targetPath}' is outside the Tier 3/4 search index.`;
        loading = false;
        return;
      }

      const relRes = await searchClient.relations({
        seed_id: item.entity_id,
        direction: 'both',
        depth: 2,
      });
      if (cancelled) {
        return;
      }
      if (!relRes.ok) {
        incomingAll = [];
        outgoingAll = [];
        relationError = relRes.error.message;
        loading = false;
        return;
      }
      const normalized = normalizeRelationEdges(relRes.value, item.entity_id, targetPath);
      incomingAll = normalized.incoming;
      outgoingAll = normalized.outgoing;
      loading = false;
    })();

    return () => {
      cancelled = true;
    };
  });

  function matchesFilters(edge: NormalizedRelationEdge): boolean {
    if (kindFilter !== 'all' && edge.kind !== kindFilter) {
      return false;
    }
    if (stateFilter === 'resolved') {
      return edge.targetState === 'resolved';
    }
    if (stateFilter === 'external') {
      return edge.targetState === 'external';
    }
    if (stateFilter === 'unresolved') {
      return edge.targetState !== 'resolved' && edge.targetState !== 'external';
    }
    return true;
  }

  let activeSelectedItem = $derived(
    selectedItem !== null && selectedItem.relative_path === corpusPath ? selectedItem : null,
  );
  let filteredIncoming = $derived(incomingAll.filter(matchesFilters));
  let filteredOutgoing = $derived(outgoingAll.filter(matchesFilters));
  let trustLabel = $derived(
    extractRecordLabel(activeSelectedItem?.trust, ['declared_trust_tier', 'tier', 'status']),
  );
  let ssrDocMatches = $derived(data.docPath !== undefined && data.docPath === corpusPath);
  let resolvedDocPath = $derived(
    activeSelectedItem?.relative_path ?? (ssrDocMatches ? data.docPath : undefined),
  );
  let mascotSeed = $derived(corpusPath ? resolveNoteMascotSeed(corpusPath) : 'relations');
  let ogDocTitle = $derived(
    activeSelectedItem?.title ?? (ssrDocMatches ? data.docTitle : undefined) ?? corpusPath,
  );
  let ogDocDescription = $derived(
    activeSelectedItem?.description ?? (ssrDocMatches ? data.docDescription : undefined),
  );
  let ogImagePath = $derived(
    resolvedDocPath !== undefined
      ? buildNoteOgImagePath(resolvedDocPath, ssrDocMatches ? data.docHash : undefined)
      : undefined,
  );
  let ogImageAlt = $derived.by(() => {
    if (resolvedDocPath === undefined) {
      return undefined;
    }
    const mascot = pickDiverseMascotMeta(resolveNoteMascotSeed(resolvedDocPath));
    return `${ogDocTitle} — inkytinky citation relations card featuring the ${mascot.name} cyberpunk ASCII mascot`;
  });
</script>

<OpenGraphHead
  preset="relations"
  title={`Relations: ${ogDocTitle} · inkytinky`}
  description={ogDocDescription}
  imagePath={ogImagePath}
  imageAlt={ogImageAlt}
/>

<div class="relations-page">
  <header class="relations-toolbar">
    <div class="toolbar-brand">
      <AsyncMascotArt seed={mascotSeed} variant="avatar" />
      <div class="toolbar-title">
        <h1>Authored citation relations</h1>
        <p class="toolbar-path">{corpusPath}</p>
      </div>
    </div>

    <div class="filter-bar">
      <label class="filter-control">
        <span>Edge kind</span>
        <select
          value={kindFilter}
          onchange={(e) => {
            const val = e.currentTarget.value;
            if (val === 'all' || val === 'links_to' || val === 'cites' || val === 'field_ref') {
              kindFilter = val;
              updateFilterUrl(val, stateFilter);
            }
          }}
        >
          <option value="all">All kinds</option>
          <option value="links_to">links_to</option>
          <option value="cites">cites</option>
          <option value="field_ref">field_ref</option>
        </select>
      </label>

      <label class="filter-control">
        <span>Target state</span>
        <select
          value={stateFilter}
          onchange={(e) => {
            const val = e.currentTarget.value;
            if (val === 'all' || val === 'resolved' || val === 'external' || val === 'unresolved') {
              stateFilter = val;
              updateFilterUrl(kindFilter, val);
            }
          }}
        >
          <option value="all">All states</option>
          <option value="resolved">resolved (internal)</option>
          <option value="external">external (URL)</option>
          <option value="unresolved">unresolved / missing</option>
        </select>
      </label>
    </div>
  </header>

  {#if !isHydrated}
    <div class="status-box" role="status" aria-live="polite">
      Hydrating Stage 1 metadata shards for relation traversal…
    </div>
  {:else if loading}
    <div class="status-box" role="status" aria-live="polite">
      Querying authored graph neighborhood…
    </div>
  {:else if relationError !== null}
    <div class="status-box status-warn" role="status">
      <p>{relationError}</p>
      <a class="inline-btn" href="/doc/{encodeCorpusRoutePath(corpusPath)}">
        Open document in reader →
      </a>
    </div>
  {:else}
    <div class="three-pane">
      <section class="pane incoming-pane" aria-label="Referenced by">
        <h2 class="pane-heading">← Referenced by ({filteredIncoming.length})</h2>
        {#if filteredIncoming.length === 0}
          <p class="empty-copy">No incoming references match the current filters.</p>
        {:else}
          <ul class="edge-list">
            {#each filteredIncoming.slice(0, incomingVisible) as edge (edge.id)}
              <li>
                {#if edge.peerPath}
                  <a class="edge-card" href="/relations/{encodeCorpusRoutePath(edge.peerPath)}">
                    <span class="edge-title">
                      <span aria-hidden="true">← </span>{edge.peerTitle}
                    </span>
                    <span class="edge-meta">{edge.kind} · {edge.peerPath}</span>
                  </a>
                {:else}
                  <div class="edge-card is-static">
                    <span class="edge-title">
                      <span aria-hidden="true">○ </span>{edge.peerTitle}
                    </span>
                    <span class="edge-meta">{edge.kind} · {edge.targetState}</span>
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
          {#if filteredIncoming.length > incomingVisible}
            <button
              type="button"
              class="more-btn"
              onclick={() => (incomingVisible += RELATIONS_PAGE_SIZE)}
            >
              Show more ({filteredIncoming.length - incomingVisible} remaining)
            </button>
          {/if}
        {/if}
      </section>

      <section class="pane center-pane" aria-label="Selected document">
        <span class="center-eyebrow">Selected document</span>
        <h2 class="center-title">
          {activeSelectedItem?.title ?? (ssrDocMatches ? data.docTitle : undefined) ?? corpusPath}
        </h2>
        <p class="center-path">{corpusPath}</p>
        {#if activeSelectedItem?.description}
          <p class="center-desc">{activeSelectedItem.description}</p>
        {/if}
        <div class="center-badges">
          {#if activeSelectedItem?.concept_type}
            <span class="chip">{activeSelectedItem.concept_type}</span>
          {/if}
          {#if trustLabel}
            <span class="chip">{trustLabel}</span>
          {/if}
          <span class="chip">{incomingAll.length} in</span>
          <span class="chip">{outgoingAll.length} out</span>
        </div>
        <div class="center-actions">
          <a class="primary-action" href="/doc/{encodeCorpusRoutePath(corpusPath)}">
            Read document →
          </a>
        </div>
      </section>

      <section class="pane outgoing-pane" aria-label="References">
        <h2 class="pane-heading">References → ({filteredOutgoing.length})</h2>
        {#if filteredOutgoing.length === 0}
          <p class="empty-copy">No outgoing references match the current filters.</p>
        {:else}
          <ul class="edge-list">
            {#each filteredOutgoing.slice(0, outgoingVisible) as edge (edge.id)}
              <li>
                {#if edge.peerPath}
                  <a class="edge-card" href="/relations/{encodeCorpusRoutePath(edge.peerPath)}">
                    <span class="edge-title">
                      <span aria-hidden="true">→ </span>{edge.peerTitle}
                    </span>
                    <span class="edge-meta">{edge.kind} · {edge.peerPath}</span>
                  </a>
                {:else if edge.externalUrl}
                  <a
                    class="edge-card"
                    href={edge.externalUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    <span class="edge-title">
                      <span aria-hidden="true">↗ </span>{edge.peerTitle}
                    </span>
                    <span class="edge-meta">{edge.kind} · external</span>
                  </a>
                {:else}
                  <div class="edge-card is-static">
                    <span class="edge-title">
                      <span aria-hidden="true">○ </span>{edge.peerTitle}
                    </span>
                    <span class="edge-meta">{edge.kind} · {edge.targetState}</span>
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
          {#if filteredOutgoing.length > outgoingVisible}
            <button
              type="button"
              class="more-btn"
              onclick={() => (outgoingVisible += RELATIONS_PAGE_SIZE)}
            >
              Show more ({filteredOutgoing.length - outgoingVisible} remaining)
            </button>
          {/if}
        {/if}
      </section>
    </div>
  {/if}
</div>

<style>
  .relations-page {
    display: flex;
    flex-direction: column;
    gap: 24px;
  }

  .relations-toolbar {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: flex-end;
    gap: 14px 20px;
  }

  .toolbar-brand {
    display: flex;
    align-items: center;
    gap: 14px;
    min-width: 0;
  }

  .toolbar-title h1 {
    margin: 0;
    font-size: clamp(1.4rem, 2.4vw, 1.85rem);
  }

  .toolbar-path {
    margin: 4px 0 0;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    color: var(--accent-primary);
    overflow-wrap: anywhere;
  }

  .filter-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }

  .filter-control {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--ink-muted);
  }

  .filter-control select {
    min-height: 40px;
    padding: 6px 10px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
  }

  .three-pane {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 16px;
    align-items: start;
  }

  .pane {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .pane-heading,
  .center-eyebrow {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--ink-muted);
  }

  .center-title {
    margin: 0;
    font-size: 1.15rem;
    color: var(--ink-primary);
  }

  .center-path {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--accent-primary);
    overflow-wrap: anywhere;
  }

  .center-desc {
    margin: 0;
    font-size: 0.92rem;
    color: var(--ink-secondary);
  }

  .center-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .chip {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    padding: 2px 8px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--ink-secondary);
  }

  .primary-action,
  .inline-btn,
  .more-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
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

  .primary-action:hover,
  .inline-btn:hover,
  .more-btn:hover {
    background-color: var(--surface-hover);
  }

  .edge-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .edge-card {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    text-decoration: none;
    color: var(--ink-primary);
    transition: border-color 120ms ease-out, background-color 120ms ease-out;
  }

  a.edge-card:hover {
    border-color: var(--border-strong);
    background-color: var(--surface-hover);
  }

  .edge-card.is-static {
    color: var(--ink-muted);
  }

  .edge-title {
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .edge-meta {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    color: var(--ink-muted);
    overflow-wrap: anywhere;
  }

  .empty-copy {
    margin: 0;
    font-size: 0.875rem;
    color: var(--ink-muted);
  }

  .status-box {
    padding: 18px 20px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.85rem;
  }

  .status-warn {
    color: var(--status-warning);
  }

  @media (max-width: 767px) {
    .three-pane {
      grid-template-columns: 1fr;
    }

    .center-pane {
      order: -1;
    }
  }
</style>
