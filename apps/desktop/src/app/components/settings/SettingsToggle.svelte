<script lang="ts">
  // On/off control for a Settings row. It stays a native checkbox — same
  // role, same label association, same Space / label-click behaviour — and
  // only its look changes to a switch. Painted with `appearance: none`
  // because WKWebView desaturates native controls whenever the window goes
  // inactive.
  type Props = {
    id?: string | undefined;
    checked: boolean;
    disabled?: boolean;
    labelledby?: string | undefined;
    describedby?: string | undefined;
    testId?: string | undefined;
    onchange?: ((checked: boolean) => void) | undefined;
  };

  let {
    id,
    checked = $bindable(),
    disabled = false,
    labelledby,
    describedby,
    testId,
    onchange,
  }: Props = $props();
</script>

<input
  {id}
  class="settings-toggle"
  type="checkbox"
  bind:checked
  disabled={disabled || undefined}
  aria-labelledby={labelledby}
  aria-describedby={describedby}
  data-testid={testId}
  onchange={(event) => onchange?.((event.currentTarget as HTMLInputElement).checked)}
/>

<style>
  .settings-toggle {
    appearance: none;
    -webkit-appearance: none;
    position: relative;
    flex: none;
    width: 2.1rem;
    height: 1.25rem;
    margin: 0;
    border: none;
    border-radius: 999px;
    background: var(--settings-switch-off);
    box-shadow: inset 0 0 0 1px var(--settings-switch-border);
    cursor: pointer;
    transition: background-color 0.15s ease;
  }
  .settings-toggle::after {
    content: '';
    position: absolute;
    top: 0.125rem;
    left: 0.125rem;
    width: 1rem;
    height: 1rem;
    border-radius: 50%;
    background: var(--settings-switch-knob);
    box-shadow:
      0 0 0 0.5px rgba(0, 0, 0, 0.25),
      0 1px 2px rgba(0, 0, 0, 0.3);
    transition: transform 0.15s ease;
  }
  .settings-toggle:checked {
    background: var(--accent);
    box-shadow: none;
  }
  .settings-toggle:checked::after {
    transform: translateX(0.85rem);
  }
  .settings-toggle:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .settings-toggle:disabled {
    cursor: not-allowed;
    opacity: 0.45;
  }
  @media (prefers-reduced-motion: reduce) {
    .settings-toggle,
    .settings-toggle::after {
      transition: none;
    }
  }
</style>
