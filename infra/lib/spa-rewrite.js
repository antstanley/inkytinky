// CloudFront Function (viewer-request, JS runtime 2.0) attached ONLY to default `/*` SPA behavior.
// Rewrites SPA navigation routes (including `/doc/**/*.md` and `/relations/**/*.md`) to `/index.html`
// while preserving honest S3 404 responses for missing static assets.
const STATIC_ASSET_EXTENSIONS = [
  '.js',
  '.css',
  '.wasm',
  '.svg',
  '.png',
  '.ico',
  '.json',
  '.webmanifest',
  '.txt',
  '.map',
  '.woff2',
  '.woff',
];

function hasStaticExtension(uri) {
  const lower = uri.toLowerCase();
  for (let i = 0; i < STATIC_ASSET_EXTENSIONS.length; i += 1) {
    if (lower.endsWith(STATIC_ASSET_EXTENSIONS[i])) {
      return true;
    }
  }
  return false;
}

function handler(event) {
  const request = event.request;
  const uri = request.uri || '/';

  // Never rewrite SvelteKit immutable chunks, fonts, or explicitly typed static assets.
  if (uri.startsWith('/_app/') || uri.startsWith('/fonts/')) {
    return request;
  }

  // Deep document, graph, relation, and project SPA routes must resolve to index.html.
  if (
    uri.startsWith('/doc/') ||
    uri.startsWith('/graph/') ||
    uri.startsWith('/relations/') ||
    uri.startsWith('/projects/')
  ) {
    request.uri = '/index.html';
    return request;
  }

  if (uri === '/index.html' || uri === '/sw.js' || uri === '/service-worker.js' || hasStaticExtension(uri)) {
    return request;
  }

  request.uri = '/index.html';
  return request;
}
