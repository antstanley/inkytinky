import { isProjectInProgress } from '#lib/projects/url.ts';
import { serverGetProject } from '#lib/server/backend.ts';
import { buildProjectOgCardInput, renderDynamicOgPng } from '#lib/server/og-image.ts';
import type { RequestHandler } from './$types';

const PNG_HEADERS_BASE = {
  'content-type': 'image/png',
  'x-content-type-options': 'nosniff',
} as const;

export const GET: RequestHandler = async ({ params }) => {
  const slug = params.slug.trim();
  if (slug.length === 0) {
    return new Response('Not Found', {
      status: 404,
      headers: {
        'content-type': 'text/plain; charset=utf-8',
        'cache-control': 'no-store',
      },
    });
  }

  const res = await serverGetProject(slug);
  if (!res.ok) {
    if (res.error.code === 'not_found' || res.error.code === 'invalid_path') {
      return new Response('Not Found', {
        status: 404,
        headers: {
          'content-type': 'text/plain; charset=utf-8',
          'cache-control': 'no-store',
        },
      });
    }
    return new Response('Service Unavailable', {
      status: 503,
      headers: {
        'content-type': 'text/plain; charset=utf-8',
        'cache-control': 'no-store',
      },
    });
  }

  const cardInput = buildProjectOgCardInput(res.value.project);
  const png = await renderDynamicOgPng(cardInput);
  const cacheControl = isProjectInProgress(res.value.project.status)
    ? 'public, max-age=15, s-maxage=30, stale-while-revalidate=60'
    : 'public, max-age=300, s-maxage=3600, stale-while-revalidate=86400';

  return new Response(Buffer.from(png), {
    status: 200,
    headers: {
      ...PNG_HEADERS_BASE,
      'cache-control': cacheControl,
    },
  });
};
