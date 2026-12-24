<script lang="ts">
  import { onDestroy, onMount } from 'svelte';

  import appIcon from '../../../src-tauri/icons/128x128@2x.png';
  import Icon from '../components/Icon.svelte';
  import {
    beginPermissionAssist,
    closePermissionsWindow,
    fitPermissionsWindow,
    openShortcutSettings,
    recheckPermission,
    setDragSourceRect,
    watchPermissionAssist,
  } from '../lib/commands';
  import { messages, setLocale } from '../lib/i18n/index.svelte';
  import { formatAccelerator } from '../lib/keybindings';
  import { applyAppearance } from '../lib/theme';
  import type {
    Appearance,
    LocaleSetting,
    PermissionAssistSnapshot,
    PermissionsCloseReason,
  } from '../lib/types';

  // Renders the snapshots the backend sends and forwards the user's actions;
  // the assisted grant itself (pane, docking, watching, the drag source over
  // the icon) runs in Rust.

  const t = $derived(messages().permissionsWindow);

  let snapshot = $state<PermissionAssistSnapshot | null>(null);
  let busy = $state(false);

  // Snapshots arrive on a channel and as the reply to `watch`; keep the
  // newest by (generation, revision).
  const adopt = (next: PermissionAssistSnapshot): void => {
    const current = snapshot;
    if (
      current === null ||
      next.generation > current.generation ||
      (next.generation === current.generation && next.revision > current.revision)
    ) {
      snapshot = next;
    }
  };

  // Theme and language come with the snapshot: this window is not granted
  // the settings command.
  let appliedLocale: LocaleSetting | null = null;
  let appliedAppearance: Appearance | null = null;
  $effect(() => {
    const s = snapshot;
    if (!s) return;
    if (s.locale !== appliedLocale) {
      appliedLocale = s.locale;
      setLocale(s.locale);
    }
    if (s.appearance !== appliedAppearance) {
      appliedAppearance = s.appearance;
      applyAppearance(s.appearance);
    }
  });

  const generation = $derived(snapshot?.generation ?? 0);
  const welcome = $derived(snapshot?.mode === 'welcome');
  const granted = $derived(snapshot?.permission === 'granted');
  // Allowed into the apps the user chose only: auto-paste works there, so the
  // setup is done, but the user may still widen it.
  const limited = $derived(snapshot?.permission === 'limited');
  const usable = $derived(granted || limited);
  const flow = $derived(snapshot?.grantFlow ?? 'none');
  // The icon drags while assisting, and still after the watch timed out;
  // once System Settings is closed there is nothing to drop onto. Only the
  // list before macOS 27.3 takes a drag (the backend offers none otherwise).
  const dragPhase = $derived(
    !usable &&
      flow === 'accessibilityList' &&
      (snapshot?.assist === 'assisting' || snapshot?.assist === 'timedOut'),
  );
  const showBanner = $derived(dragPhase);

  // The setup as a checklist. A step is ticked only from what the app can
  // see without asking for more: System Settings opened (the assist opened it
  // and watches its window), and the grant read back. Adding the app ticks
  // once any grant reads back; choosing where it may paste only once the
  // whole Mac is allowed, since a grant per app cannot tell "Always" apart
  // from "Ask First". With a grant per app that step is neither done nor
  // still to do (`perApp`): it asks the user to check the apps they paste
  // into, without pressing them to allow the whole Mac.
  type Step = {
    key: string;
    title: string;
    detail?: string | undefined;
    done: boolean;
    perApp?: boolean;
  };
  const paneName = $derived(
    flow === 'protectionOverride' ? t.panes.protectionOverride : t.panes.accessibilityList,
  );
  const steps = $derived.by((): Step[] => {
    const s = snapshot;
    if (!s || flow === 'none') return [];
    const opened = usable || s.docked || s.assist === 'assisting' || s.assist === 'timedOut';
    const open: Step = { key: 'open', title: t.steps.open(paneName), done: opened };
    if (flow === 'protectionOverride') {
      return [
        open,
        { key: 'add', title: t.steps.addApp, detail: t.steps.addAppDetail, done: usable },
        // A grant per app may still have no app set to "Always" (a newly
        // added app starts at "Ask First"), and the OS does not say which:
        // only the whole Mac completes this step. Short of that it is left to
        // the user to check per app rather than shown as unfinished.
        limited
          ? {
              key: 'targets',
              title: t.steps.checkPerApp,
              detail: t.steps.checkPerAppDetail,
              done: false,
              perApp: true,
            }
          : {
              key: 'targets',
              title: t.steps.chooseApps,
              detail: t.steps.chooseAppsDetail,
              done: granted,
            },
      ];
    }
    return [
      open,
      {
        key: 'add',
        title: t.steps.dragIntoList,
        detail: t.steps.dragIntoListDetail,
        done: usable,
      },
      { key: 'switch', title: t.steps.switchOn, done: usable },
    ];
  });
  const currentStep = $derived(steps.findIndex((step) => !step.done && !step.perApp));
  // The current step spells out how; once System Settings is open, every step
  // left does too, since the ones after it tick together with it (adding the
  // app and choosing where it pastes cannot be seen apart). A step to check
  // per app always says what to check.
  const showsDetail = (index: number): boolean =>
    index === currentStep ||
    (currentStep > 0 && index > currentStep) ||
    steps[index]?.perApp === true;
  const showChecklist = $derived(steps.length > 0 && snapshot?.permission !== 'unavailable');

  // "Set it up without dragging": open from the start when no drag is on
  // offer, open once on its own after repeated rejected drops, and never
  // reopened once the user closed it.
  let manualOpen = $state(false);
  let manualAutoOpened = false;
  let manualClosedByUser = false;
  let manualGeneration = 0;
  $effect(() => {
    const s = snapshot;
    if (!s) return;
    // A new session starts with a fresh disclosure.
    if (s.generation !== manualGeneration) {
      manualGeneration = s.generation;
      manualOpen = false;
      manualAutoOpened = false;
      manualClosedByUser = false;
    }
    if (!showBanner || manualClosedByUser || manualAutoOpened) return;
    if (s.expandManual || !s.dragAvailable) {
      manualAutoOpened = true;
      manualOpen = true;
    }
  });
  const onManualToggle = (event: Event): void => {
    const open = (event.currentTarget as HTMLDetailsElement).open;
    manualOpen = open;
    if (!open) manualClosedByUser = true;
  };

  const run = async (action: () => Promise<void>): Promise<void> => {
    if (busy) return;
    busy = true;
    try {
      await action();
    } catch {
      // The backend reports through the next snapshot.
    } finally {
      busy = false;
    }
  };
  const allow = (): Promise<void> => run(() => beginPermissionAssist(generation));
  // "Check again" after the watch timed out also resumes it.
  const recheck = (): Promise<void> => run(() => recheckPermission(generation, true));
  // Closing never waits for another request: an "Allow…" or "Change apps…"
  // still launching System Settings must not keep Done or Escape from
  // closing, and the backend drops that launch once the session ends.
  const close = (reason: PermissionsCloseReason): Promise<void> =>
    closePermissionsWindow(generation, reason).catch(() => {});

  const shortcutLabel = $derived(
    snapshot?.paletteShortcut
      ? formatAccelerator(snapshot.paletteShortcut, snapshot.platform)
      : null,
  );

  // ---- the icon's rectangle and the window height ---------------------------

  let iconEl: HTMLImageElement | undefined = $state();
  let contentEl: HTMLDivElement | undefined = $state();

  const sendIconRect = (): void => {
    if (!snapshot || !iconEl) return;
    const r = iconEl.getBoundingClientRect();
    void setDragSourceRect(generation, {
      x: r.left,
      y: r.top,
      width: r.width,
      height: r.height,
    }).catch(() => {});
  };
  const sendHeight = (): void => {
    if (!snapshot || !contentEl) return;
    void fitPermissionsWindow(generation, Math.ceil(contentEl.scrollHeight)).catch(() => {});
  };

  // Re-send when the layout or the phase changes; Rust places the drag source
  // only while the icon should be one.
  $effect(() => {
    void snapshot?.generation;
    void snapshot?.assist;
    void snapshot?.dragAvailable;
    void showBanner;
    void manualOpen;
    void currentStep;
    void snapshot?.permission;
    queueMicrotask(() => {
      sendIconRect();
      sendHeight();
    });
  });

  let resizeObserver: ResizeObserver | undefined;
  // Coming back to the window looks again at once (the backend also keeps
  // watching while it shows).
  const onFocus = (): void => {
    if (snapshot && document.visibilityState === 'visible') {
      // Only a look: coming back to the window does not restart a watch
      // that timed out.
      void recheckPermission(generation, false).catch(() => {});
    }
  };

  const onKeydown = (event: KeyboardEvent): void => {
    if (event.key === 'Escape' && !event.defaultPrevented) {
      event.preventDefault();
      void close('close');
    }
  };

  onMount(() => {
    void watchPermissionAssist(adopt)
      .then(adopt)
      .catch(() => {});
    if (typeof ResizeObserver !== 'undefined' && contentEl) {
      resizeObserver = new ResizeObserver(() => {
        sendIconRect();
        sendHeight();
      });
      resizeObserver.observe(contentEl);
    }
    window.addEventListener('keydown', onKeydown);
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onFocus);
  });

  onDestroy(() => {
    resizeObserver?.disconnect();
    if (typeof window !== 'undefined') {
      window.removeEventListener('keydown', onKeydown);
      window.removeEventListener('focus', onFocus);
      document.removeEventListener('visibilitychange', onFocus);
    }
  });
</script>

<main class="permissions" aria-label={t.windowLabel}>
  <div class="drag-strip" data-tauri-drag-region></div>
  <div class="content" bind:this={contentEl}>
    <header class="head">
      <img
        class="app-icon"
        class:draggable={dragPhase && snapshot?.dragAvailable}
        src={appIcon}
        alt=""
        width="88"
        height="88"
        draggable="false"
        bind:this={iconEl}
      />
      <h1>{welcome ? t.titleWelcome : t.titleManage}</h1>
    </header>

    {#if showBanner}
      <div class="banner" data-testid="assist-banner">
        <p class="banner-title">{t.bannerTitle}</p>
        <p class="banner-note">{t.bannerNote}</p>
      </div>
    {/if}

    {#if snapshot}
      <section class="group">
        <div class="row" data-state={snapshot.permission}>
          <span class="tile"><Icon name="accessibility" size={16} /></span>
          <div class="text">
            <span class="title">{t.autoPasteTitle}</span>
            <span class="description">{t.autoPasteDescription}</span>
          </div>
          <div class="trailing" data-testid="permission-trailing">
            {#if granted}
              <span class="granted"><Icon name="check" size={13} />{t.granted}</span>
            {:else if limited}
              <span class="granted"><Icon name="check" size={13} />{t.limited}</span>
            {:else if snapshot.permission === 'checking'}
              <span class="muted">{t.checking}</span>
            {:else if
              snapshot.permission === 'unknown' &&
              (snapshot.assist === 'assisting' || snapshot.assist === 'openingPane')
            }
              <!-- A check failed mid-assist: say so. The drag and the docking
                   carry on; the watch keeps checking too. -->
              <span class="muted">{t.unknown}</span>
              <button type="button" class="pill" disabled={busy} onclick={recheck}>
                {t.recheck}
              </button>
            {:else if snapshot.assist === 'assisting' || snapshot.assist === 'openingPane'}
              <!-- Watched automatically: no button to check by hand. -->
              <span class="muted">{t.checking}</span>
            {:else if snapshot.assist === 'paneFailed'}
              <button type="button" class="pill" disabled={busy} onclick={allow}>{t.retry}</button>
            {:else if snapshot.assist === 'paneClosed'}
              <button type="button" class="pill" disabled={busy} onclick={allow}>{t.reopen}</button>
            {:else if snapshot.assist === 'timedOut'}
              <button type="button" class="pill" disabled={busy} onclick={recheck}>
                {t.recheck}
              </button>
            {:else if snapshot.permission === 'unknown'}
              <span class="muted">{t.unknown}</span>
              <button type="button" class="pill" disabled={busy} onclick={recheck}>
                {t.recheck}
              </button>
            {:else}
              <button type="button" class="pill primary" disabled={busy} onclick={allow}>
                {t.allow}
              </button>
            {/if}
          </div>
          {#if limited}
            <p class="note" data-testid="limited-note">
              {t.limitedNote}
              <button type="button" class="link" disabled={busy} onclick={allow}>
                {snapshot.assist === 'paneFailed' ? t.retry : t.changeApps}
              </button>
            </p>
            <!-- "Change apps…" could not open System Settings: the grant is
                 still limited, so say so beside it with the way by hand. -->
            {#if snapshot.assist === 'paneFailed'}
              <p class="note" data-testid="limited-pane-failed">
                {t.paneFailed} <span class="path">{t.manualPath(paneName)}</span>
              </p>
            {/if}
          {:else if snapshot.assist === 'paneFailed'}
            <p class="note">{t.paneFailed} <span class="path">{t.manualPath(paneName)}</span></p>
          {:else if snapshot.assist === 'paneClosed' && !usable}
            <p class="note">{t.paneClosed}</p>
          {:else if snapshot.assist === 'timedOut' && !usable}
            <p class="note">
              {t.timedOut}
              <button type="button" class="link" disabled={busy} onclick={allow}>{t.reopen}</button>
            </p>
          {/if}
          {#if showBanner}
            <details class="manual" open={manualOpen} ontoggle={onManualToggle}>
              <summary>{t.manualToggle}</summary>
              <p>{t.manualSteps}</p>
              <p class="path">{t.manualPath(paneName)}</p>
            </details>
          {/if}
          {#if showChecklist}
            <ol class="checklist" aria-label={t.checklistLabel} data-testid="grant-checklist">
              {#each steps as step, i (step.key)}
                <li
                  class="step"
                  class:done={step.done}
                  class:per-app={step.perApp}
                  class:current={i === currentStep}
                  data-testid={`grant-step-${step.key}`}
                  aria-current={i === currentStep ? 'step' : undefined}
                >
                  <span class="mark" aria-hidden="true">
                    {#if step.done}
                      <Icon name="check" size={11} />
                    {:else if step.perApp}
                      <Icon name="info" size={11} />
                    {:else}
                      {i + 1}
                    {/if}
                  </span>
                  <span class="step-text">
                    <span class="step-title">{step.title}</span>
                    {#if step.detail && showsDetail(i)}
                      <span class="step-detail">{step.detail}</span>
                    {/if}
                    {#if step.done}<span class="visually-hidden">{t.stepDone}</span>{/if}
                  </span>
                </li>
              {/each}
            </ol>
          {/if}
        </div>

        {#if welcome}
          <div class="row">
            <span class="tile"><Icon name="command" size={16} /></span>
            <div class="text">
              <span class="title">{t.shortcutTitle}</span>
            </div>
            <div class="trailing">
              {#if shortcutLabel}
                <kbd>{shortcutLabel}</kbd>
              {/if}
              <button
                type="button"
                class="pill"
                onclick={() => void openShortcutSettings(generation).catch(() => {})}
              >
                {shortcutLabel ? t.shortcutChange : t.shortcutSet}
              </button>
            </div>
          </div>
        {/if}
      </section>

      {#if !usable && snapshot.permission !== 'unavailable'}
        <p class="footnote">{t.copyOnlyNote}</p>
      {/if}

      {#if usable || welcome}
        <footer class="foot">
          {#if usable}
            <button type="button" class="pill primary" onclick={() => void close('done')}>
              {t.done}
            </button>
          {:else}
            <button type="button" class="pill" onclick={() => void close('later')}>
              {t.later}
            </button>
          {/if}
        </footer>
      {/if}

      <p class="visually-hidden" role="status">{granted ? t.granted : limited ? t.limited : ''}</p>
    {/if}
  </div>
</main>

<style>
  /* The window is sized to the content; the page scrolls only when the
     content is taller than the largest window. */
  .permissions {
    position: relative;
    height: 100vh;
    overflow-y: auto;
    background: var(--bg);
    color: var(--fg);
    user-select: none;
  }
  /* The window's title bar is an overlay; this strip under it moves the
     window without covering the traffic lights' clicks. */
  .drag-strip {
    position: absolute;
    top: 0;
    right: 0;
    left: 0;
    height: 2.2rem;
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    padding: 2.4rem 1.25rem 1.25rem;
  }
  .head {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.55rem;
  }
  /* The icon artwork draws its squircle on an opaque square; clip to the
     squircle so the corners show the window, as the Dock shows it. */
  .app-icon {
    width: 88px;
    height: 88px;
    clip-path: inset(5.5% round 22%);
    pointer-events: none;
  }
  h1 {
    margin: 0;
    font-size: 1.45rem;
    font-weight: 700;
    text-align: center;
  }
  .banner {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    padding: 0.6rem 0.8rem;
    border-radius: 10px;
    background: var(--bg-accent-soft);
    text-align: center;
  }
  .banner p {
    margin: 0;
    font-size: 0.8571rem;
    line-height: 1.45;
  }
  .banner-title {
    font-weight: 600;
  }
  .banner-note {
    color: var(--fg-secondary);
  }
  .group {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--settings-group-border);
    border-radius: 12px;
    background: var(--settings-group-bg);
  }
  .row {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: center;
    gap: 0.35rem 0.75rem;
    padding: 0.7rem 0.75rem;
  }
  .row + .row {
    border-top: 1px solid var(--settings-divider);
  }
  .tile {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 2rem;
    height: 2rem;
    border-radius: 8px;
    background: var(--settings-control-solid);
    color: var(--fg-secondary);
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
  }
  .title {
    font-size: 0.9286rem;
    font-weight: 600;
  }
  .description,
  .muted,
  .note,
  .footnote {
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.4;
  }
  .trailing {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 0.4rem;
  }
  .note,
  .manual,
  .checklist {
    grid-column: 2 / -1;
    margin: 0;
  }
  /* The setup steps: a number, or a check once the app has seen it done.
     Only the current step shows its detail, so the window stays short. */
  .checklist {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0;
    list-style: none;
  }
  .step {
    display: flex;
    gap: 0.5rem;
    align-items: flex-start;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.4;
  }
  .step.current {
    color: var(--fg);
  }
  .mark {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 1.15rem;
    height: 1.15rem;
    margin-top: 0.05rem;
    border: 1px solid var(--border, rgba(127, 127, 127, 0.4));
    border-radius: 50%;
    font-size: 0.7143rem;
    font-variant-numeric: tabular-nums;
  }
  .step.current .mark {
    border-color: var(--accent);
    color: var(--accent);
  }
  .step.per-app {
    color: var(--fg);
  }
  .step.per-app .mark {
    border-color: transparent;
    color: var(--accent);
  }
  .step.done .mark {
    border-color: var(--success);
    background: var(--success);
    color: var(--accent-fg, #fff);
  }
  .step-text {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }
  .step.current .step-title {
    font-weight: 600;
  }
  .step-detail {
    color: var(--muted);
  }
  .path {
    color: var(--fg-secondary);
  }
  .granted {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    color: var(--success);
    font-size: 0.8571rem;
    font-weight: 600;
  }
  .pill {
    padding: 0.2rem 0.75rem;
    border: none;
    border-radius: 999px;
    background: var(--settings-control-solid);
    color: var(--fg);
    font: inherit;
    font-size: 0.8571rem;
    cursor: pointer;
  }
  .pill:hover:not(:disabled) {
    background: var(--settings-control-solid-hover);
  }
  .pill.primary {
    background: var(--accent);
    color: var(--accent-fg);
    font-weight: 600;
  }
  .pill:disabled {
    cursor: default;
    opacity: 0.55;
  }
  .pill:focus-visible,
  .manual summary:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .link {
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .link:focus-visible {
    border-radius: 2px;
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .manual {
    font-size: 0.8571rem;
  }
  .manual summary {
    width: fit-content;
    color: var(--accent);
    cursor: pointer;
  }
  .manual p {
    margin: 0.3rem 0 0;
    color: var(--muted);
    line-height: 1.45;
  }
  kbd {
    padding: 0.05rem 0.4rem;
    border-radius: 5px;
    background: var(--settings-control-solid);
    font-family: inherit;
    font-size: 0.8571rem;
  }
  .footnote {
    margin: -0.3rem 0 0;
    text-align: center;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
  }
  /* Pinned to the top-left so it never adds a line below the content (the
     window is sized to the content, so that would show a scrollbar). */
  .visually-hidden {
    position: absolute;
    top: 0;
    left: 0;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
