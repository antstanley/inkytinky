<script lang="ts">
  import type { BannerArtAsset } from '#lib/banner/schema.ts';

  interface Props {
    art: BannerArtAsset;
    alt: string;
    variant?: 'hero' | 'compact';
    caption?: string;
  }

  let { art, alt, variant = 'hero', caption }: Props = $props();
</script>

<div class="mascot-stage variant-{variant}">
  <span class="corner tl" aria-hidden="true">┌</span>
  <span class="corner tr" aria-hidden="true">┐</span>
  <span class="corner bl" aria-hidden="true">└</span>
  <span class="corner br" aria-hidden="true">┘</span>

  <pre
    class="ascii-art"
    role="img"
    aria-label={alt}
  >{#each art.data_rows as row, rowIdx (rowIdx)}{#each row as run, runIdx (runIdx)}{#if run[1] !== null}<span style="color: {run[1]}">{run[0]}</span>{:else}{run[0]}{/if}{/each}{#if rowIdx < art.data_rows.length - 1}{'\n'}{/if}{/each}</pre>

  <div class="floor-fade" aria-hidden="true"></div>

  {#if caption !== undefined && caption.length > 0}
    <p class="stage-caption">
      <span class="caption-rule" aria-hidden="true">├─ </span>{caption}
    </p>
  {/if}
</div>

<style>
  .mascot-stage {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    width: 100%;
    height: 100%;
    background: radial-gradient(
      circle at 50% 46%,
      var(--surface-accent-subtle) 0%,
      transparent 58%
    );
    overflow: hidden;
  }

  .mascot-stage.variant-compact {
    padding: 16px 12px 14px;
    gap: 10px;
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

  .variant-compact .ascii-art {
    font-size: 3.7px;
    line-height: 3.95px;
  }

  .corner {
    position: absolute;
    font-family: var(--font-mono);
    font-size: 14px;
    line-height: 1;
    color: var(--border-corner);
    pointer-events: none;
  }

  .variant-compact .corner {
    font-size: 12px;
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

  .variant-compact .corner.tl,
  .variant-compact .corner.tr {
    top: 8px;
  }

  .variant-compact .corner.bl,
  .variant-compact .corner.br {
    bottom: 8px;
  }

  .variant-compact .corner.tl,
  .variant-compact .corner.bl {
    left: 10px;
  }

  .variant-compact .corner.tr,
  .variant-compact .corner.br {
    right: 10px;
  }

  .floor-fade {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 28px;
    background: linear-gradient(to bottom, transparent, var(--mascot-fade-bg, var(--surface-banner)));
    pointer-events: none;
  }

  .variant-compact .floor-fade {
    height: 20px;
  }

  .stage-caption {
    position: relative;
    z-index: 2;
    margin: 0;
    padding: 0 22px;
    font-family: var(--font-mono);
    font-size: 0.6875rem;
    font-weight: 500;
    line-height: 1.2;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ink-muted);
    text-align: center;
  }

  .caption-rule {
    color: var(--accent-primary);
    margin-right: 4px;
  }

  @media (max-width: 959px) {
    .variant-hero {
      padding: 20px 12px;
    }

    .variant-hero .ascii-art {
      font-size: clamp(3.6px, 1.25vw, 5.8px);
      line-height: clamp(3.9px, 1.34vw, 6.2px);
    }
  }

  @media (max-width: 480px) {
    .variant-compact .ascii-art {
      font-size: clamp(3.1px, 1.08vw, 3.7px);
      line-height: clamp(3.3px, 1.15vw, 3.95px);
    }
  }
</style>
