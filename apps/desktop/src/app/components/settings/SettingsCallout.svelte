<script lang="ts">
  import type { Snippet } from 'svelte';

  // A note that changes how a page should be read: a risk the user has
  // chosen (plaintext secrets), a condition on this machine (a synced data
  // folder), or why a section cannot work here. Shown only while it applies.
  type Props = {
    tone?: 'warning' | 'danger' | 'info';
    title?: string | undefined;
    role?: 'status' | 'alert' | undefined;
    id?: string | undefined;
    testId?: string | undefined;
    children: Snippet;
  };

  const { tone = 'warning', title, role, id, testId, children }: Props = $props();
</script>

<div class="settings-callout" data-tone={tone} {role} {id} data-testid={testId}>
  {#if title}
    <strong class="title">{title}</strong>
  {/if}
  {@render children()}
</div>

<style>
  .settings-callout {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    padding: 0.55rem 0.75rem;
    border: 1px solid var(--warning-border);
    border-radius: 10px;
    background: var(--warning-bg, rgba(245, 158, 11, 0.08));
    color: var(--fg);
    font-size: 0.8571rem;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .settings-callout[data-tone='danger'] {
    border-color: color-mix(in srgb, var(--danger) 45%, transparent);
    background: color-mix(in srgb, var(--danger) 9%, transparent);
  }
  .settings-callout[data-tone='info'] {
    border-color: var(--settings-group-border);
    background: var(--settings-control-bg);
  }
  .title {
    font-weight: 600;
  }
  .settings-callout :global(p) {
    margin: 0;
  }
  .settings-callout :global(code) {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.8125rem;
    user-select: all;
  }
</style>
