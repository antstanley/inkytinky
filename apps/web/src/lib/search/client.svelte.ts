/**
 * Main-thread Svelte 5 rune client orchestrating the dedicated `okf-search-wasm` Web Worker,
 * progressive hydration stages, bounded RPC timeouts, and background manifest freshness checks.
 */

import type {
  DiagnosticsRequest,
  DiagnosticsResult,
  LookupRequest,
  LookupResult,
  RelationsRequest,
  RelationsResult,
  SearchRequest,
  SearchResult,
  StatusResult,
} from 'okf-search-wasm';
import * as v from 'valibot';
import { getIndexStatus } from '#lib/api/client.ts';
import { assertNever, invariant } from '#lib/assert.ts';
import {
  INDEX_HYDRATION_TIMEOUT_MS_MAX,
  PUBLIC_MANIFEST_URL,
  SHARD_FETCH_CONCURRENCY_DEFAULT,
  WORKER_RPC_TIMEOUT_MS_MAX,
} from '#lib/limits.ts';
import {
  type AppError,
  type HydrationStage,
  type IndexStatusResponse,
  type Result,
  type WorkerRpcRequest,
  WorkerRpcResponseSchema,
  err,
  ok,
} from '#lib/schemas.ts';

interface PendingCall {
  readonly resolve: (res: Result<unknown, AppError>) => void;
  readonly timer: ReturnType<typeof setTimeout>;
}

/**
 * Reactive singleton store wrapping the off-thread `okf-search-wasm` Web Worker.
 * @public
 */
export class PortalSearchClient {
  stage = $state<HydrationStage>('idle');
  loadedShards = $state<number>(0);
  totalShards = $state<number>(0);
  workerError = $state<string | null>(null);
  statusSnapshot = $state<StatusResult | null>(null);
  remoteStatus = $state<IndexStatusResponse | null>(null);
  activeManifestEtag = $state<string | null>(null);
  updateAvailable = $state<boolean>(false);

  private worker: Worker | null = null;
  private nextRequestId = 1;
  private loadGeneration = 0;
  private readonly pending = new Map<number, PendingCall>();
  private started = false;

  /** Boots the dedicated ES module Web Worker once and starts progressive index hydration. */
  start(manifestUrl: string = PUBLIC_MANIFEST_URL): void {
    if (this.started || typeof Worker === 'undefined') {
      return;
    }
    this.started = true;
    this.worker = new Worker(new URL('./okf.worker.ts', import.meta.url), { type: 'module' });
    this.worker.addEventListener('message', (event: MessageEvent<unknown>) => {
      this.handleWorkerMessage(event.data);
    });
    this.worker.addEventListener('error', (event: ErrorEvent) => {
      this.stage = 'error';
      this.workerError = event.message || 'Search worker crashed unexpectedly';
      this.rejectAllPending({ code: 'internal_error', message: this.workerError });
    });
    void this.initIndex(manifestUrl);
  }

  /** Hydrates or reloads the sharded `OSNM`/`OSNS` index from `manifestUrl`. */
  async initIndex(
    manifestUrl: string = PUBLIC_MANIFEST_URL,
    reload = false,
  ): Promise<Result<StatusResult, AppError>> {
    const gen = ++this.loadGeneration;
    this.workerError = null;
    const res = await this.call<StatusResult>(
      reload ? 'reload_index' : 'init_index',
      { manifest_url: manifestUrl, concurrency: SHARD_FETCH_CONCURRENCY_DEFAULT },
      INDEX_HYDRATION_TIMEOUT_MS_MAX,
    );
    if (gen !== this.loadGeneration) {
      return res;
    }
    if (res.ok) {
      this.statusSnapshot = res.value;
      this.updateAvailable = false;
      const remote = await this.checkForUpdates();
      if (gen === this.loadGeneration && remote.ok) {
        this.activeManifestEtag = remote.value.manifest_etag;
        this.updateAvailable = false;
      }
    } else {
      this.workerError = res.error.message;
    }
    return res;
  }

  /** Queries `GET /api/v1/index/status` and flags `updateAvailable` when a new ETag commits. */
  async checkForUpdates(): Promise<Result<IndexStatusResponse, AppError>> {
    const res = await getIndexStatus();
    if (res.ok) {
      this.remoteStatus = res.value;
      if (this.activeManifestEtag === null) {
        this.activeManifestEtag = res.value.manifest_etag;
      } else if (this.activeManifestEtag !== res.value.manifest_etag) {
        this.updateAvailable = true;
      }
    }
    return res;
  }

  /** Executes exact or prefix lookup over hydrated `meta` shards (interactive at Stage 1). */
  lookup(request: LookupRequest): Promise<Result<LookupResult, AppError>> {
    return this.call<LookupResult>('lookup', request as unknown as Record<string, unknown>);
  }

  /** Executes ranked OKF search (`auto` / `terms` only; raw-source intents intentionally omitted). */
  search(request: SearchRequest): Promise<Result<SearchResult, AppError>> {
    return this.call<SearchResult>('search', request as unknown as Record<string, unknown>);
  }

  /** Executes incoming/outgoing authored OKF relation traversal. */
  relations(request: RelationsRequest): Promise<Result<RelationsResult, AppError>> {
    return this.call<RelationsResult>('relations', request as unknown as Record<string, unknown>);
  }

  /** Fetches current worker generation status and counts. */
  status(): Promise<Result<StatusResult, AppError>> {
    return this.call<StatusResult>('status', {});
  }

  /** Fetches bounded corpus diagnostics from the active worker index. */
  diagnostics(request?: DiagnosticsRequest): Promise<Result<DiagnosticsResult, AppError>> {
    return this.call<DiagnosticsResult>(
      'diagnostics',
      (request ?? {}) as unknown as Record<string, unknown>,
    );
  }

  /** Disposes the worker index and terminates the dedicated worker cleanly. */
  dispose(): void {
    this.loadGeneration += 1;
    if (this.worker !== null) {
      const id = this.nextRequestId;
      this.nextRequestId += 1;
      const msg: WorkerRpcRequest = { id, op: 'dispose', payload: {} };
      this.worker.postMessage(msg);
      this.worker.terminate();
      this.worker = null;
    }
    this.started = false;
    this.stage = 'idle';
    this.loadedShards = 0;
    this.totalShards = 0;
    this.statusSnapshot = null;
    this.updateAvailable = false;
    this.rejectAllPending({ code: 'internal_error', message: 'Search worker disposed' });
  }

  private call<T>(
    op: WorkerRpcRequest['op'],
    payload: Record<string, unknown>,
    timeoutMs: number = WORKER_RPC_TIMEOUT_MS_MAX,
  ): Promise<Result<T, AppError>> {
    invariant(timeoutMs > 0, 'worker RPC timeout must be positive');
    if (this.worker === null) {
      return Promise.resolve(
        err({ code: 'index_not_ready', message: 'Search worker has not started' }),
      );
    }
    const id = this.nextRequestId;
    this.nextRequestId += 1;
    const worker = this.worker;

    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        resolve(err({ code: 'upstream_error', message: `Worker op '${op}' timed out` }));
      }, timeoutMs);

      this.pending.set(id, {
        resolve: (result) => resolve(result as Result<T, AppError>),
        timer,
      });

      const frame: WorkerRpcRequest = { id, op, payload };
      worker.postMessage(frame);
    });
  }

  private handleWorkerMessage(raw: unknown): void {
    const parsed = v.safeParse(WorkerRpcResponseSchema, raw);
    if (!parsed.success) {
      return;
    }
    const frame = parsed.output;
    switch (frame.kind) {
      case 'stage_update': {
        if (frame.stage !== undefined) {
          this.stage = frame.stage;
        }
        if (frame.loaded_shards !== undefined) {
          this.loadedShards = frame.loaded_shards;
        }
        if (frame.total_shards !== undefined) {
          this.totalShards = frame.total_shards;
        }
        return;
      }
      case 'ok': {
        if (frame.id !== undefined) {
          const entry = this.pending.get(frame.id);
          if (entry !== undefined) {
            clearTimeout(entry.timer);
            this.pending.delete(frame.id);
            entry.resolve(ok(frame.data));
          }
        }
        return;
      }
      case 'error': {
        const errorValue: AppError =
          frame.error !== undefined
            ? {
                code: frame.error.code,
                message: frame.error.message,
                ...(frame.error.request_id !== undefined
                  ? { request_id: frame.error.request_id }
                  : {}),
              }
            : {
                code: 'internal_error',
                message: 'Unknown search worker error',
              };
        if (frame.id !== undefined) {
          const entry = this.pending.get(frame.id);
          if (entry !== undefined) {
            clearTimeout(entry.timer);
            this.pending.delete(frame.id);
            entry.resolve(err(errorValue));
          }
        } else {
          this.workerError = errorValue.message;
        }
        return;
      }
      default:
        assertNever(frame.kind);
    }
  }

  private rejectAllPending(errorValue: AppError): void {
    for (const [id, entry] of this.pending.entries()) {
      clearTimeout(entry.timer);
      entry.resolve(err(errorValue));
      this.pending.delete(id);
    }
  }
}

/** Singleton search client shared across all SPA routes. */
export const searchClient = new PortalSearchClient();
