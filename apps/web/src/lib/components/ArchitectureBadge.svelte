<script lang="ts">
  import { ARCHITECTURE_LABELS } from '#lib/projects/url.ts';
  import type { ProjectArchitecture } from '#lib/schemas.ts';

  interface Props {
    readonly architecture: ProjectArchitecture;
    readonly compact?: boolean;
  }

  let { architecture, compact = false }: Props = $props();

  let label = $derived(ARCHITECTURE_LABELS[architecture]);
</script>

<span class="arch-badge tone-{architecture}" class:compact>{label}</span>

<style>
  .arch-badge {
    display: inline-flex;
    align-items: center;
    padding: 2px 7px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-strong);
    background-color: var(--surface-elevated);
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 500;
    line-height: 1.3;
    letter-spacing: 0.03em;
    color: var(--ink-primary);
    white-space: nowrap;
  }

  .arch-badge.compact {
    padding: 1px 5px;
    font-size: 0.68rem;
  }

  .tone-cuda {
    color: var(--status-verified);
  }

  .tone-metal,
  .tone-mlx {
    color: var(--accent-bright);
  }

  .tone-cpu {
    color: var(--accent-parchment);
  }

  .tone-vulkan,
  .tone-webgpu,
  .tone-rocm,
  .tone-tpu {
    color: var(--accent-gold);
  }

  .tone-other {
    color: var(--ink-secondary);
  }
</style>
