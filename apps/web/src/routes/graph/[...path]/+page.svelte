<script lang="ts">
  import { page } from '$app/state';
  import ArticleGraphWorkspace from '#lib/components/ArticleGraphWorkspace.svelte';

  let rawPath = $derived(page.params.path ?? '');
</script>

<ArticleGraphWorkspace corpusPath={rawPath} routePrefix="/graph" />
