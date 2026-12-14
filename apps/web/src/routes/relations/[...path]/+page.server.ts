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
      docTitle: res.value.frontmatter?.title ?? undefined,
      docDescription: res.value.ogExcerpt,
    };
  }

  setHeaders({ 'cache-control': 'no-store' });
  return {
    docTitle: undefined as string | undefined,
    docDescription: undefined as string | undefined,
  };
};
