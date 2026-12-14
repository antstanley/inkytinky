<script lang="ts">
  import ArticleGraphWorkspace from '#lib/components/ArticleGraphWorkspace.svelte';
  import { SEED_DOCUMENTS } from '#lib/search/helpers.ts';
  import type { PageProps } from './$types';

  let { data }: PageProps = $props();
  const DEFAULT_ARTICLE_PATH = SEED_DOCUMENTS[0].path;
</script>

<ArticleGraphWorkspace
  corpusPath={DEFAULT_ARTICLE_PATH}
  routePrefix="/graph"
  initialDoc={data.initialDoc}
  initialError={data.initialError}
/>
