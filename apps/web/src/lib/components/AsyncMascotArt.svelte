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
        // Keep transparent placeholder space if dynamic chunk fails offline.
      });
    return () => {
      active = false;
    };
  });
</script>

{#if loaded !== null && loaded.id === targetMeta.id}
  <div class="async-mascot variant-{variant}">
    <MascotArt art={loaded.art} alt={loaded.alt} {variant} />
  </div>
{:else}
  <div class="async-mascot placeholder variant-{variant}" aria-hidden="true"></div>
{/if}

<style>
  .async-mascot {
    display: flex;
    align-items: center;
    justify-content: center;
    max-width: 100%;
    background: transparent;
  }

  .async-mascot.placeholder.variant-compact {
    width: 256px;
    height: 252px;
  }

  .async-mascot.placeholder.variant-avatar {
    width: 92px;
    height: 88px;
  }
</style>
