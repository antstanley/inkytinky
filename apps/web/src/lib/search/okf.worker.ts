/**
 * Dedicated ES module Web Worker hosting `okf-search-wasm` off the main UI thread.
 *
 * Hydrates `/index/manifest.osnm` + `meta` + `regions` shards with `source_mode: 'none'` and
 * `load_deps: false`, broadcasting progressive `stage_update` frames and validating every RPC frame.
 */

import {
  type DiagnosticsRequest,
  type LoadStage,
  type LookupRequest,
  OkfIndex,
  OkfSearchError,
  type RelationsRequest,
  type SearchRequest,
  type StatusRequest,
  initOkfSearch,
  loadShardedIndex,
} from 'okf-search-wasm';
import * as v from 'valibot';
import { assertNever } from '#lib/assert.ts';
import { PUBLIC_MANIFEST_URL, SHARD_FETCH_CONCURRENCY_DEFAULT } from '#lib/limits.ts';
import {
  type ErrorCode,
  type HydrationStage,
  type WorkerRpcRequest,
  WorkerRpcRequestSchema,
  type WorkerRpcResponse,
} from '#lib/schemas.ts';

let activeIndex: OkfIndex | null = null;
let loadAbort: AbortController | null = null;

const InitPayloadSchema = v.object({
  manifest_url: v.optional(v.string(), PUBLIC_MANIFEST_URL),
  concurrency: v.optional(
    v.pipe(v.number(), v.integer(), v.minValue(1), v.maxValue(16)),
    SHARD_FETCH_CONCURRENCY_DEFAULT,
  ),
});

function postFrame(frame: WorkerRpcResponse): void {
  self.postMessage(frame);
}

function broadcastStage(stage: HydrationStage, loaded?: number, total?: number): void {
  const frame: WorkerRpcResponse = {
    kind: 'stage_update',
    stage,
    ...(loaded !== undefined ? { loaded_shards: loaded } : {}),
    ...(total !== undefined ? { total_shards: total } : {}),
  };
  postFrame(frame);
}

function mapErrorCode(caught: unknown): ErrorCode {
  if (caught instanceof OkfSearchError) {
    switch (caught.code) {
      case 'not_found':
        return 'not_found';
      case 'not_indexed':
      case 'incompatible_index':
        return 'index_not_ready';
      case 'invalid_request':
      case 'invalid_config':
        return 'invalid_request';
      default:
        return 'internal_error';
    }
  }
  return 'internal_error';
}

function disposeActiveIndex(): void {
  if (loadAbort !== null) {
    loadAbort.abort();
    loadAbort = null;
  }
  if (activeIndex !== null) {
    activeIndex.dispose();
    activeIndex = null;
  }
}

async function handleLoadIndex(request: WorkerRpcRequest): Promise<void> {
  const parsed = v.safeParse(InitPayloadSchema, request.payload);
  if (!parsed.success) {
    postFrame({
      kind: 'error',
      id: request.id,
      error: { code: 'invalid_request', message: 'invalid init_index payload' },
    });
    return;
  }

  disposeActiveIndex();
  const controller = new AbortController();
  loadAbort = controller;
  broadcastStage('loading_manifest');

  try {
    await initOkfSearch();
    const index = await loadShardedIndex(parsed.output.manifest_url, {
      concurrency: parsed.output.concurrency,
      source_mode: 'none',
      load_deps: false,
      signal: controller.signal,
      on_stage_ready: (stage: LoadStage, partial: OkfIndex) => {
        if (loadAbort !== controller) {
          return;
        }
        activeIndex = partial;
        const shardState = partial.shardState();
        if (stage === 'meta') {
          broadcastStage('meta_ready', shardState?.loaded_shards, shardState?.total_shards);
        } else if (stage === 'regions') {
          broadcastStage('regions_ready', shardState?.loaded_shards, shardState?.total_shards);
        }
      },
    });
    if (loadAbort !== controller) {
      index.dispose();
      postFrame({
        kind: 'error',
        id: request.id,
        error: { code: 'conflict', message: 'Index hydration superseded by a newer reload' },
      });
      return;
    }
    activeIndex = index;
    const status = index.status();
    postFrame({ kind: 'ok', id: request.id, data: status });
  } catch (caught: unknown) {
    const superseded = loadAbort !== controller;
    if (!superseded) {
      broadcastStage('error');
    }
    postFrame({
      kind: 'error',
      id: request.id,
      error: {
        code: superseded ? 'conflict' : mapErrorCode(caught),
        message: caught instanceof Error ? caught.message : String(caught),
      },
    });
  }
}

function requireActiveIndex(): OkfIndex {
  if (activeIndex === null) {
    throw new OkfSearchError('not_indexed', 'Search index is not hydrated yet');
  }
  return activeIndex;
}

function handleQuery(request: WorkerRpcRequest): void {
  if (request.op === 'dispose') {
    disposeActiveIndex();
    postFrame({ kind: 'ok', id: request.id, data: { disposed: true } });
    return;
  }
  try {
    const index = requireActiveIndex();
    let data: unknown;
    switch (request.op) {
      case 'lookup':
        data = index.lookup(request.payload as unknown as LookupRequest);
        break;
      case 'search':
        data = index.search(request.payload as unknown as SearchRequest);
        break;
      case 'relations':
        data = index.relations(request.payload as unknown as RelationsRequest);
        break;
      case 'status':
        data = index.status(request.payload as unknown as StatusRequest);
        break;
      case 'diagnostics':
        data = index.diagnostics(request.payload as unknown as DiagnosticsRequest);
        break;
      case 'init_index':
      case 'reload_index':
        return;
      default:
        assertNever(request.op);
    }
    postFrame({ kind: 'ok', id: request.id, data });
  } catch (caught: unknown) {
    postFrame({
      kind: 'error',
      id: request.id,
      error: {
        code: mapErrorCode(caught),
        message: caught instanceof Error ? caught.message : String(caught),
      },
    });
  }
}

self.addEventListener('message', (event: MessageEvent<unknown>) => {
  const checked = v.safeParse(WorkerRpcRequestSchema, event.data);
  if (!checked.success) {
    postFrame({
      kind: 'error',
      error: { code: 'invalid_request', message: 'malformed WorkerRpcRequest' },
    });
    return;
  }
  const req = checked.output;
  if (req.op === 'init_index' || req.op === 'reload_index') {
    void handleLoadIndex(req);
  } else {
    handleQuery(req);
  }
});
