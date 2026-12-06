/// <reference no-default-lib="true"/>
/// <reference lib="esnext" />
/// <reference lib="webworker" />

/**
 * Service Worker caching `/index/*.osns` shards cache-first and `/index/manifest.osnm`
 * network-first in Cache Storage (`okf-shards-v1`), sweeping retired shards on manifest updates.
 *
 * Security invariant (Spec 05): `/api/*` and signed `/corpus/*` requests ALWAYS bypass Cache Storage.
 */

import { PUBLIC_MANIFEST_URL, SHARD_CACHE_NAME } from '#lib/limits.ts';

const sw = self as unknown as ServiceWorkerGlobalScope;

sw.addEventListener('install', (event) => {
  event.waitUntil(sw.skipWaiting());
});

sw.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(
        keys.filter((name) => name !== SHARD_CACHE_NAME).map((name) => caches.delete(name)),
      );
      await sw.clients.claim();
    })(),
  );
});

sw.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET') {
    return;
  }
  const url = new URL(request.url);
  if (url.origin !== sw.location.origin) {
    return;
  }

  // Strictly pass-through for `/api/*` and signed `/corpus/*` URLs (never cache credentials).
  if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/corpus/')) {
    return;
  }

  if (url.pathname === PUBLIC_MANIFEST_URL) {
    event.respondWith(handleManifestNetworkFirst(event, request));
    return;
  }

  if (url.pathname.startsWith('/index/') && url.pathname.endsWith('.osns')) {
    event.respondWith(handleShardCacheFirst(request, url.pathname));
  }
});

async function handleManifestNetworkFirst(event: FetchEvent, request: Request): Promise<Response> {
  const cache = await caches.open(SHARD_CACHE_NAME);
  try {
    const fresh = await fetch(request, { cache: 'no-cache' });
    if (fresh.ok) {
      const cloneForCache = fresh.clone();
      const cloneForSweep = fresh.clone();
      await cache.put(PUBLIC_MANIFEST_URL, cloneForCache);
      event.waitUntil(sweepRetiredShards(cache, cloneForSweep));
    }
    return fresh;
  } catch {
    const fallback = await cache.match(PUBLIC_MANIFEST_URL);
    if (fallback !== undefined) {
      return fallback;
    }
    return new Response('manifest unavailable offline', { status: 503 });
  }
}

async function handleShardCacheFirst(request: Request, cacheKey: string): Promise<Response> {
  const cache = await caches.open(SHARD_CACHE_NAME);
  const cached = await cache.match(cacheKey);
  if (cached !== undefined) {
    return cached;
  }
  const fresh = await fetch(request);
  if (fresh.ok) {
    await cache.put(cacheKey, fresh.clone());
  }
  return fresh;
}

async function sweepRetiredShards(cache: Cache, manifestResponse: Response): Promise<void> {
  try {
    const json: unknown = await manifestResponse.json();
    if (typeof json !== 'object' || json === null || !('shards' in json)) {
      return;
    }
    const rawShards = (json as { shards: unknown }).shards;
    if (!Array.isArray(rawShards)) {
      return;
    }
    const activePaths = new Set<string>();
    for (const entry of rawShards) {
      if (typeof entry === 'object' && entry !== null && 'file' in entry) {
        const file = (entry as { file: unknown }).file;
        if (typeof file === 'string') {
          activePaths.add(`/index/${file}`);
        }
      }
    }
    const cachedRequests = await cache.keys();
    for (const req of cachedRequests) {
      const pathname = new URL(req.url).pathname;
      if (
        pathname.startsWith('/index/') &&
        pathname.endsWith('.osns') &&
        !activePaths.has(pathname)
      ) {
        await cache.delete(req);
      }
    }
  } catch {
    // Best-effort cache sweep never blocks manifest delivery.
  }
}
