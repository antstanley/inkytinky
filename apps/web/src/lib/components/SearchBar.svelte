<script lang="ts">
  interface Props {
    value: string;
    placeholder?: string;
    label?: string;
    submitLabel?: string;
    inputId?: string;
    compact?: boolean;
    onValueChange?: (next: string) => void;
    onSubmit?: (query: string) => void;
  }

  let {
    value,
    placeholder = 'Search OKF concepts, KV-cache cartridges, quantization, arXiv IDs…',
    label = 'Search inkytinky research corpus',
    submitLabel = 'Search',
    inputId = 'portal-search-input',
    compact = false,
    onValueChange,
    onSubmit,
  }: Props = $props();

  function handleInput(event: Event): void {
    const target = event.currentTarget;
    if (target instanceof HTMLInputElement) {
      onValueChange?.(target.value);
    }
  }

  function handleSubmit(event: SubmitEvent): void {
    event.preventDefault();
    onSubmit?.(value);
  }
</script>

<form class="search-form" class:compact role="search" onsubmit={handleSubmit}>
  <label class="sr-only" for={inputId}>{label}</label>
  <div class="input-wrap">
    <input
      id={inputId}
      type="search"
      {value}
      {placeholder}
      autocomplete="off"
      spellcheck="false"
      oninput={handleInput}
    />
    <kbd class="shortcut-hint" aria-hidden="true">/</kbd>
  </div>
  <button class="submit-btn" type="submit">{submitLabel}</button>
</form>

<style>
  .search-form {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    width: 100%;
  }

  .input-wrap {
    position: relative;
    flex: 1 1 240px;
    min-width: 0;
  }

  input[type='search'] {
    width: 100%;
    min-height: 44px;
    padding: 8px 38px 8px 14px;
    background-color: var(--surface-canvas);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    font-size: 0.9375rem;
  }

  input[type='search']::placeholder {
    color: var(--ink-muted);
  }

  .shortcut-hint {
    position: absolute;
    right: 10px;
    top: 50%;
    transform: translateY(-50%);
    padding: 1px 6px;
    background-color: var(--surface-panel);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    color: var(--ink-muted);
    font-size: 0.75rem;
    pointer-events: none;
  }

  .submit-btn {
    min-height: 44px;
    padding: 0 20px;
    background-color: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--ink-primary);
    font-weight: 500;
    cursor: pointer;
    transition: background-color 120ms ease-out;
  }

  .submit-btn:hover {
    background-color: var(--surface-hover);
  }

  .search-form.compact {
    flex-wrap: nowrap;
    gap: 6px;
  }

  .search-form.compact .input-wrap {
    flex: 1 1 auto;
  }

  .search-form.compact input[type='search'] {
    min-height: 34px;
    padding: 4px 30px 4px 10px;
    font-size: 0.8125rem;
  }

  .search-form.compact .shortcut-hint {
    right: 8px;
    padding: 0 5px;
    font-size: 0.7rem;
  }

  .search-form.compact .submit-btn {
    min-height: 34px;
    padding: 0 12px;
    font-size: 0.78rem;
  }
</style>
