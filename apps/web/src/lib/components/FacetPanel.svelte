<script lang="ts">
  import { tick } from 'svelte';
  import { COLLECTION_SHORTCUTS } from '#lib/search/helpers.ts';

  export interface SearchFilterState {
    readonly pathGlob: string;
    readonly conceptType: string;
    readonly trustTier: string;
    readonly lifecycleStatus: string;
    readonly tag: string;
    readonly granularity: 'concept' | 'section';
    readonly ranking: 'auto' | 'fusion' | 'metadata' | 'body';
  }

  interface Props {
    filters: SearchFilterState;
    collapsed?: boolean;
    onUpdate: (patch: Partial<SearchFilterState>) => void;
    onReset: () => void;
  }

  let { filters, collapsed = false, onUpdate, onReset }: Props = $props();

  let drawerOpen = $state(false);
  let triggerBtn: HTMLButtonElement | undefined = $state();
  let drawerEl: HTMLDivElement | undefined = $state();

  const TRUST_OPTIONS = [
    { value: '', label: 'Any trust tier' },
    { value: 'human_reviewed', label: 'human_reviewed' },
    { value: 'machine_confirmed', label: 'machine_confirmed' },
    { value: 'unverified', label: 'unverified' },
  ] as const;

  const CONCEPT_TYPES = [
    '',
    'document',
    'Research Paper',
    'paper',
    'article',
    'repository',
    'web',
  ] as const;

  let activeCount = $derived(
    [
      filters.pathGlob,
      filters.conceptType,
      filters.trustTier,
      filters.lifecycleStatus,
      filters.tag,
    ].filter((val) => val.length > 0).length,
  );

  async function openDrawer(): Promise<void> {
    drawerOpen = true;
    await tick();
    const firstFocusable = drawerEl?.querySelector<HTMLElement>(
      'button, input, select, [tabindex]:not([tabindex="-1"])',
    );
    firstFocusable?.focus();
  }

  function closeDrawer(): void {
    drawerOpen = false;
    triggerBtn?.focus();
  }

  function handleDrawerKeydown(event: KeyboardEvent): void {
    if (!drawerOpen || drawerEl === undefined) {
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      closeDrawer();
      return;
    }
    if (event.key !== 'Tab') {
      return;
    }
    const focusables = drawerEl.querySelectorAll<HTMLElement>(
      'button:not([disabled]), input:not([disabled]), select:not([disabled]), a[href]',
    );
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (first === undefined || last === undefined) {
      return;
    }
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  }
</script>

{#snippet controls(prefix: string)}
  <div class="facet-group">
    <h2 class="facet-heading">Granularity</h2>
    <div class="segmented" role="group" aria-label="Result granularity">
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filters.granularity === 'concept'}
        onclick={() => onUpdate({ granularity: 'concept' })}
      >
        Concept
      </button>
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filters.granularity === 'section'}
        onclick={() => onUpdate({ granularity: 'section' })}
      >
        Section
      </button>
    </div>
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-ranking">Ranking mode</label>
    <select
      id="{prefix}-ranking"
      value={filters.ranking}
      onchange={(e) => {
        const val = e.currentTarget.value;
        if (val === 'auto' || val === 'fusion' || val === 'metadata' || val === 'body') {
          onUpdate({ ranking: val });
        }
      }}
    >
      <option value="auto">auto (recommended)</option>
      <option value="fusion">fusion (metadata + body)</option>
      <option value="metadata">metadata only (Stage 1)</option>
      <option value="body">body regions (Stage 2)</option>
    </select>
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-collection">Collection prefix</label>
    <select
      id="{prefix}-collection"
      value={filters.pathGlob}
      onchange={(e) => onUpdate({ pathGlob: e.currentTarget.value })}
    >
      <option value="">All indexed collections</option>
      {#each COLLECTION_SHORTCUTS as col (col.id)}
        <option value={col.pathGlob}>{col.label} ({col.pathGlob})</option>
      {/each}
    </select>
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-type">Concept type</label>
    <select
      id="{prefix}-type"
      value={filters.conceptType}
      onchange={(e) => onUpdate({ conceptType: e.currentTarget.value })}
    >
      {#each CONCEPT_TYPES as ct (ct)}
        <option value={ct}>{ct.length === 0 ? 'Any type' : ct}</option>
      {/each}
    </select>
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-trust">Trust tier</label>
    <select
      id="{prefix}-trust"
      value={filters.trustTier}
      onchange={(e) => onUpdate({ trustTier: e.currentTarget.value })}
    >
      {#each TRUST_OPTIONS as opt (opt.value)}
        <option value={opt.value}>{opt.label}</option>
      {/each}
    </select>
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-tag">Tag filter</label>
    <input
      id="{prefix}-tag"
      type="text"
      value={filters.tag}
      placeholder="e.g. academic, quantization"
      oninput={(e) => onUpdate({ tag: e.currentTarget.value.trim() })}
    />
  </div>

  <div class="facet-group">
    <label class="facet-label" for="{prefix}-lifecycle">Lifecycle status</label>
    <input
      id="{prefix}-lifecycle"
      type="text"
      value={filters.lifecycleStatus}
      placeholder="e.g. active, draft"
      oninput={(e) => onUpdate({ lifecycleStatus: e.currentTarget.value.trim() })}
    />
  </div>

  <button type="button" class="reset-btn" onclick={onReset}>
    Reset filters{#if activeCount > 0} ({activeCount}){/if}
  </button>
{/snippet}

<div class="mobile-trigger-bar">
  <button
    bind:this={triggerBtn}
    type="button"
    class="drawer-trigger"
    aria-expanded={drawerOpen}
    aria-controls="mobile-facet-drawer"
    onclick={openDrawer}
  >
    Filters{#if activeCount > 0} ({activeCount}){/if}
  </button>
</div>

<aside
  id="desktop-facet-rail"
  class="desktop-rail"
  class:is-collapsed={collapsed}
  aria-label="Search filters"
  aria-hidden={collapsed}
  inert={collapsed}
>
  <div class="rail-inner">
    {@render controls('rail')}
  </div>
</aside>

{#if drawerOpen}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="drawer-backdrop"
    role="presentation"
    onclick={(e) => {
      if (e.target === e.currentTarget) {
        closeDrawer();
      }
    }}
  >
    <div
      bind:this={drawerEl}
      id="mobile-facet-drawer"
      class="drawer-panel"
      role="dialog"
      aria-modal="true"
      aria-label="Search filters"
      tabindex="-1"
      onkeydown={handleDrawerKeydown}
    >
      <div class="drawer-header">
        <span class="drawer-title">Filters</span>
        <button type="button" class="close-btn" onclick={closeDrawer}>Close (Esc)</button>
      </div>
      {@render controls('drawer')}
    </div>
  </div>
{/if}

<style>
  .desktop-rail {
    overflow: hidden;
    min-width: 0;
    align-self: start;
  }

  .rail-inner {
    width: 280px;
    padding-right: 20px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    opacity: 1;
    transform: translateX(0);
    transition:
      opacity 200ms ease-out,
      transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .desktop-rail.is-collapsed .rail-inner {
    opacity: 0;
    transform: translateX(-16px);
    pointer-events: none;
  }

  @media (max-width: 1199px) {
    .rail-inner {
      width: 260px;
    }
  }

  .mobile-trigger-bar {
    display: none;
  }

  .drawer-trigger,
  .close-btn,
  .reset-btn,
  .seg-btn {
    min-height: 40px;
    padding: 6px 12px;
    background-color: var(--surface-banner);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    cursor: pointer;
  }

  .drawer-trigger:hover,
  .close-btn:hover,
  .reset-btn:hover,
  .seg-btn:hover {
    background-color: var(--surface-hover);
  }

  .facet-group {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .facet-heading,
  .facet-label {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 0.72rem;
    font-weight: 500;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ink-muted);
  }

  select,
  input[type='text'] {
    width: 100%;
    min-height: 40px;
    padding: 6px 10px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
  }

  .segmented {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }

  .seg-btn[aria-pressed='true'] {
    background-color: var(--surface-elevated);
    border-color: var(--accent-primary);
    color: var(--accent-bright);
  }

  .drawer-backdrop {
    position: fixed;
    inset: 0;
    z-index: 200;
    background-color: var(--surface-backdrop);
    display: flex;
    justify-content: flex-end;
  }

  .drawer-panel {
    width: min(320px, 92vw);
    height: 100%;
    overflow-y: auto;
    background-color: var(--surface-panel);
    border-left: 1px solid var(--border-strong);
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .drawer-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-bottom: 6px;
  }

  .drawer-title {
    font-family: var(--font-mono);
    font-weight: 600;
    color: var(--ink-primary);
  }

  @media (max-width: 767px) {
    .desktop-rail {
      display: none;
    }

    .mobile-trigger-bar {
      display: flex;
      justify-content: flex-start;
    }
  }
</style>
