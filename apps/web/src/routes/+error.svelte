<script lang="ts">
  import { page } from '$app/state';
  import OpenGraphHead from '#lib/components/OpenGraphHead.svelte';

  let status = $derived(page.status);
  let message = $derived(page.error?.message ?? 'The requested resource could not be found.');
</script>

<OpenGraphHead
  preset="home"
  title={`${status} — inkytinky`}
  description={message}
/>

<svelte:head>
  <meta name="robots" content="noindex" />
</svelte:head>

<section class="error-card" role="alert">
  <p class="eyebrow" aria-hidden="true">├─ HTTP {status}</p>
  <h1>
    {#if status === 404}
      Page not found
    {:else if status === 400}
      Invalid request
    {:else}
      Unable to render page
    {/if}
  </h1>
  <p class="message">{message}</p>
  <div class="actions">
    <a class="action-btn" href="/">Home</a>
    <a class="action-btn" href="/projects">Projects directory</a>
    <a class="action-btn" href="/search">Search corpus</a>
  </div>
</section>

<style>
  .error-card {
    max-width: 64ch;
    margin: 32px auto;
    padding: 24px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .eyebrow {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    letter-spacing: 0.1em;
    color: var(--status-danger);
  }

  h1 {
    margin: 0;
    font-size: clamp(1.35rem, 2.3vw, 1.85rem);
  }

  .message {
    margin: 0;
    color: var(--ink-secondary);
    font-family: var(--font-mono);
    font-size: 0.85rem;
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 8px;
  }

  .action-btn {
    display: inline-flex;
    align-items: center;
    min-height: 38px;
    padding: 6px 14px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    font-family: var(--font-mono);
    font-size: 0.8125rem;
    color: var(--ink-primary);
    text-decoration: none;
  }

  .action-btn:hover {
    background-color: var(--surface-hover);
    color: var(--accent-bright);
  }
</style>
