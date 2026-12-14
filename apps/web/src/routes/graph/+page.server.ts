import type { AppError } from '#lib/schemas.ts';
import { SEED_DOCUMENTS } from '#lib/search/helpers.ts';
import { type ServerLoadedDocument, serverLoadDocument } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

const DEFAULT_ARTICLE_PATH = SEED_DOCUMENTS[0].path;

export const load: PageServerLoad = async ({ setHeaders }) => {
  const res = await serverLoadDocument(DEFAULT_ARTICLE_PATH);
  if (res.ok) {
    setHeaders({
      'cache-control': 'public, max-age=0, s-maxage=60, stale-while-revalidate=300',
    });
    return {
      initialDoc: res.value as ServerLoadedDocument | null,
      initialError: null as AppError | null,
    };
  }

  setHeaders({ 'cache-control': 'no-store' });
  return {
    initialDoc: null as ServerLoadedDocument | null,
    initialError: res.error as AppError | null,
  };
};
