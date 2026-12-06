<script lang="ts">
  import '#lib/styles/tokens.css';
  import { onMount } from 'svelte';
  import type { Snippet } from 'svelte';
  import Header from '#lib/components/Header.svelte';
  import { searchClient } from '#lib/search/client.svelte.ts';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();

  onMount(() => {
    searchClient.start();
    const handleFocus = (): void => {
      if (searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready') {
        void searchClient.checkForUpdates();
      }
    };
    window.addEventListener('focus', handleFocus);
    return () => {
      window.removeEventListener('focus', handleFocus);
    };
  });
</script>

<a class="skip-link" href="#main-content">Skip to main content</a>

<Header />

<main id="main-content" class="portal-main">
  {@render children()}
</main>

<style>
  .portal-main {
    width: 100%;
    max-width: var(--max-width-portal);
    margin: 0 auto;
    padding: 20px;
  }

  @media (max-width: 640px) {
    .portal-main {
      padding: 14px;
    }
  }
</style>
