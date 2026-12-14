<script lang="ts">
  import { page } from '$app/state';
  import ArticleGraphWorkspace from '#lib/components/ArticleGraphWorkspace.svelte';
  import type { PageProps } from './$types';

  let { data }: PageProps = $props();
  let rawPath = $derived(page.params.path ?? '');
</script>

<ArticleGraphWorkspace
  corpusPath={rawPath}
  routePrefix="/graph"
  initialDoc={data.initialDoc}
  initialError={data.initialError}
/>
