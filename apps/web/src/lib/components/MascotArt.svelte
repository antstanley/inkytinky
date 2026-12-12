<script lang="ts">
  import type { BannerArtAsset } from '#lib/banner/schema.ts';

  interface Props {
    art: BannerArtAsset;
    alt: string;
    variant?: 'hero' | 'compact';
    caption?: string;
    scrollDissipate?: boolean;
  }

  let { art, alt, variant = 'hero', caption, scrollDissipate = false }: Props = $props();

  let stageEl: HTMLDivElement | null = $state(null);

  function hash01(seed: number): number {
    const x = Math.sin(seed * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  }

  interface RowMotion {
    delay: string;
    span: string;
    dir: number;
    drift: string;
    lift: string;
  }

  let rowMotions = $derived.by((): RowMotion[] => {
    const total = Math.max(1, art.data_rows.length - 1);
    return art.data_rows.map((_, idx) => {
      const h1 = hash01(idx + 1);
      const h2 = hash01(idx * 3 + 17);
      const h3 = hash01(idx * 7 + 41);
      const delay = (idx / total) * 0.16 + h1 * 0.22;
      const span = Math.min(0.68, Math.max(0.28, 1 - delay));
      const dir = idx % 2 === 0 ? 1 : -1;
      const drift = 95 + h2 * 185;
      const lift = (h3 - 0.5) * 18;
      return {
        delay: delay.toFixed(4),
        span: span.toFixed(4),
        dir,
        drift: drift.toFixed(1),
        lift: lift.toFixed(1),
      };
    });
  });

  $effect(() => {
    if (!scrollDissipate || stageEl === null) {
      return;
    }

    const el = stageEl;
    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
    let rafId = 0;

    const update = (): void => {
      rafId = 0;
      if (reducedMotion.matches) {
        el.style.setProperty('--scroll-p', '0');
        return;
      }
      const maxScroll = Math.max(312, el.offsetHeight * 0.8);
      const p = Math.min(1, Math.max(0, window.scrollY / maxScroll));
      el.style.setProperty('--scroll-p', p.toFixed(4));
    };

    const scheduleUpdate = (): void => {
      if (rafId === 0) {
        rafId = window.requestAnimationFrame(update);
      }
    };

    update();
    window.addEventListener('scroll', scheduleUpdate, { passive: true });
    window.addEventListener('resize', scheduleUpdate, { passive: true });
    reducedMotion.addEventListener('change', scheduleUpdate);

    return () => {
      if (rafId !== 0) {
        window.cancelAnimationFrame(rafId);
      }
      window.removeEventListener('scroll', scheduleUpdate);
      window.removeEventListener('resize', scheduleUpdate);
      reducedMotion.removeEventListener('change', scheduleUpdate);
      el.style.removeProperty('--scroll-p');
    };
  });
</script>

<div
  bind:this={stageEl}
  class="mascot-stage variant-{variant}"
  class:scroll-dissipate={scrollDissipate}
>
  <span class="corner tl" aria-hidden="true">┌</span>
  <span class="corner tr" aria-hidden="true">┐</span>
  <span class="corner bl" aria-hidden="true">└</span>
  <span class="corner br" aria-hidden="true">┘</span>

  {#if scrollDissipate}
    <pre
      class="ascii-art"
      role="img"
      aria-label={alt}
    >{#each art.data_rows as row, rowIdx (rowIdx)}{@const m = rowMotions[rowIdx] ?? { delay: '0', span: '1', dir: 1, drift: '120', lift: '0' }}<span
          class="ascii-row"
          style="--row-delay:{m.delay};--row-span:{m.span};--row-dir:{m.dir};--row-drift:{m.drift};--row-lift:{m.lift};"
        >{#each row as run, runIdx (runIdx)}{#if run[1] !== null}<span style="color: {run[1]}"
              >{run[0]}</span
            >{:else}{run[0]}{/if}{/each}</span
      >{/each}</pre>
  {:else}
    <pre
      class="ascii-art"
      role="img"
      aria-label={alt}
    >{#each art.data_rows as row, rowIdx (rowIdx)}{#each row as run, runIdx (runIdx)}{#if run[1] !== null}<span style="color: {run[1]}">{run[0]}</span>{:else}{run[0]}{/if}{/each}{#if rowIdx < art.data_rows.length - 1}{'\n'}{/if}{/each}</pre>
  {/if}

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
    font-size: 9.4px;
    line-height: 10px;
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

  .scroll-dissipate {
    --scroll-p: 0;
    mask-image: linear-gradient(
      to right,
      transparent 0%,
      #000 2.5%,
      #000 97.5%,
      transparent 100%
    );
    -webkit-mask-image: linear-gradient(
      to right,
      transparent 0%,
      #000 2.5%,
      #000 97.5%,
      transparent 100%
    );
  }

  .scroll-dissipate .corner {
    opacity: calc(1 - min(1, var(--scroll-p, 0) * 1.4));
  }

  .scroll-dissipate .ascii-row {
    display: block;
    --rp: clamp(0, calc((var(--scroll-p, 0) - var(--row-delay)) / var(--row-span)), 1);
    --e: calc(var(--rp) * var(--rp));
    transform: translate3d(
        calc(var(--e) * var(--row-dir) * var(--row-drift) * 1px),
        calc(var(--e) * var(--row-lift) * 1px),
        0
      )
      scaleX(calc(1 + var(--e) * 0.16))
      scaleY(calc(1 - var(--e) * 0.42));
    opacity: calc(1 - var(--rp));
    will-change: transform, opacity;
  }

  @media (prefers-reduced-motion: reduce) {
    .scroll-dissipate .ascii-row {
      transform: none;
      opacity: 1;
      will-change: auto;
    }

    .scroll-dissipate .corner {
      opacity: 1;
    }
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
    top: 6px;
    left: 6px;
  }

  .corner.tr {
    top: 6px;
    right: 6px;
  }

  .corner.bl {
    bottom: 6px;
    left: 6px;
  }

  .corner.br {
    bottom: 6px;
    right: 6px;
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

  @media (max-width: 1199px) {
    .variant-hero .ascii-art {
      font-size: 7.6px;
      line-height: 8.1px;
    }
  }

  @media (max-width: 959px) {
    .variant-hero {
      padding: 8px 6px;
    }

    .variant-hero .ascii-art {
      font-size: clamp(4.4px, 1.42vw, 9.4px);
      line-height: clamp(4.7px, 1.51vw, 10px);
    }
  }

  @media (max-width: 480px) {
    .variant-compact .ascii-art {
      font-size: clamp(3.1px, 1.08vw, 3.7px);
      line-height: clamp(3.3px, 1.15vw, 3.95px);
    }
  }
</style>
