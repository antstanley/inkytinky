import * as v from 'valibot';
import { type ProjectArchitecture, ProjectArchitectureSchema } from '#lib/schemas.ts';
import { serverGetProjectMatrix } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ url, setHeaders }) => {
  const rawArch = url.searchParams.get('arch');
  const parsedArch =
    rawArch !== null && rawArch.trim().length > 0
      ? v.safeParse(ProjectArchitectureSchema, rawArch.trim().toLowerCase())
      : null;
  const selectedArch: ProjectArchitecture | null =
    parsedArch !== null && parsedArch.success ? parsedArch.output : null;

  const res = await serverGetProjectMatrix(selectedArch !== null ? [selectedArch] : undefined);
  if (res.ok) {
    setHeaders({
      'cache-control': 'public, max-age=0, s-maxage=30, stale-while-revalidate=60',
    });
    return {
      initialMatrix: res.value,
      initialMatrixArch: selectedArch,
      initialMatrixError: null as string | null,
    };
  }

  setHeaders({ 'cache-control': 'no-store' });
  return {
    initialMatrix: null,
    initialMatrixArch: selectedArch,
    initialMatrixError: res.error.message,
  };
};
