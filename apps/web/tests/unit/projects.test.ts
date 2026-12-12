import { describe, expect, it } from 'vite-plus/test';
import { getProject, getProjectMatrix, submitProject } from '#lib/api/client.ts';
import { splitFrontmatter } from '#lib/markdown/frontmatter.ts';
import {
  formatContextSummary,
  formatDurationMs,
  formatEstimatedCostUsd,
} from '#lib/projects/telemetry.ts';
import { parseClientRepoUrl } from '#lib/projects/url.ts';

describe('parseClientRepoUrl', () => {
  it('parses canonical GitHub, GitLab, Bitbucket, and Tangled HTTPS URLs', () => {
    const gh = parseClientRepoUrl('https://github.com/antstanley/inky-lambda/');
    expect(gh.ok).toBe(true);
    if (gh.ok) {
      expect(gh.preview.forge).toBe('github');
      expect(gh.preview.canonicalUrl).toBe('https://github.com/antstanley/inky-lambda');
      expect(gh.preview.slugPreview).toBe('github-antstanley-inky-lambda');
    }

    const gl = parseClientRepoUrl('https://gitlab.com/team/sub/inkling-kernels.git');
    expect(gl.ok).toBe(true);
    if (gl.ok) {
      expect(gl.preview.forge).toBe('gitlab');
      expect(gl.preview.canonicalUrl).toBe('https://gitlab.com/team/sub/inkling-kernels');
    }

    const bb = parseClientRepoUrl('https://bitbucket.org/org/inkling-bench');
    expect(bb.ok).toBe(true);
    if (bb.ok) {
      expect(bb.preview.forge).toBe('bitbucket');
    }

    const tg = parseClientRepoUrl('https://tangled.sh/@alice.bsky.social/inky-metal');
    expect(tg.ok).toBe(true);
    if (tg.ok) {
      expect(tg.preview.forge).toBe('tangled');
      expect(tg.preview.canonicalUrl).toBe('https://tangled.org/@alice.bsky.social/inky-metal');
    }
  });

  it('rejects non-HTTPS schemes, disallowed hosts, credentials, and subpaths', () => {
    for (const bad of [
      '',
      'http://github.com/antstanley/inky-lambda',
      'ssh://git@github.com/antstanley/inky-lambda.git',
      'https://user:pass@github.com/antstanley/inky-lambda',
      'https://github.com.evil.tld/a/b',
      'https://github.com/antstanley/inky-lambda?tab=readme',
      'https://github.com/antstanley/inky-lambda/tree/main',
      'https://github.com/antstanley/../secret',
      'https://github.com/antstanley/..git',
      'https://github.com/antstanley/bad!name',
      'https://tangled.org/@@double/repo',
    ]) {
      expect(parseClientRepoUrl(bad).ok).toBe(false);
    }
  });
});

describe('Projects API client validation', () => {
  it('parses valid matrix responses and preserves 409 conflict slug details', async () => {
    const matrixFetch: typeof globalThis.fetch = async () =>
      new Response(
        JSON.stringify({
          projects: [
            {
              slug: 'github-antstanley-inky-lambda',
              display_name: 'inky-lambda',
              summary: 'Hand-fused Rust and CUDA engine.',
              forge: 'github',
              canonical_repo_url: 'https://github.com/antstanley/inky-lambda',
              status: 'ready',
              architectures: ['cuda'],
              techniques: ['kv-cartridges'],
              features: ['serverless-cold-start'],
              methods: ['looped-moe-routing'],
              research_refs: ['notes/article/inkling-ikv.md'],
              updated_at: '2026-12-10T10:00:00Z',
            },
          ],
          architectures: [{ architecture: 'cuda', count: 1 }],
          dimensions: [
            {
              id: 'technique:kv-cartridges',
              kind: 'technique',
              label: 'Pre-processed KV Cartridges',
              corpus_path: 'notes/article/inkling-ikv.md',
              project_count: 1,
            },
          ],
          cells: [
            {
              project_slug: 'github-antstanley-inky-lambda',
              dimension_id: 'technique:kv-cartridges',
            },
          ],
          selected_architectures: ['cuda'],
          generated_at: '2026-12-10T10:00:00Z',
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      );

    const matrixRes = await getProjectMatrix(['cuda'], { fetch: matrixFetch });
    expect(matrixRes.ok).toBe(true);
    if (matrixRes.ok) {
      expect(matrixRes.value.dimensions[0]?.corpus_path).toBe('notes/article/inkling-ikv.md');
    }

    const dupFetch: typeof globalThis.fetch = async () =>
      new Response(
        JSON.stringify({
          code: 'conflict',
          message: "repository is already tracked under project 'github-antstanley-inky-lambda'",
          details: { slug: 'github-antstanley-inky-lambda' },
        }),
        { status: 409, headers: { 'content-type': 'application/json' } },
      );

    const dupRes = await submitProject('https://github.com/antstanley/inky-lambda', {
      fetch: dupFetch,
    });
    expect(dupRes.ok).toBe(false);
    if (!dupRes.ok) {
      expect(dupRes.error.code).toBe('conflict');
      expect(dupRes.error.details?.['slug']).toBe('github-antstanley-inky-lambda');
    }

    // Reject non-HTTPS canonical_repo_url (e.g. javascript:// or http://) at Valibot boundary.
    const unsafeFetch: typeof globalThis.fetch = async () =>
      new Response(
        JSON.stringify({
          projects: [
            {
              slug: 'github-antstanley-inky-lambda',
              display_name: 'inky-lambda',
              forge: 'github',
              canonical_repo_url: 'javascript://alert(1)',
              status: 'ready',
              architectures: ['cuda'],
              techniques: [],
              features: [],
              methods: [],
              research_refs: [],
              updated_at: '2026-12-10T10:00:00Z',
            },
          ],
          architectures: [{ architecture: 'cuda', count: 1 }],
          dimensions: [],
          cells: [],
          selected_architectures: [],
          generated_at: '2026-12-10T10:00:00Z',
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      );
    const unsafeRes = await getProjectMatrix([], { fetch: unsafeFetch });
    expect(unsafeRes.ok).toBe(false);
  });

  it('validates ProjectDetailResponse runs with integer GPU inference_telemetry', async () => {
    const baseProject = {
      slug: 'github-antstanley-inky-lambda',
      display_name: 'inky-lambda',
      summary: 'Hand-fused Rust and CUDA engine.',
      forge: 'github',
      canonical_repo_url: 'https://github.com/antstanley/inky-lambda',
      clone_url: 'https://github.com/antstanley/inky-lambda.git',
      default_branch: 'main',
      status: 'ready',
      architectures: ['cuda'],
      techniques: ['kv-cartridges'],
      features: [],
      methods: [],
      research_refs: [],
      assessment_count: 1,
      submitted_at: '2026-12-10T10:00:00Z',
      updated_at: '2026-12-12T09:05:00Z',
    };

    const okFetch: typeof globalThis.fetch = async () =>
      new Response(
        JSON.stringify({
          project: baseProject,
          recent_runs: [
            {
              run_id: 'run-gpu-1',
              slug: 'github-antstanley-inky-lambda',
              trigger: 'submission',
              status: 'ready',
              started_at: '2026-12-12T09:00:00Z',
              completed_at: '2026-12-12T09:04:12Z',
              inference_telemetry: {
                cartridge_mode: 'pool',
                routed_chunks: ['core_curated', 'chunk_042'],
                total_turns: 9,
                avg_ttft_ms: 192,
                avg_decode_tok_s_x100: 8440,
                peak_active_vram_mib: 455,
                inference_duration_ms: 190_000,
                context_prefix_tokens: 457_754,
                peak_prompt_tokens: 24_927,
                total_completion_tokens: 5_038,
                estimated_cost_micro_usd: 145_500,
                inference_platform:
                  'AWS Lambda Managed Instances · g6e.2xlarge (NVIDIA L40S 48 GiB, us-east-1)',
              },
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      );

    const okRes = await getProject('github-antstanley-inky-lambda', { fetch: okFetch });
    expect(okRes.ok).toBe(true);
    if (okRes.ok) {
      expect(okRes.value.recent_runs[0]?.inference_telemetry?.cartridge_mode).toBe('pool');
      expect(okRes.value.recent_runs[0]?.inference_telemetry?.avg_decode_tok_s_x100).toBe(8440);
    }

    // Reject fractional floats, total_turns < 1, > 8 routed_chunks, or unknown fields on inference_telemetry.
    const invalidTelemetries = [
      {
        cartridge_mode: 'pool',
        routed_chunks: [],
        total_turns: 1,
        avg_decode_tok_s_x100: 84.4,
      },
      {
        cartridge_mode: 'pool',
        routed_chunks: [],
        total_turns: 0,
      },
      {
        cartridge_mode: 'pool',
        routed_chunks: ['c1', 'c2', 'c3', 'c4', 'c5', 'c6', 'c7', 'c8', 'c9'],
        total_turns: 1,
      },
      {
        cartridge_mode: 'pool',
        routed_chunks: [],
        total_turns: 1,
        unexpected_field: true,
      },
    ];
    for (const badTelemetry of invalidTelemetries) {
      const badFetch: typeof globalThis.fetch = async () =>
        new Response(
          JSON.stringify({
            project: baseProject,
            recent_runs: [
              {
                run_id: 'run-gpu-bad',
                slug: 'github-antstanley-inky-lambda',
                trigger: 'submission',
                status: 'ready',
                started_at: '2026-12-12T09:00:00Z',
                inference_telemetry: badTelemetry,
              },
            ],
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        );
      const badRes = await getProject('github-antstanley-inky-lambda', { fetch: badFetch });
      expect(badRes.ok).toBe(false);
    }
  });

  it('parses injected assessment YAML frontmatter and formats telemetry fields', () => {
    const md = [
      '---',
      'type: project',
      'title: "inky-lambda"',
      'resource: "https://github.com/antstanley/inky-lambda"',
      'assessment:',
      '  completed_at: "2026-12-12T22:10:05Z"',
      '  overall_ms: 240000',
      '  inference_ms: 190000',
      '  decode_tok_s: 82.53',
      '  avg_ttft_ms: 25850',
      '  turns: 6',
      '  context_prefix_tokens: 457754',
      '  peak_prompt_tokens: 24927',
      '  total_completion_tokens: 5038',
      '  peak_vram_mib: 633',
      '  estimated_cost_usd: 0.1455',
      '  platform: "AWS Lambda Managed Instances · g6e.2xlarge (NVIDIA L40S 48 GiB, us-east-1)"',
      '  model: "inkling-2-mini"',
      '  cartridge_mode: "pool"',
      '  cartridges:',
      '    - "core_curated"',
      '    - "web_01"',
      '---',
      '',
      '# inky-lambda',
    ].join('\n');

    const parsed = splitFrontmatter(md);
    expect(parsed.hasFrontmatter).toBe(true);
    expect(parsed.metadata.assessment).toBeDefined();
    if (parsed.metadata.assessment !== undefined) {
      expect(parsed.metadata.assessment.completed_at).toBe('2026-12-12T22:10:05Z');
      expect(parsed.metadata.assessment.decode_tok_s).toBe(82.53);
      expect(parsed.metadata.assessment.cartridges).toEqual(['core_curated', 'web_01']);
      expect(formatDurationMs(parsed.metadata.assessment.overall_ms)).toBe('4m 0s');
      expect(formatDurationMs(parsed.metadata.assessment.inference_ms)).toBe('3m 10s');
      expect(formatEstimatedCostUsd(parsed.metadata.assessment.estimated_cost_usd)).toBe(
        '~$0.1455',
      );
      expect(formatContextSummary(parsed.metadata.assessment)).toBe(
        '457,754 cartridge prefix · 24,927 peak prompt · 5,038 output tok',
      );
    }
  });
});
