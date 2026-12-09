<script lang="ts">
  import ArticleGraphWorkspace from '#lib/components/ArticleGraphWorkspace.svelte';
  import { SEED_DOCUMENTS } from '#lib/search/helpers.ts';

  const DEFAULT_ARTICLE_PATH = SEED_DOCUMENTS[0].path;
</script>

<ArticleGraphWorkspace corpusPath={DEFAULT_ARTICLE_PATH} routePrefix="/graph" />
