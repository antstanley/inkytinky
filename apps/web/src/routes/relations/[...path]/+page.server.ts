import { error } from '@sveltejs/kit';
import { serverLoadDocument } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ params, setHeaders }) => {
  const rawPath = params.path ?? '';
  const res = await serverLoadDocument(rawPath);
  if (res.ok) {
    setHeaders({
      'cache-control': 'public, max-age=0, s-maxage=60, stale-while-revalidate=300',
    });
    return {
      docPath: res.value.path as string | undefined,
      docTitle: res.value.frontmatter?.title ?? undefined,
      docDescription: res.value.ogExcerpt,
      docHash: res.value.verification.computed_hash.replace(/^blake3:/, '').slice(0, 10),
    };
  }

  setHeaders({ 'cache-control': 'no-store' });
  if (res.error.code === 'not_found') {
    error(404, res.error.message);
  }
  if (res.error.code === 'invalid_path') {
    error(400, res.error.message);
  }
  return {
    docPath: undefined as string | undefined,
    docTitle: undefined as string | undefined,
    docDescription: undefined as string | undefined,
    docHash: undefined as string | undefined,
  };
};
