<script lang="ts">
  import Icon, { type IconName } from './Icon.svelte';

  // One column of actions — deterministic and AI alike — each a full-width row
  // with its own glyph. AI entries carry a small badge rather than a separate
  // section, so the user scans by intent ("what do I want done?") instead of
  // by implementation. An action that cannot run says why on its own row, not
  // only in a tooltip. The parent owns all state, ordering, filtering and the
  // keyboard; this component only paints the rows and forwards clicks.
  type PickerItem = {
    // Stable key, also used as the button's `data-testid`.
    key: string;
    label: string;
    icon: IconName;
    isAi: boolean;
    disabled: boolean;
    // Why the entry is disabled (e.g. AI unavailable): its tooltip, and shown
    // under its label unless `noteReason` is false (the parent says it once
    // for the whole list instead).
    reason?: string | undefined;
    noteReason?: boolean;
    // True while this action is the one in flight, for the inline spinner.
    pending: boolean;
    run: () => void;
  };

  type Props = {
    items: PickerItem[];
    aiBadge: string;
  };

  const { items, aiBadge }: Props = $props();
</script>

<ul class="picker" data-testid="action-picker">
  {#each items as item (item.key)}
    <li>
      <button
        type="button"
        class="action"
        class:ai={item.isAi}
        data-testid={item.key}
        data-action
        disabled={item.disabled}
        title={item.reason}
        aria-label={item.isAi ? `${item.label}, ${aiBadge}` : item.label}
        onclick={item.run}
      >
        <span class="glyph"><Icon name={item.icon} size={16} /></span>
        <span class="text">
          <span class="label">{item.label}</span>
          {#if item.disabled && item.reason && item.noteReason !== false}
            <span class="reason" aria-hidden="true">{item.reason}</span>
          {/if}
        </span>
        {#if item.isAi}<span class="badge" aria-hidden="true">{aiBadge}</span>{/if}
        {#if item.pending}<span class="spinner" aria-hidden="true"></span>{/if}
      </button>
    </li>
  {/each}
</ul>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .action {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    width: 100%;
    min-height: 34px;
    padding: 0.25rem 0.625rem;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 14px;
    text-align: left;
    cursor: pointer;
  }
  .action:hover:not(:disabled),
  .action:focus-visible {
    background: var(--palette-hover, rgba(255, 255, 255, 0.06));
    outline: none;
  }
  .action:focus {
    outline: none;
    background: var(--palette-selected, #303d50);
  }
  .action:disabled {
    cursor: default;
  }
  .action:disabled .label,
  .action:disabled .glyph {
    opacity: 0.45;
  }
  .glyph {
    display: inline-flex;
    flex: none;
    color: var(--muted, rgba(255, 255, 255, 0.6));
  }
  .action:focus .glyph {
    color: var(--fg, #f5f5f5);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .label,
  .reason {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .reason {
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 12px;
  }
  .badge {
    flex: none;
    padding: 0.05rem 0.45rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 22%, transparent);
    color: var(--accent, #6c8dff);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }
  .action:disabled .badge {
    opacity: 0.5;
  }
  .spinner {
    flex: none;
    width: 0.75rem;
    height: 0.75rem;
    border: 2px solid color-mix(in srgb, var(--fg, #f5f5f5) 25%, transparent);
    border-top-color: var(--accent, #6c8dff);
    border-radius: 50%;
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
    }
  }
</style>
