import { humanizeCorpusPath } from '#lib/seo/og.ts';
import { serverLoadDocument } from '#lib/server/backend.ts';
import { buildNoteOgCardInput, renderDynamicOgPng } from '#lib/server/og-image.ts';
import type { RequestHandler } from './$types';

const PNG_SUFFIX = '.png';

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
  const rawPath = params.path;
  if (!rawPath.endsWith(PNG_SUFFIX) || rawPath.length <= PNG_SUFFIX.length) {
    return textErrorResponse(404, 'Not Found');
  }

  const corpusPath = rawPath.slice(0, -PNG_SUFFIX.length);
  const res = await serverLoadDocument(corpusPath);
  if (!res.ok) {
    if (res.error.code === 'not_found') {
      return textErrorResponse(404, 'Not Found');
    }
    if (res.error.code === 'invalid_path' || res.error.code === 'invalid_request') {
      return textErrorResponse(400, 'Bad Request');
    }
    return textErrorResponse(503, 'Service Unavailable');
  }

  const doc = res.value;
  const title = doc.frontmatter?.title?.trim() || humanizeCorpusPath(doc.path);
  const description =
    doc.frontmatter?.description?.trim() ||
    doc.ogExcerpt?.trim() ||
    `Citation-verified OKF v0.2 research note (${doc.path}) with BLAKE3 provenance and live corpus links.`;

  let png: Uint8Array;
  try {
    const cardInput = buildNoteOgCardInput({
      path: doc.path,
      title,
      description,
      frontmatterType: doc.frontmatter?.type,
      tags: doc.frontmatter?.tags,
    });
    png = await renderDynamicOgPng(cardInput);
  } catch (caught: unknown) {
    console.error('Failed to render dynamic note OG PNG', {
      path: doc.path,
      error: caught instanceof Error ? caught.message : String(caught),
    });
    return textErrorResponse(503, 'Service Unavailable');
  }

  return new Response(Buffer.from(png), {
    status: 200,
    headers: {
      'content-type': 'image/png',
      'x-content-type-options': 'nosniff',
      'content-length': String(png.byteLength),
      'cache-control': 'public, max-age=300, s-maxage=3600, stale-while-revalidate=86400',
    },
  });
};
