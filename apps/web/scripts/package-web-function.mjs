#!/usr/bin/env node
/**
 * Assembles a self-contained AWS Lambda Web Function deployment directory at `apps/web/dist-lambda`.
 *
 * Output layout (packaged into a zip by CDK `s3-assets.Asset`):
 *   dist-lambda/
 *     index.js        <- Native HTTP server binding `AWS_LAMBDA_HTTP_ENDPOINT` -> SvelteKit `handler`
 *     package.json    <- `{ "type": "module" }`
 *     build/          <- `@sveltejs/adapter-node` SSR server + client manifest
 *     node_modules/   <- Production-only, dereferenced runtime dependencies (100% offline copy)
 */

import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const WEB_DIR = resolve(SCRIPT_DIR, '..');
const BUILD_DIR = join(WEB_DIR, 'build');
const OG_ASSETS_SRC_DIR = join(WEB_DIR, 'src', 'lib', 'server', 'og-assets');
const OUT_DIR = join(WEB_DIR, 'dist-lambda');
const ZIP_PATH = join(WEB_DIR, 'dist-lambda.zip');
const META_PATH = join(WEB_DIR, 'dist-lambda.json');
const SKIP_RUNTIME_PACKAGES = new Set(['okf-search-wasm', 'svelte', 'sanitize-html']);

if (!existsSync(join(BUILD_DIR, 'handler.js'))) {
  console.error(`error: SvelteKit adapter-node build not found at ${BUILD_DIR}/handler.js`);
  console.error('Run `pnpm --filter web build` first.');
  process.exit(1);
}

const LAMBDA_SERVER_INDEX_JS = `import http from 'node:http';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { handler } from './build/handler.js';

process.env.OG_ASSETS_DIR ??= fileURLToPath(new URL('./og-assets', import.meta.url));

function parseListenTarget() {
  const rawEndpoint = process.env.AWS_LAMBDA_HTTP_ENDPOINT?.trim();
  if (rawEndpoint && rawEndpoint.length > 0) {
    const normalized = rawEndpoint.replace(/^https?:\\/\\//i, '').replace(/\\/+$/, '');
    const lastColon = normalized.lastIndexOf(':');
    if (lastColon > 0) {
      const host = normalized.slice(0, lastColon).replace(/^\\[|\\]$/g, '');
      const portRaw = normalized.slice(lastColon + 1);
      if (/^\\d+$/.test(portRaw)) {
        const port = Number.parseInt(portRaw, 10);
        if (host.length > 0 && port > 0 && port <= 65535) {
          return { host, port };
        }
      }
    }
    throw new Error(\`Invalid AWS_LAMBDA_HTTP_ENDPOINT: \${rawEndpoint}\`);
  }

  const host = process.env.HOST?.trim() || '127.0.0.1';
  const portRaw = process.env.PORT?.trim() || '3000';
  const port = /^\\d+$/.test(portRaw) ? Number.parseInt(portRaw, 10) : NaN;
  if (!Number.isInteger(port) || port <= 0 || port > 65535) {
    throw new Error(\`Invalid PORT: \${portRaw}\`);
  }
  return { host, port };
}

const { host, port } = parseListenTarget();

const server = http.createServer((req, res) => {
  handler(req, res, () => {
    res.statusCode = 404;
    res.end('Not Found');
  });
});

// Keep idle connections aligned with CloudFront / Lambda Web Function frontends.
server.keepAliveTimeout = 65_000;
server.headersTimeout = 66_000;

server.listen(port, host, () => {
  console.log(\`inkytinky SSR server listening on http://\${host}:\${port}\`);
});

let shuttingDown = false;
function shutdown() {
  if (shuttingDown) {
    return;
  }
  shuttingDown = true;
  server.closeIdleConnections?.();
  server.close(() => {
    process.exit(0);
  });
  setTimeout(() => {
    server.closeAllConnections?.();
    process.exit(0);
  }, 5_000).unref();
}

process.on('SIGTERM', shutdown);
process.on('SIGINT', shutdown);
`;

/**
 * Resolves the installed real directory of `pkgName` starting from `fromDir` up through parent
 * `node_modules` directories (compatible with pnpm's virtual store layout).
 */
function findInstalledPackageDir(pkgName, fromDir) {
  let cursor = fromDir;
  while (true) {
    const candidate = join(cursor, 'node_modules', pkgName);
    if (existsSync(join(candidate, 'package.json'))) {
      return realpathSync(candidate);
    }
    const parent = dirname(cursor);
    if (parent === cursor) {
      return null;
    }
    cursor = parent;
  }
}

/**
 * Copies a package directory excluding nested `node_modules` (handled explicitly by the graph walk)
 * and strips large source maps to keep the Lambda bundle compact.
 */
function copyPackageDir(srcDir, destDir) {
  mkdirSync(dirname(destDir), { recursive: true });
  cpSync(srcDir, destDir, {
    recursive: true,
    dereference: true,
    filter: (srcPath) => {
      if (srcPath === srcDir) {
        return true;
      }
      const rel = srcPath.slice(srcDir.length + 1);
      if (rel === 'node_modules' || rel.startsWith('node_modules/')) {
        return false;
      }
      if (rel.endsWith('.map')) {
        return false;
      }
      return true;
    },
  });
}

function materializeProductionNodeModules(outModulesDir) {
  const webPkg = JSON.parse(readFileSync(join(WEB_DIR, 'package.json'), 'utf8'));
  const rootDeps = Object.keys(webPkg.dependencies ?? {}).filter(
    (name) => !SKIP_RUNTIME_PACKAGES.has(name),
  );

  /** Map of top-level hoisted package name -> real source directory already placed there. */
  const hoistedRealDir = new Map();
  /** Set of `${srcRealDir}=>${destDir}` already traversed. */
  const visited = new Set();
  /** @type {Array<{ pkgName: string; srcDir: string; destDir: string }>} */
  const queue = [];

  for (const pkgName of rootDeps) {
    const srcDir = findInstalledPackageDir(pkgName, WEB_DIR);
    if (srcDir === null) {
      throw new Error(`Missing production dependency '${pkgName}' under ${WEB_DIR}/node_modules`);
    }
    const destDir = join(outModulesDir, pkgName);
    hoistedRealDir.set(pkgName, srcDir);
    queue.push({ pkgName, srcDir, destDir });
  }

  while (queue.length > 0) {
    const current = queue.shift();
    if (!current) {
      continue;
    }
    const visitKey = `${current.srcDir}=>${current.destDir}`;
    if (visited.has(visitKey)) {
      continue;
    }
    visited.add(visitKey);

    copyPackageDir(current.srcDir, current.destDir);

    const pkgJsonPath = join(current.srcDir, 'package.json');
    const pkgJson = JSON.parse(readFileSync(pkgJsonPath, 'utf8'));
    const requiredDeps = Object.keys(pkgJson.dependencies ?? {});
    const optionalDeps = Object.keys(pkgJson.optionalDependencies ?? {});

    for (const [depName, isOptional] of [
      ...requiredDeps.map((d) => [d, false]),
      ...optionalDeps.map((d) => [d, true]),
    ]) {
      const resolvedSrc = findInstalledPackageDir(depName, current.srcDir);
      if (resolvedSrc === null) {
        if (!isOptional) {
          throw new Error(
            `Unable to resolve transitive dependency '${depName}' required by '${current.pkgName}'`,
          );
        }
        continue;
      }

      const existingTop = hoistedRealDir.get(depName);
      if (existingTop === undefined) {
        hoistedRealDir.set(depName, resolvedSrc);
        queue.push({
          pkgName: depName,
          srcDir: resolvedSrc,
          destDir: join(outModulesDir, depName),
        });
      } else if (existingTop !== resolvedSrc) {
        queue.push({
          pkgName: depName,
          srcDir: resolvedSrc,
          destDir: join(current.destDir, 'node_modules', depName),
        });
      }
    }
  }
}

rmSync(OUT_DIR, { recursive: true, force: true });
mkdirSync(OUT_DIR, { recursive: true });

materializeProductionNodeModules(join(OUT_DIR, 'node_modules'));

// Copy compiled SvelteKit adapter-node build output (excluding source maps).
cpSync(BUILD_DIR, join(OUT_DIR, 'build'), {
  recursive: true,
  filter: (srcPath) => !srcPath.endsWith('.map'),
});

// Copy server-side OG rendering assets (Nordwand Mono + Inter TTF fonts & pre-rendered mascot PNGs).
const REQUIRED_OG_FONTS = [
  'NordwandMono-Bold.ttf',
  'NordwandMono-Medium.ttf',
  'NordwandMono-Regular.ttf',
  'Inter-Regular.ttf',
  'Inter-Medium.ttf',
];
const REQUIRED_OG_MASCOTS = [
  'tokyo',
  'lagos',
  'delhi',
  'rio',
  'london',
  'shanghai',
  'sydney',
  'cdmx',
  'nairobi',
  'istanbul',
];
for (const fontFile of REQUIRED_OG_FONTS) {
  if (!existsSync(join(OG_ASSETS_SRC_DIR, 'fonts', fontFile))) {
    console.error(`error: missing OG font asset ${join(OG_ASSETS_SRC_DIR, 'fonts', fontFile)}`);
    process.exit(1);
  }
}
for (const mascotId of REQUIRED_OG_MASCOTS) {
  if (!existsSync(join(OG_ASSETS_SRC_DIR, 'mascots', `${mascotId}.png`))) {
    console.error(
      `error: missing OG mascot panel ${join(OG_ASSETS_SRC_DIR, 'mascots', `${mascotId}.png`)}`,
    );
    process.exit(1);
  }
}
cpSync(OG_ASSETS_SRC_DIR, join(OUT_DIR, 'og-assets'), { recursive: true });

const packagedResvgWasmPath = join(
  OUT_DIR,
  'node_modules',
  '@resvg',
  'resvg-wasm',
  'index_bg.wasm',
);
if (!existsSync(packagedResvgWasmPath)) {
  console.error(`error: missing packaged @resvg/resvg-wasm binary at ${packagedResvgWasmPath}`);
  process.exit(1);
}

writeFileSync(
  join(OUT_DIR, 'package.json'),
  `${JSON.stringify({ name: 'inkytinky-web-ssr', private: true, type: 'module' }, null, 2)}\n`,
  'utf8',
);
writeFileSync(join(OUT_DIR, 'index.js'), LAMBDA_SERVER_INDEX_JS, 'utf8');

// Verify all SSR server entry modules and dynamic OG endpoints load cleanly and render a real
// 1200x630 PNG from `dist-lambda` under `--no-experimental-require-module` (matching AWS Lambda
// Web Functions `nodejs24.x` constraints).
execFileSync(
  process.execPath,
  [
    '--no-experimental-require-module',
    '--input-type=module',
    '-e',
    `import { createRequire } from 'node:module';
     const outDir = ${JSON.stringify(OUT_DIR)};
     process.env.OG_ASSETS_DIR = ${JSON.stringify(join(OUT_DIR, 'og-assets'))};
     process.env.API_ORIGIN = 'http://127.0.0.1:1';
     process.env.ORIGIN_VERIFY_HEADER_VALUE = 'package-sanity-check';
     const reqFromBundle = createRequire(${JSON.stringify(join(OUT_DIR, 'build', 'handler.js'))});
     const resolvedWasm = reqFromBundle.resolve('@resvg/resvg-wasm/index_bg.wasm');
     if (!resolvedWasm.startsWith(outDir)) {
       throw new Error('Expected @resvg/resvg-wasm/index_bg.wasm inside dist-lambda, got: ' + resolvedWasm);
     }
     import { handler } from ${JSON.stringify(join(OUT_DIR, 'build', 'handler.js'))};
     import * as projectPage from ${JSON.stringify(join(OUT_DIR, 'build', 'server', 'entries', 'pages', 'projects', '_slug_', '_page.server.ts.js'))};
     import * as docPage from ${JSON.stringify(join(OUT_DIR, 'build', 'server', 'entries', 'pages', 'doc', '_...path_', '_page.server.ts.js'))};
     import * as projectOg from ${JSON.stringify(join(OUT_DIR, 'build', 'server', 'entries', 'endpoints', 'og', 'projects', '_slug_.png', '_server.ts.js'))};
     import * as docOg from ${JSON.stringify(join(OUT_DIR, 'build', 'server', 'entries', 'endpoints', 'og', 'doc', '_...path_', '_server.ts.js'))};
     if (
       typeof handler !== 'function' ||
       typeof projectPage.load !== 'function' ||
       typeof docPage.load !== 'function' ||
       typeof projectOg.GET !== 'function' ||
       typeof docOg.GET !== 'function'
     ) {
       throw new Error('Packaged SSR handler, route loaders, or OG image endpoints failed sanity check');
     }
     globalThis.fetch = async () => new Response(JSON.stringify({
       project: {
         slug: 'github-eriskii-erisinky',
         display_name: 'eriskii/erisinky',
         summary: 'High-speed Metal and CUDA inference engine for Inkling 2 Mini.',
         forge: 'github',
         canonical_repo_url: 'https://github.com/eriskii/erisinky',
         clone_url: 'https://github.com/eriskii/erisinky.git',
         status: 'ready',
         architectures: ['metal', 'cuda'],
         techniques: [],
         features: [],
         methods: [],
         research_refs: [],
         primary_language: 'Rust',
         license: 'MIT',
         submitted_at: '2026-12-10T00:00:00Z',
         updated_at: '2026-12-12T00:00:00Z',
         assessment_count: 1,
       },
       recent_runs: [],
     }), { status: 200, headers: { 'content-type': 'application/json' } });
     const ogRes = await projectOg.GET({ params: { slug: 'github-eriskii-erisinky' } });
     if (ogRes.status !== 200 || ogRes.headers.get('content-type') !== 'image/png') {
       throw new Error('Unexpected packaged OG PNG response: ' + ogRes.status + ' ' + ogRes.headers.get('content-type'));
     }
     const pngBuf = Buffer.from(await ogRes.arrayBuffer());
     if (
       pngBuf.length < 10000 ||
       pngBuf.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a' ||
       pngBuf.readUInt32BE(16) !== 1200 ||
       pngBuf.readUInt32BE(20) !== 630
     ) {
       throw new Error('Packaged dynamic OG endpoint returned invalid PNG payload');
     }`,
  ],
  { cwd: OUT_DIR, stdio: 'inherit' },
);

// Package a zip archive (`dist-lambda.zip`) and content-hash metadata (`dist-lambda.json`)
// ready for SSE-S3 upload to the Lambda Web Function artifacts bucket.
rmSync(ZIP_PATH, { force: true });
execFileSync('zip', ['-q', '-r', ZIP_PATH, '.'], { cwd: OUT_DIR, stdio: 'inherit' });
const sha256 = createHash('sha256').update(readFileSync(ZIP_PATH)).digest('hex');
writeFileSync(
  META_PATH,
  `${JSON.stringify({ zipPath: ZIP_PATH, sha256, shortHash: sha256.slice(0, 16) }, null, 2)}\n`,
  'utf8',
);

console.log(
  `Packaged AWS Lambda Web Function bundle at ${OUT_DIR} (${ZIP_PATH}, sha256:${sha256.slice(0, 16)})`,
);
