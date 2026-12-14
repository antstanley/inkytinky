import { isProjectInProgress } from '#lib/projects/url.ts';
import { serverGetProject } from '#lib/server/backend.ts';
import { buildProjectOgCardInput, renderDynamicOgPng } from '#lib/server/og-image.ts';
import type { RequestHandler } from './$types';

const PNG_HEADERS_BASE = {
  'content-type': 'image/png',
  'x-content-type-options': 'nosniff',
} as const;

function textErrorResponse(status: number, body: string): Response {
  return new Response(body, {
    status,
    headers: {
      'content-type': 'text/plain; charset=utf-8',
      'x-content-type-options': 'nosniff',
      'cache-control': 'no-store',
    },
  });
}

export const GET: RequestHandler = async ({ params }) => {
  const slug = params.slug;
  if (slug.length === 0) {
    return textErrorResponse(404, 'Not Found');
  }

  const res = await serverGetProject(slug);
  if (!res.ok) {
    if (res.error.code === 'not_found') {
      return textErrorResponse(404, 'Not Found');
    }
    if (res.error.code === 'invalid_request' || res.error.code === 'invalid_path') {
      return textErrorResponse(400, 'Bad Request');
    }
    return textErrorResponse(503, 'Service Unavailable');
  }

  let png: Uint8Array;
  try {
    const cardInput = buildProjectOgCardInput(res.value.project);
    png = await renderDynamicOgPng(cardInput);
  } catch (caught: unknown) {
    console.error('Failed to render dynamic project OG PNG', {
      slug: res.value.project.slug,
      error: caught instanceof Error ? caught.message : String(caught),
    });
    return textErrorResponse(503, 'Service Unavailable');
  }

  const cacheControl = isProjectInProgress(res.value.project.status)
    ? 'public, max-age=15, s-maxage=30, stale-while-revalidate=60'
    : 'public, max-age=300, s-maxage=3600, stale-while-revalidate=86400';

  return new Response(Buffer.from(png), {
    status: 200,
    headers: {
      ...PNG_HEADERS_BASE,
      'content-length': String(png.byteLength),
      'cache-control': cacheControl,
    },
  });
};
