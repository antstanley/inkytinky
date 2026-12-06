<script lang="ts">
  import type { SearchItem } from 'okf-search-wasm';
  import { encodeCorpusRoutePath, extractRecordLabel } from '#lib/search/helpers.ts';

  interface Props {
    item: SearchItem;
  }

  let { item }: Props = $props();

  let docHref = $derived(`/doc/${encodeCorpusRoutePath(item.relative_path)}`);
  let relHref = $derived(`/relations/${encodeCorpusRoutePath(item.relative_path)}`);
  let trustLabel = $derived(
    extractRecordLabel(item.trust, ['declared_trust_tier', 'tier', 'status']),
  );
  let lifecycleLabel = $derived(extractRecordLabel(item.lifecycle, ['status', 'stage']));

  let matchedHeadings = $derived.by(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    for (const excerpt of item.excerpts) {
      const heading = excerpt.heading_ancestry[excerpt.heading_ancestry.length - 1];
      if (heading !== undefined && heading.length > 0 && !seen.has(heading)) {
        seen.add(heading);
        list.push(heading);
        if (list.length >= 4) {
          break;
        }
      }
    }
    return list;
  });

  let primarySnippet = $derived(item.excerpts[0]?.text ?? item.description ?? null);
</script>

<article class="result-card">
  <div class="card-top">
    <span class="corpus-path">{item.relative_path}</span>
    {#if item.score !== null && item.score !== undefined}
      <span class="score-pill">score {item.score.toFixed(2)}</span>
    {/if}
  </div>

  <h3 class="result-title">
    <a href={docHref}>{item.title || item.relative_path}</a>
  </h3>

  {#if primarySnippet !== null && primarySnippet.length > 0}
    <p class="snippet">{primarySnippet}</p>
  {/if}

  {#if matchedHeadings.length > 0}
    <div class="headings-row" aria-label="Matched section headings">
      {#each matchedHeadings as heading (heading)}
        <span class="heading-chip">§ {heading}</span>
      {/each}
    </div>
  {/if}

  <div class="meta-row">
    <div class="badges">
      {#if item.concept_type}
        <span class="meta-badge">{item.concept_type}</span>
      {/if}
      <span class="meta-badge">{item.entity_kind}</span>
      {#if trustLabel}
        <span class="meta-badge">{trustLabel}</span>
      {/if}
      {#if lifecycleLabel}
        <span class="meta-badge">{lifecycleLabel}</span>
      {/if}
      {#each item.tags.slice(0, 4) as tag (tag)}
        <span class="tag-badge">#{tag}</span>
      {/each}
    </div>

    <div class="card-actions">
      <a class="action-link" href={docHref}>Read →</a>
      <a class="action-link" href={relHref}>Relations</a>
    </div>
  </div>
</article>

<style>
  .result-card {
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-left: 3px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    transition: border-left-color 120ms ease-out, background-color 120ms ease-out;
  }

  .result-card:hover,
  .result-card:focus-within {
    border-left-color: var(--accent-primary);
    background-color: var(--surface-panel);
  }

  .card-top {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }

  .corpus-path {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--accent-primary);
    overflow-wrap: anywhere;
    font-variant-ligatures: none;
  }

  .score-pill {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-muted);
  }

  .result-title {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 1rem;
    font-weight: 600;
    line-height: 1.35;
  }

  .result-title a {
    color: var(--ink-primary);
    text-decoration: none;
  }

  .result-title a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .snippet {
    margin: 0;
    font-family: var(--font-prose);
    font-size: 0.9375rem;
    line-height: 1.55;
    color: var(--ink-secondary);
    display: -webkit-box;
    line-clamp: 3;
    -webkit-line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .headings-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .heading-chip {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    padding: 2px 8px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--accent-parchment);
  }

  .meta-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding-top: 8px;
    border-top: 1px solid var(--border-subtle);
  }

  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .meta-badge,
  .tag-badge {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    padding: 2px 7px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--ink-muted);
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: 14px;
    font-family: var(--font-mono);
    font-size: 0.8125rem;
  }

  .action-link {
    color: var(--link-default);
    text-decoration: none;
  }

  .action-link:hover {
    text-decoration: underline;
  }
</style>
