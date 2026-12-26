<script lang="ts">
  import { tick, untrack } from 'svelte';

  import { codeLanguageName } from '../lib/codeLanguage';
  import { parseHexColor } from '../lib/colorCode';
  import { formatByteCount, formatRelativeTime } from '../lib/formatting';
  import { matchRanges } from '../lib/highlightQuery';
  import { messages } from '../lib/i18n/index.svelte';
  import { isImeComposing, yieldsToControlActivation } from '../lib/keybindings';
  import type { Binding } from '../lib/keybindings';
  import { privacyOutcome } from '../lib/privacyOutcome';
  import { primaryRankReason, rankReasonLabel, rankReasonLabels } from '../lib/rankReason';
  import { additionalClipboardCategories, hasAccompanyingImage } from '../lib/representations';
  import { offersSourceAppIcon } from '../lib/sourceAppIcon';
  import { templateFieldNames } from '../lib/templateFields';
  import { clearTextSelectionIn } from '../lib/textSelection';
  import { tooltip } from '../lib/tooltip.svelte';
  import type { DirectAction, EntryPreviewDto, SearchResultDto } from '../lib/types';
  import { capabilitiesState } from '../stores/capabilities.svelte';
  import { kindLabel } from './filterLabels';
  import HighlightedText from './HighlightedText.svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import PreviewBodyFileList from './PreviewBodyFileList.svelte';
  import PreviewBodyImage from './PreviewBodyImage.svelte';
  import PreviewBodyText from './PreviewBodyText.svelte';
  import PreviewBodyUrl from './PreviewBodyUrl.svelte';
  import PreviewUrlConfirmDialog from './PreviewUrlConfirmDialog.svelte';
  import SelectionCount from './SelectionCount.svelte';
  import SourceAppIcon from './SourceAppIcon.svelte';

  // Renderer-side mirror of the backend `URL_SCHEME_ALLOWLIST`. The
  // `open_url_external` command re-validates this server-side so a
  // forged invoke can't escape — keeping the list here lets us hide
  // the trigger entirely when the user couldn't act on it anyway.
  const URL_OPEN_SCHEMES = new Set(['https', 'http']);

  // `image/png` → `PNG`. Strip the `+xml` / `+json` structured-syntax suffix
  // so `image/svg+xml` renders as `SVG`. Used by the head summary chip.
  const formatImageMime = (mime: string | null | undefined): string | null => {
    if (!mime) return null;
    const slash = mime.indexOf('/');
    let subtype = slash < 0 ? mime : mime.slice(slash + 1);
    const plus = subtype.indexOf('+');
    if (plus > 0) subtype = subtype.slice(0, plus);
    if (!subtype) return null;
    return subtype.toUpperCase();
  };

  type Props = {
    item: SearchResultDto | undefined;
    preview: EntryPreviewDto | undefined;
    loading: boolean;
    errorMessage: string | undefined;
    expanded?: boolean;
    // A palette showing only a few rows: the footer details step aside and the
    // padding tightens so the body gets the little height there is.
    tight?: boolean;
    expandedLoading?: boolean;
    expandedErrorMessage?: string | undefined;
    // Loads the whole body of a truncated preview. The palette also opens the
    // full-width preview for it, so the button works from the side pane too.
    onExpandBody?: (entryId: string) => void;
    // Re-fetches a preview whose fetch failed.
    onRetry?: () => void;
    // Copies the previewed entry without pasting it, whatever the auto-paste
    // setting, and leaves the palette open; resolves to whether it landed.
    // Omitted (so the header button is hidden) while rows are multi-selected,
    // where a single-entry copy would be ambiguous.
    onCopy?: ((entryId: string) => Promise<boolean>) | undefined;
    // Toggles the full-width preview from the header.
    onToggleExpand?: (() => void) | undefined;
    // Opens the action panel straight into editing this entry, or filling in
    // a named pin's fields. Omitted while rows are multi-selected.
    onEdit?: ((action: DirectAction) => void) | undefined;
    // Bindable: true while a plain Enter in the expanded preview will open
    // the URL, so the palette can stand down its Enter-to-paste binding and
    // the two handlers don't both fire on the same keystroke.
    enterOpensUrl?: boolean;
    // Bindable: true while the open-URL confirm dialog is up, so the palette
    // can stand its whole keyboard down behind the modal.
    urlConfirmOpen?: boolean;
    // The query the visible results were produced for (searchState.appliedQuery),
    // forwarded to the text body so the preview marks the same hits as the row.
    query?: string | undefined;
    // Resolved palette key bindings, forwarded to the image body so its zoom
    // chord yields to any palette action mapped onto the same keys.
    bindings?: readonly Binding[] | undefined;
  };

  let {
    item,
    preview,
    loading,
    errorMessage,
    expanded = false,
    tight = false,
    expandedLoading = false,
    expandedErrorMessage = undefined,
    onExpandBody,
    onRetry,
    onCopy,
    onToggleExpand,
    onEdit,
    enterOpensUrl = $bindable(false),
    urlConfirmOpen = $bindable(false),
    query,
    bindings,
  }: Props = $props();
  const t = $derived(messages());
  const bodyText = $derived(preview?.previewText ?? item?.preview ?? '');
  // Coarse, user-facing categories of the extra formats the clip kept beyond
  // its primary kind (e.g. a file list that also carried an image + text).
  // Surfaced in the resting footer when present (informational, not a paste-
  // picker affordance); empty when nothing rides along the primary.
  const additionalData = $derived(additionalClipboardCategories(item?.representationSummary));
  // Localised "why it matched" list, e.g. "Exact, Recent". Falls back to the
  // em-dash placeholder when a result somehow carries no reasons.
  const rankLabel = $derived(
    item ? rankReasonLabels(item.rankReasons, t.rankReason).join(', ') : '',
  );

  // Strongest match reason for a search hit (undefined for the recent
  // listing). Result rows drop their reason chip while this pane is showing,
  // so it rests here next to the source app.
  const matchLabel = $derived.by((): string | undefined => {
    const reason = item ? primaryRankReason(item.rankReasons) : undefined;
    return reason !== undefined ? rankReasonLabel(reason, t.rankReason) : undefined;
  });

  // The consequence of the entry's sensitivity (masked preview, hidden
  // content, no paste), explained in words under the header.
  const privacy = $derived(item ? privacyOutcome(item.sensitivity, t.privacyOutcome) : undefined);

  // Host platform for the expanded image's keyboard zoom chord (Cmd on macOS,
  // Ctrl elsewhere); pinch / Ctrl-wheel / double-click need no platform input.
  const imagePlatform = $derived(capabilitiesState.capabilities?.platform);

  let detailsOpen = $state(false);
  const detailsId = $props.id();

  // Size summary in Details: kind-specific one-liner that surfaces lineCount /
  // byteCount / dimensions / domain / file count without ever leaking
  // sensitive body bytes.
  const summaryChip = $derived.by((): string | undefined => {
    if (!preview) return undefined;
    const body = preview.body;
    switch (body.type) {
      case 'text':
      case 'code':
      case 'richText':
      case 'unknown': {
        const lines = t.preview.summary.lines(preview.metadata.lineCount);
        const bytes = formatByteCount(preview.metadata.byteCount);
        return `${lines} · ${bytes}`;
      }
      case 'image': {
        return t.preview.summary.image({
          dimensions:
            body.width != null && body.height != null ? `${body.width}×${body.height}` : null,
          format: formatImageMime(body.mimeType ?? null),
          bytes: formatByteCount(body.byteCount),
        });
      }
      case 'fileList': {
        return t.preview.fileList.summary(body.entries.length, body.total);
      }
      case 'url': {
        // The dedicated URL layout already shows the host on its own row,
        // so the chip is redundant for URL kinds — leave it blank.
        return undefined;
      }
    }
  });

  // Truncation note: branch on the DTO's structured `truncation` so the
  // head+tail variant can spell out the elided byte count. Falls back to
  // the legacy boolean for older payloads that lack `truncation` (e.g.
  // tests or non-bundled IPC consumers).
  const truncationNote = $derived.by((): string | undefined => {
    if (!preview) return undefined;
    const truncation = preview.metadata.truncation;
    if (truncation) {
      switch (truncation.kind) {
        case 'none':
          return undefined;
        case 'headOnly': {
          const shown = formatByteCount(Math.max(0, preview.metadata.byteCount - elidedBytes()));
          const total = formatByteCount(preview.metadata.byteCount);
          return t.preview.truncation.headOnly({ shown, total });
        }
        case 'headAndTail': {
          const elided = formatByteCount(truncation.elidedBytes);
          return t.preview.truncation.headAndTail({ elided });
        }
      }
    }
    return preview.metadata.truncated ? t.preview.truncated : undefined;
  });

  // For the headOnly fallback we don't get an explicit elided count, so we
  // infer it from `byteCount` vs. the standard 128 KiB cap (best-effort).
  function elidedBytes(): number {
    if (!preview) return 0;
    const trunc = preview.metadata.truncation;
    if (trunc?.kind === 'headAndTail') return trunc.elidedBytes;
    if (trunc?.kind === 'headOnly') return Math.max(0, preview.metadata.byteCount - 128 * 1024);
    return 0;
  }

  const showElidedMatchWarning = $derived(preview?.metadata.elidedContainsMatch === true);

  // Expand button only shows for Public, text-bearing bodies that were
  // actually trimmed. Image / fileList expansions are out of scope (the
  // bodies are not text and the IPC returns a richer DTO that we don't
  // re-render here).
  const canExpandBody = $derived.by((): boolean => {
    if (!preview) return false;
    if (!preview.metadata.fullContentAvailable) return false;
    if (!preview.metadata.truncated) return false;
    const kind = preview.body.type;
    return kind === 'text' || kind === 'code' || kind === 'richText' || kind === 'unknown';
  });

  // URL-kind derived state. `urlBody` is `undefined` for non-URL bodies;
  // the template guards with `urlBody` so it never reaches the renderer
  // in that case.
  const urlBody = $derived(preview?.body.type === 'url' ? preview.body : undefined);
  // Gate the external-open trigger to Public + allowlisted-scheme URLs.
  // Backend re-checks this; the renderer keeps the hint and the button
  // hidden when the action would just bounce.
  const urlCanOpen = $derived.by((): boolean => {
    if (!urlBody) return false;
    if (item?.sensitivity !== 'Public') return false;
    const scheme = urlBody.scheme?.toLowerCase();
    return scheme !== undefined && URL_OPEN_SCHEMES.has(scheme);
  });
  // Body type used to decide which child component owns the body slot.
  // Computed once so the template stays readable.
  const bodyKind = $derived(preview?.body.type);
  const isCodeBody = $derived(bodyKind === 'code');
  // Fall back to `metadata.language` so older DTOs (or ones where the
  // body-level hint is missing) still drive syntax highlighting — matches
  // the pre-refactor source of truth.
  const codeLanguage = $derived(
    preview?.body.type === 'code'
      ? (preview.body.language ?? preview.metadata.language ?? null)
      : null,
  );

  // Header: the language for code, otherwise the backend's kind title, led
  // by the same glyph the result row uses for the kind.
  const HEAD_ICON: Record<string, IconName> = {
    text: 'text',
    url: 'link',
    code: 'code',
    image: 'image',
    fileList: 'file',
  };
  const headIcon = $derived<IconName>(item ? (HEAD_ICON[item.kind] ?? 'text') : 'text');
  // Always a localized kind (or the language name): the preview's title is
  // derived from the body, so it is neither a kind nor safe to repeat here.
  const headLabel = $derived(
    codeLanguageName(codeLanguage ?? item?.language) ??
      (item ? kindLabel(item.kind, t.palette.filters) : ''),
  );
  // A lone hex colour is shown as a large swatch with its value. Only for
  // bodies shown as is: a masked or hidden entry must not reveal its colour.
  const swatch = $derived(
    item?.kind === 'text' &&
      (bodyKind === undefined || bodyKind === 'text') &&
      (item.sensitivity === 'Public' || item.sensitivity === 'Unknown')
      ? parseHexColor(bodyText)
      : undefined,
  );
  // Blocked entries cannot be pasted or copied, so they get no copy button.
  const canCopy = $derived(onCopy !== undefined && item?.sensitivity !== 'Blocked');
  // Text and code whose body may be shown can be edited from the header; a
  // named pin with fields offers filling them in instead, its usual next
  // step. Masked bodies (secret, blocked) never get the button, so editing
  // cannot reveal them.
  const editAction = $derived.by((): DirectAction | undefined => {
    if (onEdit === undefined || item === undefined) return undefined;
    if (item.kind !== 'text' && item.kind !== 'code') return undefined;
    if (item.sensitivity !== 'Public' && item.sensitivity !== 'Unknown') return undefined;
    const namedPin = item.pinned && item.label !== undefined;
    return namedPin && templateFieldNames(bodyText).length > 0
      ? 'entry-fill-template'
      : 'entry-edit';
  });
  const editLabel = $derived(
    editAction === 'entry-fill-template' ? t.actionMenu.fillTemplate : t.actionMenu.editText,
  );
  // The palette stays open after a copy, so the button itself confirms it:
  // a check for a moment, for the entry that was copied only.
  const COPIED_FEEDBACK_MS = 1500;
  let copiedFor = $state<string | undefined>(undefined);
  let copiedTimer: number | undefined;
  const copied = $derived(item !== undefined && copiedFor === item.id);
  let unmounted = false;
  const copyPreviewed = async (id: string): Promise<void> => {
    // A copy that lands after the pane is gone has nothing left to confirm.
    if (!(await onCopy?.(id)) || unmounted) return;
    copiedFor = id;
    window.clearTimeout(copiedTimer);
    copiedTimer = window.setTimeout(() => (copiedFor = undefined), COPIED_FEEDBACK_MS);
  };
  $effect(() => () => {
    unmounted = true;
    window.clearTimeout(copiedTimer);
  });

  // Text recognized in an image body, joined line by line.
  const recognizedImageText = $derived(
    preview?.body.type === 'image' && preview.body.recognizedLines?.length
      ? preview.body.recognizedLines.map((line) => line.text).join('\n')
      : undefined,
  );

  // Search-match stepping for text and code bodies. The marks carry their
  // match ordinal (`data-match`), so stepping only has to scroll the first
  // piece of the target match into view; the body styles it as current. The
  // stepper appears when there is somewhere to step to: several matches, or a
  // single one in a body long enough to scroll past it.
  const textBodyShown = $derived(
    bodyKind !== 'url' && bodyKind !== 'image' && bodyKind !== 'fileList',
  );
  const matchCount = $derived(textBodyShown ? matchRanges(bodyText, query).length : 0);
  const LONG_BODY_LINES = 20;
  // A swatch shows the colour, not the text, so it has no marks to step to.
  const showMatchNav = $derived(
    swatch === undefined &&
      (matchCount > 1 ||
        (matchCount === 1 && (preview?.metadata.lineCount ?? 0) > LONG_BODY_LINES)),
  );
  let currentMatch = $state<number | undefined>(undefined);
  let bodyWrapEl: HTMLDivElement | undefined = $state();
  // A new body or query starts unstepped, scrolled so the first match is in
  // view: a match deep in a long body would otherwise sit below the fold with
  // only the stepper hinting it exists. Only the body's own scroller moves,
  // and only when the match is outside it, so a match near the top leaves the
  // body at its start. A slow refetch swaps the body for the loading state,
  // which resets its scroll, so the body coming back counts as new too.
  $effect(() => {
    void bodyText;
    void query;
    currentMatch = undefined;
    if (!loading && matchCount > 0) void revealFirstMatch();
  });
  // Marked text belongs to the body it was marked in. Another entry, the same
  // one masked, or a changed body is written into the same elements, where the
  // old range would mark text the user never chose. A new row object or preview
  // that says the same leaves the body, and the selection, alone.
  const itemId = $derived(item?.id);
  const itemSensitivity = $derived(item?.sensitivity);
  $effect(() => {
    void itemId;
    void itemSensitivity;
    void bodyText;
    clearTextSelectionIn(untrack(() => bodyWrapEl));
  });
  const revealFirstMatch = async (): Promise<void> => {
    await tick();
    const wrap = bodyWrapEl;
    const first = wrap?.querySelector<HTMLElement>('[data-match="0"]');
    if (!wrap || !first) return;
    const top =
      first.getBoundingClientRect().top - wrap.getBoundingClientRect().top + wrap.scrollTop;
    const visible =
      top >= wrap.scrollTop && top + first.offsetHeight <= wrap.scrollTop + wrap.clientHeight;
    if (!visible) wrap.scrollTop = Math.max(0, top - wrap.clientHeight / 3);
  };
  const stepMatch = async (step: 1 | -1): Promise<void> => {
    if (matchCount === 0) return;
    const from = currentMatch ?? (step === 1 ? -1 : 0);
    const next = (from + step + matchCount) % matchCount;
    currentMatch = next;
    await tick();
    bodyWrapEl
      ?.querySelector(`[data-match="${next}"]`)
      ?.scrollIntoView({ block: 'center', inline: 'nearest' });
  };

  // Confirm modal state. The renderer pops a curated dialog whose body
  // names the host so a renderer compromise can't silently re-direct
  // the user to an attacker URL while the dialog reads "example.com".
  let confirmOpenUrl = $state(false);
  // Matches the dialog's render condition below, so the palette sees exactly
  // whether the modal is on screen.
  const urlConfirmShown = $derived(
    confirmOpenUrl && urlBody !== undefined && preview !== undefined && urlCanOpen,
  );
  $effect(() => {
    urlConfirmOpen = urlConfirmShown;
  });

  // Enter-to-open owns the keystroke only inside the expanded preview, and
  // only for a plain Enter — modified Enter (paste-as-plain = ⌘⇧Enter,
  // copy = ⌘Enter) stays with the palette. Mirror that exact condition into
  // the bindable `enterOpensUrl` so the palette suppresses its own confirm
  // binding while we're the rightful Enter handler; otherwise both fire and
  // the URL opens *and* the entry pastes.
  $effect(() => {
    enterOpensUrl = expanded && urlCanOpen && !confirmOpenUrl;
  });
  // Attaches to `window` because the preview pane has no focused child by
  // default; the palette stands down its confirm binding (see
  // `enterOpensUrl`) so this window-scoped listener is the sole Enter
  // handler while expanded.
  const onUrlEnterKeydown = (event: KeyboardEvent): void => {
    if (event.key !== 'Enter') return;
    // The Enter that commits an IME 変換 belongs to the focused search input,
    // not to opening the previewed URL.
    if (isImeComposing(event)) return;
    if (yieldsToControlActivation(event)) return;
    // Leave modified Enter to the palette's copy / paste-as-plain bindings.
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    if (confirmOpenUrl) return;
    event.preventDefault();
    confirmOpenUrl = true;
  };
  $effect(() => {
    if (!expanded || !urlCanOpen) return;
    if (typeof window === 'undefined') return;
    window.addEventListener('keydown', onUrlEnterKeydown);
    return () => window.removeEventListener('keydown', onUrlEnterKeydown);
  });
</script>

<aside class="preview-pane" class:expanded class:tight>
  {#if item}
    <header class="head">
      <span class="head-label">
        <span class="head-glyph"><Icon name={headIcon} size={16} /></span>
        <span class="kind" data-testid="preview-kind">{headLabel}</span>
        <SelectionCount root={bodyWrapEl} />
      </span>
      <span class="head-right">
        {#if privacy && (item.sensitivity === 'Secret' || item.sensitivity === 'Blocked')}
          <!-- Resting privacy warning, mirroring the palette row's chip. The raw
               sensitivity value still lives in Details; the absence of this
               badge is deliberately not a "Public" claim. -->
          <span class="sens-badge" data-testid="preview-sensitivity" title={privacy.description}>
            {privacy.label}
          </span>
        {/if}
        {#if canCopy}
          <button
            type="button"
            class="head-tool"
            data-testid="preview-copy"
            class:copied
            aria-label={copied ? t.preview.copied : t.preview.copy}
            {@attach tooltip(() => (copied ? t.preview.copied : t.preview.copy))}
            onclick={() => void copyPreviewed(item.id)}
          >
            <Icon name={copied ? 'check' : 'copy'} size={17} />
          </button>
        {/if}
        {#if editAction}
          <button
            type="button"
            class="head-tool"
            data-testid="preview-edit"
            aria-label={editLabel}
            {@attach tooltip(() => editLabel)}
            onclick={() => editAction && onEdit?.(editAction)}
          >
            <Icon name={editAction === 'entry-fill-template' ? 'form' : 'edit'} size={16} />
          </button>
        {/if}
        {#if onToggleExpand}
          <button
            type="button"
            class="head-tool"
            data-testid="preview-expand"
            aria-label={t.settings.hotkeys.paletteActions['open-preview']}
            {@attach tooltip(() => t.settings.hotkeys.paletteActions['open-preview'])}
            aria-expanded={expanded}
            onclick={onToggleExpand}
          >
            <Icon name={expanded ? 'collapse' : 'expand'} size={16} />
          </button>
        {/if}
      </span>
    </header>
    {#if privacy}
      <p class="privacy-note" data-testid="preview-privacy">{privacy.description}</p>
    {/if}
    {#if showMatchNav && !loading && !errorMessage}
      <div class="match-nav" role="group" aria-label={t.preview.matches.label}>
        <span class="match-position" role="status" data-testid="preview-match-position">
          {currentMatch === undefined
            ? t.preview.matches.count(matchCount)
            : t.preview.matches.position(currentMatch + 1, matchCount)}
        </span>
        <button
          type="button"
          aria-label={t.preview.matches.previous}
          {@attach tooltip(() => t.preview.matches.previous)}
          onclick={() => void stepMatch(-1)}
        >
          ↑
        </button>
        <button
          type="button"
          aria-label={t.preview.matches.next}
          {@attach tooltip(() => t.preview.matches.next)}
          onclick={() => void stepMatch(1)}
        >
          ↓
        </button>
      </div>
    {/if}
    <div class="body-wrap" bind:this={bodyWrapEl}>
      {#if loading}
        <p class="state">{t.preview.loading}</p>
      {:else if errorMessage}
        <div class="state error" role="alert">
          <p>{errorMessage}</p>
          {#if onRetry}
            <button type="button" class="retry" onclick={onRetry}>{t.preview.retry}</button>
          {/if}
        </div>
      {:else if urlBody}
        <PreviewBodyUrl
          body={urlBody}
          canOpen={urlCanOpen}
          labels={{
            confirm: t.preview.url.confirm,
            punycodeBadge: t.preview.url.punycodeBadge,
            punycodeBadgeTitle: t.preview.url.punycodeBadgeTitle,
          }}
          onRequestOpen={() => {
            confirmOpenUrl = true;
          }}
        />
      {:else if preview && preview.body.type === 'image'}
        <PreviewBodyImage
          entryId={preview.id}
          body={preview.body}
          {expanded}
          altText={t.preview.image.alt}
          unavailableText={t.preview.image.unavailable}
          loadingText={t.preview.image.loading}
          platform={imagePlatform}
          {bindings}
          {query}
        />
        {#if !expanded && recognizedImageText}
          <!-- The recognized text sits under the picture as plain, selectable
               text, so part of it can be copied while looking at the image.
               It opens on its own when it holds the search match. -->
          <details
            class="image-text"
            data-testid="preview-image-text"
            open={matchRanges(recognizedImageText, query ?? '').length > 0}
          >
            <summary>{t.preview.image.recognizedText}</summary>
            <pre class="image-text-body"><HighlightedText
                text={recognizedImageText}
                {query}
              /></pre>
          </details>
        {/if}
      {:else if preview && preview.body.type === 'fileList'}
        <PreviewBodyFileList
          entries={preview.body.entries}
          total={preview.body.total}
          commonParentDisplay={preview.body.commonParentDisplay}
          inFolderLabel={t.preview.fileList.inFolder}
          moreFilesLabel={t.preview.fileList.moreFiles}
          locationLabel={t.preview.fileList.location}
          fileRowAria={t.preview.fileList.fileRowAria}
          entryId={preview.id}
          hasImage={hasAccompanyingImage(item.representationSummary)}
          thumbnailAlt={t.preview.fileList.thumbnailAlt}
        />
      {:else if swatch}
        <div class="swatch-body">
          <div class="swatch" data-testid="preview-swatch" style:background-color={swatch}></div>
          <p class="swatch-value">{swatch}</p>
        </div>
      {:else}
        <PreviewBodyText
          text={bodyText}
          language={codeLanguage}
          isCode={isCodeBody}
          {query}
          {currentMatch}
        />
      {/if}
    </div>
    {#if preview && truncationNote}
      <div class="truncation" data-testid="preview-truncation">
        <p class="note">{truncationNote}</p>
        {#if showElidedMatchWarning}
          <p class="note warn" role="status" data-testid="preview-elided-match">
            ⚠ {t.preview.truncation.elidedMatch}
          </p>
        {/if}
        {#if canExpandBody}
          <button
            type="button"
            class="expand"
            data-testid="preview-expand-button"
            disabled={expandedLoading}
            onclick={() => onExpandBody?.(preview.id)}
          >
            {expandedLoading ? t.preview.truncation.expanding : t.preview.truncation.expand}
          </button>
        {/if}
        {#if expandedErrorMessage}
          <p class="note error" role="alert">{expandedErrorMessage}</p>
        {/if}
      </div>
    {/if}
    <footer class="foot">
      {#if expanded && urlCanOpen}
        <p class="kbd-hint" data-testid="preview-url-open-hint">
          <kbd>Enter</kbd>
          {t.preview.url.openHint}
        </p>
      {/if}
      {#if matchLabel || additionalData.length > 0}
        <!-- Resting detail worth surfacing without opening Details: the
             strongest match reason for a search hit, and (when the clip kept
             more than its primary kind) the extra-format categories. The
             latter is informational — it reports what the clip carried, not
             that a paste-format picker will open (the ⇧⌘⏎ picker appears only
             for ≥2 pasteable formats). Raw diagnostics still fold away below. -->
        <dl class="primary">
          {#if matchLabel}
            <dt>{t.preview.fields.match}</dt>
            <dd data-testid="preview-match">{matchLabel}</dd>
          {/if}
          {#if additionalData.length > 0}
            <dt>{t.preview.additionalData}</dt>
            <dd>
              {additionalData.map((category) => t.preview.clipboardCategory[category]).join(', ')}
            </dd>
          {/if}
        </dl>
      {/if}
      <!-- The technical fields (id / sensitivity / size / rank) are opened
           from the button at the end of the provenance row, so the resting
           pane shows only the body, where it came from and when. Kept in the
           DOM while closed so it can be referenced by the button. -->
      <div class="details" id={detailsId} data-testid="preview-details" hidden={!detailsOpen}>
        <dl>
          <dt>{t.preview.fields.id}</dt>
          <dd>{item.id}</dd>
          <dt>{t.preview.fields.sensitivity}</dt>
          <dd>{item.sensitivity}</dd>
          <dt>{t.preview.fields.size}</dt>
          <dd data-testid="preview-summary">
            {summaryChip ?? (preview ? formatByteCount(preview.metadata.byteCount) : '')}
          </dd>
          <dt>{t.preview.fields.rank}</dt>
          <dd>{rankLabel || t.preview.none}</dd>
        </dl>
      </div>
      <!-- Where the entry came from and when, pinned to the bottom of the pane
           so it sits in the same place whatever the body's length. -->
      <div class="provenance" data-testid="preview-provenance">
        <span class="source">
          {#if offersSourceAppIcon(item, capabilitiesState.capabilities?.platform)}
            <SourceAppIcon entryId={item.id} source={item.sourceAppName} size={16} />
          {/if}
          <span class="source-name">{item.sourceAppName ?? ''}</span>
        </span>
        <span class="time">{formatRelativeTime(item.createdAt)}</span>
        <button
          type="button"
          class="head-tool details-toggle"
          data-testid="preview-details-toggle"
          aria-label={t.preview.details}
          {@attach tooltip(() => t.preview.details)}
          aria-expanded={detailsOpen}
          aria-controls={detailsId}
          onclick={() => (detailsOpen = !detailsOpen)}
        >
          <Icon name="info" size={15} />
        </button>
      </div>
    </footer>
  {:else}
    <p class="empty">{t.preview.empty}</p>
  {/if}
  {#if urlConfirmShown && urlBody && preview}
    <PreviewUrlConfirmDialog
      entryId={preview.id}
      body={urlBody}
      labels={{
        title: t.preview.url.confirmTitle,
        description: t.preview.url.confirmDescription,
        hostLabel: t.preview.url.confirmHostLabel,
        cancel: t.preview.url.cancel,
        confirm: t.preview.url.confirm,
        openFailed: t.preview.url.openFailed,
      }}
      onClose={() => {
        confirmOpenUrl = false;
      }}
    />
  {/if}
</aside>

<style>
  .preview-pane {
    /* Chrome (headings, notes, buttons) keeps the arrow and is not
       selectable; only the bodies below opt back in. */
    cursor: default;
    user-select: none;
    -webkit-user-select: none;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    /* The list keeps the larger share (52%) since it is where the entry is
       found; the pane takes the rest, ~355px in the default 740px window and
       never under 260px at the 680px two-column threshold. */
    flex: 0 0 48%;
    min-width: 260px;
    padding: 1rem 1.1rem;
    border-left: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    background: var(--palette-pane-bg, var(--bg-elevated, rgba(255, 255, 255, 0.02)));
    min-height: 0;
    overflow: hidden;
  }
  .preview-pane.expanded {
    border-left: none;
  }
  .preview-pane.tight:not(.expanded) {
    gap: 0.35rem;
    padding: 0.5rem 0.9rem;
  }
  .preview-pane.tight:not(.expanded) .foot {
    display: none;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    min-height: 30px;
    color: var(--fg, #f5f5f5);
    font-size: 14px;
  }
  .head-label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }
  .head-glyph {
    display: flex;
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .kind {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .head-tool {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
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
  .head-tool.copied,
  .head-tool.copied:hover {
    color: var(--palette-live, #80bd9e);
  }
  .head-right {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }
  .sens-badge {
    /* Resting privacy warning. Mirrors the palette row's Secret/Blocked cue but
       reads as a small bordered chip in the preview header (which already
       uppercases its text). */
    padding: 0.05rem 0.35rem;
    border: 1px solid color-mix(in srgb, var(--warning, #f59e0b) 45%, transparent);
    border-radius: 4px;
    color: var(--warning, #f59e0b);
    font-size: 0.65rem;
    letter-spacing: 0.04em;
  }
  .privacy-note {
    margin: 0;
    padding: 0 0.75rem 0.4rem;
    color: var(--warning, #f59e0b);
    font-size: 0.75rem;
    line-height: 1.4;
  }
  /* The body sits straight on the pane, aligned with the header, rather than
     in a card of its own: a short entry leaves the space below it empty. */
  .body-wrap {
    flex: 1;
    min-height: 0;
    overflow: auto;
    margin: 0 -0.5rem;
  }
  .body-wrap :global(.body) {
    font-size: 14px;
    line-height: 1.5;
  }
  .body-wrap :global(.body.prose) {
    font-size: 15px;
    line-height: 1.5;
  }
  .swatch-body {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.5rem;
  }
  .swatch {
    width: 100%;
    height: 7.5rem;
    border-radius: 10px;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.16);
  }
  .swatch-value {
    /* Text the user may select shows the text cursor over its whole box. */
    cursor: text;
    user-select: text;
    -webkit-user-select: text;
    margin: 0;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 15px;
  }
  .provenance {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 22px;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.72));
    font-size: 13px;
  }
  .provenance .source {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    min-width: 0;
  }
  .provenance .source-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .provenance .time {
    flex: none;
    margin-left: auto;
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .state,
  .note {
    margin: 0;
    padding: 0.75rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.8125rem;
  }
  .state.error,
  .note.error {
    color: var(--danger, #f87171);
  }
  .note {
    padding: 0;
  }
  .note.warn {
    color: var(--warn, #f5c97b);
  }
  .truncation {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .state.error p {
    margin: 0 0 0.5rem;
  }
  .image-text {
    margin: 0.5rem 0.25rem 0.25rem;
    font-size: 0.8125rem;
  }
  .image-text summary {
    color: var(--muted, rgba(255, 255, 255, 0.6));
    cursor: pointer;
  }
  .image-text-body {
    margin: 0.35rem 0 0;
    white-space: pre-wrap;
    word-break: break-word;
    cursor: text;
    user-select: text;
    -webkit-user-select: text;
  }
  .match-nav {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0 0.75rem 0.25rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.75rem;
  }
  .match-position {
    margin-right: 0.25rem;
    font-variant-numeric: tabular-nums;
  }
  .match-nav button,
  .retry,
  .truncation .expand {
    padding: 0.25rem 0.6rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
    border-radius: 4px;
    background: transparent;
    color: var(--fg, #f5f5f5);
    font: inherit;
    font-size: 0.75rem;
    cursor: pointer;
  }
  .match-nav button {
    padding: 0.1rem 0.45rem;
  }
  .match-nav button:focus-visible,
  .retry:focus-visible,
  .truncation .expand:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .truncation .expand {
    align-self: flex-start;
  }
  .truncation .expand:disabled {
    opacity: 0.5;
    cursor: progress;
  }
  .truncation .expand:hover:not(:disabled) {
    background: var(--bg-elevated, rgba(255, 255, 255, 0.05));
  }
  .foot {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .foot dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 0.25rem 0.75rem;
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 0.75rem;
  }
  .foot dt {
    color: var(--muted, rgba(255, 255, 255, 0.4));
  }
  .foot dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .details-toggle {
    flex: none;
    width: 24px;
    height: 24px;
  }
  .empty {
    color: var(--muted, rgba(255, 255, 255, 0.4));
    font-size: 0.875rem;
  }
  .kbd-hint {
    margin: 0 0 0.25rem;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 0.75rem;
  }
  .kbd-hint kbd {
    margin-right: 0.35em;
    padding: 0.05rem 0.3rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.16));
    border-radius: 3px;
    background: var(--bg-elevated, rgba(255, 255, 255, 0.06));
    font-family: inherit;
    font-size: 0.7rem;
  }
</style>
