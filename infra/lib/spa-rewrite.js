// CloudFront Function (viewer-request, JS 2.0) on default `/*` SPA behavior.
// Passes static assets & `/og/*` PNGs through, serves per-page Open Graph HTML to link crawlers
// (or `?og=1`), and rewrites browser SPA routes to `/index.html`.
const STATIC_EXT_RE = /\.(js|css|wasm|svg|png|ico|json|webmanifest|txt|map|woff2?)$/i;
const CRAWLER_UA_RE =
  /twitterbot|slackbot|discordbot|facebookexternalhit|facebot|linkedinbot|whatsapp|telegrambot|bluesky|applebot|imessage|embedly|pinterest|skypeuripreview|vkshare|opengraph|iframely|metainspector|outbrain|quora link preview|rogerbot|showyoubot|w3c_validator|bitlybot|google-inspectiontool|chatgpt-user|oai-searchbot|claudebot|perplexitybot/i;

// [ogType, title, description, imageSlug, mascotAltSuffix]
const OG_PRESETS = {
  home: [
    'website',
    'inkytinky — OKF v0.2 Research Portal',
    'Citation-verified OKF v0.2 research corpus and ecosystem comparison matrix for Inkling 2 Mini inference engines, KV-cache cartridges, and sparse paging.',
    'home',
    'hero mascot swapping a memory cartridge',
  ],
  projects: [
    'website',
    'Projects — inkytinky',
    'Explore community Inkling 2 Mini inference engines, Metal and CUDA kernels, KV-cache tools, and automated GPU-assessed OKF v0.2 project pages.',
    'projects',
    'Afropunk Lagos mascot with gold fiber-optic locs',
  ],
  projectDetail: [
    'article',
    'Project Assessment — inkytinky',
    'Automated Inkling 2 Mini GPU project assessment with architecture breakdown, benchmarks, corpus research links, BLAKE3 provenance, and inference telemetry.',
    'project-detail',
    'Tokyo Nights non-binary mascot with neural visor',
  ],
  projectsNew: [
    'website',
    'Add Project — inkytinky',
    'Submit a public GitHub, GitLab, Bitbucket, or Tangled repository for Git Smart HTTP verification and automated Inkling 2 Mini GPU assessment.',
    'projects-new',
    'Rio Latin Heat mascot with waveform visor',
  ],
  search: [
    'website',
    'Search · inkytinky',
    'Local-first off-thread okf-search-wasm hybrid BM25 and semantic search across Inkling KV-cache cartridges, sparse paging, and quantization notes.',
    'search',
    'optic-visor mascot with hybrid BM25 and semantic WASM search tags',
  ],
  doc: [
    'article',
    'Research Note · inkytinky',
    'Cryptographically BLAKE3-verified OKF v0.2 Markdown research note with YAML provenance, clickable corpus citations, and dependents rail.',
    'doc',
    'Delhi Tech-Mystic mascot with third-eye optic lens',
  ],
  relations: [
    'website',
    'Relations · inkytinky',
    'Inspect bidirectional incoming dependents and outgoing research references up to 128 hops across the Inkling OKF v0.2 corpus.',
    'relations',
    'CDMX Neon Calavera mascot with marigold LEDs',
  ],
  graph: [
    'website',
    'Dependents Graph · inkytinky',
    'Interactive concentric citation graph paired side-by-side with citation-verified OKF v0.2 research articles.',
    'graph',
    'Shanghai Jade Circuit mascot with holo-grid cube',
  ],
  status: [
    'website',
    'Index Status & Diagnostics · inkytinky',
    'Live OSNM manifest generation, shard integrity, Web Worker hydration status, and OKF v0.2 corpus diagnostics for inkytinky.',
    'status',
    'calibration mascot with OSNM manifest diagnostics badges',
  ],
};

function isPreviewRequest(req) {
  if (req.querystring && req.querystring.og && req.querystring.og.value === '1') return true;
  const ua = req.headers && req.headers['user-agent'] && req.headers['user-agent'].value;
  return Boolean(ua && CRAWLER_UA_RE.test(ua));
}

function safeHost(req) {
  const host = req.headers && req.headers.host && req.headers.host.value;
  return host && /^[a-zA-Z0-9.-]+$/.test(host) ? host : 'inkytinky.dev';
}

function esc(s) {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function safeDecode(seg) {
  try {
    return decodeURIComponent(seg);
  } catch (e) {
    return seg;
  }
}

function humanizeSlug(raw) {
  const decoded = safeDecode(raw);
  const stripped = decoded.replace(/^(github|gitlab|bitbucket|tangled)-/i, '');
  const parts = stripped.split('-').filter(Boolean);
  return parts.length <= 1 ? stripped || decoded : parts[0] + '/' + parts.slice(1).join('-');
}

function humanizePath(raw) {
  const parts = safeDecode(raw).replace(/^\/+/, '').replace(/\.md$/i, '').split('/').filter(Boolean);
  const leaf = parts.length > 0 ? parts[parts.length - 1] : '';
  if (!leaf) return 'Research Note';
  return leaf
    .split(/[-_]+/)
    .filter(Boolean)
    .map(function (w) {
      return w.charAt(0).toUpperCase() + w.slice(1);
    })
    .join(' ');
}

function resolveOg(rawUri) {
  const path = rawUri.length > 1 ? rawUri.replace(/\/+$/, '') : '/';
  let p = OG_PRESETS.home;
  let title = '';
  let desc = '';

  if (path === '/projects') p = OG_PRESETS.projects;
  else if (path === '/projects/new') p = OG_PRESETS.projectsNew;
  else if (path.startsWith('/projects/')) {
    p = OG_PRESETS.projectDetail;
    const slug = path.slice(10);
    if (slug) {
      const label = humanizeSlug(slug);
      title = label + ' — Projects — inkytinky';
      desc =
        'Automated Inkling 2 Mini GPU assessment for ' +
        label +
        ': architecture breakdown, benchmarks, corpus citations, and L40S inference telemetry.';
    }
  } else if (path === '/search') p = OG_PRESETS.search;
  else if (path === '/status') p = OG_PRESETS.status;
  else if (path === '/relations' || path.startsWith('/relations/')) {
    p = OG_PRESETS.relations;
    const rel = path.length > 11 ? path.slice(11) : '';
    if (rel) {
      title = 'Relations: ' + humanizePath(rel) + ' · inkytinky';
      desc = 'Explore incoming dependents and outgoing research citations for ' + safeDecode(rel) + '.';
    }
  } else if (path === '/graph' || path.startsWith('/graph/')) {
    p = OG_PRESETS.graph;
    const gp = path.length > 7 ? path.slice(7) : '';
    if (gp) {
      title = 'Graph: ' + humanizePath(gp) + ' · inkytinky';
      desc = 'Interactive concentric citation topology around ' + safeDecode(gp) + '.';
    }
  } else if (path.startsWith('/doc/')) {
    p = OG_PRESETS.doc;
    const dp = path.slice(5);
    if (dp) {
      title = humanizePath(dp) + ' · inkytinky';
      desc = 'Citation-verified OKF v0.2 research note (' + safeDecode(dp) + ') with BLAKE3 provenance.';
    }
  }

  return {
    canonicalPath: path === '/index.html' ? '/' : path,
    type: p[0],
    title: (title || p[1]).slice(0, 90),
    desc: (desc || p[2]).slice(0, 200),
    img: '/og/' + p[3] + '.png',
    alt: 'inkytinky Open Graph preview featuring the ASCII cyborg ' + p[4],
  };
}

function tag(attr, key, val) {
  return '<meta ' + attr + '="' + key + '" content="' + esc(val) + '" />';
}

function buildOgResponse(req, uri) {
  const origin = 'https://' + safeHost(req);
  const og = resolveOg(uri);
  const url = origin + og.canonicalPath;
  const img = origin + og.img;
  const body =
    '<!doctype html><html lang="en" data-theme="dark"><head><meta charset="utf-8" />' +
    '<title>' + esc(og.title) + '</title>' +
    tag('name', 'description', og.desc) +
    tag('name', 'theme-color', '#090d14') +
    '<link rel="canonical" href="' + esc(url) + '" />' +
    tag('property', 'og:site_name', 'inkytinky') +
    tag('property', 'og:type', og.type) +
    tag('property', 'og:title', og.title) +
    tag('property', 'og:description', og.desc) +
    tag('property', 'og:url', url) +
    tag('property', 'og:image', img) +
    tag('property', 'og:image:secure_url', img) +
    tag('property', 'og:image:type', 'image/png') +
    tag('property', 'og:image:width', '1200') +
    tag('property', 'og:image:height', '630') +
    tag('property', 'og:image:alt', og.alt) +
    tag('name', 'twitter:card', 'summary_large_image') +
    tag('name', 'twitter:title', og.title) +
    tag('name', 'twitter:description', og.desc) +
    tag('name', 'twitter:image', img) +
    tag('name', 'twitter:image:alt', og.alt) +
    '</head><body><h1>' + esc(og.title) + '</h1><p>' + esc(og.desc) + '</p></body></html>';

  return {
    statusCode: 200,
    statusDescription: 'OK',
    headers: {
      'content-type': { value: 'text/html; charset=utf-8' },
      'cache-control': { value: 'public, max-age=300' },
      vary: { value: 'User-Agent' },
    },
    body,
  };
}

function handler(event) {
  const request = event.request;
  const uri = request.uri || '/';

  if (uri.startsWith('/_app/') || uri.startsWith('/fonts/') || uri.startsWith('/og/')) {
    return request;
  }

  const isDeepSpaRoute =
    uri.startsWith('/doc/') ||
    uri.startsWith('/graph/') ||
    uri.startsWith('/relations/') ||
    uri.startsWith('/projects/');

  if (
    !isDeepSpaRoute &&
    (uri === '/index.html' ||
      uri === '/sw.js' ||
      uri === '/service-worker.js' ||
      STATIC_EXT_RE.test(uri))
  ) {
    return request;
  }

  if (isPreviewRequest(request)) {
    return buildOgResponse(request, uri);
  }

  request.uri = '/index.html';
  return request;
}
