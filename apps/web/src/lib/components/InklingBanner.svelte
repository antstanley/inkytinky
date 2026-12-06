<script lang="ts">
  import { BANNER_L2A } from '#lib/banner/l2a.ts';
  import { ARCHIVAL_CORPUS_DOCUMENT_COUNT } from '#lib/limits.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';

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
  <!-- Decorative microgrid and faint citation graph arcs -->
  <svg
    class="banner-bg"
    viewBox="0 0 1360 440"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    <defs>
      <pattern id="inkling-grid" width="32" height="32" patternUnits="userSpaceOnUse">
        <path
          d="M 32 0 L 0 0 0 32"
          fill="none"
          stroke="var(--grid-line)"
          stroke-width="0.6"
          opacity="0.45"
        />
      </pattern>
      <linearGradient id="inkling-top-rule" x1="0%" y1="0%" x2="100%" y2="0%">
        <stop offset="0%" stop-color="var(--accent-primary)" />
        <stop offset="58%" stop-color="var(--accent-rule-end)" />
        <stop offset="100%" stop-color="var(--accent-rule-end)" stop-opacity="0.12" />
      </linearGradient>
    </defs>
    <rect width="1360" height="440" fill="url(#inkling-grid)" />
    <g
      fill="none"
      stroke="var(--accent-primary)"
      stroke-width="1"
      opacity="0.13"
    >
      <path d="M 88 330 C 260 220, 440 160, 740 120" />
      <path d="M 150 345 C 360 310, 560 260, 820 210" />
      <path d="M 240 110 C 430 140, 620 205, 845 305" />
      <circle cx="88" cy="330" r="3" fill="var(--accent-primary)" />
      <circle cx="740" cy="120" r="3" fill="var(--accent-primary)" />
      <circle cx="820" cy="210" r="2.5" fill="var(--accent-primary)" />
      <circle cx="240" cy="110" r="2.5" fill="var(--accent-primary)" />
    </g>
    <rect x="0" y="0" width="1360" height="2" fill="url(#inkling-top-rule)" />
  </svg>

  <div class="copy-col">
    <p class="eyebrow">
      <span aria-hidden="true">├─ </span>INKLING 2 MINI · INFERENCE ENGINE CORPUS
    </p>

    <div class="headline-group">
      <h1 id="hero-title" class="hero-title">
        Inkling Research Graph<span class="cursor-bar" aria-hidden="true">_</span>
      </h1>
      <p class="subtitle">
        Citation-verified OKF corpus behind the
        <span class="engine-name">erisinky</span> Rust &amp; Metal inference engine — KV-cache
        cartridges, sparse paging &amp; quantization.
      </p>
    </div>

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

  <div class="art-stage">
    <span class="corner tl" aria-hidden="true">┌</span>
    <span class="corner tr" aria-hidden="true">┐</span>
    <span class="corner bl" aria-hidden="true">└</span>
    <span class="corner br" aria-hidden="true">┘</span>

    <pre
      class="ascii-art"
      role="img"
      aria-label="Inkling mascot portrait rendered in dense Nordwand Mono ASCII art holding a blue-tipped feather quill and crown parchment"
    >{#each BANNER_L2A.data_rows as row, rowIdx (rowIdx)}{#each row as run, runIdx (runIdx)}{#if run[1] !== null}<span style="color: {run[1]}">{run[0]}</span>{:else}{run[0]}{/if}{/each}{#if rowIdx < BANNER_L2A.data_rows.length - 1}{'\n'}{/if}{/each}</pre>

    <div class="floor-fade" aria-hidden="true"></div>
  </div>
</section>

<style>
  .inkling-banner {
    position: relative;
    width: 100%;
    max-width: var(--max-width-portal);
    height: 440px;
    margin: 0 auto;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 480px;
    grid-template-rows: 100%;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .banner-bg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }

  .copy-col {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 40px 44px 32px 56px;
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
    gap: 16px;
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

  .subtitle {
    margin: 0;
    max-width: 60ch;
    font-family: var(--font-mono);
    font-size: 0.90625rem;
    font-weight: 400;
    line-height: 1.6;
    color: var(--ink-secondary);
  }

  .engine-name {
    color: var(--accent-parchment);
    font-weight: 500;
  }

  .telemetry-strip {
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
    align-items: center;
    justify-content: center;
    border-left: 1px solid var(--border-subtle);
    background: radial-gradient(
      circle at 50% 46%,
      var(--surface-accent-subtle) 0%,
      transparent 58%
    );
    overflow: hidden;
  }

  .ascii-art {
    margin: 0;
    padding: 0;
    font-family: var(--font-mono);
    font-size: 5.8px;
    line-height: 6.2px;
    font-weight: 500;
    letter-spacing: 0;
    white-space: pre;
    font-variant-ligatures: none;
    font-feature-settings:
      'liga' 0,
      'dlig' 0,
      'calt' 0;
    user-select: none;
  }

  .corner {
    position: absolute;
    font-family: var(--font-mono);
    font-size: 14px;
    line-height: 1;
    color: var(--border-corner);
    pointer-events: none;
  }

  .corner.tl {
    top: 12px;
    left: 14px;
  }

  .corner.tr {
    top: 12px;
    right: 14px;
  }

  .corner.bl {
    bottom: 12px;
    left: 14px;
  }

  .corner.br {
    bottom: 12px;
    right: 14px;
  }

  .floor-fade {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 28px;
    background: linear-gradient(to bottom, transparent, var(--surface-banner));
    pointer-events: none;
  }

  @media (max-width: 959px) {
    .inkling-banner {
      height: auto;
      grid-template-columns: 1fr;
      grid-template-rows: auto auto;
    }

    .copy-col {
      padding: 24px 20px 20px;
      gap: 20px;
    }

    .art-stage {
      border-left: 0;
      border-top: 1px solid var(--border-subtle);
      padding: 20px 12px;
    }

    .ascii-art {
      font-size: clamp(3.6px, 1.25vw, 5.8px);
      line-height: clamp(3.9px, 1.34vw, 6.2px);
    }
  }
</style>
