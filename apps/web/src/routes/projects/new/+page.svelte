<script lang="ts">
  import { goto } from '$app/navigation';
  import { submitProject } from '#lib/api/client.ts';
  import AsyncMascotArt from '#lib/components/AsyncMascotArt.svelte';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';
  import { FORGE_LABELS, parseClientRepoUrl } from '#lib/projects/url.ts';

  const EXAMPLE_URLS: readonly { readonly label: string; readonly url: string }[] = [
    {
      label: 'GitHub',
      url: 'https://github.com/antstanley/inky-lambda',
    },
    {
      label: 'GitLab',
      url: 'https://gitlab.com/org/inkling-runtime',
    },
    {
      label: 'Bitbucket',
      url: 'https://bitbucket.org/team/inkling-kernels',
    },
    {
      label: 'Tangled',
      url: 'https://tangled.org/@handle/inkling-metal',
    },
  ];

  let repoUrl = $state('');
  let submitting = $state(false);
  let submitError = $state<string | null>(null);
  let duplicateSlug = $state<string | null>(null);

  let validation = $derived(parseClientRepoUrl(repoUrl));
  let hasInput = $derived(repoUrl.trim().length > 0);

  async function handleSubmit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    submitError = null;
    duplicateSlug = null;

    if (!validation.ok) {
      submitError = validation.reason;
      return;
    }

    submitting = true;
    const res = await submitProject(validation.preview.canonicalUrl);
    submitting = false;

    if (res.ok) {
      void goto(`/projects/${encodeURIComponent(res.value.project.slug)}`);
      return;
    }

    if (res.error.code === 'conflict') {
      const existing = res.error.details?.['slug'];
      if (typeof existing === 'string' && existing.length > 0) {
        duplicateSlug = existing;
      }
    }
    submitError = res.error.message;
  }
</script>

<OpenGraphHead preset="projects-new" />

<div class="submit-wrap">
  <nav class="breadcrumb" aria-label="Breadcrumb">
    <a href="/projects">← Back to projects</a>
  </nav>

  <section class="submit-card" aria-labelledby="add-project-heading">
    <div class="submit-header">
      <div class="submit-copy">
        <p class="eyebrow" aria-hidden="true">├─ SUBMIT REPOSITORY</p>
        <h1 id="add-project-heading" class="page-title">Add an Inkling 2 Mini Project</h1>
        <p class="lead">
          Submit a public <strong>GitHub</strong>, <strong>GitLab</strong>,
          <strong>Bitbucket</strong>, or <strong>Tangled</strong> repository URL. Our two-stage
          pipeline verifies reachability and hygiene first, then runs <code>nanus</code> in an
          isolated Lambda microVM to publish an OKF v0.2 project page into the corpus.
        </p>

        <div class="forge-pills" aria-label="Supported Git forges">
          <span class="forge-pill">github.com</span>
          <span class="forge-pill">gitlab.com</span>
          <span class="forge-pill">bitbucket.org</span>
          <span class="forge-pill">tangled.org / tangled.sh</span>
        </div>
      </div>

      <div class="submit-art">
        <AsyncMascotArt mascotId="rio" variant="compact" caption="RIO · ASSESSMENT PIPELINE" />
      </div>
    </div>

    <form class="submit-form" onsubmit={handleSubmit}>
      <label class="field-label" for="repo-url-input">Repository HTTPS URL</label>
      <input
        id="repo-url-input"
        type="url"
        bind:value={repoUrl}
        placeholder="https://github.com/owner/repo"
        autocomplete="off"
        spellcheck="false"
        required
      />

      {#if hasInput}
        {#if validation.ok}
          <div class="preview-box valid" role="status" aria-live="polite">
            <span class="preview-glyph" aria-hidden="true">✓</span>
            <div class="preview-meta">
              <strong>{FORGE_LABELS[validation.preview.forge]}</strong>
              <span>{validation.preview.ownerPath}/{validation.preview.repoName}</span>
              <code>slug: {validation.preview.slugPreview}</code>
            </div>
          </div>
        {:else}
          <div class="preview-box invalid" role="status" aria-live="polite">
            <span class="preview-glyph" aria-hidden="true">▲</span>
            <span>{validation.reason}</span>
          </div>
        {/if}
      {/if}

      {#if submitError !== null}
        <div class="alert-box" role="alert">
          <p>{submitError}</p>
          {#if duplicateSlug !== null}
            <a href="/projects/{encodeURIComponent(duplicateSlug)}">
              Open existing project page ({duplicateSlug}) →
            </a>
          {/if}
        </div>
      {/if}

      <div class="form-actions">
        <button type="submit" class="submit-btn" disabled={submitting || !validation.ok}>
          {submitting ? 'Submitting…' : 'Submit & queue assessment'}
        </button>
        <a class="cancel-link" href="/projects">Cancel</a>
      </div>
    </form>

    <div class="pipeline-notes">
      <h2>How automated assessment works</h2>
      <ol>
        <li>
          <strong>Stage 1 — URL verification &amp; hygiene (no LLM):</strong> Probes Git Smart HTTP
          reachability, validates public access, deduplicates in-flight jobs, and extracts the
          remote <code>HEAD</code> commit SHA.
        </li>
        <li>
          <strong>Stage 2 — Isolated microVM + <code>nanus</code>:</strong> Shallow-clones the
          verified commit into an ephemeral arm64 AWS Lambda container, analyzes architectures and
          techniques against the curated Inkling taxonomy, links corpus research notes, and writes
          <code>notes/projects/&lt;slug&gt;.md</code> to S3.
        </li>
        <li>
          <strong>Daily refresh:</strong> A scheduled daily watcher checks for upstream commits and
          re-assesses only when <code>HEAD</code> changes.
        </li>
      </ol>
    </div>

    <div class="examples-bar">
      <span class="examples-label">Format examples:</span>
      {#each EXAMPLE_URLS as ex (ex.label)}
        <button
          type="button"
          class="example-btn"
          onclick={() => {
            repoUrl = ex.url;
            submitError = null;
            duplicateSlug = null;
          }}
        >
          {ex.label}
        </button>
      {/each}
    </div>
  </section>
</div>

<style>
  .submit-wrap {
    max-width: 720px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .breadcrumb {
    font-family: var(--font-mono);
    font-size: 0.82rem;
  }

  .breadcrumb a {
    text-decoration: none;
  }

  .breadcrumb a:hover {
    text-decoration: underline;
  }

  .submit-card {
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 24px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .submit-header {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 16px 20px;
    align-items: center;
  }

  .submit-copy {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .submit-art {
    justify-self: end;
  }

  @media (max-width: 760px) {
    .submit-header {
      grid-template-columns: 1fr;
    }

    .submit-art {
      justify-self: center;
    }
  }

  .eyebrow {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    letter-spacing: 0.1em;
    color: var(--accent-primary);
  }

  .page-title {
    margin: 0;
    font-size: clamp(1.35rem, 2.3vw, 1.85rem);
    font-weight: 700;
  }

  .lead {
    margin: 0;
    color: var(--ink-secondary);
    font-size: 0.95rem;
    line-height: 1.6;
  }

  .forge-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .forge-pill {
    padding: 3px 9px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.74rem;
    color: var(--accent-parchment);
  }

  .submit-form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field-label {
    font-family: var(--font-mono);
    font-size: 0.82rem;
    color: var(--ink-primary);
  }

  .submit-form input {
    width: 100%;
    min-height: 44px;
    padding: 8px 12px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
  }

  .preview-box {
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

  .preview-box.valid {
    color: var(--status-verified);
  }

  .preview-box.invalid {
    color: var(--status-warning);
  }

  .preview-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 12px;
    color: var(--ink-primary);
  }

  .preview-meta code {
    color: var(--ink-muted);
  }

  .alert-box {
    padding: 12px 14px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.82rem;
    color: var(--status-danger);
  }

  .alert-box p {
    margin: 0 0 6px;
  }

  .form-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
    margin-top: 4px;
  }

  .submit-btn {
    min-height: 42px;
    padding: 8px 16px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    font-weight: 600;
    cursor: pointer;
  }

  .submit-btn:hover:not(:disabled) {
    background-color: var(--surface-hover);
    color: var(--accent-bright);
  }

  .submit-btn:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  .cancel-link {
    font-family: var(--font-mono);
    font-size: 0.82rem;
    color: var(--ink-secondary);
    text-decoration: none;
  }

  .cancel-link:hover {
    text-decoration: underline;
  }

  .pipeline-notes {
    padding-top: 16px;
    color: var(--ink-secondary);
    font-size: 0.88rem;
  }

  .pipeline-notes h2 {
    margin: 0 0 8px;
    font-size: 0.92rem;
  }

  .pipeline-notes ol {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .examples-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding-top: 10px;
    font-family: var(--font-mono);
    font-size: 0.76rem;
  }

  .examples-label {
    color: var(--ink-muted);
  }

  .example-btn {
    min-height: 30px;
    padding: 2px 9px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-size: 0.74rem;
    color: var(--ink-secondary);
    cursor: pointer;
  }

  .example-btn:hover {
    background-color: var(--surface-hover);
    color: var(--ink-primary);
  }
</style>
