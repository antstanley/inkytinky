<script lang="ts">
  import type { Snippet } from 'svelte';
  import { BANNER_L2A, BANNER_L2A_ALT } from '#lib/banner/l2a.ts';
  import MascotArt from '#lib/components/MascotArt.svelte';
  import { ARCHIVAL_CORPUS_DOCUMENT_COUNT } from '#lib/limits.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';

  interface Props {
    children?: Snippet;
  }

  let { children }: Props = $props();

  function getIndexedDocumentCount(): number | null {
    const gen = searchClient.statusSnapshot?.generation;
    if (gen === null || gen === undefined) {
      return null;
    }
    const counts = gen['counts'];
    if (typeof counts !== 'object' || counts === null) {
      return null;
    }
    const docs = (counts as Record<string, unknown>)['documents'];
    return typeof docs === 'number' && Number.isFinite(docs) ? docs : null;
  }

  let indexedCount = $derived(getIndexedDocumentCount());
</script>

<section class="inkling-banner" aria-labelledby="hero-title">
  <div class="art-stage">
    <MascotArt
      art={BANNER_L2A}
      alt={BANNER_L2A_ALT}
      variant="hero"
      scrollDissipate
      twinkleCartridges
    />
  </div>

  <div class="copy-col">
    <div class="headline-group">
      <p class="eyebrow">
        <span aria-hidden="true">├─ </span>INKLING 2 MINI · TINKY WITH INKY
      </p>
      <h1 id="hero-title" class="hero-title">
        inkytinky<span class="cursor-bar" aria-hidden="true">_</span>
      </h1>
    </div>

    {#if children}
      <div class="banner-slot">
        {@render children()}
      </div>
    {/if}

    <div class="telemetry-strip">
      {#if indexedCount !== null}
        <span class="telemetry-item">
          <strong class="telemetry-val">{indexedCount.toLocaleString()}</strong> indexed
          <span class="telemetry-sep" aria-hidden="true">·</span>
          <strong class="telemetry-val">{ARCHIVAL_CORPUS_DOCUMENT_COUNT.toLocaleString()}</strong>
          archival notes
        </span>
      {:else}
        <span class="telemetry-item">
          <strong class="telemetry-val">{ARCHIVAL_CORPUS_DOCUMENT_COUNT.toLocaleString()}</strong>
          OKF v0.2 notes
        </span>
      {/if}
      <span class="telemetry-pipe" aria-hidden="true">│</span>
      <span class="telemetry-item">
        <strong class="telemetry-val">128-hop</strong> citation graph
      </span>
      <span class="telemetry-pipe" aria-hidden="true">│</span>
      <span class="telemetry-item">
        <strong class="telemetry-val">okf-search-wasm</strong>
      </span>
      <span class="telemetry-pipe" aria-hidden="true">│</span>
      <span class="telemetry-item">
        <span class="diamond-marker" aria-hidden="true">◆</span> Inkling 2 Mini
      </span>
    </div>
  </div>
</section>

<style>
  .inkling-banner {
    position: relative;
    width: 100%;
    max-width: var(--max-width-portal);
    height: 640px;
    margin: 0 auto;
    display: grid;
    grid-template-columns: 650px minmax(0, 1fr);
    grid-template-rows: 100%;
    overflow: hidden;
  }

  .copy-col {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 28px;
    padding: 28px 0 24px 28px;
    min-width: 0;
  }

  .eyebrow {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 500;
    line-height: 1.2;
    letter-spacing: 0.11em;
    text-transform: uppercase;
    color: var(--accent-primary);
  }

  .headline-group {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .hero-title {
    margin: 0;
    font-family: var(--font-mono);
    font-size: clamp(1.85rem, 3.6vw, 2.875rem);
    font-weight: 700;
    line-height: 1.08;
    letter-spacing: -0.028em;
    color: var(--ink-primary);
  }

  .cursor-bar {
    color: var(--accent-primary);
  }

  .banner-slot {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .telemetry-strip {
    margin-top: auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding-top: 20px;
    border-top: 1px solid var(--border-subtle);
    font-family: var(--font-mono);
    font-size: 0.78125rem;
    color: var(--ink-muted);
  }

  .telemetry-val {
    color: var(--ink-primary);
    font-weight: 500;
  }

  .telemetry-pipe {
    color: var(--border-divider);
  }

  .telemetry-sep {
    margin: 0 4px;
    color: var(--ink-muted);
  }

  .diamond-marker {
    color: var(--accent-crimson);
    margin-right: 4px;
  }

  .art-stage {
    position: relative;
    z-index: 1;
    display: flex;
    overflow: hidden;
    --mascot-fade-bg: var(--surface-canvas);
  }

  @media (max-width: 1199px) {
    .inkling-banner {
      height: 540px;
      grid-template-columns: 520px minmax(0, 1fr);
    }
  }

  @media (max-width: 959px) {
    .inkling-banner {
      height: auto;
      grid-template-columns: 1fr;
      grid-template-rows: auto auto;
    }

    .copy-col {
      padding: 16px 0 12px;
      gap: 20px;
    }

    .art-stage {
      border: 0;
    }
  }
</style>
