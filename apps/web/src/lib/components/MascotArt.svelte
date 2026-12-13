<script lang="ts">
  import type { BannerArtAsset } from '#lib/banner/schema.ts';

  interface Props {
    art: BannerArtAsset;
    alt: string;
    variant?: 'hero' | 'compact' | 'avatar';
    caption?: string | undefined;
    scrollDissipate?: boolean;
    twinkleCartridges?: boolean;
  }

  let {
    art,
    alt,
    variant = 'hero',
    caption,
    scrollDissipate = false,
    twinkleCartridges = false,
  }: Props = $props();

  let stageEl: HTMLDivElement | null = $state(null);
  let isFullyVisible = $state(false);

  function hash01(seed: number): number {
    const x = Math.sin(seed * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  }

  function parseHexRgb(hex: string): [number, number, number] | null {
    if (hex.length !== 7 || !hex.startsWith('#')) {
      return null;
    }
    const n = Number.parseInt(hex.slice(1), 16);
    if (Number.isNaN(n)) {
      return null;
    }
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }

  function isCartridgeGlyph(rowIdx: number, colIdx: number, color: string | null): boolean {
    if (color === null) {
      return false;
    }
    const rgb = parseHexRgb(color);
    if (rgb === null) {
      return false;
    }
    const [r, g, b] = rgb;

    // Cranial-compartment cyan memory cartridge only
    if (rowIdx >= 13 && rowIdx <= 19 && colIdx >= 68 && colIdx <= 77) {
      return g >= 120 && b >= 136 && g - r >= 70;
    }
    return false;
  }

  interface RenderSegment {
    text: string;
    color: string | null;
    twinkle: boolean;
    dur: string;
    delay: string;
  }

  let heroRows = $derived.by((): RenderSegment[][] => {
    return art.data_rows.map((row, rowIdx) => {
      const segments: RenderSegment[] = [];
      let col = 0;
      for (const run of row) {
        const text = run[0];
        const color = run[1];
        if (!twinkleCartridges || color === null) {
          segments.push({ text, color, twinkle: false, dur: '', delay: '' });
          col += text.length;
          continue;
        }
        let plainBuf = '';
        for (let i = 0; i < text.length; i++) {
          const colIdx = col + i;
          const ch = text[i] ?? '';
          if (isCartridgeGlyph(rowIdx, colIdx, color)) {
            if (plainBuf.length > 0) {
              segments.push({ text: plainBuf, color, twinkle: false, dur: '', delay: '' });
              plainBuf = '';
            }
            const seed = rowIdx * 131 + colIdx * 17 + 1;
            const dur = 2.1 + hash01(seed) * 2.3;
            const delay = -(hash01(seed * 3 + 7) * dur);
            segments.push({
              text: ch,
              color,
              twinkle: true,
              dur: `${dur.toFixed(2)}s`,
              delay: `${delay.toFixed(2)}s`,
            });
          } else {
            plainBuf += ch;
          }
        }
        if (plainBuf.length > 0) {
          segments.push({ text: plainBuf, color, twinkle: false, dur: '', delay: '' });
        }
        col += text.length;
      }
      return segments;
    });
  });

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
    if ((!scrollDissipate && !twinkleCartridges) || stageEl === null) {
      isFullyVisible = false;
      return;
    }

    const el = stageEl;
    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
    let rafId = 0;
    let inFullView = true;

    const update = (): void => {
      rafId = 0;
      if (reducedMotion.matches) {
        if (scrollDissipate) {
          el.style.setProperty('--scroll-p', '0');
        }
        isFullyVisible = false;
        return;
      }

      if (scrollDissipate) {
        const maxScroll = Math.max(312, el.offsetHeight * 0.8);
        const p = Math.min(1, Math.max(0, window.scrollY / maxScroll));
        el.style.setProperty('--scroll-p', p.toFixed(4));
        isFullyVisible = twinkleCartridges && inFullView && p < 0.01;
      } else {
        isFullyVisible = twinkleCartridges && inFullView;
      }
    };

    const scheduleUpdate = (): void => {
      if (rafId === 0) {
        rafId = window.requestAnimationFrame(update);
      }
    };

    let observer: IntersectionObserver | null = null;
    if (twinkleCartridges && typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        (entries) => {
          const entry = entries[0];
          if (entry !== undefined) {
            inFullView = entry.intersectionRatio >= 0.9;
            scheduleUpdate();
          }
        },
        { threshold: [0, 0.9, 0.98, 1] },
      );
      observer.observe(el);
    }

    update();
    window.addEventListener('scroll', scheduleUpdate, { passive: true });
    window.addEventListener('resize', scheduleUpdate, { passive: true });
    reducedMotion.addEventListener('change', scheduleUpdate);

    return () => {
      if (rafId !== 0) {
        window.cancelAnimationFrame(rafId);
      }
      observer?.disconnect();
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
  class:twinkle-active={twinkleCartridges && isFullyVisible}
>
  <span class="corner tl" aria-hidden="true">┌</span>
  <span class="corner tr" aria-hidden="true">┐</span>
  <span class="corner bl" aria-hidden="true">└</span>
  <span class="corner br" aria-hidden="true">┘</span>

  {#if scrollDissipate || twinkleCartridges}
    <pre
      class="ascii-art"
      role="img"
      aria-label={alt}
    >{#each heroRows as segments, rowIdx (rowIdx)}{@const m = rowMotions[rowIdx] ?? { delay: '0', span: '1', dir: 1, drift: '120', lift: '0' }}<span
          class="ascii-row"
          style={scrollDissipate
            ? `--row-delay:${m.delay};--row-span:${m.span};--row-dir:${m.dir};--row-drift:${m.drift};--row-lift:${m.lift};`
            : undefined}
        >{#each segments as seg, segIdx (segIdx)}{#if seg.twinkle}<span
              class="cartridge-glyph"
              style="color:{seg.color};--tw-dur:{seg.dur};--tw-delay:{seg.delay};"
              >{seg.text}</span
            >{:else if seg.color !== null}<span style="color: {seg.color}">{seg.text}</span
            >{:else}{seg.text}{/if}{/each}</span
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

  .ascii-row {
    display: block;
  }

  .scroll-dissipate .ascii-row {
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

  .twinkle-active .cartridge-glyph {
    animation: cartridge-twinkle var(--tw-dur, 3s) ease-in-out var(--tw-delay, 0s) infinite;
  }

  @keyframes cartridge-twinkle {
    0%,
    100% {
      opacity: 1;
      filter: brightness(1);
      text-shadow: none;
    }
    38% {
      opacity: 0.72;
      filter: brightness(0.86);
      text-shadow: none;
    }
    54% {
      opacity: 1;
      filter: brightness(1.7);
      text-shadow:
        0 0 6px currentColor,
        0 0 13px currentColor;
    }
    64% {
      opacity: 0.92;
      filter: brightness(1.1);
      text-shadow: 0 0 3px currentColor;
    }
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

    .twinkle-active .cartridge-glyph {
      animation: none;
    }
  }

  .variant-compact .ascii-art {
    font-size: 3.7px;
    line-height: 3.95px;
  }

  .variant-avatar {
    width: 96px;
    height: 92px;
    padding: 4px;
    gap: 0;
    border: 1px solid var(--border-subtle);
    border-top-color: var(--mascot-accent, var(--border-subtle));
    border-radius: var(--radius-sm);
    background-color: var(--surface-canvas);
  }

  .variant-avatar .ascii-art {
    font-size: 3.7px;
    line-height: 3.95px;
    transform: scale(0.35);
    transform-origin: center center;
  }

  .variant-avatar .corner {
    display: none;
  }

  .variant-avatar .floor-fade {
    height: 12px;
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
