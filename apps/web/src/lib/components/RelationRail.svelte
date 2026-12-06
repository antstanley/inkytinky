<script lang="ts">
  import { encodeCorpusRoutePath, type NormalizedRelationEdge } from '#lib/search/helpers.ts';

  interface Props {
    currentPath: string;
    incoming: readonly NormalizedRelationEdge[];
    outgoing: readonly NormalizedRelationEdge[];
  }

  let { currentPath, incoming, outgoing }: Props = $props();

  const PREVIEW_MAX = 8;
  let fullExplorerHref = $derived(`/relations/${encodeCorpusRoutePath(currentPath)}`);
</script>

<section class="relation-rail" aria-label="Document relations summary">
  <div class="rail-header">
    <h2 class="rail-heading">Authored relations</h2>
    <a class="rail-more" href={fullExplorerHref}>3-pane view →</a>
  </div>

  <div class="rail-block">
    <h3 class="sub-heading">← Referenced by ({incoming.length})</h3>
    {#if incoming.length === 0}
      <p class="empty-note">No indexed incoming references.</p>
    {:else}
      <ul class="rel-list">
        {#each incoming.slice(0, PREVIEW_MAX) as edge (edge.id)}
          <li>
            {#if edge.peerPath}
              <a href="/doc/{encodeCorpusRoutePath(edge.peerPath)}">
                <span aria-hidden="true">← </span>{edge.peerTitle}
              </a>
            {:else}
              <span class="unresolved"><span aria-hidden="true">○ </span>{edge.peerTitle}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="rail-block">
    <h3 class="sub-heading">References → ({outgoing.length})</h3>
    {#if outgoing.length === 0}
      <p class="empty-note">No indexed outgoing references.</p>
    {:else}
      <ul class="rel-list">
        {#each outgoing.slice(0, PREVIEW_MAX) as edge (edge.id)}
          <li>
            {#if edge.peerPath}
              <a href="/doc/{encodeCorpusRoutePath(edge.peerPath)}">
                <span aria-hidden="true">→ </span>{edge.peerTitle}
              </a>
            {:else if edge.externalUrl}
              <a href={edge.externalUrl} target="_blank" rel="noopener noreferrer">
                <span aria-hidden="true">↗ </span>{edge.peerTitle}
              </a>
            {:else}
              <span class="unresolved"><span aria-hidden="true">○ </span>{edge.peerTitle}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>

<style>
  .relation-rail {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .rail-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .rail-heading {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--ink-primary);
  }

  .rail-more {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--link-default);
    text-decoration: none;
  }

  .rail-more:hover {
    text-decoration: underline;
  }

  .rail-block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sub-heading {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-muted);
  }

  .empty-note {
    margin: 0;
    font-size: 0.8125rem;
    color: var(--ink-muted);
  }

  .rel-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .rel-list a,
  .unresolved {
    display: block;
    font-family: var(--font-mono);
    font-size: 0.78rem;
    line-height: 1.4;
    overflow-wrap: anywhere;
    text-decoration: none;
  }

  .rel-list a {
    color: var(--link-default);
  }

  .rel-list a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .unresolved {
    color: var(--ink-muted);
  }
</style>
