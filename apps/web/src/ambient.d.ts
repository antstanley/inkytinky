import type { WasmSource } from 'okf-search-wasm';

/**
 * Module augmentation exposing `initOkfSearch` from `okf-search-wasm`'s
 * browser/node runtime entry points (`dist/web.js` / `dist/node-entry.js`).
 */
declare module 'okf-search-wasm' {
  export function initOkfSearch(source?: WasmSource): Promise<void>;
}

export {};
