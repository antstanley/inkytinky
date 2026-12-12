/**
 * Display formatters and merge helpers for automated project assessment telemetry.
 *
 * Bridges OKF v0.2 YAML frontmatter (`assessment:`) and `GET /api/v1/projects/{slug}`
 * `AssessmentRunSummary.inference_telemetry` so every project document displays consistent
 * speed, context, timing, cost, platform, and cartridge metadata.
 */

import type { FrontmatterAssessment } from '#lib/markdown/frontmatter.ts';
import type { ProjectDetailResponse } from '#lib/schemas.ts';

/** Formats millisecond durations into compact human-readable strings (`420 ms`, `12.4 s`, `4m 18s`). */
export function formatDurationMs(ms: number | undefined): string {
  if (ms === undefined || !Number.isFinite(ms) || ms < 0) {
    return '—';
  }
  const roundedMs = Math.round(ms);
  if (roundedMs < 1_000) {
    return `${roundedMs} ms`;
  }
  const roundedTenths = Math.round(ms / 100);
  if (roundedTenths < 600) {
    return `${(roundedTenths / 10).toFixed(1)} s`;
  }
  const totalSeconds = Math.round(ms / 1_000);
  const mins = Math.floor(totalSeconds / 60);
  const remSecs = totalSeconds - mins * 60;
  return `${mins}m ${remSecs}s`;
}

/** Formats turn counts with proper singular/plural grammar (`1 turn`, `6 turns`). */
export function formatTurnsLabel(turns: number): string {
  return turns === 1 ? '1 turn' : `${turns} turns`;
}

/** Formats token counts with thousands separators (`457,754`). */
function formatTokenCount(tokens: number | undefined): string {
  if (tokens === undefined || !Number.isFinite(tokens) || tokens < 0) {
    return '—';
  }
  return Math.round(tokens).toLocaleString('en-US');
}

/** Formats estimated assessment cost in USD (`~$0.1455` or `<$0.0001`). */
export function formatEstimatedCostUsd(usd: number | undefined): string {
  if (usd === undefined || !Number.isFinite(usd) || usd < 0) {
    return '—';
  }
  if (usd === 0) {
    return '$0.00';
  }
  if (usd < 0.0001) {
    return '<$0.0001';
  }
  return `~$${usd.toFixed(4)}`;
}

/** Formats context summary across mounted cartridge prefix, peak prompt, and completion tokens. */
export function formatContextSummary(meta: FrontmatterAssessment): string | null {
  const parts: string[] = [];
  if (meta.context_prefix_tokens !== undefined) {
    parts.push(`${formatTokenCount(meta.context_prefix_tokens)} cartridge prefix`);
  }
  if (meta.peak_prompt_tokens !== undefined) {
    parts.push(`${formatTokenCount(meta.peak_prompt_tokens)} peak prompt`);
  }
  if (meta.total_completion_tokens !== undefined) {
    parts.push(`${formatTokenCount(meta.total_completion_tokens)} output`);
  }
  if (parts.length === 0) {
    return null;
  }
  return `${parts.join(' · ')} tok`;
}

type RunInferenceTelemetry = NonNullable<
  ProjectDetailResponse['recent_runs'][number]['inference_telemetry']
>;

/** Formats compact single-cell summary for the Recent Assessment Runs table. */
export function formatRunTelemetrySummary(tel: RunInferenceTelemetry): string {
  const parts: string[] = [];
  if (tel.avg_decode_tok_s_x100 !== undefined) {
    parts.push(`${(tel.avg_decode_tok_s_x100 / 100).toFixed(1)} tok/s`);
  }
  if (tel.estimated_cost_micro_usd !== undefined) {
    parts.push(formatEstimatedCostUsd(tel.estimated_cost_micro_usd / 1_000_000));
  }
  if (tel.routed_chunks.length > 0) {
    parts.push(tel.routed_chunks.join(', '));
  }
  if (parts.length === 0) {
    return `${formatTurnsLabel(tel.total_turns)} · ${tel.cartridge_mode}`;
  }
  return parts.join(' · ');
}

/** Extracts a `FrontmatterAssessment` fallback from the latest ready run in `ProjectDetailResponse`. */
export function assessmentFromLatestRun(
  detail: ProjectDetailResponse | null,
): FrontmatterAssessment | undefined {
  if (detail === null) {
    return undefined;
  }
  const latestCommit = detail.project.last_assessed_commit;
  const latestReady =
    (latestCommit !== undefined
      ? detail.recent_runs.find((run) => run.status === 'ready' && run.commit_sha === latestCommit)
      : undefined) ?? detail.recent_runs.find((run) => run.status === 'ready');
  if (latestReady === undefined) {
    return undefined;
  }
  const tel = latestReady.inference_telemetry;
  if (tel === undefined && latestReady.duration_ms === undefined) {
    return undefined;
  }
  const out: {
    completed_at?: string;
    overall_ms?: number;
    inference_ms?: number;
    decode_tok_s?: number;
    avg_ttft_ms?: number;
    turns?: number;
    context_prefix_tokens?: number;
    peak_prompt_tokens?: number;
    total_completion_tokens?: number;
    peak_vram_mib?: number;
    estimated_cost_usd?: number;
    platform?: string;
    cartridge_mode?: string;
    cartridges: string[];
  } = {
    cartridges: tel !== undefined ? [...tel.routed_chunks] : [],
  };
  const completedAt = latestReady.completed_at ?? detail.project.last_assessed_at;
  if (completedAt !== undefined) out.completed_at = completedAt;
  if (latestReady.duration_ms !== undefined) out.overall_ms = latestReady.duration_ms;
  if (tel !== undefined) {
    if (tel.inference_duration_ms !== undefined) out.inference_ms = tel.inference_duration_ms;
    if (tel.avg_decode_tok_s_x100 !== undefined) out.decode_tok_s = tel.avg_decode_tok_s_x100 / 100;
    if (tel.avg_ttft_ms !== undefined) out.avg_ttft_ms = tel.avg_ttft_ms;
    out.turns = tel.total_turns;
    if (tel.context_prefix_tokens !== undefined) {
      out.context_prefix_tokens = tel.context_prefix_tokens;
    }
    if (tel.peak_prompt_tokens !== undefined) out.peak_prompt_tokens = tel.peak_prompt_tokens;
    if (tel.total_completion_tokens !== undefined) {
      out.total_completion_tokens = tel.total_completion_tokens;
    }
    if (tel.peak_active_vram_mib !== undefined) out.peak_vram_mib = tel.peak_active_vram_mib;
    if (tel.estimated_cost_micro_usd !== undefined) {
      out.estimated_cost_usd = tel.estimated_cost_micro_usd / 1_000_000;
    }
    if (tel.inference_platform !== undefined) out.platform = tel.inference_platform;
    out.cartridge_mode = tel.cartridge_mode;
  }
  return out;
}
