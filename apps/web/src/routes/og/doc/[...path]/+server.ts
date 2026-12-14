import { humanizeCorpusPath } from '#lib/seo/og.ts';
import { serverLoadDocument } from '#lib/server/backend.ts';
import { buildNoteOgCardInput, renderDynamicOgPng } from '#lib/server/og-image.ts';
import type { RequestHandler } from './$types';

const PNG_SUFFIX = '.png';

export const GET: RequestHandler = async ({ params }) => {
  const rawPath = params.path.trim();
  if (!rawPath.endsWith(PNG_SUFFIX) || rawPath.length <= PNG_SUFFIX.length) {
    return new Response('Not Found', {
      status: 404,
      headers: {
        'content-type': 'text/plain; charset=utf-8',
        'cache-control': 'no-store',
      },
    });
  }

  const corpusPath = rawPath.slice(0, -PNG_SUFFIX.length);
  const res = await serverLoadDocument(corpusPath);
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

  const doc = res.value;
  const title = doc.frontmatter?.title?.trim() || humanizeCorpusPath(doc.path);
  const description =
    doc.frontmatter?.description?.trim() ||
    doc.ogExcerpt?.trim() ||
    `Citation-verified OKF v0.2 research note (${doc.path}) with BLAKE3 provenance and live corpus links.`;

  const cardInput = buildNoteOgCardInput({
    path: doc.path,
    title,
    description,
    frontmatterType: doc.frontmatter?.type,
    tags: doc.frontmatter?.tags,
  });
  const png = await renderDynamicOgPng(cardInput);

  return new Response(Buffer.from(png), {
    status: 200,
    headers: {
      'content-type': 'image/png',
      'x-content-type-options': 'nosniff',
      'cache-control': 'public, max-age=300, s-maxage=3600, stale-while-revalidate=86400',
    },
  });
};
