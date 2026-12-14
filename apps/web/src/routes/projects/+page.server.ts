import * as v from 'valibot';
import {
  type ProjectArchitecture,
  ProjectArchitectureSchema,
  type ProjectForge,
  ProjectForgeSchema,
  type ProjectStatus,
  ProjectStatusSchema,
} from '#lib/schemas.ts';
import { serverListProjects } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

function parseOptionalEnum<T extends string>(
  raw: string | null,
  schema: v.BaseSchema<unknown, T, v.BaseIssue<unknown>>,
): T | null {
  if (raw === null || raw.trim().length === 0) {
    return null;
  }
  const parsed = v.safeParse(schema, raw.trim().toLowerCase());
  return parsed.success ? parsed.output : null;
}

export const load: PageServerLoad = async ({ url, setHeaders }) => {
  const selectedArch: ProjectArchitecture | null = parseOptionalEnum(
    url.searchParams.get('arch'),
    ProjectArchitectureSchema,
  );
  const selectedForge: ProjectForge | null = parseOptionalEnum(
    url.searchParams.get('forge'),
    ProjectForgeSchema,
  );
  const selectedStatus: ProjectStatus | null = parseOptionalEnum(
    url.searchParams.get('status'),
    ProjectStatusSchema,
  );
  const activeQuery = (url.searchParams.get('q') ?? '').trim();

  const filters = {
    ...(selectedArch !== null ? { architectures: [selectedArch] } : {}),
    ...(selectedForge !== null ? { forge: selectedForge } : {}),
    ...(selectedStatus !== null ? { status: selectedStatus } : {}),
    ...(activeQuery.length > 0 ? { q: activeQuery } : {}),
  };

  const initialFilterKey = [
    selectedArch ?? '',
    selectedForge ?? '',
    selectedStatus ?? '',
    activeQuery,
  ].join('|');

  const res = await serverListProjects(filters);
  if (res.ok) {
    setHeaders({
      'cache-control': 'public, max-age=0, s-maxage=15, stale-while-revalidate=30',
    });
    return {
      initialResponse: res.value,
      initialFilterKey,
      initialError: null as string | null,
    };
  }

  setHeaders({ 'cache-control': 'no-store' });
  return {
    initialResponse: null,
    initialFilterKey,
    initialError: res.error.message,
  };
};
