import { serverGetHealth, serverGetIndexStatus } from '#lib/server/backend.ts';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ setHeaders }) => {
  setHeaders({ 'cache-control': 'no-store' });
  const [healthRes, indexStatusRes] = await Promise.all([
    serverGetHealth(),
    serverGetIndexStatus(),
  ]);
  return {
    initialHealth: healthRes.ok ? healthRes.value : null,
    initialRemoteStatus: indexStatusRes.ok ? indexStatusRes.value : null,
  };
};
