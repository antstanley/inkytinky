<script lang="ts">
  import { page } from '$app/state';
  import { onMount } from 'svelte';
  import {
    OG_DEFAULT_ORIGIN,
    type OgCardKey,
    type OgType,
    getOgPreset,
    resolveOpenGraphForPath,
  } from '#lib/seo/og.ts';

  interface Props {
    /** Optional explicit preset key; inferred automatically from `page.url.pathname` if omitted. */
    preset?: OgCardKey | undefined;
    title?: string | undefined;
    description?: string | undefined;
    ogType?: OgType | undefined;
    imagePath?: `/og/${string}.png` | undefined;
    imageAlt?: string | undefined;
  }

  let { preset, title, description, ogType, imagePath, imageAlt }: Props = $props();

  onMount(() => {
    for (const el of document.head.querySelectorAll('meta[data-og-fallback]')) {
      el.remove();
    }
  });

  let meta = $derived.by(() => {
    const pathname = page.url.pathname;
    const origin =
      page.url.protocol === 'https:' || page.url.protocol === 'http:'
        ? page.url.origin
        : OG_DEFAULT_ORIGIN;
    const basePreset = preset !== undefined ? getOgPreset(preset) : undefined;
    return resolveOpenGraphForPath(pathname, origin, {
      title,
      description,
      ogType: ogType ?? basePreset?.ogType,
      imagePath: imagePath ?? basePreset?.imagePath,
      imageAlt: imageAlt ?? basePreset?.imageAlt,
    });
  });
</script>

<svelte:head>
  <title>{meta.title}</title>
  <meta name="description" content={meta.description} />
  <link rel="canonical" href={meta.canonicalUrl} />

  <meta property="og:site_name" content={meta.siteName} />
  <meta property="og:type" content={meta.ogType} />
  <meta property="og:title" content={meta.title} />
  <meta property="og:description" content={meta.description} />
  <meta property="og:url" content={meta.canonicalUrl} />
  <meta property="og:image" content={meta.imageUrl} />
  <meta property="og:image:secure_url" content={meta.imageUrl} />
  <meta property="og:image:type" content="image/png" />
  <meta property="og:image:width" content={String(meta.imageWidth)} />
  <meta property="og:image:height" content={String(meta.imageHeight)} />
  <meta property="og:image:alt" content={meta.imageAlt} />

  <meta name="twitter:card" content={meta.twitterCard} />
  <meta name="twitter:title" content={meta.title} />
  <meta name="twitter:description" content={meta.description} />
  <meta name="twitter:image" content={meta.imageUrl} />
  <meta name="twitter:image:alt" content={meta.imageAlt} />
</svelte:head>
