<script lang="ts">
  import type { DiagnosticsResult } from 'okf-search-wasm';
  import { onMount } from 'svelte';
  import { getHealth } from '#lib/api/client.ts';
  import { MASCOT_CALIBRATION_ALT, MASCOT_CALIBRATION_L2A } from '#lib/banner/calibration.ts';
  import MascotArt from '#lib/components/MascotArt.svelte';
  import { documentLoader } from '#lib/markdown/loader.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import type { HealthResponse } from '#lib/schemas.ts';

  let health = $state<HealthResponse | null>(null);
  let diagnostics = $state<DiagnosticsResult | null>(null);
  let severityFilter = $state<'all' | 'error' | 'warning' | 'info'>('all');
  let checking = $state(false);
  let reloading = $state(false);
  let checkMessage = $state<string | null>(null);

  async function refreshRemoteStatus(): Promise<void> {
    checking = true;
    checkMessage = null;
    const [statusRes, healthRes] = await Promise.all([
      searchClient.checkForUpdates(),
      getHealth(),
    ]);
    if (healthRes.ok) {
      health = healthRes.value;
    }
    if (statusRes.ok) {
      checkMessage = searchClient.updateAvailable
        ? `Newer manifest ETag detected (${statusRes.value.manifest_etag}).`
        : `Up to date with published manifest (${statusRes.value.manifest_etag}).`;
    } else {
      checkMessage = `Status check failed: ${statusRes.error.message}`;
    }
    checking = false;
  }

  async function loadDiagnostics(): Promise<void> {
    if (searchClient.stage !== 'meta_ready' && searchClient.stage !== 'regions_ready') {
      return;
    }
    const res = await searchClient.diagnostics({
      ...(severityFilter !== 'all' ? { severities: [severityFilter] } : {}),
      limit: 100,
    });
    if (res.ok) {
      diagnostics = res.value;
    }
  }

  async function handleReloadIndex(): Promise<void> {
    if (reloading) {
      return;
    }
    reloading = true;
    documentLoader.clearCache();
    await searchClient.initIndex(undefined, true);
    await loadDiagnostics();
    reloading = false;
  }

  onMount(() => {
    void refreshRemoteStatus();
  });

  $effect(() => {
    const _stage = searchClient.stage;
    const _sev = severityFilter;
    void _stage;
    void _sev;
    void loadDiagnostics();
  });

  function readGenerationCount(key: string): string {
    const gen = searchClient.statusSnapshot?.generation;
    if (gen === null || gen === undefined) {
      return '—';
    }
    const counts = gen['counts'];
    if (typeof counts !== 'object' || counts === null) {
      return '—';
    }
    const val = (counts as Record<string, unknown>)[key];
    return typeof val === 'number' ? val.toLocaleString() : '—';
  }

  function readDiagField(row: Record<string, unknown>, key: string): string {
    const val = row[key];
    return typeof val === 'string' && val.length > 0 ? val : '—';
  }
</script>

<svelte:head>
  <title>Index Status & Diagnostics · inkytinky</title>
</svelte:head>

<div class="status-page">
  <header class="status-header">
    <div class="status-copy">
      <div>
        <p class="status-eyebrow">
          <span aria-hidden="true">├─ </span>WORKER &amp; CORPUS TELEMETRY
        </p>
        <h1>Index status &amp; diagnostics</h1>
        <p class="subtitle">
          Live telemetry from the local <code>okf-search-wasm</code> Web Worker and
          <code>/api/v1/index/status</code>.
        </p>
      </div>

      <div class="header-actions">
        <button type="button" class="action-btn" disabled={checking} onclick={refreshRemoteStatus}>
          {checking ? 'Checking…' : 'Check for index updates'}
        </button>
        <button type="button" class="action-btn" disabled={reloading} onclick={handleReloadIndex}>
          {reloading ? 'Reloading…' : 'Reload index'}
        </button>
      </div>
    </div>

    <div class="status-art">
      <MascotArt
        art={MASCOT_CALIBRATION_L2A}
        alt={MASCOT_CALIBRATION_ALT}
        variant="compact"
        caption="SELF-CALIBRATION · DIAGNOSTICS"
      />
    </div>
  </header>

  {#if checkMessage !== null}
    <div class="notice-bar" role="status" aria-live="polite">{checkMessage}</div>
  {/if}

  <div class="telemetry-grid">
    <section class="panel" aria-label="Browser worker telemetry">
      <h2>Browser Web Worker</h2>
      <div class="table-wrap">
        <table>
          <tbody>
            <tr>
              <th>Hydration stage</th>
              <td class="mono">{searchClient.stage}</td>
            </tr>
            <tr>
              <th>Shards loaded</th>
              <td class="mono">{searchClient.loadedShards} / {searchClient.totalShards}</td>
            </tr>
            <tr>
              <th>Generation ID</th>
              <td class="mono">{searchClient.statusSnapshot?.context.generation_id ?? '—'}</td>
            </tr>
            <tr>
              <th>Indexed documents</th>
              <td class="mono">{readGenerationCount('documents')}</td>
            </tr>
            <tr>
              <th>Indexed concepts</th>
              <td class="mono">{readGenerationCount('concepts')}</td>
            </tr>
            <tr>
              <th>Indexed sections</th>
              <td class="mono">{readGenerationCount('sections')}</td>
            </tr>
            <tr>
              <th>Authored edges</th>
              <td class="mono">{readGenerationCount('edges')}</td>
            </tr>
            <tr>
              <th>Version vector</th>
              <td class="mono">
                {#if searchClient.statusSnapshot}
                  {searchClient.statusSnapshot.context.versions.okf_profile} · snap v{searchClient.statusSnapshot.context.versions.snapshot_format}
                  · wire v{searchClient.statusSnapshot.context.versions.wire_schema}
                {:else}
                  —
                {/if}
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>

    <section class="panel" aria-label="Published API index telemetry">
      <h2>Published Index API</h2>
      <div class="table-wrap">
        <table>
          <tbody>
            <tr>
              <th>API health</th>
              <td class="mono">
                {health ? `${health.status} (${health.service} ${health.version})` : '—'}
              </td>
            </tr>
            <tr>
              <th>Manifest URL</th>
              <td class="mono">{searchClient.remoteStatus?.manifest_url ?? '/index/manifest.osnm'}</td>
            </tr>
            <tr>
              <th>Manifest ETag</th>
              <td class="mono">{searchClient.remoteStatus?.manifest_etag ?? '—'}</td>
            </tr>
            <tr>
              <th>Generation ID</th>
              <td class="mono">{searchClient.remoteStatus?.generation_id ?? '—'}</td>
            </tr>
            <tr>
              <th>Published at</th>
              <td class="mono">{searchClient.remoteStatus?.published_at ?? '—'}</td>
            </tr>
            <tr>
              <th>Shard buckets</th>
              <td class="mono">
                {#if searchClient.remoteStatus}
                  {searchClient.remoteStatus.meta_shards} meta +
                  {searchClient.remoteStatus.regions_shards} regions ({searchClient.remoteStatus.shard_count}
                  buckets)
                {:else}
                  —
                {/if}
              </td>
            </tr>
            <tr>
              <th>Document / concept count</th>
              <td class="mono">
                {#if searchClient.remoteStatus}
                  {searchClient.remoteStatus.document_count.toLocaleString()} docs ·
                  {searchClient.remoteStatus.concept_count.toLocaleString()} concepts
                {:else}
                  —
                {/if}
              </td>
            </tr>
            <tr>
              <th>Update status</th>
              <td class="mono">
                {searchClient.updateAvailable ? '▲ New generation ready to reload' : '✓ Synchronized'}
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>
  </div>

  <section class="panel" aria-label="Corpus diagnostics browser">
    <div class="diag-header">
      <h2>
        Corpus diagnostics
        {#if diagnostics}
          ({diagnostics.diagnostics.length})
        {/if}
      </h2>

      <label class="sev-filter">
        <span>Severity</span>
        <select
          value={severityFilter}
          onchange={(e) => {
            const val = e.currentTarget.value;
            if (val === 'all' || val === 'error' || val === 'warning' || val === 'info') {
              severityFilter = val;
            }
          }}
        >
          <option value="all">All</option>
          <option value="error">error</option>
          <option value="warning">warning</option>
          <option value="info">info</option>
        </select>
      </label>
    </div>

    {#if diagnostics === null}
      <p class="muted">Diagnostics load once Stage 1 metadata shards finish hydrating.</p>
    {:else if diagnostics.diagnostics.length === 0}
      <p class="muted">No diagnostics reported for the selected severity filter.</p>
    {:else}
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Severity</th>
              <th>Code</th>
              <th>Path</th>
              <th>Message</th>
            </tr>
          </thead>
          <tbody>
            {#each diagnostics.diagnostics as diag, idx (idx)}
              <tr>
                <td class="mono">{readDiagField(diag, 'severity')}</td>
                <td class="mono">{readDiagField(diag, 'code')}</td>
                <td class="mono">{readDiagField(diag, 'relative_path')}</td>
                <td>{readDiagField(diag, 'message')}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
</div>

<style>
  .status-page {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .status-header {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-top: 2px solid var(--accent-primary);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .status-copy {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 18px;
    padding: 24px 28px;
    min-width: 0;
  }

  .status-eyebrow {
    margin: 0 0 8px;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 500;
    line-height: 1.2;
    letter-spacing: 0.11em;
    text-transform: uppercase;
    color: var(--accent-primary);
  }

  .status-header h1 {
    margin: 0;
    font-size: clamp(1.5rem, 2.5vw, 2rem);
  }

  .subtitle {
    margin: 8px 0 0;
    max-width: 58ch;
    color: var(--ink-secondary);
    font-size: 0.92rem;
  }

  .status-art {
    display: flex;
    border-left: 1px solid var(--border-subtle);
    overflow: hidden;
  }

  .header-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .action-btn {
    min-height: 40px;
    padding: 6px 14px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    cursor: pointer;
  }

  .action-btn:hover:not(:disabled) {
    background-color: var(--surface-hover);
  }

  .notice-bar {
    padding: 10px 14px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-left: 3px solid var(--accent-primary);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    color: var(--ink-primary);
  }

  .telemetry-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }

  .panel {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 16px;
    min-width: 0;
  }

  .panel h2 {
    margin: 0 0 12px;
    font-size: 1rem;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 0.78rem;
    overflow-wrap: anywhere;
    font-variant-ligatures: none;
  }

  .diag-header {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    margin-bottom: 10px;
  }

  .diag-header h2 {
    margin: 0;
  }

  .sev-filter {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--ink-muted);
  }

  .sev-filter select {
    min-height: 36px;
    padding: 4px 10px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
  }

  .muted {
    margin: 0;
    color: var(--ink-muted);
    font-size: 0.875rem;
  }

  @media (max-width: 900px) {
    .status-header {
      grid-template-columns: 1fr;
    }

    .status-copy {
      padding: 20px;
    }

    .status-art {
      border-left: 0;
      border-top: 1px solid var(--border-subtle);
    }

    .telemetry-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
