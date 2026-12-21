<script lang="ts">
  import { tick, untrack } from 'svelte';

  import {
    cancelAiAction,
    copyTextFromPalette,
    getAiAvailability,
    getEditableEntryText,
    getEntryLabel,
    pasteTextFromPalette,
    recognizeImageText,
    runQuickAction,
    saveAiResult,
    setEntryLabel,
    startAiAction,
    updateEntryText,
  } from '../lib/commands';
  import { describeError, isCancelledError } from '../lib/errors';
  import { messages } from '../lib/i18n/index.svelte';
  import { isImeComposing, menuStepChord } from '../lib/keybindings';
  import { MAX_TEXT_ENTRY_SIZE_BYTES } from '../lib/limits';
  import { isTauri, subscribe, TAURI_EVENTS } from '../lib/tauri';
  import {
    MAX_TEMPLATE_FIELDS,
    filledByteLength,
    fillTemplate,
    templateFieldNames,
    utf8ByteLength,
  } from '../lib/templateFields';
  import type {
    AiAvailability,
    AiDeltaEvent,
    AiDoneEvent,
    AiErrorEvent,
    AiReplaceEvent,
    ContentKind,
    DirectAction,
    EntryLabel,
    QuickActionId,
    SearchResultDto,
  } from '../lib/types';
  import { rememberActionResult, rememberedActionResult } from '../stores/actionResult.svelte';
  import { aiActionsSupported, imageTextRecognitionSupported } from '../stores/capabilities.svelte';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import { runSessionEndingAction, showingNumber } from '../stores/paletteSession.svelte';
  import { reloadPreview } from '../stores/searchPreview.svelte';
  import { refreshCurrent } from '../stores/searchQuery.svelte';
  import { settingsState } from '../stores/settings.svelte';
  import ActionPicker from './ActionPicker.svelte';
  import ActionRunPanel from './ActionRunPanel.svelte';
  import CompactPreview from './CompactPreview.svelte';
  import EntryLabelForm from './EntryLabelForm.svelte';
  import EntryThumbnail from './EntryThumbnail.svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import TemplateFillForm from './TemplateFillForm.svelte';

  // One `nagori://ai/*` event, tagged with its channel so a held event can be
  // replayed through the same handler as a live one.
  type AiStreamEvent =
    | { kind: 'delta'; payload: AiDeltaEvent }
    | { kind: 'replace'; payload: AiReplaceEvent }
    | { kind: 'done'; payload: AiDoneEvent }
    | { kind: 'error'; payload: AiErrorEvent }
    | { kind: 'cancelled'; payload: { requestId: string } };

  type Props = {
    target: SearchResultDto | undefined;
    open: boolean;
    onClose: () => void;
    // Recognises the `open-actions` chord (Cmd/Ctrl+K, or the user's remap).
    // The panel swallows its own keydowns while focused, so it needs this to
    // toggle itself closed on the same chord that opened it. Optional so the
    // component still renders in isolation (tests/non-Tauri) without it.
    matchesToggle?: (event: KeyboardEvent) => boolean;
    // The target's body as the palette's preview shows it, for the "original"
    // side of a transform result (falling back to the row's snippet), and
    // whether that preview had to leave part of the body out.
    sourceText?: string | undefined;
    sourceTruncated?: boolean;
    // Open straight into this action's work view instead of the menu (the
    // preview's edit button). Escape then closes the panel rather than
    // stepping back to the menu, returning to the search as it was.
    startWith?: DirectAction | undefined;
  };

  const {
    target,
    open,
    onClose,
    matchesToggle,
    sourceText,
    sourceTruncated = false,
    startWith,
  }: Props = $props();
  // The transform ran on the whole body, so a cut-down original says so.
  const sourcePartial = $derived(sourceText === undefined || sourceTruncated);

  // Deterministic, on-device transforms. They run synchronously through the
  // daemon and never touch a language model.
  const QUICK_ACTION_IDS: readonly QuickActionId[] = [
    'SummarizeFirstSentence',
    'FormatJson',
    'ExtractTasks',
    'RedactSecrets',
  ];

  // The streaming, model-backed text actions, in capability-matrix order.
  // `Translate` is omitted: it needs a target-language picker and is CLI-only
  // for now.
  type AiTextActionId = 'Summarize' | 'Rewrite' | 'FormatMarkdown' | 'ExtractTasks' | 'ExplainCode';
  const AI_ACTION_IDS: readonly AiTextActionId[] = [
    'Summarize',
    'Rewrite',
    'FormatMarkdown',
    'ExtractTasks',
    'ExplainCode',
  ];

  // Deterministic actions still pass through `running` internally, but the
  // running UI only appears once a run outlives this threshold — sub-150ms
  // transforms then read as idle→result (or result→result) with no flash.
  const QUICK_RUNNING_DELAY_MS = 120;
  // How long the copy/save "OK" and the post-completion "Done" flashes linger.
  const FLASH_MS = 1500;
  const DONE_FLASH_MS = 1200;

  const t = $derived(messages());

  // The deterministic run in flight: a quick action, or `extract` while an
  // image's text is being recognized.
  let pending: QuickActionId | 'extract' | undefined = $state(undefined);
  let lastResult: string | undefined = $state(undefined);
  let runError: string | undefined = $state(undefined);
  let copyOk = $state(false);
  let saveOk = $state(false);
  let copyError = $state<string | undefined>(undefined);
  let saveError = $state<string | undefined>(undefined);
  let saving = $state(false);
  // The work area shows a result kept from earlier in this palette session
  // (see `stores/actionResult`) rather than one just produced.
  let restored = $state(false);
  let pasteError = $state<string | undefined>(undefined);
  let panelEl: HTMLElement | undefined = $state();

  // Editing: the settled result shows in a textarea. `editedEntryId` is set
  // when the work area holds the target's own body (the Edit action), which
  // is the only case where the edit may replace the stored entry; edits of a
  // transform result are pasted, copied, or saved as a new item instead.
  let editing = $state(false);
  let editedEntryId = $state<string | undefined>(undefined);
  let updating = $state(false);
  let updateOk = $state(false);
  let updateError = $state<string | undefined>(undefined);
  let updateFlashTimer: ReturnType<typeof setTimeout> | undefined;

  // Naming: the work area shows the name form instead of a result. The label
  // is loaded first so the form opens on the current name.
  let naming = $state(false);
  let namingLabel = $state<EntryLabel | null>(null);
  let namingBusy = $state(false);
  let namingError = $state<string | undefined>(undefined);

  // Filling a named pin's `{{fields}}`: the work area shows one input per
  // field. `filling` holds the pin's text while the form is up; the filled
  // copy then opens in the editor as a one-off output (`filledOutput`) that
  // can be pasted or copied but never stored — no update, no save, and not
  // remembered for the session, so the typed values leave no trace.
  let filling = $state<{ text: string; fields: string[]; limit: number } | undefined>(undefined);
  let fillError = $state<string | undefined>(undefined);
  let filledOutput = $state(false);
  // The entry size limit the filled output answers to, fixed when the form
  // opened from the live settings.
  let filledLimit = 0;

  let quickRunningVisible = $state(false);
  let quickRunningTimer: ReturnType<typeof setTimeout> | undefined;

  // Streaming AI state. `aiRequestId` scopes the `nagori://ai/*` events we
  // accept; `aiText` is the request-local display buffer.
  let availability = $state<AiAvailability | undefined>(undefined);
  // True while the availability probe for this open is in flight, so the AI
  // buttons read "checking" rather than "unavailable" until it answers.
  let availabilityLoading = $state(false);
  let aiRequestId = $state<string | undefined>(undefined);
  let aiText = $state('');
  let aiStreaming = $state(false);
  // Which AI action is currently streaming, for the inline spinner.
  let aiPendingAction = $state<AiTextActionId | undefined>(undefined);
  // Brief "Done" flash when an AI run completes, mirroring copy/save feedback.
  let doneFlash = $state(false);
  let doneFlashTimer: ReturnType<typeof setTimeout> | undefined;

  // Non-reactive guards. `runToken` fences a quick action's async result so a
  // run that resolves after the inspector was closed (and possibly reopened on
  // a different target) can't commit stale output. `cancelRequested` remembers a
  // cancel pressed during the AI startup window — before `startAiAction` has
  // returned a request id — so we can cancel the moment that id arrives.
  let runToken = 0;
  let cancelRequested = false;
  // The backend starts streaming before `startAiAction` returns the request
  // id, so a fast run can emit its deltas — and even its only terminal
  // `done` / `error` — before we know which id is ours. While a start is in
  // flight every `nagori://ai/*` event is held here and replayed once the id
  // arrives; dropping them instead would strand the UI in the running state.
  let aiStarting = false;
  let earlyAiEvents: AiStreamEvent[] = [];
  // Resolves once the request-scoped `nagori://ai/*` listeners have actually
  // attached on the backend (Tauri's `listen()` is async, so `subscribe()`
  // returning does not mean we are listening yet). `runAiAction` awaits this
  // before starting a run so a fast `done`/`error` can't be emitted in the gap
  // between subscribe and attach — which would drop the terminal event and
  // strand the UI in the running state. Reset to a fresh pending promise each
  // time the inspector (re)subscribes; resolved by default while unsubscribed.
  // `aiListenersAttached` is the synchronous fast-path: once true, a run skips
  // the await entirely, so the common open-then-click case adds no latency and
  // the gate only ever delays a click that lands inside the attach window.
  let aiListenersReady: Promise<void> = Promise.resolve();
  let aiListenersAttached = true;

  type FlashTimer = ReturnType<typeof setTimeout> | undefined;
  let copyFlashTimer: FlashTimer = undefined;
  let saveFlashTimer: FlashTimer = undefined;

  const resetResultFeedback = (): void => {
    copyOk = false;
    saveOk = false;
    updateOk = false;
    copyError = undefined;
    saveError = undefined;
    pasteError = undefined;
    updateError = undefined;
    saving = false;
    updating = false;
    if (updateFlashTimer !== undefined) clearTimeout(updateFlashTimer);
    updateFlashTimer = undefined;
    if (copyFlashTimer !== undefined) clearTimeout(copyFlashTimer);
    if (saveFlashTimer !== undefined) clearTimeout(saveFlashTimer);
    copyFlashTimer = undefined;
    saveFlashTimer = undefined;
  };

  // A run is in flight whenever a quick action or an AI stream is active; the
  // whole picker disables so a second action can't race the first. The picker
  // stays visible (compact) so the user can chain runs once one settles.
  const busy = $derived(aiStreaming || pending !== undefined);

  // The single work-area state machine. Error wins, then an active run, then a
  // settled result; otherwise we're idle. Quick runs only count as `running`
  // once they cross the delay above, so fast ones skip the running view.
  const phase = $derived.by((): 'idle' | 'running' | 'result' | 'error' => {
    if (runError !== undefined) return 'error';
    if (aiStreaming || (pending !== undefined && quickRunningVisible)) return 'running';
    if (lastResult !== undefined) return 'result';
    return 'idle';
  });
  // Two views. The menu floats over the palette, leaving the list and the
  // preview in sight; once an action has something to show (a run, a result,
  // an error, or a form) the work view takes the whole palette.
  // Opened straight into an action (`startWith`): the work view shows from the
  // first frame, while the body loads, so the menu never flashes up.
  let direct = $state(false);
  const working = $derived(phase !== 'idle' || naming || filling !== undefined || direct);
  // A transform result sits beside what it was made from. The entry's own
  // body in the editor, a filled template, and the forms have no "before".
  const showSource = $derived(
    working &&
      phase !== 'idle' &&
      !naming &&
      filling === undefined &&
      editedEntryId === undefined &&
      !filledOutput,
  );

  // Stream partials into the same area the final result uses, so the text
  // never jumps when a run completes. While a slow deterministic run shows the
  // "Working…" header, drop the previous result's body so it doesn't sit under
  // it; the fast path (no running indicator yet) keeps the prior result until
  // the new one replaces it.
  const workText = $derived.by((): string => {
    if (aiStreaming) return aiText;
    if (pending !== undefined && quickRunningVisible) return '';
    return lastResult ?? '';
  });
  const runningLabel = $derived(aiStreaming ? t.actionMenu.generating : t.actionMenu.working);

  // The localized "why is this disabled" hint for one action: its remediation
  // key, or a generic fallback. `undefined` when the action is available.
  // A backend remediation hint wins; otherwise the per-action status says
  // whether AI is turned off, still getting ready, or not usable here.
  const reasonFor = (entry: AiAvailability['actions'][number] | undefined): string | undefined => {
    if (entry?.available) return undefined;
    if (entry === undefined && availabilityLoading) return t.actionMenu.aiChecking;
    const remediation = entry?.remediation
      ? t.actionMenu.aiRemediation[entry.remediation]
      : undefined;
    if (remediation !== undefined) return remediation;
    switch (entry?.status) {
      case 'disabled_by_settings':
      case 'not_configured':
        return t.actionMenu.aiDisabled;
      case 'asset_missing':
        return t.actionMenu.aiPreparing;
      case 'language_unsupported':
        return t.actionMenu.aiLanguageUnsupported;
      default:
        return t.actionMenu.aiUnavailable;
    }
  };

  // Actions operate on an entry's text representation, so a content kind with
  // no usable text leaves them out of the menu rather than silently running
  // them on an empty or meaningless string. Images carry no text;
  // file lists and bare URLs carry only incidental text (paths, the URL itself)
  // the text transforms would mangle — the lone exception is `RedactSecrets`,
  // which is exactly what you want on a URL holding a token. The daemon also
  // refuses text-less content, so this is UX, not the safety boundary.
  const actionAppliesToKind = (kind: ContentKind, id: string): boolean => {
    switch (kind) {
      case 'image':
      case 'fileList':
        return false;
      case 'url':
        return id === 'RedactSecrets';
      default:
        return true;
    }
  };

  // The localized hover hint for an action disabled because it can't run on the
  // focused entry's content kind. `undefined` for kinds we never gate.
  const inapplicableReason = (kind: ContentKind): string | undefined => {
    switch (kind) {
      case 'image':
        return t.actionMenu.notApplicable.image;
      case 'fileList':
        return t.actionMenu.notApplicable.fileList;
      case 'url':
        return t.actionMenu.notApplicable.url;
      default:
        return undefined;
    }
  };

  // One descriptor per AI text action, gated by its own availability.
  // Empty on hosts with no AI backend (today non-macOS) so the menu shows
  // only quick actions — no dead AI buttons, no "unavailable" footnote. An
  // action the user has turned off (or never set up) in Settings is left out
  // too; one that is only getting ready, or failing for now, stays listed
  // with its reason.
  // The settings already say which actions are turned off, so those rows are
  // left out from the first frame rather than shown as *checking* and then
  // pulled when the availability probe answers (which would shift the rows
  // above them). Mirrors the daemon's own settings gate.
  const offInSettings = (action: AiTextActionId): boolean => {
    const ai = settingsState.settings?.ai;
    if (ai === undefined) return false;
    return (
      !ai.enabled ||
      ai.provider === 'disabled' ||
      (ai.allowedActions.length > 0 && !ai.allowedActions.includes(action))
    );
  };
  const aiActionList = $derived(
    aiActionsSupported()
      ? AI_ACTION_IDS.flatMap((action) => {
          const entry = availability?.actions.find((e) => e.action === action);
          if (
            offInSettings(action) ||
            entry?.status === 'disabled_by_settings' ||
            entry?.status === 'not_configured'
          ) {
            return [];
          }
          return [
            {
              action,
              label: t.actionMenu.aiActions[action],
              available: entry?.available ?? false,
              reason: reasonFor(entry),
            },
          ];
        })
      : [],
  );
  const anyAiAvailable = $derived(aiActionList.some((item) => item.available));
  // True when the focused entry's content kind gates every surfaced AI action
  // off (an image / file list / bare URL). The per-button "doesn't apply"
  // reason already explains that, so the AI-availability footnote below would
  // only contradict it.
  const aiGatedByKind = $derived(
    !!target && aiActionList.every((item) => !actionAppliesToKind(target.kind, item.action)),
  );
  // Shown once below the list when nothing is runnable. The text actions all
  // resolve to the same on-device backend, so the first hint represents them
  // all (e.g. "enable Apple Intelligence"). Suppressed where AI has no backend
  // (the actions are hidden there, so a footnote would be noise) and where the
  // content kind already gates every AI action off.
  const aiUnavailableReason = $derived(
    !aiActionsSupported() || anyAiAvailable || aiGatedByKind
      ? undefined
      : (aiActionList.find((item) => item.reason)?.reason ?? t.actionMenu.aiUnavailable),
  );

  const flashDone = (): void => {
    doneFlash = true;
    if (doneFlashTimer !== undefined) clearTimeout(doneFlashTimer);
    doneFlashTimer = setTimeout(() => {
      doneFlashTimer = undefined;
      doneFlash = false;
    }, DONE_FLASH_MS);
  };

  // Tear down the work area back to idle: invalidate any in-flight quick run
  // (the bumped `runToken` fences late resolutions), cancel an active AI
  // stream, and clear every transient flag and timer. Shared by the close and
  // re-target effects so both leave the same clean slate.
  const resetRun = (): void => {
    runToken += 1;
    cancelRequested = false;
    leaveEditAndNaming();
    namingBusy = false;
    aiStarting = false;
    earlyAiEvents = [];
    if (aiRequestId !== undefined) void cancelAiAction(aiRequestId);
    lastResult = undefined;
    restored = false;
    runError = undefined;
    resetResultFeedback();
    pending = undefined;
    aiText = '';
    aiStreaming = false;
    aiRequestId = undefined;
    aiPendingAction = undefined;
    doneFlash = false;
    quickRunningVisible = false;
    if (quickRunningTimer !== undefined) {
      clearTimeout(quickRunningTimer);
      quickRunningTimer = undefined;
    }
    if (doneFlashTimer !== undefined) {
      clearTimeout(doneFlashTimer);
      doneFlashTimer = undefined;
    }
  };

  // Bring back the result this session last produced for the target, when the
  // work area is otherwise empty. Offered as the menu's first row rather than
  // shown on open, so ⌘K always lands on the menu.
  const restoreRememberedResult = (): void => {
    const text = rememberedActionResult(target?.id);
    if (text === undefined || phase !== 'idle') return;
    lastResult = text;
    restored = true;
  };
  // Re-read whenever the menu shows, since a run remembers its result while
  // the menu is away.
  const hasRememberedResult = $derived(
    open && !working && rememberedActionResult(target?.id) !== undefined,
  );

  const run = async (id: QuickActionId): Promise<void> => {
    if (!target || !isTauri() || busy) return;
    const token = ++runToken;
    const entryId = target.id;
    restored = false;
    leaveEditAndNaming();
    pending = id;
    runError = undefined;
    resetResultFeedback();
    // Arm the delayed running indicator; a fast resolve clears it first.
    if (quickRunningTimer !== undefined) clearTimeout(quickRunningTimer);
    quickRunningVisible = false;
    quickRunningTimer = setTimeout(() => {
      quickRunningTimer = undefined;
      quickRunningVisible = true;
    }, QUICK_RUNNING_DELAY_MS);
    try {
      const result = await runQuickAction(id, target.id);
      // Bail if the menu was closed (and the reset bumped `runToken`) while the
      // IPC was in flight, so a stale result can't land in a reopened menu.
      if (token !== runToken) return;
      lastResult = result.text;
      rememberActionResult(entryId, result.text);
    } catch (err) {
      if (token !== runToken) return;
      runError = describeError(err);
      lastResult = undefined;
    } finally {
      // Only this run owns the shared running state; if it was superseded, the
      // reset (or the newer run) already cleared it.
      if (token === runToken) {
        pending = undefined;
        if (quickRunningTimer !== undefined) {
          clearTimeout(quickRunningTimer);
          quickRunningTimer = undefined;
        }
        quickRunningVisible = false;
      }
    }
  };

  const runAiAction = async (action: AiTextActionId): Promise<void> => {
    const entry = aiActionList.find((item) => item.action === action);
    if (!target || !isTauri() || busy || !entry?.available) return;
    // Fence the startup window the same way `run` does: closing, re-targeting,
    // or starting another action bumps `runToken`, so a `startAiAction` that
    // resolves after any of those can detect it lost the race.
    const token = ++runToken;
    runError = undefined;
    resetResultFeedback();
    leaveEditAndNaming();
    lastResult = undefined;
    restored = false;
    aiText = '';
    aiStreaming = true;
    aiPendingAction = action;
    doneFlash = false;
    cancelRequested = false;
    try {
      // Don't start the backend run until the request-scoped listeners have
      // attached; otherwise a fast `done`/`error` could fire before we are
      // listening and the UI would hang in the running state. The fast-path
      // boolean keeps the common open-then-click case synchronous; only a click
      // that lands inside the attach window pays the await. Bail if a close /
      // re-target / newer run superseded us while we waited; if the gate rejects
      // (a listener failed to attach), the `catch` below surfaces the error
      // instead of starting a run whose terminal event could never arrive.
      if (!aiListenersAttached) {
        await aiListenersReady;
        if (token !== runToken) return;
      }
      aiStarting = true;
      earlyAiEvents = [];
      const id = await startAiAction(action, target.id);
      // Superseded while the backend was spinning up (the inspector was closed
      // or re-targeted before the id arrived): cancel the orphaned backend run
      // so it doesn't stream into a now-stale request, and don't adopt its id.
      // The reset that superseded us already dropped the held events.
      if (token !== runToken) {
        void cancelAiAction(id);
        return;
      }
      const early = earlyAiEvents;
      aiStarting = false;
      earlyAiEvents = [];
      // Cancel pressed during startup (before the id existed): honour it now
      // that the backend has a handle, and abandon this run.
      if (cancelRequested) {
        cancelRequested = false;
        void cancelAiAction(id);
        aiStreaming = false;
        aiPendingAction = undefined;
        returnToKey = activeKey;
        activeKey = undefined;
        return;
      }
      aiRequestId = id;
      // Replay what this run emitted before its id was known, in order. Events
      // for other requests are discarded by the usual id check, and a replayed
      // terminal event settles the run exactly as a live one would.
      for (const event of early) routeAiEvent(event);
    } catch (err) {
      // A superseding run (or the reset) already owns the work area; don't let
      // this run's failure clobber it.
      if (token !== runToken) return;
      aiStarting = false;
      earlyAiEvents = [];
      runError = describeError(err);
      aiStreaming = false;
      aiRequestId = undefined;
      aiPendingAction = undefined;
    }
  };

  const leaveEditAndNaming = (): void => {
    editing = false;
    editedEntryId = undefined;
    naming = false;
    namingError = undefined;
    filling = undefined;
    fillError = undefined;
    // A filled-in text never outlives its own output: dropping it here means
    // whatever runs next cannot briefly offer it to *Save* or remember it
    // while its own result is still loading.
    if (filledOutput) lastResult = undefined;
    filledOutput = false;
  };

  // Text-shaped entries whose body the palette may show can be edited; images
  // and file lists carry no editable text, and masked bodies never reach the
  // renderer.
  const editableKind = (kind: ContentKind): boolean => kind !== 'image' && kind !== 'fileList';
  const editableSensitivity = (item: SearchResultDto): boolean =>
    item.sensitivity === 'Public' || item.sensitivity === 'Unknown';

  // Load the target's own body into the editor. Pasting it from there pastes
  // the edited copy once; *Update item* replaces the stored body.
  const startEditEntry = async (): Promise<void> => {
    if (!target || !isTauri() || busy) return;
    const token = ++runToken;
    const entryId = target.id;
    restored = false;
    runError = undefined;
    resetResultFeedback();
    leaveEditAndNaming();
    // Nothing is editable until the body arrives: the previous edit must not
    // stay in the editor, where typing would remember it as a transform result.
    lastResult = undefined;
    try {
      const text = await getEditableEntryText(entryId);
      if (token !== runToken) return;
      lastResult = text;
      editing = true;
      editedEntryId = entryId;
    } catch (err) {
      if (token !== runToken) return;
      runError = describeError(err);
      lastResult = undefined;
    }
  };

  // Only a named pin offers its fields: naming is how a snippet is marked as
  // kept for reuse, and limiting the action to those keeps `{{` in ordinary
  // copied code from ever being treated as a field.
  const isNamedPin = (item: SearchResultDto): boolean => item.pinned && item.label !== undefined;

  // Load the pin's text and ask for its fields. A pin without fields says so
  // in the work area instead of opening an empty form.
  // `orEdit`: a pin without fields opens its body in the editor instead of
  // saying it has none (the preview's button, which cannot see the whole body).
  const startFillTemplate = async ({ orEdit = false } = {}): Promise<void> => {
    if (!target || !isTauri() || busy) return;
    const token = ++runToken;
    const entryId = target.id;
    lastResult = undefined;
    restored = false;
    runError = undefined;
    resetResultFeedback();
    leaveEditAndNaming();
    try {
      const text = await getEditableEntryText(entryId);
      const limit = MAX_TEXT_ENTRY_SIZE_BYTES;
      if (token !== runToken) return;
      const fields = templateFieldNames(text);
      if (fields.length === 0 && orEdit) {
        activeKey = 'entry-edit';
        lastResult = text;
        editing = true;
        editedEntryId = entryId;
        return;
      }
      if (fields.length === 0) {
        runError = t.actionMenu.fillForm.noFields;
        return;
      }
      if (fields.length > MAX_TEMPLATE_FIELDS) {
        runError = t.actionMenu.fillForm.tooManyFields(MAX_TEMPLATE_FIELDS);
        return;
      }
      filling = { text, fields, limit };
    } catch (err) {
      if (token !== runToken) return;
      runError = describeError(err);
    }
  };

  // The filled text stays within the entry size limit through later edits
  // too, so the editor cannot grow it past what the form would refuse.
  const filledOutputTooLarge = (text: string): boolean =>
    filledOutput && utf8ByteLength(text) > filledLimit;

  const submitFill = (values: ReadonlyMap<string, string>): void => {
    if (filling === undefined) return;
    if (filledByteLength(filling.text, values) > filling.limit) {
      fillError = t.actionMenu.fillForm.tooLarge;
      return;
    }
    const filled = fillTemplate(filling.text, values);
    filledLimit = filling.limit;
    filling = undefined;
    fillError = undefined;
    lastResult = filled;
    editing = true;
    editedEntryId = undefined;
    filledOutput = true;
    void focusAfterFillForm();
  };

  // The fill form unmounts with the focus still in one of its controls, which
  // would drop it to the document body — past this panel's keydown guard, so
  // the next Enter would reach the palette and paste the pin's raw text.
  // Hand focus to the filled text's editor, or to the panel when the form was
  // cancelled.
  const focusAfterFillForm = async (): Promise<void> => {
    await tick();
    const editor = panelEl?.querySelector<HTMLTextAreaElement>('textarea.editor');
    (editor ?? panelEl)?.focus();
  };

  // Back to the menu, which takes the focus itself (see the view effect).
  const cancelFill = (): void => {
    leaveEditAndNaming();
  };

  // Read the text in an image entry on device. The text lands in the work
  // area like a transform result, so it can be edited, pasted, copied, or
  // saved as a new item.
  const startExtractText = async (): Promise<void> => {
    if (!target || !isTauri() || busy) return;
    const token = ++runToken;
    restored = false;
    runError = undefined;
    resetResultFeedback();
    leaveEditAndNaming();
    pending = 'extract';
    // Recognition can take seconds (the first one loads the model), so arm
    // the same delayed running indicator as a quick action.
    if (quickRunningTimer !== undefined) clearTimeout(quickRunningTimer);
    quickRunningVisible = false;
    quickRunningTimer = setTimeout(() => {
      quickRunningTimer = undefined;
      quickRunningVisible = true;
    }, QUICK_RUNNING_DELAY_MS);
    const entryId = target.id;
    try {
      const recognized = await recognizeImageText(entryId);
      // The recognized text is stored with the entry, so a preview fetched
      // (or cached) before it is stale: drop it, even when the menu was
      // closed or moved to another row meanwhile. Its text read as private
      // or secret, so the image is masked now: refresh the list too so the
      // picture stops showing.
      if (recognized.masked) void refreshCurrent();
      void reloadPreview(entryId);
      if (token !== runToken) return;
      if (recognized.text.trim() === '') {
        runError = t.actionMenu.noTextFound;
        lastResult = undefined;
      } else {
        lastResult = recognized.text;
      }
    } catch (err) {
      if (token !== runToken) return;
      runError = describeError(err);
      lastResult = undefined;
    } finally {
      if (token === runToken) {
        pending = undefined;
        if (quickRunningTimer !== undefined) {
          clearTimeout(quickRunningTimer);
          quickRunningTimer = undefined;
        }
        quickRunningVisible = false;
      }
    }
  };

  // The Edit button goes away as the editor appears, so the focus moves into
  // the editor rather than dropping to the document body.
  const startEditResult = async (): Promise<void> => {
    if (lastResult === undefined) return;
    editing = true;
    await tick();
    panelEl?.querySelector<HTMLTextAreaElement>('textarea.editor')?.focus();
  };

  const editText = (text: string): void => {
    lastResult = text;
    updateOk = false;
    if (target && editedEntryId === undefined && !filledOutput) {
      rememberActionResult(target.id, text);
    }
  };

  const updateEntry = async (): Promise<void> => {
    const text = lastResult;
    const entryId = editedEntryId;
    if (text === undefined || entryId === undefined || !isTauri() || updating) return;
    const token = runToken;
    updating = true;
    updateError = undefined;
    try {
      await updateEntryText(entryId, text);
      // The stored body changed whether or not the editor is still open:
      // closing it (or moving to another row) while the update was on its
      // way must not leave the old body cached, or Enter would paste a body
      // other than the one the preview showed.
      void reloadPreview(entryId);
      void refreshCurrent();
      if (token !== runToken) return;
      // The editor stays live while the update is in flight: confirm only
      // the text that was saved, not one typed after it was sent.
      if (lastResult !== text) return;
      updateOk = true;
      if (updateFlashTimer !== undefined) clearTimeout(updateFlashTimer);
      updateFlashTimer = setTimeout(() => {
        updateFlashTimer = undefined;
        updateOk = false;
      }, FLASH_MS);
    } catch (err) {
      if (token === runToken) updateError = describeError(err);
    } finally {
      if (token === runToken) updating = false;
    }
  };

  const startNaming = async (): Promise<void> => {
    if (!target || !isTauri() || busy) return;
    const token = ++runToken;
    const entryId = target.id;
    lastResult = undefined;
    restored = false;
    runError = undefined;
    resetResultFeedback();
    leaveEditAndNaming();
    // A save from an earlier form may still be in flight; its completion is
    // fenced by `runToken`, so this form starts unblocked.
    namingBusy = false;
    try {
      const label = await getEntryLabel(entryId);
      if (token !== runToken) return;
      namingLabel = label;
      naming = true;
    } catch (err) {
      if (token !== runToken) return;
      runError = describeError(err);
    }
  };

  const submitName = async (name: string | null, aliases: string[]): Promise<void> => {
    if (!target || namingBusy) return;
    const token = runToken;
    const entryId = target.id;
    namingBusy = true;
    namingError = undefined;
    try {
      await setEntryLabel(entryId, name, aliases);
      // The name (and the pin it brings) is saved even if the form was
      // closed meanwhile: the list shows it either way.
      void refreshCurrent();
      if (token !== runToken) return;
      naming = false;
    } catch (err) {
      if (token === runToken) namingError = describeError(err);
    } finally {
      if (token === runToken) namingBusy = false;
    }
  };

  const cancelAi = (): void => {
    if (aiRequestId !== undefined) {
      void cancelAiAction(aiRequestId);
    } else if (aiStreaming) {
      // The request id hasn't arrived yet; remember the intent so `runAiAction`
      // cancels the moment `startAiAction` resolves.
      cancelRequested = true;
    }
  };

  // One flat list of buttons (AI ones badged), so the user scans by intent,
  // not by section. An action that does not apply to the target's content
  // kind is left out (`hidden`), so an image shows image actions and code
  // shows code actions. Of the rest, those that can run come first; those
  // that cannot for now — a masked body, AI still getting ready — follow
  // with their reason.
  const allPickerItems = $derived([
    ...(hasRememberedResult
      ? [
          {
            key: 'entry-previous-result',
            label: t.actionMenu.previousResult,
            isAi: false,
            disabled: busy,
            reason: undefined,
            pending: false,
            // A form still loading for another action must not land on top.
            run: () => {
              runToken += 1;
              restoreRememberedResult();
            },
          },
        ]
      : []),
    {
      key: 'entry-name',
      label: t.actionMenu.nameEntry,
      isAi: false,
      disabled: !target || busy,
      reason: undefined,
      pending: false,
      run: () => void startNaming(),
    },
    (() => {
      const kindOk = !target || editableKind(target.kind);
      const sensitivityOk = !target || editableSensitivity(target);
      return {
        key: 'entry-edit',
        label: t.actionMenu.editText,
        isAi: false,
        hidden: !kindOk,
        disabled: !target || busy || !kindOk || !sensitivityOk,
        reason:
          target && !kindOk
            ? inapplicableReason(target.kind)
            : target && !sensitivityOk
              ? t.actionMenu.notEditable
              : undefined,
        pending: false,
        run: () => void startEditEntry(),
      };
    })(),
    ...(target && isNamedPin(target)
      ? [
          (() => {
            const kindOk = editableKind(target.kind);
            const sensitivityOk = editableSensitivity(target);
            return {
              key: 'entry-fill-template',
              label: t.actionMenu.fillTemplate,
              isAi: false,
              hidden: !kindOk,
              disabled: busy || !kindOk || !sensitivityOk,
              reason: !kindOk
                ? inapplicableReason(target.kind)
                : !sensitivityOk
                  ? t.actionMenu.notEditable
                  : undefined,
              pending: false,
              run: () => void startFillTemplate(),
            };
          })(),
        ]
      : []),
    ...(imageTextRecognitionSupported()
      ? [
          (() => {
            const kindOk = !target || target.kind === 'image';
            const sensitivityOk = !target || editableSensitivity(target);
            return {
              key: 'entry-extract-text',
              label: t.actionMenu.extractText,
              isAi: false,
              hidden: !kindOk,
              disabled: !target || busy || !kindOk || !sensitivityOk,
              reason:
                target && !kindOk
                  ? t.actionMenu.imageOnly
                  : target && !sensitivityOk
                    ? t.actionMenu.notReadable
                    : undefined,
              pending: pending === 'extract',
              run: () => void startExtractText(),
            };
          })(),
        ]
      : []),
    ...QUICK_ACTION_IDS.map((id) => {
      const applies = !target || actionAppliesToKind(target.kind, id);
      return {
        key: `quick-${id}`,
        label: t.actionMenu.actions[id],
        isAi: false,
        hidden: !applies,
        disabled: !target || busy || !applies,
        reason: target && !applies ? inapplicableReason(target.kind) : undefined,
        pending: pending === id,
        run: () => void run(id),
      };
    }),
    ...aiActionList.map((item) => {
      const applies = !target || actionAppliesToKind(target.kind, item.action);
      return {
        key: `ai-${item.action}`,
        label: item.label,
        isAi: true,
        hidden: !applies,
        disabled: !target || busy || !item.available || !applies,
        // A content mismatch is the more relevant explanation than the generic
        // AI-availability hint, so it wins when both apply.
        reason: target && !applies ? inapplicableReason(target.kind) : item.reason,
        pending: aiPendingAction === item.action,
        run: () => void runAiAction(item.action),
      };
    }),
  ]);
  // Ordered only on settled reasons: an AI action still waiting on the
  // availability probe keeps its place, so the list does not reshuffle under
  // the pointer when the probe answers.
  const sinks = (item: { reason?: string | undefined }): boolean =>
    item.reason !== undefined && item.reason !== t.actionMenu.aiChecking;
  const shownItems = $derived(allPickerItems.filter((item) => !('hidden' in item && item.hidden)));
  const pickerItems = $derived([
    ...shownItems.filter((item) => !sinks(item)),
    ...shownItems.filter((item) => sinks(item)),
  ]);
  // Each action's glyph: AI actions share one, so the badge and the glyph
  // agree on what is model-backed.
  const ICONS: Record<string, IconName> = {
    'entry-previous-result': 'summary',
    'entry-name': 'tag',
    'entry-edit': 'edit',
    'entry-fill-template': 'form',
    'entry-extract-text': 'scan',
    'quick-SummarizeFirstSentence': 'summary',
    'quick-FormatJson': 'braces',
    'quick-ExtractTasks': 'tasks',
    'quick-RedactSecrets': 'shield',
  };
  const iconFor = (key: string): IconName =>
    ICONS[key] ?? (key.startsWith('ai-') ? 'sparkle' : 'text');

  // The action whose work fills the work view, named in its header.
  let activeKey = $state<string | undefined>(undefined);
  const activeLabel = $derived(
    activeKey === undefined
      ? undefined
      : allPickerItems.find((item) => item.key === activeKey)?.label,
  );

  // A reason the note under the list already gives is not repeated on every
  // row it applies to.
  const listReason = $derived(aiUnavailableReason);
  const menuItems = $derived(
    pickerItems.map((item) =>
      Object.assign({}, item, {
        icon: iconFor(item.key),
        noteReason: item.reason !== listReason,
        run: () => {
          activeKey = item.key;
          item.run();
        },
      }),
    ),
  );

  // Copy/save failures keep the result intact and can be retried independently.
  // Fence feedback by both run and attempt so a late completion cannot update
  // another entry, a newer result, or a newer retry of the same operation.
  const flashOk = async (
    setOk: (value: boolean) => void,
    setError: (value: string | undefined) => void,
    timerRef: { value: FlashTimer; attempt: number },
    fn: () => Promise<void>,
  ): Promise<boolean> => {
    const token = runToken;
    const targetId = target?.id;
    const attempt = ++timerRef.attempt;
    const isCurrent = (): boolean =>
      open && token === runToken && target?.id === targetId && attempt === timerRef.attempt;
    if (timerRef.value !== undefined) clearTimeout(timerRef.value);
    timerRef.value = undefined;
    setOk(false);
    setError(undefined);
    try {
      await fn();
      if (!isCurrent()) return true;
      setOk(true);
      timerRef.value = setTimeout(() => {
        if (!isCurrent()) return;
        timerRef.value = undefined;
        setOk(false);
      }, FLASH_MS);
      return true;
    } catch (err) {
      // `cancelled`: the palette was dismissed before the copy could land.
      if (!isCurrent() || isCancelledError(err)) return false;
      setOk(false);
      setError(describeError(err));
      return false;
    }
  };

  const copyTimerRef = {
    attempt: 0,
    get value() {
      return copyFlashTimer;
    },
    set value(v: FlashTimer) {
      copyFlashTimer = v;
    },
  };
  const saveTimerRef = {
    attempt: 0,
    get value() {
      return saveFlashTimer;
    },
    set value(v: FlashTimer) {
      saveFlashTimer = v;
    },
  };

  const copyResult = async (): Promise<void> => {
    const text = lastResult;
    if (text !== undefined) await copyText(text);
  };

  // The editor's own copy / cut of a filled text would write it straight from
  // the webview, skipping both the size check and the app's clipboard path
  // (whose write the capture loop recognises and keeps out of the history).
  // Route the selection through the same path as *Copy* instead; a cut also
  // removes the selection from the editor. Other results keep the native
  // behaviour.
  const routeEditorClipboard = (event: ClipboardEvent, cut: boolean): void => {
    const editor = event.currentTarget;
    if (!filledOutput || !(editor instanceof HTMLTextAreaElement)) return;
    event.preventDefault();
    const { selectionStart: start, selectionEnd: end } = editor;
    const before = editor.value;
    const selected = before.slice(start, end);
    if (selected === '') return;
    const token = runToken;
    void (async () => {
      // A cut removes the selection only once it is on the clipboard, so a
      // refused or failed copy leaves the text where it was — and only while
      // the same filled output is still on screen in the editor it was cut
      // from. Without that, a copy landing after the inspector closed or moved
      // on would write the remains back as an ordinary (remembered) result.
      const copied = await copyText(selected);
      if (!cut || !copied || token !== runToken || !filledOutput) return;
      if (!editor.isConnected || editor.value !== before) return;
      editor.setRangeText('', start, end, 'end');
      editText(editor.value);
    })();
  };

  // Resolves to whether the text reached the clipboard.
  const copyText = (text: string): Promise<boolean> => {
    if (filledOutputTooLarge(text)) {
      copyError = t.actionMenu.fillForm.tooLarge;
      return Promise.resolve(false);
    }
    return flashOk(
      (v) => (copyOk = v),
      (v) => (copyError = v),
      copyTimerRef,
      // Through the app's own clipboard path rather than the webview's, so the
      // capture loop recognises the write and the result stays out of the
      // history until the user saves it.
      () =>
        isTauri()
          ? copyTextFromPalette(text, showingNumber())
          : navigator.clipboard.writeText(text),
    );
  };

  // Paste the result straight into the app the palette was opened from. The
  // palette hides on success; a failure before that point stays visible here.
  const pasteResult = async (): Promise<void> => {
    const text = lastResult;
    if (text === undefined || !isTauri()) return;
    const token = runToken;
    pasteError = undefined;
    if (filledOutputTooLarge(text)) {
      pasteError = t.actionMenu.fillForm.tooLarge;
      return;
    }
    try {
      await runSessionEndingAction((session) => pasteTextFromPalette(text, session));
    } catch (err) {
      if (token === runToken && open) pasteError = describeError(err);
    }
  };

  const saveResult = async (): Promise<void> => {
    const text = lastResult;
    if (text === undefined || !isTauri() || saving) return;
    const token = runToken;
    saving = true;
    try {
      await flashOk(
        (v) => (saveOk = v),
        (v) => (saveError = v),
        saveTimerRef,
        async () => {
          await saveAiResult(text);
        },
      );
    } finally {
      if (token === runToken) saving = false;
    }
  };

  // Leave the work view for the menu: the run is cancelled and its result
  // put away (it is still remembered for the session, so reopening the menu
  // on this entry brings it back).
  // The menu comes back focused on the action the user came from.
  let returnToKey: string | undefined;
  const backToMenu = (): void => {
    direct = false;
    returnToKey = activeKey;
    resetRun();
    activeKey = undefined;
  };

  // Escape steps back one level: it cancels an in-flight stream first (so a
  // stray keystroke doesn't abandon the run *and* leave), then returns from
  // the work view to the menu, and closes from the menu.
  const onEscape = (): void => {
    if (aiStreaming) cancelAi();
    else if (direct) onClose();
    else if (working) backToMenu();
    else onClose();
  };

  // Tab cycles within the open view instead of reaching the palette behind it,
  // where a following Enter would paste the selected row.
  const FOCUSABLE =
    'button:not(:disabled), textarea:not(:disabled), input:not(:disabled), select:not(:disabled), [tabindex]:not([tabindex="-1"])';
  const trapTab = (event: KeyboardEvent): void => {
    if (!panelEl) return;
    const items = Array.from(panelEl.querySelectorAll<HTMLElement>(FOCUSABLE));
    if (items.length === 0) {
      event.preventDefault();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (event.shiftKey && (active === first || active === panelEl)) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first?.focus();
    }
  };

  // Arrow keys walk the menu's rows, skipping actions that cannot run; Enter
  // runs the focused one (a plain button click). With a dozen actions at
  // most, picking by arrow beats typing a name, so there is no search field.
  const enabledActions = (): HTMLButtonElement[] =>
    panelEl
      ? Array.from(
          panelEl.querySelectorAll<HTMLButtonElement>('button[data-action]:not(:disabled)'),
        )
      : [];
  const focusMenu = (): void => {
    const actions = enabledActions();
    const previous = actions.find((button) => button.dataset.testid === returnToKey);
    returnToKey = undefined;
    (previous ?? actions[0] ?? panelEl)?.focus();
  };
  const onMenuKeydown = (event: KeyboardEvent): boolean => {
    const actions = enabledActions();
    if (actions.length === 0) return false;
    const current = actions.indexOf(document.activeElement as HTMLButtonElement);
    const last = actions.length - 1;
    // The list's other step chords (Ctrl+N / Ctrl+P on macOS) step like ↓ / ↑.
    const step = menuStepChord(event, currentPaletteBindings());
    const key = step === 'next' ? 'ArrowDown' : step === 'prev' ? 'ArrowUp' : event.key;
    let next: number;
    switch (key) {
      case 'ArrowDown':
        next = current < 0 ? 0 : Math.min(current + 1, last);
        break;
      case 'ArrowUp':
        next = current < 0 ? last : Math.max(current - 1, 0);
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = last;
        break;
      default:
        return false;
    }
    actions[next]?.focus();
    return true;
  };

  // Reset transient feedback when the user dismisses or re-opens the inspector.
  // An in-flight AI run is cancelled so the backend (and its concurrency permit)
  // is released rather than streaming on to no one.
  $effect(() => {
    if (!open) {
      resetRun();
      activeKey = undefined;
      direct = false;
    }
  });

  // The palette feeds the inspector its live selection. While it is open the
  // list is a read-only reference surface (hover, row clicks and the per-row
  // pin button are inert, and the menu owns the arrow keys), but a refresh can
  // still move the selection. The work area belongs to the *previous* target,
  // so when the id changes under an open inspector we cancel any run and go
  // back to the menu rather than leave a stale result (or land a finishing
  // run) against the new entry.
  // `lastSeenTargetId` tracks the id while closed too, so reopening on the same
  // entry (the common case) is not treated as a change. `untrack` keeps this
  // effect's dependencies to `open` + `target.id` only.
  let lastSeenTargetId: string | undefined = undefined;
  $effect(() => {
    const id = target?.id;
    if (!open) {
      lastSeenTargetId = id;
      return;
    }
    if (id === lastSeenTargetId) return;
    lastSeenTargetId = id;
    untrack(() => {
      resetRun();
      activeKey = undefined;
      direct = false;
    });
  });

  // Opened with `startWith`: run that action at once, as its menu row would.
  // Declared after the target watch above, which resets the work area when
  // the panel opens on a new entry and would otherwise undo this. An
  // action the menu would refuse (a masked body, a run in flight) falls back
  // to the menu, which explains why.
  $effect(() => {
    if (!open || startWith === undefined) return;
    const key = startWith;
    untrack(() => {
      if (direct || activeKey !== undefined) return;
      const item = allPickerItems.find((candidate) => candidate.key === key);
      if (item === undefined || ('hidden' in item && item.hidden) || item.disabled) return;
      direct = true;
      // A named pin is resolved from its whole body: its fields are filled
      // in when it has any, wherever they sit, and it is edited otherwise.
      const pin = target !== undefined && isNamedPin(target);
      if (pin && allPickerItems.some((candidate) => candidate.key === 'entry-fill-template')) {
        activeKey = 'entry-fill-template';
        void startFillTemplate({ orEdit: true });
        return;
      }
      activeKey = key;
      item.run();
    });
  });

  // Probe AI availability each time the inspector opens so the AI buttons
  // reflect the live Apple Intelligence / provider state (disabled + reason).
  // Skipped where AI has no backend: the actions are hidden there, so the
  // probe would only ever report "unavailable" to a list nobody renders.
  $effect(() => {
    if (!open || !isTauri() || !aiActionsSupported()) return;
    void (async () => {
      availabilityLoading = true;
      try {
        availability = await getAiAvailability();
      } catch {
        availability = undefined;
      } finally {
        availabilityLoading = false;
      }
    })();
  });

  // `aiRequestId` is the id returned by `startAiAction` — authoritative and
  // scoped to *this* run, so we never adopt a stray `started` from another
  // run/window. `runAiAction` waits on `aiListenersReady` before starting, so
  // even the fastest terminal event lands after every listener has attached;
  // one that lands before the id itself is held in `earlyAiEvents`.
  const isActiveRequest = (id: string): boolean => aiRequestId !== undefined && id === aiRequestId;

  const applyAiEvent = (event: AiStreamEvent): void => {
    switch (event.kind) {
      case 'delta':
        aiText += event.payload.text;
        break;
      case 'replace':
        aiText = event.payload.text;
        break;
      case 'done':
        aiText = event.payload.finalText;
        lastResult = event.payload.finalText;
        // Re-targeting cancels a stream, so a run that finishes belongs to
        // the current target.
        if (target) rememberActionResult(target.id, event.payload.finalText);
        aiStreaming = false;
        aiRequestId = undefined;
        aiPendingAction = undefined;
        flashDone();
        break;
      case 'error':
        runError = event.payload.message;
        aiStreaming = false;
        aiRequestId = undefined;
        aiPendingAction = undefined;
        break;
      case 'cancelled':
        aiStreaming = false;
        aiRequestId = undefined;
        aiPendingAction = undefined;
        // Nothing is left to show, so the menu comes back on this action.
        if (lastResult === undefined) {
          returnToKey = activeKey;
          activeKey = undefined;
        }
        break;
    }
  };

  // Apply an event for the active run, hold it while a start is still waiting
  // for its id, and drop anything else (another run, or a run already ended).
  const routeAiEvent = (event: AiStreamEvent): void => {
    if (isActiveRequest(event.payload.requestId)) {
      applyAiEvent(event);
    } else if (aiStarting) {
      earlyAiEvents.push(event);
    }
  };

  // Subscribe to the request-scoped streaming events while the inspector is
  // open. Events whose `requestId` does not match the active run are discarded.
  $effect(() => {
    if (!open || !isTauri()) return;
    // Arm the ready gate: resolve once every subscription's underlying
    // `listen()` has attached so a run started afterward can't miss an event,
    // or reject if any attach fails so a run fails closed instead of starting
    // with a missing listener (which would never deliver its terminal event and
    // strand the UI).
    let attached = 0;
    // Assigned synchronously by the Promise executor below before any use.
    let resolveReady!: () => void;
    let rejectReady!: (reason: unknown) => void;
    aiListenersAttached = false;
    aiListenersReady = new Promise<void>((resolve, reject) => {
      resolveReady = resolve;
      rejectReady = reject;
    });
    // Keep a rejected gate from surfacing as an unhandled rejection when no run
    // is awaiting it; a run that *does* await sees the rejection on its own.
    aiListenersReady.catch(() => {});
    const SUBSCRIPTION_COUNT = 5;
    const markAttached = (): void => {
      attached += 1;
      if (attached === SUBSCRIPTION_COUNT) {
        aiListenersAttached = true;
        resolveReady();
      }
    };
    const markFailed = (): void => {
      rejectReady(new Error('ai event listener failed to attach'));
    };
    const unsubscribers = [
      subscribe<AiDeltaEvent>(
        TAURI_EVENTS.aiDelta,
        (payload) => routeAiEvent({ kind: 'delta', payload }),
        markAttached,
        markFailed,
      ),
      subscribe<AiReplaceEvent>(
        TAURI_EVENTS.aiReplace,
        (payload) => routeAiEvent({ kind: 'replace', payload }),
        markAttached,
        markFailed,
      ),
      subscribe<AiDoneEvent>(
        TAURI_EVENTS.aiDone,
        (payload) => routeAiEvent({ kind: 'done', payload }),
        markAttached,
        markFailed,
      ),
      subscribe<AiErrorEvent>(
        TAURI_EVENTS.aiError,
        (payload) => routeAiEvent({ kind: 'error', payload }),
        markAttached,
        markFailed,
      ),
      subscribe<{ requestId: string }>(
        TAURI_EVENTS.aiCancelled,
        (payload) => routeAiEvent({ kind: 'cancelled', payload }),
        markAttached,
        markFailed,
      ),
    ];
    return () => {
      // Unblock any run still awaiting this gate — it bails on its `runToken`
      // check, since closing/re-targeting bumps the token via `resetRun` — then
      // drop back to the resolved default so the next open re-arms a fresh
      // pending gate.
      resolveReady();
      aiListenersAttached = true;
      aiListenersReady = Promise.resolve();
      for (const unsub of unsubscribers) unsub();
    };
  });

  // Focus follows the view: the first runnable action when the menu shows,
  // the work view itself when it takes over (unless a form inside it has
  // already taken the focus), so the keydown handler below always owns the
  // keyboard.
  $effect(() => {
    if (!open) return;
    const inWork = working;
    void panelEl;
    void (async () => {
      await tick();
      if (!open || !panelEl?.isConnected) return;
      if (!inWork) focusMenu();
      else if (!panelEl.contains(document.activeElement)) panelEl.focus();
    })();
  });

  // A press outside the floating menu dismisses it, like any popover. The
  // footer's actions button toggles the menu itself, so its press is left to
  // its own click.
  const dismissOnOutsidePress = (event: PointerEvent): void => {
    const el = event.target;
    if (!(el instanceof Node) || panelEl?.contains(el)) return;
    if (el instanceof Element && el.closest('[data-testid="status-open-actions"]')) return;
    onClose();
  };
  $effect(() => {
    if (!open || working) return;
    window.addEventListener('pointerdown', dismissOnOutsidePress, true);
    return () => window.removeEventListener('pointerdown', dismissOnOutsidePress, true);
  });

  // Starting an AI stream disables the action button that launched it, so focus
  // would otherwise land on a disabled control (or <body>) and route Escape
  // past the panel (to the palette's window handler) instead of into our
  // cancel logic. Pull focus back to the panel when a stream begins so it
  // keeps owning the keyboard. Gated on `aiStreaming` (not `busy`) so quick
  // sub-150ms runs don't yank focus on every click.
  $effect(() => {
    if (aiStreaming && panelEl) {
      panelEl.focus();
    }
  });

  // Cancel any in-flight timers on destroy so they don't fire a state write
  // into a component that no longer has a consumer.
  $effect(() => {
    return () => {
      runToken += 1;
      if (copyFlashTimer !== undefined) clearTimeout(copyFlashTimer);
      if (saveFlashTimer !== undefined) clearTimeout(saveFlashTimer);
      if (updateFlashTimer !== undefined) clearTimeout(updateFlashTimer);
      if (quickRunningTimer !== undefined) clearTimeout(quickRunningTimer);
      if (doneFlashTimer !== undefined) clearTimeout(doneFlashTimer);
    };
  });
</script>

{#snippet runPanel()}
  <ActionRunPanel
    {phase}
    text={workText}
    streaming={aiStreaming}
    {runningLabel}
    errorMessage={runError}
    {doneFlash}
    labels={{
      result: t.actionMenu.resultTitle,
      copy: t.actionMenu.copyResult,
      copied: t.actionMenu.copied,
      save: t.actionMenu.saveResult,
      saved: t.actionMenu.saved,
      cancel: t.actionMenu.aiCancel,
      done: t.actionMenu.done,
      previousResult: t.actionMenu.previousResult,
      paste: t.actionMenu.pasteResult,
      edit: t.actionMenu.editResult,
      editorLabel: t.actionMenu.editorLabel,
      update: t.actionMenu.updateEntry,
      updated: t.actionMenu.updated,
    }}
    {restored}
    {editing}
    canUpdate={editing && editedEntryId !== undefined && editedEntryId === target?.id}
    {updateOk}
    {updating}
    onStartEdit={() => void startEditResult()}
    onEditText={editText}
    onEditorClipboard={routeEditorClipboard}
    onUpdate={() => void updateEntry()}
    {copyOk}
    {saveOk}
    {saving}
    canSave={isTauri()}
    offerSave={!filledOutput}
    canPaste={isTauri()}
    onCopy={() => void copyResult()}
    onPaste={() => void pasteResult()}
    onSave={() => void saveResult()}
    onCancel={cancelAi}
  />
{/snippet}

{#if open}
  <!-- Two surfaces of one non-modal task, never a separate window: the
       palette's focus, paste target and session stay as they are. The menu is
       a popover over the palette's lower right, so the list and the preview
       stay in sight; the work view covers the palette while an action has
       something to show, and Escape or its back button returns to the menu.
       `role="dialog"` without `aria-modal` marks either as a labelled,
       Escape-dismissible surface. While focused it owns the keyboard
       (keydowns are stopped before the palette's window handler) so the
       palette's shortcuts don't fire underneath it. -->
  <div
    class={working ? 'action-work' : 'action-menu'}
    data-testid="action-inspector"
    data-view={working ? 'work' : 'menu'}
    role="dialog"
    aria-labelledby={working ? 'action-inspector-title' : undefined}
    aria-label={working ? undefined : t.actionMenu.title}
    tabindex="-1"
    bind:this={panelEl}
    onkeydown={(e) => {
      // The open-actions chord pressed while the inspector holds focus toggles
      // it closed. Swallow it so the window-level handler can't re-open it on
      // the same keystroke, and dismiss outright: closing cancels any in-flight
      // run (via the `open` effect), unlike Escape which steps back one level.
      // A key an editor inside already handled (a template form's fill chord)
      // or one still composing in an IME is not the toggle.
      if (!e.defaultPrevented && !isImeComposing(e) && matchesToggle?.(e)) {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      // A cursor key from Settings steps the menu even when it is built on
      // Escape or Tab (Ctrl+Esc, Ctrl+Tab), as it does in the other menus.
      if (!working && menuStepChord(e, currentPaletteBindings()) && onMenuKeydown(e)) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (e.key === 'Escape') {
        e.stopPropagation();
        onEscape();
        return;
      }
      if (e.key === 'Tab') trapTab(e);
      else if (!working && onMenuKeydown(e)) e.preventDefault();
      e.stopPropagation();
    }}
  >
    {#if working}
      <header class="work-head">
        <button
          type="button"
          class="head-tool"
          data-testid="action-back"
          aria-label={t.actionMenu.back}
          onclick={backToMenu}><Icon name="back" size={17} /></button
        >
        <span id="action-inspector-title" class="work-title"
          >{activeLabel ?? t.actionMenu.title}</span
        >
        <button
          type="button"
          class="head-tool close"
          aria-label={t.actionMenu.close}
          onclick={onClose}><Icon name="close" size={16} /></button
        >
      </header>

      <div class="work-body" class:split={showSource}>
        {#if showSource && target}
          <section class="source" data-testid="action-source" aria-label={t.actionMenu.original}>
            <h3 class="pane-title">
              {t.actionMenu.original}
              {#if sourcePartial}<span class="partial" data-testid="action-source-partial"
                  >{t.actionMenu.originalPartial}</span
                >{/if}
            </h3>
            {#if target.kind === 'image'}
              <div class="source-image">
                <EntryThumbnail
                  entryId={target.id}
                  alt=""
                  variant="preview"
                  testId="action-source-image"
                />
              </div>
            {:else}
              <pre class="source-text">{sourceText ?? target.preview}</pre>
            {/if}
          </section>
        {/if}

        <div class="work-main">
          {#if !showSource}
            <CompactPreview item={target} compact />
          {/if}

          {#if copyError !== undefined}
            <p class="result-error" role="alert">{t.actionMenu.copyFailed} {copyError}</p>
          {/if}
          {#if saveError !== undefined}
            <p class="result-error" role="alert">{t.actionMenu.saveFailed} {saveError}</p>
          {/if}
          {#if pasteError !== undefined}
            <p class="result-error" role="alert">{t.actionMenu.pasteFailed} {pasteError}</p>
          {/if}
          {#if updateError !== undefined}
            <p class="result-error" role="alert">{t.actionMenu.updateFailed} {updateError}</p>
          {/if}

          {#if naming && target}
            {#key target.id}
              <EntryLabelForm
                initial={namingLabel}
                labels={t.actionMenu.nameForm}
                busy={namingBusy}
                errorMessage={namingError}
                onSave={(name, aliases) => void submitName(name, aliases)}
                onRemove={() => void submitName(null, [])}
                onCancel={() => (naming = false)}
              />
            {/key}
          {/if}

          {#if filling && target}
            {#key target.id}
              <TemplateFillForm
                fields={filling.fields}
                labels={t.actionMenu.fillForm}
                errorMessage={fillError}
                onFill={submitFill}
                onChange={() => (fillError = undefined)}
                onCancel={cancelFill}
              />
            {/key}
          {/if}

          {@render runPanel()}
        </div>
      </div>
    {:else}
      <div class="menu-list">
        <ActionPicker items={menuItems} aiBadge={t.actionMenu.aiBadge} />
      </div>
      {#if aiUnavailableReason}
        <p class="ai-reason" data-testid="actions-ai-reason">{aiUnavailableReason}</p>
      {/if}
      {#if !isTauri()}
        <p class="hint">{t.actionMenu.tauriRequired}</p>
      {/if}
    {/if}
  </div>
{/if}

<style>
  /* The menu: a popover in the palette's lower right, free to cover the
     footer and the search field's end while it is open, so a dozen actions
     fit without scrolling. */
  .action-menu {
    position: absolute;
    right: 12px;
    bottom: 12px;
    z-index: 30;
    display: flex;
    flex-direction: column;
    width: 330px;
    max-width: calc(100% - 24px);
    max-height: calc(100% - 24px);
    overflow: hidden;
    border: 1px solid var(--palette-frame-border, rgba(255, 255, 255, 0.12));
    border-radius: 12px;
    background: var(--palette-pane-bg, #202125);
    color: var(--fg, #f5f5f5);
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.38);
  }
  .menu-list {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: 0.375rem;
  }
  .action-menu .ai-reason,
  .action-menu .hint {
    padding: 0.5rem 0.875rem 0.625rem;
    border-top: 1px solid var(--palette-divider, rgba(255, 255, 255, 0.08));
  }

  /* The work view: the whole palette, until Escape or Back. */
  .action-work {
    position: absolute;
    inset: 0;
    z-index: 30;
    display: flex;
    flex-direction: column;
    background: var(--palette-bg, #191a1d);
    color: var(--fg, #f5f5f5);
  }
  .work-head {
    display: flex;
    flex: none;
    align-items: center;
    gap: 0.5rem;
    height: 58px;
    padding: 0 0.75rem;
    border-bottom: 1px solid var(--palette-divider, rgba(255, 255, 255, 0.08));
  }
  .work-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-size: 15px;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .head-tool {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    cursor: pointer;
  }
  .head-tool:hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
    color: var(--fg, #f5f5f5);
  }
  .head-tool:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .work-body {
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .source {
    display: flex;
    flex: 1 1 50%;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
    padding: 1rem;
    border-right: 1px solid var(--palette-divider, rgba(255, 255, 255, 0.08));
    background: var(--palette-pane-bg, #202125);
  }
  .pane-title {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 12px;
    font-weight: 600;
  }
  .partial {
    font-weight: 400;
  }
  .source-text {
    flex: 1;
    min-height: 0;
    margin: 0;
    overflow: auto;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 13px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .source-image {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .work-main {
    display: flex;
    flex: 1 1 50%;
    flex-direction: column;
    gap: 0.625rem;
    min-width: 0;
    min-height: 0;
    padding: 1rem;
    overflow: hidden;
  }
  .action-work:focus,
  .action-menu:focus {
    outline: none;
  }
  .ai-reason {
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 12px;
  }
  .result-error {
    flex: none;
    max-height: 5rem;
    overflow: auto;
    margin: 0;
    padding: 0.5rem 0.7rem;
    border-radius: 6px;
    background: color-mix(in srgb, var(--danger, #f87171) 14%, transparent);
    color: var(--danger, #f87171);
    font-size: 0.8125rem;
    overflow-wrap: anywhere;
  }
  .hint {
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 12px;
  }
</style>
