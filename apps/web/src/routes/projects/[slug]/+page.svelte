<script lang="ts">
  import { page } from '$app/state';
  import { getProject } from '#lib/api/client.ts';
  import ArchitectureBadge from '#lib/components/ArchitectureBadge.svelte';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import ProvenanceCard from '#lib/components/ProvenanceCard.svelte';
  import { PROJECT_POLL_INTERVAL_MS } from '#lib/limits.ts';
  import { type LoadedDocument, documentLoader } from '#lib/markdown/loader.ts';
  import {
    assessmentFromLatestRun,
    formatDurationMs,
    formatRunTelemetrySummary,
  } from '#lib/projects/telemetry.ts';
  import {
    FORGE_LABELS,
    PROJECT_STATUS_META,
    formatDimensionKey,
    isProjectInProgress,
  } from '#lib/projects/url.ts';
  import type { ProjectDetailResponse } from '#lib/schemas.ts';
  import { searchClient } from '#lib/search/client.svelte.ts';
  import { encodeCorpusRoutePath } from '#lib/search/helpers.ts';
  import { pickDiverseMascotMeta } from '#lib/banner/pick.ts';
  import {
    buildProjectOgImagePath,
    computeOgVersionToken,
    formatProjectOgDescription,
  } from '#lib/seo/og.ts';
  import type { PageProps } from './$types';

  let { data }: PageProps = $props();

  let slug = $derived(page.params.slug ?? '');

  const PROJECT_POLL_FAILURES_MAX = 6;

  let polledDetail = $state<ProjectDetailResponse | null>(null);
  let polledSlug = $state<string | null>(null);
  let clientErrorMessage = $state<string | null>(null);
  let pollErrorMessage = $state<string | null>(null);
  let loading = $state(false);

  let hydratedDoc = $state<LoadedDocument | null>(null);
  let hydratedDocPath = $state<string | null>(null);
  let clientDocError = $state<string | null>(null);
  let docLoading = $state(false);

  let detail = $derived(
    polledDetail !== null && polledSlug === slug
      ? polledDetail
      : data.detail !== null && data.detail.project.slug === slug
        ? data.detail
        : null,
  );
  let errorMessage = $derived(clientErrorMessage ?? data.initialError);
  let activeCorpusPath = $derived(detail?.project.corpus_path);
  let loadedDoc = $derived(
    hydratedDoc !== null && hydratedDocPath === activeCorpusPath
      ? hydratedDoc
      : data.initialDoc !== null && data.initialDoc.path === activeCorpusPath
        ? data.initialDoc
        : null,
  );
  let docError = $derived(
    loadedDoc !== null ? null : (clientDocError ?? data.initialDocError),
  );
  let isIndexHydrated = $derived(
    searchClient.stage === 'meta_ready' || searchClient.stage === 'regions_ready',
  );

  $effect(() => {
    const currentSlug = slug;
    const ssrDetail = data.detail;
    if (currentSlug.length === 0) {
      return;
    }

    const controller = new AbortController();
    let timerId: ReturnType<typeof setTimeout> | null = null;
    let consecutivePollFailures = 0;
    polledDetail = null;
    polledSlug = null;
    clientErrorMessage = null;
    pollErrorMessage = null;

    // If SSR already loaded a terminal project (`ready`, `rejected`, `failed`), skip initial fetch.
    if (ssrDetail !== null && ssrDetail.project.slug === currentSlug) {
      loading = false;
      if (!isProjectInProgress(ssrDetail.project.status)) {
        return () => {
          controller.abort();
        };
      }
    } else {
      loading = true;
    }

    async function fetchDetail(): Promise<void> {
      const res = await getProject(currentSlug, { signal: controller.signal });
      if (controller.signal.aborted) {
        return;
      }
      if (res.ok) {
        polledDetail = res.value;
        polledSlug = currentSlug;
        clientErrorMessage = null;
        pollErrorMessage = null;
        consecutivePollFailures = 0;
        loading = false;
        if (isProjectInProgress(res.value.project.status)) {
          timerId = setTimeout(() => {
            void fetchDetail();
          }, PROJECT_POLL_INTERVAL_MS);
        }
      } else {
        const latest =
          polledDetail !== null && polledSlug === currentSlug ? polledDetail : ssrDetail;
        if (latest !== null && isProjectInProgress(latest.project.status)) {
          consecutivePollFailures += 1;
          pollErrorMessage = `Live status refresh failed (${res.error.message}).`;
          if (consecutivePollFailures < PROJECT_POLL_FAILURES_MAX) {
            timerId = setTimeout(() => {
              void fetchDetail();
            }, PROJECT_POLL_INTERVAL_MS);
          }
        } else {
          clientErrorMessage = res.error.message;
        }
        loading = false;
      }
    }

    if (ssrDetail !== null && ssrDetail.project.slug === currentSlug) {
      timerId = setTimeout(() => {
        void fetchDetail();
      }, PROJECT_POLL_INTERVAL_MS);
    } else {
      void fetchDetail();
    }

    return () => {
      controller.abort();
      if (timerId !== null) {
        clearTimeout(timerId);
      }
    };
  });

  $effect(() => {
    const corpusPath = activeCorpusPath;
    const indexReady = isIndexHydrated;
    const hasSsrDoc = data.initialDoc !== null && data.initialDoc.path === corpusPath;

    if (corpusPath === undefined) {
      hydratedDoc = null;
      hydratedDocPath = null;
      clientDocError = null;
      docLoading = false;
      return;
    }

    // Keep the SSR-rendered report visible until the browser search index is ready to verify BLAKE3.
    if (hasSsrDoc && !indexReady) {
      hydratedDoc = null;
      hydratedDocPath = null;
      clientDocError = null;
      docLoading = false;
      return;
    }

    const controller = new AbortController();
    if (!hasSsrDoc) {
      docLoading = true;
    }
    clientDocError = null;

    void documentLoader
      .load(corpusPath, {
        ...(indexReady
          ? {
              lookupByPath: (path) => searchClient.lookup({ by: 'path', value: path }),
              searchMetadata: (req) => searchClient.search(req),
            }
          : {}),
        signal: controller.signal,
      })
      .then((res) => {
        if (controller.signal.aborted) {
          return;
        }
        if (res.ok) {
          hydratedDoc = res.value;
          hydratedDocPath = corpusPath;
          clientDocError = null;
        } else if (!hasSsrDoc) {
          clientDocError = res.error.message;
        }
        docLoading = false;
      });

    return () => {
      controller.abort();
    };
  });

  let latestRunAssessment = $derived(assessmentFromLatestRun(detail));
  let ogTitle = $derived(
    detail ? `${detail.project.display_name} — Projects — inkytinky` : data.ogTitle,
  );
  let ogDescription = $derived(
    detail ? formatProjectOgDescription(detail.project) : data.ogDescription,
  );
  let ogImagePath = $derived.by(() => {
    if (detail === null) {
      return undefined;
    }
    const version = computeOgVersionToken([
      detail.project.status,
      detail.project.updated_at,
      detail.project.display_name,
      detail.project.summary,
      detail.project.primary_language,
      detail.project.license,
      detail.project.architectures.join(','),
    ]);
    return buildProjectOgImagePath(detail.project.slug, version);
  });
  let ogImageAlt = $derived.by(() => {
    if (detail === null) {
      return undefined;
    }
    const mascot = pickDiverseMascotMeta(detail.project.slug);
    return `${detail.project.display_name} — inkytinky project assessment card featuring the ${mascot.name} cyberpunk ASCII mascot`;
  });

  function shortSha(sha: string | undefined): string {
    return sha !== undefined ? sha.slice(0, 12) : 'pending';
  }
</script>

<OpenGraphHead
  preset="project-detail"
  title={ogTitle}
  description={ogDescription}
  imagePath={ogImagePath}
  imageAlt={ogImageAlt}
/>

<div class="project-detail-page">
  <nav class="breadcrumb" aria-label="Breadcrumb">
    <a href="/projects">← All projects</a>
    <span aria-hidden="true">/</span>
    <span class="crumb-slug">{slug}</span>
  </nav>

  {#if loading && detail === null}
    <div class="status-box" role="status" aria-live="polite">Loading project details…</div>
  {:else if errorMessage !== null && detail === null}
    <div class="status-box error" role="alert">
      <p>Unable to load project: {errorMessage}</p>
      <a href="/projects">Return to projects directory →</a>
    </div>
  {:else if detail !== null}
    {@const project = detail.project}
    {@const statusMeta = PROJECT_STATUS_META[project.status]}

    <header class="project-hero tone-{statusMeta.tone}">
      <div class="hero-copy">
        <div class="hero-top">
          <span class="forge-pill">{FORGE_LABELS[project.forge]}</span>
          <span class="status-pill tone-{statusMeta.tone}" role="status" aria-live="polite">
            <span aria-hidden="true">{statusMeta.glyph}</span>
            {statusMeta.label}
          </span>
          {#if project.primary_language !== undefined}
            <span class="meta-pill">{project.primary_language}</span>
          {/if}
          {#if project.license !== undefined}
            <span class="meta-pill">{project.license}</span>
          {/if}
        </div>

        <h1 class="project-title">{project.display_name}</h1>

        {#if project.architectures.length > 0}
          <div class="arch-list" aria-label="Supported architectures">
            {#each project.architectures as arch (arch)}
              <ArchitectureBadge architecture={arch} />
            {/each}
          </div>
        {/if}

        {#if project.summary !== undefined}
          <p class="project-summary">{project.summary}</p>
        {/if}

        <div class="hero-links">
          <a
            class="primary-link"
            href={project.canonical_repo_url}
            target="_blank"
            rel="noopener noreferrer"
          >
            Open repository on {FORGE_LABELS[project.forge]} ↗
          </a>
          {#if project.corpus_path !== undefined}
            <a class="secondary-link" href="/doc/{encodeCorpusRoutePath(project.corpus_path)}">
              Open in corpus reader →
            </a>
            <a class="secondary-link" href="/graph/{encodeCorpusRoutePath(project.corpus_path)}">
              Inspect graph
            </a>
          {/if}
        </div>
      </div>

      <div class="hero-art">
        <AsyncMascotArt seed={project.slug} variant="compact" />
      </div>
    </header>

    {#if isProjectInProgress(project.status)}
      <section class="progress-banner" role="status" aria-live="polite">
        <strong>▲ Automated assessment in progress ({project.status})</strong>
        <p>
          Stage-1 verifies repository reachability and hygiene before Stage-2 runs
          <code>nanus</code> inside an isolated Lambda microVM to publish an OKF v0.2 project page.
          This page refreshes automatically every 5 seconds.
        </p>
        {#if pollErrorMessage !== null}
          <p class="poll-warning" role="alert">{pollErrorMessage}</p>
        {/if}
      </section>
    {:else if project.status === 'rejected' || project.status === 'failed'}
      <section class="failure-banner" role="alert">
        <strong>✕ {statusMeta.label}</strong>
        <p>{project.status_reason ?? 'No diagnostic message recorded.'}</p>
      </section>
    {/if}

    <div class="detail-grid">
      <div class="main-col">
        {#if project.corpus_path !== undefined}
          {#if docLoading}
            <div class="status-box" role="status">Loading OKF v0.2 project page from corpus…</div>
          {:else if docError !== null}
            <div class="status-box warning" role="status">
              OKF v0.2 corpus note (<code>{project.corpus_path}</code>) is not yet available locally:
              {docError}
            </div>
          {:else if loadedDoc !== null && loadedDoc.verification.status === 'mismatch'}
            <div class="status-box error" role="alert">
              Integrity check failed: downloaded OKF v0.2 project page digest does not match the
              indexed BLAKE3 hash. Prose has been withheld.
            </div>
          {:else if loadedDoc !== null && loadedDoc.html !== null}
            <article class="prose project-prose">
              <!-- HTML sanitized by DOMPurify inside #lib/markdown/render.ts -->
              <!-- eslint-disable-next-line svelte/no-at-html-tags -->
              {@html loadedDoc.html}
            </article>
          {/if}
        {:else if project.status === 'ready'}
          <section class="summary-card">
            <h2>Project Overview</h2>
            <p>
              {project.summary ??
                'This project is indexed in the Inkling ecosystem catalog and awaiting its full OKF v0.2 corpus page.'}
            </p>
          </section>
        {/if}

        {#if detail.recent_runs.length > 0}
          <section class="runs-section" aria-labelledby="runs-heading">
            <h2 id="runs-heading">Recent Assessment Runs</h2>
            <div class="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th scope="col">Started</th>
                    <th scope="col">Trigger</th>
                    <th scope="col">Status</th>
                    <th scope="col">Commit</th>
                    <th scope="col">Time</th>
                    <th scope="col">Telemetry</th>
                    <th scope="col">Details</th>
                  </tr>
                </thead>
                <tbody>
                  {#each detail.recent_runs as run (run.run_id)}
                    {@const tel = run.inference_telemetry}
                    <tr>
                      <td><code>{run.started_at}</code></td>
                      <td><code>{run.trigger}</code></td>
                      <td><code>{run.status}</code></td>
                      <td><code>{shortSha(run.commit_sha)}</code></td>
                      <td>
                        <code>
                          {formatDurationMs(run.duration_ms)}
                          {#if tel?.inference_duration_ms !== undefined}
                            ({formatDurationMs(tel.inference_duration_ms)} GPU)
                          {/if}
                        </code>
                      </td>
                      <td>
                        {#if tel !== undefined}
                          <code>{formatRunTelemetrySummary(tel)}</code>
                        {:else}
                          —
                        {/if}
                      </td>
                      <td>{run.message ?? '—'}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </section>
        {/if}
      </div>

      <aside class="side-rail" aria-label="Project metadata and corpus references">
        {#if loadedDoc !== null && loadedDoc.headings.length > 0}
          <section class="rail-card" aria-label="Project report sections">
            <h2 class="rail-title">On This Page</h2>
            <nav aria-label="Project report table of contents">
              <ul class="toc-list">
                {#each loadedDoc.headings as heading (heading.id)}
                  <li class="toc-depth-{heading.level}">
                    <a href="#{heading.id}">{heading.text}</a>
                  </li>
                {/each}
              </ul>
            </nav>
          </section>
        {/if}

        <section class="rail-card">
          <h2 class="rail-title">Repository Telemetry</h2>
          <dl class="kv-list">
            <dt>Slug</dt>
            <dd><code>{project.slug}</code></dd>
            <dt>Assessed Commit</dt>
            <dd><code>{shortSha(project.last_assessed_commit)}</code></dd>
            <dt>Default Branch</dt>
            <dd><code>{project.default_branch ?? '—'}</code></dd>
            <dt>Assessments</dt>
            <dd><code>{project.assessment_count}</code></dd>
            <dt>Last Checked</dt>
            <dd><code>{project.last_checked_at ?? 'pending'}</code></dd>
          </dl>
        </section>

        {#if project.techniques.length > 0 || project.methods.length > 0 || project.features.length > 0}
          <section class="rail-card">
            <h2 class="rail-title">Techniques, Methods &amp; Features</h2>
            <div class="chip-stack">
              {#each project.techniques as t (t)}
                <span class="dim-chip tech">{formatDimensionKey(t)}</span>
              {/each}
              {#each project.methods as m (m)}
                <span class="dim-chip method">{formatDimensionKey(m)}</span>
              {/each}
              {#each project.features as f (f)}
                <span class="dim-chip feat">{formatDimensionKey(f)}</span>
              {/each}
            </div>
          </section>
        {/if}

        {#if project.research_refs.length > 0}
          <section class="rail-card">
            <h2 class="rail-title">Corpus Research References ({project.research_refs.length})</h2>
            <ul class="ref-list">
              {#each project.research_refs as refPath (refPath)}
                <li>
                  <a href="/doc/{encodeCorpusRoutePath(refPath)}">{refPath}</a>
                </li>
              {/each}
            </ul>
          </section>
        {/if}

        {#if loadedDoc !== null}
          <ProvenanceCard
            path={loadedDoc.path}
            frontmatter={loadedDoc.frontmatter}
            verification={loadedDoc.verification}
            contentLength={loadedDoc.contentLength}
            etag={loadedDoc.etag}
            fallbackAssessment={latestRunAssessment}
          />
        {/if}
      </aside>
    </div>
  {/if}
</div>

<style>
  .project-detail-page {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .breadcrumb {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    color: var(--ink-muted);
  }

  .breadcrumb a {
    text-decoration: none;
  }

  .breadcrumb a:hover {
    text-decoration: underline;
  }

  .project-hero {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 20px 22px;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 18px 24px;
    align-items: center;
  }

  .hero-copy {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .hero-art {
    justify-self: end;
  }

  @media (max-width: 860px) {
    .project-hero {
      grid-template-columns: 1fr;
    }

    .hero-art {
      justify-self: center;
    }
  }

  .hero-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .forge-pill,
  .meta-pill {
    padding: 2px 8px;
    background-color: var(--surface-elevated);
    border-radius: var(--radius-sm);
    color: var(--accent-parchment);
  }

  .meta-pill {
    color: var(--ink-secondary);
  }

  .status-pill.tone-verified {
    color: var(--status-verified);
  }

  .status-pill.tone-warning {
    color: var(--status-warning);
  }

  .status-pill.tone-danger {
    color: var(--status-danger);
  }

  .project-title {
    margin: 0;
    font-size: clamp(1.5rem, 2.6vw, 2.1rem);
    font-weight: 700;
  }

  .arch-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .project-summary {
    margin: 0;
    max-width: 78ch;
    color: var(--ink-secondary);
    font-size: 0.98rem;
    line-height: 1.6;
  }

  .hero-links {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    padding-top: 6px;
    font-family: var(--font-mono);
    font-size: 0.82rem;
  }

  .hero-links a {
    text-decoration: none;
  }

  .hero-links a:hover {
    text-decoration: underline;
  }

  .progress-banner,
  .failure-banner {
    padding: 14px 16px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.84rem;
  }

  .progress-banner {
    color: var(--status-warning);
  }

  .failure-banner {
    color: var(--status-danger);
  }

  .progress-banner p,
  .failure-banner p {
    margin: 6px 0 0;
    color: var(--ink-secondary);
  }

  .progress-banner .poll-warning {
    color: var(--status-danger);
  }

  .detail-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 320px;
    gap: 24px;
    align-items: start;
  }

  .main-col {
    display: flex;
    flex-direction: column;
    gap: 20px;
    min-width: 0;
  }

  .project-prose {
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 22px 24px;
    max-width: none;
  }

  .summary-card,
  .rail-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 16px;
  }

  .side-rail {
    display: flex;
    flex-direction: column;
    gap: 14px;
    position: sticky;
    top: calc(var(--header-height) + 16px);
  }

  .rail-title {
    margin: 0 0 10px;
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--ink-primary);
  }

  .kv-list {
    margin: 0;
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 12px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .kv-list dt {
    color: var(--ink-muted);
  }

  .kv-list dd {
    margin: 0;
    color: var(--ink-primary);
    overflow-wrap: anywhere;
  }

  .chip-stack {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .dim-chip {
    padding: 2px 8px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.72rem;
  }

  .dim-chip.tech {
    color: var(--accent-primary);
  }

  .dim-chip.method {
    color: var(--accent-parchment);
  }

  .dim-chip.feat {
    color: var(--accent-gold);
  }

  .ref-list {
    margin: 0;
    padding-left: 16px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .ref-list a {
    overflow-wrap: anywhere;
    text-decoration: none;
  }

  .ref-list a:hover {
    text-decoration: underline;
  }

  .toc-list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .toc-list li.toc-depth-3 {
    padding-left: 12px;
  }

  .toc-list a {
    color: var(--ink-secondary);
    text-decoration: none;
  }

  .toc-list a:hover {
    color: var(--accent-bright);
    text-decoration: underline;
  }

  .runs-section h2 {
    margin: 0 0 8px;
    font-size: 1rem;
  }

  .status-box {
    padding: 16px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.84rem;
    color: var(--ink-secondary);
  }

  .status-box.warning {
    color: var(--status-warning);
  }

  .status-box.error {
    color: var(--status-danger);
  }

  @media (max-width: 1024px) {
    .detail-grid {
      grid-template-columns: 1fr;
    }

    .side-rail {
      position: static;
    }
  }
</style>
