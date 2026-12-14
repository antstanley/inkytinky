import { error } from '@sveltejs/kit';
import type { AppError } from '#lib/schemas.ts';
import { type ServerLoadedDocument, serverLoadDocument } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ params, setHeaders }) => {
  const rawPath = params.path ?? '';
  const res = await serverLoadDocument(rawPath);
  if (!res.ok) {
    setHeaders({ 'cache-control': 'no-store' });
    if (res.error.code === 'not_found') {
      error(404, res.error.message);
    }
    if (res.error.code === 'invalid_path') {
      error(400, res.error.message);
    }
    return {
      initialDoc: null as ServerLoadedDocument | null,
      initialError: res.error as AppError | null,
    };
  }

  setHeaders({
    'cache-control': 'public, max-age=0, s-maxage=60, stale-while-revalidate=300',
  });
  return {
    initialDoc: res.value as ServerLoadedDocument | null,
    initialError: null as AppError | null,
  };
};
