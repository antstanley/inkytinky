/**
 * Client-side named limit constants with explicit units (.specs/portal/specs/06-development.md).
 */

/** Canonical OKF bundle namespace key for the Inkling corpus. */
export const DEFAULT_BUNDLE_KEY = 'inkling';

/** Canonical same-origin path to the public sharded manifest. */
export const PUBLIC_MANIFEST_URL = '/index/manifest.osnm';

/** Total archival OKF v0.2 documents in the repository snapshot. */
export const ARCHIVAL_CORPUS_DOCUMENT_COUNT = 23_813;

/** Maximum UTF-8 byte length of a `CorpusPath`. */
export const CORPUS_PATH_BYTES_MAX = 1_024;

/** Maximum items in a single batch presign request. */
export const PRESIGN_BATCH_ITEMS_MAX = 20;

/** Parallel HTTP/2 `.osns` shard fetches passed to `loadShardedIndex`. */
export const SHARD_FETCH_CONCURRENCY_DEFAULT = 6;

/** Hard timeout in milliseconds per UI-to-Worker query RPC call. */
export const WORKER_RPC_TIMEOUT_MS_MAX = 30_000;

/** Hard timeout in milliseconds for initial `manifest.osnm` + `meta` + `regions` hydration. */
export const INDEX_HYDRATION_TIMEOUT_MS_MAX = 120_000;

/** Hard `AbortSignal.timeout` ceiling in milliseconds for `/api/v1/*` requests. */
export const API_REQUEST_TIMEOUT_MS_MAX = 10_000;

/** Hard timeout in milliseconds for downloading one signed Markdown document. */
export const SIGNED_DOC_FETCH_TIMEOUT_MS_MAX = 15_000;

/** Maximum automatic re-presign retries when a signed URL returns HTTP 403. */
export const SIGNED_DOC_RETRY_ON_403_MAX = 1;

/** Input debounce in milliseconds before dispatching live `search()` to the Web Worker. */
export const SEARCH_DEBOUNCE_MS = 150;

/** Default results requested per search query (`okf-search` ceiling: 500). */
export const SEARCH_PAGE_RESULTS_DEFAULT = 20;

/** Incremental display page size in incoming/outgoing relation lists. */
export const RELATIONS_PAGE_SIZE = 25;

/** Bounded in-memory LRU cache capacity for verified parsed Markdown documents in active tab. */
export const READER_DOC_CACHE_ENTRIES_MAX = 16;

/** Service Worker Cache API bucket name for immutable `.osns` shards and manifest fallback. */
export const SHARD_CACHE_NAME = 'okf-shards-v1';

/** Minimum selectable hop depth for the interactive dependents graph. */
export const GRAPH_DEPTH_MIN = 1;

/** Default hop depth for the interactive dependents graph. */
export const GRAPH_DEPTH_DEFAULT = 2;

/** Maximum selectable hop depth for the interactive dependents graph. */
export const GRAPH_DEPTH_MAX = 4;

/** Hard upper bound on rendered document nodes in the interactive dependents graph. */
export const GRAPH_NODES_MAX = 72;

/** Hard upper bound on rendered directed edges in the interactive dependents graph. */
export const GRAPH_EDGES_MAX = 180;

/** Hard upper bound on BFS frontier relation RPC calls per graph build. */
export const GRAPH_BFS_EXPANSIONS_MAX = 64;

/** Maximum ASCII byte length of a `ProjectSlug`. */
export const PROJECT_SLUG_BYTES_MAX = 128;

/** Maximum UTF-8 byte length of a submitted repository URL. */
export const PROJECT_URL_BYTES_MAX = 512;

/** Maximum projects returned in one `/api/v1/projects` or matrix response. */
export const PROJECTS_LIST_MAX = 500;

/** Maximum recent assessment runs returned by `GET /api/v1/projects/{slug}`. */
export const PROJECT_RECENT_RUNS_MAX = 10;

/** Client-side polling interval in milliseconds while a project is queued/verifying/assessing. */
export const PROJECT_POLL_INTERVAL_MS = 5_000;
