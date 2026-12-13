<script lang="ts">
  import { goto } from '$app/navigation';
  import { onMount } from 'svelte';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import { SEED_DOCUMENTS, encodeCorpusRoutePath } from '#lib/search/helpers.ts';

  const DEFAULT_SEED = SEED_DOCUMENTS[0].path;

  onMount(() => {
    void goto(`/relations/${encodeCorpusRoutePath(DEFAULT_SEED)}`, { replace: true });
  });
</script>

<OpenGraphHead preset="relations" />

<section class="redirect-card" role="status" aria-live="polite">
  <div class="redirect-art">
    <AsyncMascotArt mascotId="cdmx" variant="compact" caption="CDMX · CITATION LEDGER" />
  </div>
  <h1>3-Pane Relation Explorer</h1>
  <p>Opening default seed document ({DEFAULT_SEED})…</p>
  <ul>
    {#each SEED_DOCUMENTS as seed (seed.path)}
      <li>
        <a href="/relations/{encodeCorpusRoutePath(seed.path)}">{seed.title}</a>
      </li>
    {/each}
  </ul>
</section>

<style>
  .redirect-card {
    max-width: 64ch;
    margin: 24px auto;
    padding: 20px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }
</style>
