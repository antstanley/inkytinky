<script lang="ts">
  import {
    type DiverseMascotId,
    type LoadedDiverseMascot,
    getDiverseMascotMeta,
    loadDiverseMascot,
    pickDiverseMascotMeta,
  } from '#lib/banner/pick.ts';
  import MascotArt from '#lib/components/MascotArt.svelte';

  interface Props {
    /** Explicit mascot ID (takes precedence over `seed`). */
    mascotId?: DiverseMascotId | undefined;
    /** Deterministic seed (e.g. project slug or corpus path) used to assign a mascot. */
    seed?: string | undefined;
    variant?: 'compact' | 'avatar';
  }

  let { mascotId, seed, variant = 'compact' }: Props = $props();

  let targetMeta = $derived(
    mascotId !== undefined
      ? getDiverseMascotMeta(mascotId)
      : pickDiverseMascotMeta(seed ?? 'inkytinky'),
  );

  let loaded = $state<LoadedDiverseMascot | null>(null);

  $effect(() => {
    let active = true;
    const id = targetMeta.id;
    void loadDiverseMascot(id)
      .then((res) => {
        if (active) {
          loaded = res;
        }
      })
      .catch(() => {
        // Keep subtle placeholder frame if dynamic chunk fails offline.
      });
    return () => {
      active = false;
    };
  });
</script>

{#if loaded !== null && loaded.id === targetMeta.id}
  <div class="async-mascot variant-{variant}" style="--mascot-accent: {loaded.accentHex}">
    <MascotArt art={loaded.art} alt={loaded.alt} {variant} />
  </div>
{:else}
  <div
    class="async-mascot placeholder variant-{variant}"
    style="--mascot-accent: {targetMeta.accentHex}"
    aria-hidden="true"
  ></div>
{/if}

<style>
  .async-mascot {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    max-width: 100%;
  }

  .async-mascot.placeholder.variant-compact {
    width: 268px;
    height: 256px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background-color: var(--surface-banner);
  }

  .async-mascot.placeholder.variant-avatar {
    width: 96px;
    height: 92px;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    background-color: var(--surface-banner);
  }
</style>
