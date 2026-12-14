import { error } from '@sveltejs/kit';
import { isProjectInProgress } from '#lib/projects/url.ts';
import { formatProjectOgDescription } from '#lib/seo/og.ts';
import {
  type ServerLoadedDocument,
  serverGetProject,
  serverLoadDocument,
} from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ params, setHeaders }) => {
  const res = await serverGetProject(params.slug);
  if (!res.ok) {
    setHeaders({ 'cache-control': 'no-store' });
    if (res.error.code === 'not_found') {
      error(404, res.error.message);
    }
    if (res.error.code === 'invalid_request') {
      error(400, res.error.message);
    }
    return {
      detail: null,
      initialDoc: null as ServerLoadedDocument | null,
      initialDocError: null as string | null,
      initialError: res.error.message,
      ogTitle: undefined as string | undefined,
      ogDescription: undefined as string | undefined,
    };
  }

  const detail = res.value;
  const project = detail.project;

  let initialDoc: ServerLoadedDocument | null = null;
  let initialDocError: string | null = null;
  if (project.corpus_path !== undefined) {
    const docRes = await serverLoadDocument(project.corpus_path);
    if (docRes.ok) {
      initialDoc = docRes.value;
    } else {
      initialDocError = docRes.error.message;
    }
  }

  setHeaders({
    'cache-control': isProjectInProgress(project.status)
      ? 'no-store'
      : 'public, max-age=0, s-maxage=30, stale-while-revalidate=60',
  });

  return {
    detail,
    initialDoc,
    initialDocError,
    initialError: null as string | null,
    ogTitle: `${project.display_name} — Projects — inkytinky`,
    ogDescription: formatProjectOgDescription(project),
  };
};
