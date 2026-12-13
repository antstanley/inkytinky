<script lang="ts">
  import type { DocumentFrontmatter, FrontmatterAssessment } from '#lib/markdown/frontmatter.ts';
  import type { IntegrityVerification } from '#lib/markdown/integrity.ts';
  import {
    formatContextSummary,
    formatDurationMs,
    formatEstimatedCostUsd,
    formatTurnsLabel,
  } from '#lib/projects/telemetry.ts';
  import { encodeCorpusRoutePath, isSafeHttpUrl } from '#lib/search/helpers.ts';

  interface Props {
    path: string;
    frontmatter: DocumentFrontmatter | null;
    verification: IntegrityVerification;
    contentLength: number;
    etag: string;
    fallbackAssessment?: FrontmatterAssessment | undefined;
    onReloadIndex?: () => void;
  }

  let {
    path,
    frontmatter,
    verification,
    contentLength,
    etag,
    fallbackAssessment,
    onReloadIndex,
  }: Props = $props();

  let uniqueTags = $derived(frontmatter !== null ? Array.from(new Set(frontmatter.tags)) : []);
  let assessment = $derived(frontmatter?.assessment ?? fallbackAssessment);
  let contextSummary = $derived(
    assessment !== undefined ? formatContextSummary(assessment) : null,
  );
  let modelLabel = $derived.by(() => {
    if (assessment === undefined || assessment.platform !== undefined) {
      return null;
    }
    if (assessment.provider !== undefined && assessment.model !== undefined) {
      return assessment.provider === assessment.model
        ? assessment.model
        : `${assessment.provider} / ${assessment.model}`;
    }
    return assessment.model ?? assessment.provider ?? null;
  });
  let hasRenderableAssessment = $derived(
    assessment !== undefined &&
      (assessment.decode_tok_s !== undefined ||
        assessment.turns !== undefined ||
        contextSummary !== null ||
        assessment.peak_vram_mib !== undefined ||
        assessment.estimated_cost_usd !== undefined ||
        assessment.overall_ms !== undefined ||
        assessment.inference_ms !== undefined ||
        assessment.avg_ttft_ms !== undefined ||
        assessment.completed_at !== undefined ||
        assessment.platform !== undefined ||
        modelLabel !== null ||
        assessment.cartridges.length > 0 ||
        assessment.cartridge_mode !== undefined),
  );

  let shortComputed = $derived(verification.computed_hash.slice(0, 23));
  let relationsHref = $derived(`/relations/${encodeCorpusRoutePath(path)}`);
  let formattedSize = $derived(
    contentLength >= 1024 ? `${(contentLength / 1024).toFixed(1)} KiB` : `${contentLength} B`,
  );
</script>

<section class="provenance-card" aria-label="Document provenance and integrity">
  {#if verification.status === 'verified'}
    <div class="integrity-banner status-verified" role="status">
      <span class="status-icon" aria-hidden="true">✓</span>
      <div class="status-copy">
        <strong>Verified · {shortComputed}…</strong>
        <span class="status-sub">BLAKE3 digest matches active search index</span>
      </div>
    </div>
  {:else if verification.status === 'archival_unindexed'}
    <div class="integrity-banner status-warning" role="status">
      <span class="status-icon" aria-hidden="true">▲</span>
      <div class="status-copy">
        <strong>Archival document · unverified against index</strong>
        <span class="status-sub">
          Outside Tier 3/4 search index · computed {shortComputed}…
        </span>
      </div>
    </div>
  {:else}
    <div class="integrity-banner status-danger" role="alert">
      <span class="status-icon" aria-hidden="true">✕</span>
      <div class="status-copy">
        <strong>Digest mismatch · prose withheld</strong>
        <span class="status-sub">
          Downloaded bytes do not match indexed BLAKE3 digest. Reload the search index to synchronize.
        </span>
        {#if onReloadIndex}
          <button type="button" class="reload-index-btn" onclick={onReloadIndex}>
            Reload index
          </button>
        {/if}
      </div>
    </div>
  {/if}

  <dl class="meta-list">
    <div class="meta-row">
      <dt>Path</dt>
      <dd class="mono-wrap">{path}</dd>
    </div>

    {#if frontmatter?.type}
      <div class="meta-row">
        <dt>Type</dt>
        <dd>{frontmatter.type}</dd>
      </div>
    {/if}

    {#if frontmatter?.resource}
      <div class="meta-row">
        <dt>Primary source</dt>
        <dd class="mono-wrap">
          {#if isSafeHttpUrl(frontmatter.resource)}
            <a href={frontmatter.resource} target="_blank" rel="noopener noreferrer">
              {frontmatter.resource}
            </a>
          {:else}
            <span>{frontmatter.resource}</span>
          {/if}
        </dd>
      </div>
    {/if}

    {#if frontmatter?.review_scope}
      <div class="meta-row">
        <dt>Review scope</dt>
        <dd>{frontmatter.review_scope}</dd>
      </div>
    {/if}

    {#if frontmatter?.trust}
      <div class="meta-row">
        <dt>Trust</dt>
        <dd>{frontmatter.trust}</dd>
      </div>
    {/if}

    {#if frontmatter?.lifecycle}
      <div class="meta-row">
        <dt>Lifecycle</dt>
        <dd>{frontmatter.lifecycle}</dd>
      </div>
    {/if}

    <div class="meta-row">
      <dt>Payload</dt>
      <dd class="mono-wrap">{formattedSize} · ETag {etag}</dd>
    </div>

    {#if frontmatter && frontmatter.sources.length > 0}
      <div class="meta-row">
        <dt>Declared sources</dt>
        <dd>{frontmatter.sources.length} OKF source entries</dd>
      </div>
    {/if}
  </dl>

  {#if assessment !== undefined && hasRenderableAssessment}
    <div class="assessment-block" aria-label="Assessment telemetry">
      <h3 class="assessment-heading">Assessment Telemetry</h3>
      <dl class="meta-list">
        {#if assessment.decode_tok_s !== undefined}
          <div class="meta-row">
            <dt>Decode speed</dt>
            <dd class="mono-wrap">
              {assessment.decode_tok_s.toFixed(2)} tok/s
              {#if assessment.turns !== undefined}
                · {formatTurnsLabel(assessment.turns)}
              {/if}
            </dd>
          </div>
        {:else if assessment.turns !== undefined}
          <div class="meta-row">
            <dt>Inference turns</dt>
            <dd class="mono-wrap">{formatTurnsLabel(assessment.turns)}</dd>
          </div>
        {/if}

        {#if contextSummary !== null || assessment.peak_vram_mib !== undefined}
          <div class="meta-row">
            <dt>Context used</dt>
            <dd class="mono-wrap">
              {#if contextSummary !== null}
                {contextSummary}
              {/if}
              {#if assessment.peak_vram_mib !== undefined}
                {#if contextSummary !== null} · {/if}{assessment.peak_vram_mib} MiB VRAM
              {/if}
            </dd>
          </div>
        {/if}

        {#if assessment.estimated_cost_usd !== undefined}
          <div class="meta-row">
            <dt>Approx. cost</dt>
            <dd class="mono-wrap">{formatEstimatedCostUsd(assessment.estimated_cost_usd)}</dd>
          </div>
        {/if}

        {#if assessment.overall_ms !== undefined || assessment.inference_ms !== undefined || assessment.avg_ttft_ms !== undefined}
          <div class="meta-row">
            <dt>
              {assessment.inference_ms !== undefined
                ? 'Duration (overall / inference)'
                : 'Duration'}
            </dt>
            <dd class="mono-wrap">
              {#if assessment.inference_ms !== undefined}
                {formatDurationMs(assessment.overall_ms)} / {formatDurationMs(assessment.inference_ms)}
              {:else if assessment.overall_ms !== undefined}
                {formatDurationMs(assessment.overall_ms)}
              {/if}
              {#if assessment.avg_ttft_ms !== undefined}
                {#if assessment.overall_ms !== undefined || assessment.inference_ms !== undefined} · {/if}TTFT {formatDurationMs(assessment.avg_ttft_ms)}
              {/if}
            </dd>
          </div>
        {/if}

        {#if assessment.completed_at !== undefined}
          <div class="meta-row">
            <dt>Completed (UTC)</dt>
            <dd class="mono-wrap">{assessment.completed_at}</dd>
          </div>
        {/if}

        {#if assessment.platform !== undefined}
          <div class="meta-row">
            <dt>Inference platform</dt>
            <dd class="mono-wrap">{assessment.platform}</dd>
          </div>
        {:else if modelLabel !== null}
          <div class="meta-row">
            <dt>Model</dt>
            <dd class="mono-wrap">{modelLabel}</dd>
          </div>
        {/if}

        {#if assessment.cartridges.length > 0 || assessment.cartridge_mode !== undefined}
          <div class="meta-row">
            <dt>Cartridges</dt>
            <dd class="mono-wrap">
              {#if assessment.cartridge_mode !== undefined}
                {assessment.cartridge_mode}
                {#if assessment.cartridges.length > 0} · {/if}
              {/if}
              {assessment.cartridges.join(', ')}
            </dd>
          </div>
        {/if}
      </dl>
    </div>
  {/if}

  {#if uniqueTags.length > 0}
    <div class="tags-wrap" aria-label="Document tags">
      {#each uniqueTags as tag (tag)}
        <a class="tag-link" href="/search?tag={encodeURIComponent(tag)}">#{tag}</a>
      {/each}
    </div>
  {/if}

  <a class="explorer-link" href={relationsHref}>Explore citation relations →</a>
</section>

<style>
  .provenance-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .integrity-banner {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.78rem;
  }

  .integrity-banner.status-verified {
    color: var(--status-verified);
  }

  .integrity-banner.status-warning {
    color: var(--status-warning);
  }

  .integrity-banner.status-danger {
    color: var(--status-danger);
  }

  .status-icon {
    font-weight: 700;
    line-height: 1.4;
  }

  .status-copy {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .status-sub {
    color: var(--ink-secondary);
    font-size: 0.75rem;
    line-height: 1.4;
  }

  .reload-index-btn {
    align-self: flex-start;
    margin-top: 6px;
    min-height: 36px;
    padding: 4px 12px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    cursor: pointer;
  }

  .meta-list {
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .meta-row {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  dt {
    font-family: var(--font-mono);
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--ink-muted);
  }

  dd {
    margin: 0;
    font-size: 0.84rem;
    color: var(--ink-secondary);
    overflow-wrap: anywhere;
  }

  .mono-wrap {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    font-variant-ligatures: none;
  }

  .assessment-block {
    padding-top: 12px;
    border-top: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .assessment-heading {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.74rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--accent-parchment);
  }

  .tags-wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .tag-link {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    padding: 2px 7px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--accent-primary);
    text-decoration: none;
  }

  .tag-link:hover {
    border-color: var(--border-strong);
    color: var(--accent-bright);
  }

  .explorer-link {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 40px;
    padding: 6px 12px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    color: var(--ink-primary);
    text-decoration: none;
  }

  .explorer-link:hover {
    background-color: var(--surface-hover);
  }
</style>
