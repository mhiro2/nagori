# Desktop app

The Tauri command layer, the Svelte frontend, and the tray, hotkeys, updater and other shell integration.

## Tauri boundary and frontend

**Command layer (`apps/desktop/src-tauri`).** Tauri commands are thin:
deserialize → call `NagoriRuntime` → serialize a DTO. Direct SQL,
ranking, or AI logic in a `#[tauri::command]` is a regression.

```rust
#[tauri::command]
async fn search_clipboard(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchResultDto>, CommandError> {
    state.runtime.search(query.into()).await.map_err(Into::into)
}
```

**Window / shell exception.** Two narrow categories of platform call
**do** live in the command layer because they coordinate desktop
focus, not domain logic:

- `state.window.activate_app(bundle_id)` (via the
  `WindowBehavior` trait) — reactivates the app that was frontmost
  before the palette stole focus, so Cmd+V lands in the right window.
  The palette-confirm path runs this **regardless of the `auto_paste`
  setting**: with auto-paste on, focus must return before the synthesised
  Cmd+V; with auto-paste off, every palette output format leaves the user to
  paste manually, and restoring focus means their next Cmd+V hits the source
  window without first clicking to re-activate it. Linux Wayland captures no
  frontmost handle, so this is a no-op there and the compositor's own post-hide
  focus handoff returns focus to the source surface.

Both are deliberately scoped to UI focus / shell integration and do
not duplicate runtime logic.

**Frontend layout** (`apps/desktop/src/app/components/`):

- `Palette.svelte` — top-level container. Stacks `SearchBox` (with the
  `FilterMenu` trigger and a settings button at the field's trailing edge) →
  `FilterChips` → (`ResultList` + `PreviewPane`) → `StatusBar`. The window
  is transparent and undecorated, so the palette draws its own rounded,
  hairline-edged frame over an opaque surface; its `--palette-*` colour tokens
  (one set per theme in `app.css`) are remapped onto the shared tokens for the
  palette subtree only, leaving the Settings window's look alone. The action
  menu (`ActionInspector.svelte`) floats over the palette rather than taking
  a column, and its work view covers the whole frame, so the list and the
  preview stay as they were underneath. The selection is an index into
  the result list, so each result set decides where the cursor lands
  (`searchQuery.svelte.ts`): a new query starts at the top, while a same-query
  refresh — a background capture's `clipboard_changed`, a pin toggle, a
  delete, a filter change — keeps the cursor on the selected entry by id (or
  on its neighbour at the same position when that entry left the list). A
  capture landing mid-browse therefore can't swap the target of the next
  Enter, the preview, or the inspector for the newest entry. Palette
  bindings are resolved by a window-level keydown listener, so a chord that
  doubles as a text-editing gesture is left to the search box while it holds
  text (`yieldsToTextField` in `keybindings.ts`): the word-delete chords
  (Ctrl+Backspace / Ctrl+Delete on Windows/Linux — where the primary-modifier
  swap turns the ⌘⌫ delete into Ctrl+Backspace — and ⌥⌫ on macOS) and
  Home / End. From an empty query they fire their palette actions as usual,
  and an auto-repeated deletion chord never does, so holding Ctrl+Backspace
  to wipe the query cannot roll on into deleting entries. ⌘⌫ on macOS stays
  a palette chord even while typing, matching the Finder / Maccy convention.
  The defaults live in one table (`PALETTE_BINDINGS`); an entry with a `slot`
  is the one binding a `paletteHotkeys` setting stands for (`buildBindings`):
  an absent setting keeps it, an empty string switches it off, any other
  value replaces it. Entries without a slot are fixed, so the "Next item" /
  "Previous item" settings change only the extra cursor keys (Ctrl+N /
  Ctrl+P, shipped on macOS only because Ctrl+P is the pin chord elsewhere)
  and ↑↓ always move the cursor. Settings refuses a value whose chord —
  resolved per platform, so `CmdOrCtrl+P` and `Ctrl+P` are one chord off
  macOS — another binding or a global shortcut already holds, or that types
  into the search field
  (`paletteHotkeyProblem`), names the holder, and changes nothing else; a
  return to the default is checked the same way, and switching a key off
  frees it for a swap. `validate_for_save` refuses the same shapes among the
  stored values. A stored collision (a value saved before a newer default
  took its key, or one edited by hand) still loads: a user value takes over
  a modified default as it did when saved, two user values on one chord are
  both left unbound, the unmodified fixed keys (arrows, Home / End, Enter,
  Escape) always win, a stored key that types into the search field stays
  unbound, and Settings notes the problem under each setting involved. The open menus step with the same `select-next` / `select-prev`
  bindings (`menuStepChord`), so a changed cursor key works there too.
  Plain Enter / Space on a focused native control belong to that control
  (`yieldsToControlActivation`), so activating a filter, disclosure, or settings
  button cannot also confirm a result. The search input and enabled result
  options retain palette confirmation; Space confirms a focused result without
  consuming spaces typed into search. During multi-selection a plain row click
  clears the group and selects the clicked row without executing it; confirm
  pastes the joined selection (`paste_entries_combined`, through the same
  hide → restore-focus → auto-paste path as a single entry) and copy copies
  it. Both join in the order and with the separator the combined preview
  sets (`stores/combine.svelte.ts`). Shift+↑/↓
  (`multi-extend-next` / `multi-extend-prev`) grows or shrinks a contiguous
  range from the cursor (`extendMultiSelect`). Every way of growing the
  selection stops at `MAX_MULTI_SELECTION` (100, mirroring
  `MAX_COMBINED_COPY_ENTRIES`): select-all takes the first rows, a range fills
  from its anchor, a toggle or range step past it is refused, and the footer
  says the limit was reached. The range is held by entry id —
  anchor, moving end, and the selection that existed before it started, which
  always survives shrinking. Any other selection change, plain navigation
  (arrows, Home / End, hovering onto another row), showing the palette again,
  or a new result set
  (`reconcileMultiSelect`) ends the range, and the next press anchors afresh at
  the cursor. An auto-repeated press never starts a range, so holding the chord
  while a capture lands stops instead of sweeping the new row in. The chord does
  nothing while the expanded preview hides the list, and, like Home / End, it
  belongs to the search box's text selection while the query holds text
  (`targetHoldsText`, checked after the chord resolved to the range, so a user
  remap of Shift+↑/↓ still fires there).
- `SearchEmptyState.svelte` — replaces an empty result list with distinct
  loading, search-error, no-query-match, no-filter-match, paused-capture, and
  first-capture guidance. Search errors offer retry; query/filter misses offer
  one reset that clears both the query and filters and returns focus to search.
  Loading and guidance use
  `role="status"`, while a settled error uses `role="alert"`.
- `FilterMenu.svelte` — one trigger at the search field's trailing edge
  opens a panel holding every filter, so the resting palette spends no row on
  them. Filters compose freely: a single-select date window (*Today* /
  *Yesterday* / *Last 7 days* / *Last 30 days*, re-clicking the active one
  clears it), multi-select content kinds (*Text* / *URL* / *Code* / *Image* /
  *Files*, each mapping to one `ContentKind`), a single-select source app, and
  a *Pinned* toggle. Choosing the source-app row swaps the panel's content for
  the app list (with a back button, and a search field once there are more
  than eight apps) instead of opening a second menu below it, so every row
  stays inside the panel; the panel is capped to the window below the search
  field and scrolls in a short window. A condition in force reads as an
  accent-tinted chip, and the chosen app carries a check mark. The source-app options come from the
  `list_source_apps` command — every distinct source app in the live
  (non-blocked) history, most recently seen first, grouped over the partial
  `idx_entries_source_app_name_live` index — rather than from the result
  page, which only holds the rows that matched and collapses to the active app
  once the filter applies. The list refreshes each time the panel or the app
  list opens; the active app and any app on screen that the last fetch
  predates are folded in, and a leading *All apps* row clears the selection.
  The trigger shows how many conditions are in force. ↓ on the trigger opens
  the panel on the first condition in force, arrows move between its
  controls, Escape steps back from the app list and otherwise closes the panel
  and returns focus to the trigger, and focus or a click leaving it closes
  it. While open, every keydown in the menu — the trigger included — is
  stopped so it never reaches the palette's window-level bindings, and an
  Enter that commits an IME candidate picks nothing. All filters feed
  `currentFilters()` into every `searchClipboard` call; the daemon's
  search-cache key compares the full `SearchFilters` struct, so each
  combination caches independently.
- `FilterChips.svelte` — the conditions in force, shown under the search
  field only while there are any: one chip per condition (the date window,
  *Pinned*, each kind, the source app) with its own remove button, plus a
  *Clear all* button once there are several and the "kept from last time"
  note. Removing a chip moves focus to its neighbour; removing the last one
  returns focus to the search field.
- `lib/tooltip.ts` — the label for the palette's icon-only buttons (filter
  menu, settings, pin, preview copy / expand / details, match stepping, chip
  remove), in place of `title`, whose webview tooltip waits about a second.
  It shows after 350ms (or on focus reached with Tab), at once for a
  neighbour right after one was shown, from one body-level element kept
  inside the window; it hides on scroll or when the window loses focus, and
  is `aria-hidden` since it repeats the button's accessible name.
- `StatusBar.svelte` — one 44px line: the recording state (which doubles as
  the capture toggle, shown as a warning while paused), the number of rows
  shown (worded as "shown", since the palette only knows the page it fetched,
  not the size of the history), and diagnostic notices on the left; on the
  right, what Enter will do and the action menu. The search timing is not
  shown. Other shortcuts (pin, preview, multi-select, settings) keep working
  without a hint; the mouse reaches them through the row, the search field's
  settings button and the action menu, and the full-width preview gets a
  footer button only while the side preview is not on screen. Shortcut hints
  use the same effective `buildBindings` result as the palette matcher,
  including remaps and collision removal. The confirmation verb follows the
  current behavior: paste, copy and return, or opening a URL confirmation.
  During multi-selection the right side swaps to the combined paste, the
  combined copy (described as saving the joined rows as a new item) and
  clearing the selection, and the left side counts the selection and the rows
  the join leaves out. The paste / copy labels count the rows the join takes
  (`combineCounts`), a bulk delete the whole selection; with nothing
  joinable, or a join the preview says is too large, paste and copy are
  disabled everywhere (footer, keys, right-click menu) with the reason in the
  user's language, and the message goes away with the selection. A bulk
  action acts on the selection as it stood at the key press: if it changed
  while the action waited for a search, the action is dropped with a note. The
  right-click menu on a selection acts on the rows it was opened for; if any
  of them left the list before a paste, copy or delete runs, the action is
  dropped with a note rather than run on what remains. The preview is keyed to
  the selection, order, separator and entry size limit, and asked again when
  the list refreshes (a selected body may have been edited), keeping the
  previous answer on screen until the new one arrives. The preview
  pane gives way to the combined preview: the daemon's own join
  (`preview_entries_combined`, sharing `walk_combined` with the copy, read
  only, the first 4,000 characters with line breaks and indentation as
  stored, checked by the copy's policy and shown redacted wherever it is
  sensitive — under `StoreFull` too, which copies the raw join — with no
  audit row or entry written, nothing for a join over the
  limit, latest request wins), an order toggle (list order / reversed — the
  recent listing is newest first, so reversed is the copy order) and the
  separator choice; with the side pane hidden the `open-preview` chord shows
  it full width. The
  Accessibility indicator opens the permissions window
  (`open_permissions_window`; from the palette it only shows the window and
  never starts the grant). It uses the shared 5-state
  `resolvePermissionUiState`, shows only while auto-paste is on and the
  permission read succeeded, and hides once the grant lands and on
  `Unavailable` platforms (everything but macOS) where there is no grant
  to request. A paste-failure notice links to *Advanced*, or to *General*
  when the helper tool is missing. Persistent
  paste-failure and capture-skipped notices expand to show their localized
  reason and a settings link; a separate × button dismisses them. Paste
  diagnostics take priority over Accessibility warnings, followed by
  capture-skipped notices; an `accessibilityMissing` failure folds into the
  Accessibility indicator. Warnings never hide the actions.
- `ResultItem.svelte` — kind-aware row renderer. Every row is one 40px line
  with a 24px leading column, so the text starts at the same x whatever the
  kind: the column holds a picture when there is one (an image thumbnail, or
  the swatch of a lone six-digit hex colour on a Public / Unknown row, see
  `lib/colorCode`), otherwise the icon of the app the entry was copied from
  (`SourceAppIcon.svelte`, macOS; see *Source-app icons*), and a kind glyph
  of the same size while that loads or where there is none. The selected
  row is an inset, rounded band with a hairline edge, distinct from the
  lighter hover wash and from the focus ring drawn while the list holds
  keyboard focus. A row shows its pin in one place, the pin toggle after the
  time: filled gold on a pinned row, and on other rows an outline only while
  the pointer is on the selected row, so a row reached with the keyboard
  stays clean. Clicking it toggles the pin without pasting the row. A named
  entry leads with its name. URL rows show the host and path only — a
  service name would read like the app the entry came from. Code rows show
  their first line with text on it. Hover selects a row only
  when the pointer actually moves over it (`mousemove`, de-duplicated on screen
  position in `ResultList`), never on `mouseenter`: engines dispatch a
  synthetic move at the unchanged position when content scrolls under a
  resting pointer, so an arrow-key scroll or a capture landing at the top
  would otherwise hand the selection to whatever row sits under the cursor.
  Focusing a row selects it;
  arrow navigation moves DOM focus with the selection once focus is inside the
  result list, while navigation from search retains input focus. Rows and pin
  buttons are disabled while the action inspector locks the list. Without the
  preview pane, code rows show a language badge sourced from the backend
  `language` (the same canonical
  id the preview highlighter uses), falling back to a client-side sniff
  (`lib/codeLanguage`) only for legacy rows that predate detection. Image
  rows — which carry no body text — surface the probed `width×height`
  dimensions, the primary payload's byte size, and a *Screenshot* badge
  when the source app looks like a screenshot tool (`lib/screenshotSource`).
  Public / Unknown image rows show a small cropped thumbnail in the leading
  column, from the same `/thumb/<id>` endpoint the preview uses
  (`EntryThumbnail.svelte`, shared with the file-list preview): consecutive
  screenshots share a source, size and age, so the picture is the quickest
  way to tell them apart. The image is lazy-loaded, so only rows scrolled
  into view request (and, on a cache miss, generate) a thumbnail; it retries
  the endpoint's 503 a couple of times and falls back to the kind glyph; the
  glyph holds the slot until the picture has loaded, so a pending or failed
  thumbnail never shows a broken-image placeholder.
  Other sensitivities keep the glyph, since the endpoint refuses them.
  A small reason chip surfaces the strongest *match* signal (*Exact* /
  *Prefix* / *Match* / *Text* / *Fuzzy* / *Semantic*) for query-driven
  rows; recent-listing rows stay chip-free since their only reason is
  recency. Semantic / fuzzy hits get a distinct hue so they read as a
  deliberate match type rather than a weaker one. Rows stay one line and
  give the width to the content: while the preview pane is showing they are
  *compact*, keeping only the privacy marker and the age in the trailing
  metadata, and the source app and match reason rest in the pane's footer
  instead (both return to the row when the pane is turned off). Each row has a
  checkbox (a sibling button, like the pin toggle) that adds it to the
  multi-selection without pasting: before anything is selected it shows only
  on the hovered selected row, in place of the source icon so the row never
  shifts, and once a selection exists every row reserves a leading column for
  it. The right-click menu offers the same entry (*Select*) and, on the
  selection, *Clear selection*. A
  selected row that grows to two lines was considered and rejected: the rows
  below would shift under a stationary pointer (and hover selects), the list
  height is sized from a fixed per-row height, and the pane already shows
  the extra detail for the highlighted row. For a query-driven row the
  preview text is the backend's match excerpt when the match sits past the
  head of the body (see *Match excerpts* in [Search](./search.md)), so the
  row shows the matched passage instead of a shared opening. The row's preview text
  is run through the shared `lib/highlightQuery` helper — a
  case-insensitive raw-substring scan (one pass per whitespace term,
  overlapping ranges merged) — so exact / substring / CJK hits are marked
  in place via `HighlightedText.svelte`; FTS / semantic hits that have no
  literal substring simply show no marks and lean on the reason chip. The
  query is `searchState.appliedQuery` (the query the visible results were
  produced for), threaded through `ResultList`, and the same helper marks
  the preview pane body, so list and preview stay in lockstep. Only the
  rows near the viewport are in the DOM (`lib/listWindow`): every row is
  `ROW_HEIGHT_PX` tall, so the scroll offset alone says which rows those are,
  and the rest are margins of the right height. What a search, a cursor
  move or a refresh renders therefore does not grow with the number of loaded
  rows.
  Two rows stay rendered wherever the list is scrolled to: the selected one,
  which `aria-activedescendant` names and DOM focus may be on, and the first
  history row, which carries the heading below the pins. `aria-posinset` /
  `aria-setsize` tell assistive technology about the rows that are left out.
- Palette focus model (`Palette.svelte`, `SearchBox.svelte`,
  `ResultList.svelte`). The search input is a labelled `combobox` that keeps
  focus while typing; ↑/↓ move the highlighted result, which the input exposes
  through `aria-activedescendant` (the option ids are keyed by entry id so they
  survive re-ranking). The result list is a labelled, `aria-multiselectable`
  listbox. Only the highlighted row is tabbable (roving `tabindex`), so Tab
  moves from the search box and filters into the list in one step, and arrows
  then carry DOM focus with the cursor. `aria-selected` reports the
  multi-selection only, never the cursor, so a screen reader does not hear
  every highlighted row as selected. A single visually hidden polite live
  region announces the result count when a new query or filter set lands
  (`searchState.resultScopeVersion`; background refreshes and paging keep the
  version and stay silent) and multi-selection changes. Empty results are left
  to the empty state's own status message, and paging to the list footer, so
  no change is announced twice. While rows are multi-selected, the status bar
  shows the count, an explicit *Copy in list order (n)* button (the join runs
  top to bottom as listed, which can be the reverse of copy order) and *Clear
  selection*; each selected row shows a check in its leading column.
- Placement and size (`commands/window_commands.rs`, `Palette.svelte`). Each
  open centres the palette on the monitor under the cursor — not the active
  window's: that needs per-platform window-list access (and Wayland withholds
  it), while the cursor is where the user's attention is when they press the
  hotkey, and the two agree in the common case. It centres within the
  monitor's *work area* (`Monitor::work_area`), so it never opens under the
  menu bar, the Dock or a taskbar, and shrinks to fit a work area smaller than
  the window (`fit_centered`, unit-tested). With `palettePosition: pointer`
  it opens instead with the pointer over the highlighted row's text — the row
  Enter or a click without moving acts on — moved in from the work area's
  edges only as far as needed (`fit_at`, unit-tested), and a later height fit
  keeps that corner rather than re-centring. The window is first placed from
  the last measured anchor (`DEFAULT_POINTER_ANCHOR` before there is one);
  once the rows it opened with are laid out, the palette measures the
  highlighted row's text (`getBoundingClientRect`, so a pin header, kept
  filters or a resumed search are accounted for) and
  `align_palette_to_pointer` moves the window to put it under the pointer and
  keeps the measurement. The request names the showing it was measured in (the
  backend palette session number) and is dropped for any other; it aligns to
  the pointer position recorded when the showing was placed (also reused by a
  compact-layout width change), never a fresh read; and the palette skips it
  once a key, wheel or pointer movement shows the user has started, so
  the window never jumps under a hand already on its way. Until the placement
  puts the row under the pointer (or fails), or a key, pointer movement or
  scroll shows the user has started, a click on a row (or on its pin toggle or
  selection box) does nothing: the window first shows where the last placement
  left it, and a pin header or kept filters that changed since shift every row
  under a resting pointer. `align_palette_to_pointer` answers whether the row
  landed there; a window moved aside to stay on screen leaves another row
  under the pointer, so the hold stays until the pointer moves. A press
  neither ends the hold nor stops the placement, and a press on a row does not
  focus (and so select) it, since the placement measures the selected row;
  only the primary button's press counts; keys are never held. Whether a
  showing was placed at the pointer comes from the backend
  (`palette_placed_at_pointer`, asked as the showing starts), not the
  palette's copy of the settings, which can lag a change just made; a centred
  showing is released as soon as it answers, and so is one when the question
  fails. On Windows the
  anchor and the window size are taken at the target monitor's scale, since
  the window may still carry the one it was hidden on and is resized by the
  ratio when it moves (`rescale`); it is moved before it is resized, so that
  ratio is not applied twice. The pointer is read outside the session lock,
  since the read can wait on the UI thread. Hover selection already ignores a pointer that has not moved, so the
  row under a resting pointer is not picked by opening there. The *Visible rows* setting is a
  height: on mount, whenever the setting changes, and on every show the
  palette measures its chrome (search box, filters, status bar) and asks
  `fit_palette_height` for that plus `rows × 40px` (twelve rows by default;
  an upgrade moves a setting still at the old default of eight, sized for
  48px rows, to twelve); the backend clamps it to the work area and
  re-centres, so the configured rows show without scrolling
  where the screen has room, a tall setting on a small screen still fits, and
  a window shrunk on a small screen grows back on a larger one. A notice
  appearing in the status bar does not re-fit the window. With four rows or
  fewer the preview pane drops its footer details and tightens its padding,
  so the body keeps some of the little height there is; the compact footer
  hides its key guide while a status note shows, so the note reads whole.
  The user can move the palette by pressing on the frame around the search
  field or its glyph (`SearchBox.svelte`), kept open or not: the palette
  sends `drag_palette` with its showing's number, and the backend notes the
  move on that showing before starting the native drag, so the palette needs
  no core window permission. For the rest of that showing the height and
  width fits keep the top-left corner instead of centring again,
  `align_palette_to_pointer` stands down, and a kept-open palette brought
  back by the hotkey stays put; the next showing opens where *Where the
  palette opens* says. Only with *Where you last moved it*
  (`palettePosition: last`) is a position stored: while a dragged showing
  moves, each `WindowEvent::Moved` records the window's top-left corner in
  memory as an offset from its monitor's work-area origin, keyed by the
  monitor's name and its origin in the arrangement (so two displays of one
  model keep their own places), and the file write is coalesced over
  300 ms (`state/palette_place.rs`, up to 8 monitors, in
  `<database file>.palette-place.json` beside the database). A showing opens at the offset
  saved for the monitor under the pointer, moved in from the edges by
  `plan_open` when the work area, scale, row count or layout width changed
  since, and the height fit keeps that corner; a monitor never dragged on
  (or one unplugged and replaced) gets the centred placement. Keeping the
  palette open is independent of this setting.
- Narrow layout (`Palette.svelte`, `FilterChips.svelte`). The window can be
  as narrow as 480px while the side preview pane takes 38% of the palette
  width (clamped to 260–360px, so ~270px in the default 720px window), so below a
  measured palette width of 680px (`bind:clientWidth`) the list takes the
  full width: the side preview steps aside (the expanded preview stays one
  deliberate toggle away — the `open-preview` chord or the status-bar
  *Preview* button) and the four date chips fold into one *Date* menu with an
  *Any time* reset, which keeps the filter row on one line in the longer
  translations (German / French date labels). The *Kept from last time* note
  is the first thing to shrink when the row is full. An unmeasured width (0)
  keeps the wide layout.
- Layouts (`paletteLayout`, picked from pictures in Settings ▸ Appearance).
  `split` (the default) shows the list and the preview side by side,
  `list_only` gives the list the full width (the preview stays one toggle
  away as the expanded view), and `compact` is described next.
- Compact layout (`paletteLayout: compact`, `Palette.svelte`,
  `fit_palette_width`). An opt-in alternative to the side-by-side default:
  the palette shows a 480px list alone (the window's minimum width) and widens
  the window by 320px to the right while the preview is asked for (the
  `open-preview` chord or the status-bar *Preview* toggle, closed again by
  Escape; the pane's own header button still opens the full-width view) or
  rows are multi-selected (the combined preview). The window keeps its left edge
  (`resize_from_left`, shifting left only to stay in the work area) and the
  list keeps its width, so opening the pane never moves the rows. Every
  showing starts with the list alone, centred, and without a full-width preview left over; leaving the layout restores the
  740px split width, centred. The action menu is an overlay and needs no pane.
  The footer stays one 44px line at 480px: live capture shows as its dot (a
  pause keeps its words), the count is short (the full wording is its
  tooltip), and secondary actions show their keys with the names as tooltips
  and accessible names.
- Reopen behaviour (`stores/paletteSession`, `Palette.svelte`). The palette
  window hides on blur, so a window `focus` means it was shown again, and how
  the previous showing ended decides what the new one does. One that ended
  with an action that hides the palette (a paste or copy of an entry or a
  representation, or pasting an action result — the IPCs run through
  `runSessionEndingAction`) starts a new paste: the query, filters, and
  multi-selection are cleared, the inspector and expanded preview close, and
  the recent list shows. One dismissed without acting (Escape, clicking away,
  the hotkey) resumes: the query, filters, and multi-selection are kept, and
  the query text is selected so typing starts a new search while ↑/↓ and Enter
  continue the kept one. Active filters that survive a resume get a *Kept
  from last time* note beside the clear control until a filter changes. An
  action counts as an ending once its IPC succeeds, or when the backend's
  `paste_failed` event — sent only after the palette hid and the copy landed —
  arrives while one is in flight; a bare rejection (a copy that failed before
  the hide, or one the user clicked away from) does not, so it resumes. An
  action's result only speaks for the showing it started in: reopening while
  one is still running (a paste waiting out its delay after the hide) starts
  fresh, and that action's late result no longer decides the reopen after
  that. The showing's identity is the backend's palette session number
  (`PaletteTicket::id`), which the palette learns on each show
  (`current_palette_session`): `paste_failed` notices carry the number of the
  showing their paste started in, so a late notice from an earlier showing is
  not taken for the current one. The same number travels with every palette
  copy and paste command, and the backend drops one whose showing is no longer
  the open one, so a request still on its way when the palette was dismissed
  and shown again never acts for the new showing; a failure that comes back
  after the palette was shown again is reported as cancelled, not in the new
  showing's status bar. Escape and the close action let go of the actions
  still running (the backend drops them), so the next opening resumes; a
  click away cannot be told from the hide after a paste and keeps the fresh
  rule. Either
  way focus lands in the search box and the cursor on the first row with the
  list scrolled to the top: the entries copied since the last showing are the
  likeliest target, while the row highlighted back then has been pushed down by
  them. A same-query refresh otherwise keeps the cursor on the selected entry,
  so the reopen's search carries a `cursorToTop` flag that also covers a
  capture refresh superseding it; moving the cursor before it lands drops the
  flag, so Enter acts on the row the user picked. Every hide closes the action inspector,
  cancelling its run, so nothing from the dismissed session comes back.
- Result paging (`stores/searchPages`, `ResultList.svelte`). A search asks for
  50 rows. Once the user nears the end of the list, by scrolling or with the
  cursor, the next 100 are read through `search_rest` / `search_next` and added
  below, until every match is listed; a list nobody reads through costs one
  page. Down on the last row waits for the next rows instead of wrapping while
  there are more. The footer below the listbox (outside it, so the listbox only
  owns options) says how many entries are shown and offers *Show more* as well;
  when a page fails the list stays, the footer says so, and only that button
  (or Down on the last row) asks again. If too many entries match to order them
  all, the end of the list suggests narrowing the search instead of claiming
  that everything is shown. The count lives in a live region that stays mounted
  once the list was paged; when the last page removes a focused *Show more*,
  focus moves to the first newly loaded row. An answer for a list that has been
  replaced is dropped, and a continuation the backend let go of is started
  again behind the rows already listed.
- Keeping a list current (`stores/searchPages`). The unpaged recent listing is
  simply searched again on every change. Any other list keeps its order until
  the next search, so nothing jumps while the user reads on, and picks changes
  up by re-reading its rows by id (`refresh_search_rows`): a row shows the
  entry's current text, pin, name and sensitivity, and leaves when the entry is
  gone or no longer passes the filters. An edit that no longer matches the query
  keeps its row until the next search. A change that names its entry re-reads
  that entry only; one that does not (a mutation over IPC) marks every listed
  row: those in view, selected or multi-selected are re-read first, the others
  right after, so no deleted text waits to be scrolled to. An action reads its
  rows again before it acts if they are still marked, and is refused when that
  fails; the status bar then shows the error. A paged recent listing also reads its
  first page again, so new copies appear on top, and starts afresh when more
  than a page arrived at once. Changing the query, a filter or the order,
  clearing the history, or reopening the palette is a new search.
- Full-history search (`stores/searchQuery`, `SearchEmptyState.svelte`,
  `ResultList.svelte`). When the fast Auto search for a non-empty query
  returns nothing, the empty state says the quick search found nothing and
  offers *Search all history*, which re-runs the query as
  `SearchMode::Exact` — an unbounded substring scan that also finds
  fragments the bounded window misses. A non-empty Auto result list offers
  the same search in a footer (*Not in this list?*), so an old identifier
  or URL fragment stays reachable while recent look-alikes fill the list;
  the search box takes focus first, because the footer unmounts once the
  wider results land. The choice is scoped to the query and filters:
  refreshes keep the wider search, a new query or filter change returns to
  Auto. The status bar marks results that came from it, and an
  empty full-history result says no entry contains the text instead of
  offering the search again.
- `PreviewPane.svelte` — hydrates full preview lazily through
  `get_entry_preview` (head+tail-truncated at 128 KiB / 4 000 lines so the
  end of large bodies stays visible). The palette asks
  `stores/searchPreview` for the selected row's preview on every selection
  change, held arrow keys included, with no debounce: the store answers from
  a 32-entry cache at once (keyed by entry and sensitivity, plus the query
  for a truncated body; dropped on an edit, an image's text recognition, a
  settings save or a history clear, and for a fetch started before any of
  them; everything — cache, body on screen, fetches on their way — is
  forgotten when the palette hides, and the next showing fetches afresh; a
  palette kept open ignores its webview's `blur` and learns of a real hide
  from the native `nagori://palette_hidden` notice), and otherwise keeps at most two fetches in
  flight, the newest selection replacing any that waits, so the pane follows
  the cursor at the backend's pace. An answer for a row the user has left
  only fills the cache; until the selected row's body is shown the pane
  falls back to the row's own list snippet. The pane's chrome keeps the
  arrow cursor and is not selectable; each body that is (text and code,
  recognized image text, URL host and path, file paths, a swatch value,
  the combined preview) shows the text cursor over its whole box. The header names what the body is
  (the language for code, otherwise the kind) and carries a copy button —
  copy only, never a paste, whatever the auto-paste setting; it calls
  `copy_entry_in_palette`, the palette copy without the hide (same session
  check), so the palette stays open and the button turns into a check for a
  moment instead; hidden during
  multi-selection and for Blocked entries — beside the full-width preview
  toggle. The header names a
  localized kind rather than the preview's title, which is derived from the
  body. The body sits on the pane without a card of its own, so a short entry
  leaves the space below it empty, and the source app and age rest at the
  bottom of the pane. The technical fields (id, sensitivity, the size summary
  — lines and bytes, image dimensions and format, file count — and the match
  reasons) are opened from a button at the end of that row.
  A lone six-digit hex colour on a Public / Unknown entry is shown as a large
  swatch with its value. Includes a token-based syntax
  highlighter for `code` kinds. The same query match the result row marks
  is visible in the full body: `lib/highlightQuery` computes the match
  ranges (capping its own scan at 32 KiB so a large body stays bounded),
  non-code bodies render them directly, and code bodies overlay them on the
  token stream (`markSpans` splits tokens at match edges), so a match inside
  a keyword or string keeps its grammar colour under the mark. Every mark
  carries its match ordinal; when there are several matches, or one in a
  body longer than 20 lines, a stepper (*N matches*, ↑ / ↓ buttons with a
  polite position readout) scrolls to the previous / next match and styles
  it as current. A new body or query scrolls the body's own scroller so the
  first match is in view when it lies outside it, leaving a body whose first
  match is already visible at its start. A failed preview fetch shows its error with *Try again*
  (`retryPreview`, which forces `hydratePreview` past its settled-state
  guard — a failed query-only refetch keeps the old body on screen, which the
  guard would otherwise treat as done). When a search query matches text
  inside the elided middle, the DTO's `elidedContainsMatch` flag surfaces a
  warning. The flag is decided against the entry's stored normalized text
  (a term is hidden when the whole body holds more of it than the visible
  head and tail), so only the bounded visible part is normalized per
  keystroke, and an untruncated preview is kept across query-only changes
  instead of being fetched again. For Public text entries the truncation notice offers *Show full
  body*, which fetches the body up to 1 MiB via `get_entry_preview_full`;
  used from the side pane it also opens the full-width preview, where a
  body that size is readable. Non-Public entries hide the affordance
  because the IPC enforces the same gate.
  URL entries use a dedicated three-tier layout (`host_display` on top,
  `scheme` + `path_and_query` muted below) sourced from the
  `PreviewBodyDto::Url` fields populated via `url::Url::parse` +
  `idna::domain_to_unicode`. When the displayed Unicode host differs from
  its ASCII (`xn--…`) form a `role="status"` punycode badge surfaces the
  ASCII via `title`. The pane registers an Enter-key handler in
  `expanded` mode that opens a confirm modal and only then invokes
  `open_url_external(entry_id, url)`. The backend command re-fetches the
  entry, verifies the URL matches the stored claim, enforces
  `Sensitivity::Public`, restricts the scheme allowlist to `https` /
  `http`, and dispatches via `open --` (macOS), `ShellExecuteW` (Windows
  — avoids the `cmd.exe` argument parser), or `xdg-open` (Linux).
  Non-Public entries hide both the Enter hint and the open button. The
  full-width expanded preview is toggled by the `open-preview` binding
  (default `CmdOrCtrl+E`, remappable via `paletteHotkeys`, also reachable
  from the status-bar **Preview** hint button); the status bar surfaces the
  resolved accelerator so the feature is discoverable rather than buried.
  Image kinds render through `PreviewBodyImage.svelte`, whose summary chip
  shows `dimensions · format · size`; in the expanded preview it zooms the
  original payload. The primary gestures are pointer-driven — a trackpad
  pinch (WebKit delivers this as the non-standard `gesturechange` event with
  a cumulative `event.scale`, since wry leaves WKWebView's native
  magnification off), `Ctrl`/`Cmd` + wheel (the cross-platform / Chromium
  pinch path), and double-click to toggle fit ↔ 2×. A keyboard chord
  (`CmdOrCtrl` + `=` / `+` in, `-` out, `0` refit) is the secondary,
  keyboard-first path — a *chord* rather than a bare key because the search
  box keeps focus across the palette, so a bare `0` / `-` would be an
  ordinary search character, whereas a modifier chord types nothing into the
  field and lets the `window` listener stay correct no matter where focus
  sits (Tauri ships with webview zoom hotkeys disabled, so the chord reaches
  the app instead of resizing the whole UI). Each gesture anchors on its own
  point: after the zoom the scroll offset is re-pinned so the pixel under the
  pointer (or the frame centre, for the keyboard chord) stays put, rather than
  growing the image off the top-left corner. Zoom sizes a scroll *stage* in
  CSS rather than applying a `transform`, so the frame's `overflow: auto`
  becomes real scroll-to-pan once the image is larger than the pane; the stage
  scales by the *continuous* (unrounded) zoom so its size matches the
  re-pin ratio exactly — a sub-percent step that left the stage put would
  otherwise drift the anchored point. The frame sets `user-select: none` so the
  double-click toggle never leaves an OS text/range selection behind
  (`dblclick`'s `preventDefault` can't undo a selection the preceding mousedown
  already made). A small percentage readout (a `role="status"` live region,
  rounded to a whole percent) stays visible the whole time the preview is
  expanded — including at 100 %, where it doubles as a hint that the image is
  zoomable.
  `fileList` bodies render through `PreviewBodyFileList.svelte` from the
  backend-supplied `FileEntry[]` (basename, home-folded parent, extension,
  kind) plus a hoisted `commonParentDisplay`: a single file becomes a
  basename heading over a `Location` row, while multiple files share the
  common-parent header with each row dimmed relative to it. The renderer no
  longer splits raw paths — the `nagori-core` `file_path` module does that
  server-side (basename / parent / longest-common-parent / `~` folding /
  extension), the same width-independent rules `lib/filePath.ts` keeps for
  the palette badge and colour dot.
  The footer keeps the resting identification aids visible — the *source*
  line, and *additional clipboard data* when present: the coarse, user-facing
  categories (Image / Text / Files) a clip kept *beyond* its primary kind,
  rather than the raw MIME list (result rows no longer carry that chip at all,
  as it was an internal-format dump with little bearing on selection). That
  row is informational, not a paste-format picker affordance — the ⇧⌘⏎ picker
  opens only for ≥2 pasteable formats. The header carries a resting privacy
  badge for `Secret` / `Blocked` entries, mirroring the row chip; its absence
  is deliberately not a "Public" claim. Neither chip shows the classifier's
  raw name: `lib/privacyOutcome` maps the sensitivity to what it means for
  the user — *Masked* (a secret: the preview masks it and deleting erases it
  at once), *Private* (masked preview, no image thumbnail), *Hidden* (blocked:
  the content is hidden and cannot be pasted) — with the sentence as the
  chip's tooltip and, in the preview, as a note under the header (Private
  entries get the note without a row chip, keeping the row for content). The remaining technical fields — id,
  sensitivity (the full value, every entry), size, and *rank* (the entry's
  `RankReason`s as localised labels, the same vocabulary as the row chip, so
  the full "why it matched / why it ranked here" set including the recency /
  frequency / pin boosts the row chip omits is recoverable) — fold into a
  collapsed **Details** disclosure so the resting pane leads with the body
  rather than diagnostics.
- `ActionInspector.svelte` — the actions for the selected entry, in two
  views of one non-modal surface inside the palette (never a separate
  window, so the palette's focus, paste target and session stay as they
  are). The **menu** opens on the `open-actions` binding as a 330px popover
  in the palette's lower right, free to cover the footer and the end of the
  search field so a dozen 34px rows fit without scrolling, while the list
  stays in sight (the menu repeats neither a title nor the target, which
  the selected row already shows): one column of rows, each with its own
  line glyph, focused on the first action that can run. ↑/↓, Home and End move between the runnable
  rows, Enter runs one, Escape or a press outside closes the menu, and
  closing hands the focus back to where it was when the menu opened (the
  footer button, the search field), so a following Enter cannot reach the
  palette's confirm. With a dozen actions at most there is no search
  field. Once an action has something to show — a run, a result, an
  error, a form — the **work view** covers the whole palette with a back
  button and the action's name: a transform result sits beside the
  original body (the preview's text, or the image for text recognition),
  while editing the entry's own body, a filled template and the naming
  form use the full width. The original is the preview's text, so when
  the preview had to cut the body down it is marked *Partly shown* (the
  action itself ran on the whole body). Escape in the work view cancels a running
  stream first, then returns to the menu, focused on the action it came
  from (a cancelled stream with nothing to show lands there too). Tab
  cycles within the open view, and a key that still reaches the palette
  from outside it (focus dropped to the body) is sent back to it rather
  than moving the selection or pasting; only Escape and the
  `open-actions` chord act from there. While either view is open the
  result list is a read-only reference surface — hover, row clicks, and
  the per-row pin button are inert, so a stray mouse move or click can't
  silently re-target (and cancel a running action or discard a finished
  result) or tear down the palette. It
  composes `CompactPreview.svelte` (the target's localized kind, source and
  time with a short snippet), `ActionPicker.svelte` (the rows, mixing the
  deterministic quick actions — Summarize first sentence, Format JSON,
  Extract tasks, Redact secrets — with the availability-gated,
  model-backed AI actions — *Summarize*, *Rewrite*, *Format as Markdown*,
  *Organize tasks*, *Explain code* — each AI row marked with a small `AI`
  badge). Only actions that apply are listed: one that does not fit the
  target's content kind is left out, so an image shows image actions and
  code shows code actions, and the AI actions are left out altogether when
  AI is turned off (or not set up) in Settings — read from the settings
  already loaded, so those rows never show as *checking* first and then
  vanish under the pointer when the availability probe answers. One that applies but cannot
  run for now — a masked body, AI still getting ready or unavailable on the
  system — is listed after the rest, disabled, with its reason under its
  label (said once under the list when every AI row shares it). It also uses
  `ActionRunPanel.svelte` (a single `idle / running / result / error` work
  area that grows to fill the view). Streaming AI partials and the final
  result land in that one area, so the output never jumps position on
  completion; the AI actions stream over the run's own IPC channel, and a
  fast deterministic run skips the running indicator (shown only once it
  outlives ~120 ms). While the availability probe is in flight the AI
  buttons read *checking* and keep their place, so the list does not
  reshuffle when it answers. An AI button that cannot run gives the
  backend's remediation hint when there is one, otherwise one derived from
  the per-action status (the on-device model still getting ready, an
  unsupported language, or generally unavailable). Either view is a focusable
  non-modal `role="dialog"` that stops keydowns from leaking into the
  palette's window handler while focused; pressing the `open-actions` chord
  again closes it outright (cancelling any run, unlike Escape's step back).
  Opening is not keyboard-only: the status bar's actions button (which
  toggles the menu) and the row context menu's *Actions…* item call the same
  open path. The result shows *Paste*, *Copy* and *Save as new entry*.
  *Paste* (`paste_text_from_palette`) and *Copy* (`copy_text_from_palette`)
  publish the text through the daemon's clipboard lease
  (`ClipboardLease::publish_text`) instead of `navigator.clipboard`: the
  write goes through the adapter, whose self-write tracking makes the
  capture loop skip it, so the result reaches the clipboard (and, for
  *Paste*, the source app via the palette's hide → restore-focus →
  auto-paste path) without becoming a history row. *Save as new entry*
  (`save_ai_result`) stays the one way to keep it. On Wayland, where the
  adapter does not track its own writes, the capture loop still records
  the copied result. The last result of the palette session is kept
  (`stores/actionResult`): after closing the menu or stepping to another row
  and back, the menu offers it as its first row, *Previous result*, which
  reopens it under that heading; the palette forgets it when it hides.
  Copy/save failures appear as separate inline `role="alert"` messages while
  the result and its buttons stay available for retry. Retrying clears that
  operation's error; going back to the menu, starting another action,
  changing target, or closing clears the feedback. Run and attempt tokens prevent late
  copy/save completions or success timers from changing a newer result's state.
  A settled result can be edited in place: *Edit* swaps the result for a
  textarea whose text the result buttons then use, so a translated name or a
  SQL value can be fixed before pasting without leaving the palette. Two
  picker items work on the entry itself rather than transforming it. *Edit
  text* loads the entry's full body (`get_editable_entry_text`, refused for
  masked and non-text entries, so the button is disabled with a reason for
  those) straight into the editor; *Paste* then pastes the edited copy once,
  and *Update item* (`update_entry_text`) replaces the stored body instead —
  the new body is classified and policy-checked like a new entry, and the
  entry keeps its id, pin, name, use count and source while its
  representations, search document, thumbnail and embedding are rebuilt or
  dropped (`SqliteStore::replace_content`; an embedding still being computed
  for the old body is not written back, since vector writes require the
  entry's current content hash), turning it into a plain text entry, and the
  preview on screen is re-read (`reloadPreview`).
  *Update item* is offered only for the entry's own body, never for a
  transform result. *Extract text* (shown where the
  `image_text_recognition` capability is available, enabled for readable
  image entries) reads the image on device (`recognize_image_text`) and
  lands the text in the same editable work area, so a line of a screenshot
  can be copied, pasted or saved as a new item; an image with no text says
  so. In the preview, an image's recognized lines that match the query are
  outlined on the inline picture (the expanded view letterboxes the image
  and skips them), and the recognized text is listed under it as
  selectable text that opens on its own when it holds the match; image
  result rows show the matched passage of that text next to the pixel
  dimensions. *Settings → AI → Search text in images* turns the background
  indexer on. The preview pane's header offers the same edit in one click
  (`PreviewPane.svelte`'s edit button, `ActionInspector`'s `startWith`):
  for a Public / Unknown text or code entry it opens the panel straight
  into *Edit text*, and for a named pin into *Fill in fields…* when its
  whole body (read on the click, not the possibly cut preview) has
  `{{fields}}`, else into the editor; the button's label follows the
  shown body. The menu never shows on the way; Escape
  closes the panel rather than stepping back to the menu, and the focus
  returns to the search field with the query and the selected row as they
  were. Masked entries, images, file lists and URLs get no button, nor do
  multi-selected rows; an entry the menu would refuse falls back to the
  menu with its reason. *Name…* (`EntryLabelForm.svelte`) opens a small form for
  the name and comma-separated aliases (`get_entry_label` /
  `set_entry_label`); saving pins the entry and refreshes the list, where
  `ResultItem.svelte` leads a named row with its name in bold. A named
  text pin also offers *Fill in fields…* (`TemplateFillForm.svelte`,
  `lib/templateFields.ts`): `{{name}}` placeholders in its body (one line,
  no braces inside, at most 64 characters, trimmed) are asked once each, in
  order of first appearance — at most 32 distinct fields, beyond which the
  pin is refused rather than opening an unwieldy form — and every occurrence is substituted in a single
  literal pass — values are never re-expanded, evaluated, or looked up from
  the environment or clipboard. Fields are read only by this explicit action,
  so a plain paste always uses the stored text and braces in ordinary code
  are never interpreted. An empty field blocks filling (a lone space or line
  break counts as a value, since values are inserted literally), and a result over
  the text-entry ceiling (`MAX_ENTRY_SIZE_BYTES`) is refused. The filled text opens in the editor as
  a one-off output: *Paste* / *Copy* go through the palette's own clipboard
  path (so the write is not captured back into the history, except on
  Wayland, whose adapter does not recognise its own writes yet), while
  *Update item* and *Save as new entry* are not offered and the text is not
  kept as the session's remembered result. The size limit is computed before
  the text is built and re-checked when an edited fill is pasted or copied,
  and starting any other action drops the filled text at once. The editor's
  own copy / cut of a filled text is routed through the same path as *Copy*,
  so it is size-checked and kept out of the history like the button; a cut
  removes the selection only after the copy succeeded. Closing the form hands
  focus to the filled text's editor (or, on cancel, to the menu's first
  action), so the next Enter stays inside the inspector instead of reaching
  the palette's paste. Cancelling, re-targeting, or closing the
  inspector drops the typed values.
  Clearing the whole history is not offered here — that destructive action
  lives on the tray menu and the palette's own `clear-history` chord, both
  behind the confirmation dialog described below.
- `EntryContextMenu.svelte` — a right-click context menu on a result row that
  surfaces the per-entry actions for mouse-driven use: *Paste*, *Copy*, *Paste
  as…*, *Pin* / *Unpin*, *Actions…* (opens `ActionInspector.svelte` on that
  row, re-anchored by id), and *Delete*. The *Paste as…* row appears only when the entry
  has ≥2 distinct pasteable formats (`offersPasteFormatChoice`, derived
  synchronously from the row's `representationSummary` so the menu opens without
  an IPC) and opens the same representation picker as the ⇧⌘⏎ chord; neither
  falls back to pasting another format. The target id(s) are captured when the menu opens (in an
  `entryContextMenu` store) and every item acts on them directly, never on the
  live selection, so a background `refreshCurrent` / `runQuery` landing between
  opening the menu and clicking an item can't redirect the action. Right-clicking
  a row that is part of the multi-selection acts on the whole selection (combined
  copy / bulk delete); otherwise it acts on that single row without disturbing the
  selection. It is a plain DOM popover, not a native menu: the palette hides on
  `window` blur (`App.svelte`), and a native popup would steal key focus and fire
  that blur, tearing the palette down the instant the menu opened. It clamps into
  the window, focuses itself and swallows its own keydowns (so Escape closes only
  the menu rather than leaking to the window handler that hides the palette — with
  a matching guard in `App.svelte` as belt-and-suspenders), and dismisses on
  outside click / Escape / blur through document-capture listeners (capture so an
  outside right-click can immediately re-open the menu on another row). While the
  action menu is open the list is a read-only reference surface, so a
  right-click there is suppressed entirely (mirrors the frozen hover / click).
  With auto-paste disabled, the output labels become *Copy and return* and
  *Copy as…*; both keep the same format-selection behavior and respect the setting.
  Each row leads with a glyph, *Delete* is drawn in the danger colour, a
  disabled row says why under its label, and the menu is capped to the window
  height and scrolls, so every row stays reachable in a short palette.
- `ClearHistoryConfirmDialog.svelte` — the confirmation in front of *Clear
  history*, the palette's one irreversible bulk action. Reached by the ⌘⌥⌫
  chord (the single-row ⌘⌫ delete plus a modifier) and by the tray item, which
  shows the palette and emits `nagori://clear_history_requested` rather than
  clearing on the click — one dialog for both surfaces, so they cannot drift on
  what the user is asked. It is always shown: there is no setting or
  "don't ask again" box to skip it (clearing on quit is a separate,
  explicit setting). The dialog guards against a
  mistyped chord, not against a compromised webview: the palette already holds
  `delete_entries`, which reaches the same rows. Focus starts on *Cancel*, so
  an Enter pressed right after the chord backs out; only the *Clear history*
  button clears, and a failed clear keeps the dialog open with the reason.
- `ConfirmDialog.svelte` — the frame shared by the in-app confirmations (clear
  history, open a previewed URL, store secrets in plaintext): icon, title,
  description, an optional tinted callout for the consequence, an error line
  and a *Cancel* / confirm pair, in a default or danger tone. It keeps keys
  and Tab focus inside the dialog (`lib/dialogFocus.ts`), so nothing reaches
  the palette's window shortcuts behind it, parks focus on the dialog while a
  request runs, and hands focus back on close. Each dialog keeps its own
  request and error handling; only the URL dialog lets Enter on the dialog
  confirm, matching the *Enter to open* hint that raised it. An
  auto-repeated Enter is never taken as a decision (the Enter that opened
  the URL dialog may still be held), and an Enter or Escape still held when
  a dialog closes is kept from repeating into the palette. Hiding the window
  cancels an open dialog unless its request is already running. When the window is too
  short for the body, the body scrolls above the always-visible buttons; the
  arrow, Page and Home / End keys scroll it from anywhere in the dialog, and
  it joins the Tab order only while it overflows.
- **Quick Look (macOS only).** Cmd+Y on a selected palette row invokes
  the `preview_entry` Tauri command, which is gated to the desktop
  process because the daemon does not host an AppKit event loop. The
  command rejects non-`Public` entries up front, then materialises the
  entry payload under `std::env::temp_dir()/nagori-preview/<entry_id>.<ext>`
  through `nagori_storage::ensure_private_directory` (restrictive perms)
  and spawns `/usr/bin/qlmanage -p` via the `PreviewController` adapter
  (`MacosPreviewController`). `qlmanage` was chosen over an in-process
  `QLPreviewPanel` to avoid the ObjC data-source protocol — the on-screen
  affordance is identical. Windows and Linux Wayland report
  `preview_quick_look = Unsupported` (Windows has no OS-provided
  overlay; Linux lacks a desktop-environment-agnostic equivalent), and
  the palette gates the keybinding on the capability snapshot so the
  shortcut becomes inert outside macOS. The `<entry_id>.<ext>` temp files
  are a plaintext cache, so they are scrubbed on every history-erasure
  surface rather than left to accumulate: the desktop `setup` hook wipes
  the whole `nagori-preview/` dir at launch (clearing a crashed session's
  leftovers), `delete_entry` / `delete_entries` remove the matching
  `<entry_id>.*` file, `clear_history` purges the whole dir, and the
  `clear_on_quit` exit path purges it again. A regenerate-on-demand cache
  means a pinned entry's temp file removed by `clear_history` is simply
  rebuilt on its next preview.
- Settings and permissions window placement (macOS) — both windows join
  the active Space when ordered front (`NSWindowCollectionBehavior`
  `MoveToActiveSpace` + `FullScreenAuxiliary`, never `CanJoinAllSpaces`),
  so opening one never switches the user to the Space it was last shown on
  and it can appear over a full-screen app. Before each show they are put on
  the display of the window they were opened from (the palette, which may
  have been dragged off the pointer's display, or the permissions window),
  or under the pointer from the tray and first launch; a frame lying wholly
  inside that display's work area is kept, anything else is centred and
  shrunk to fit (another display, an unplugged one, a resolution change).
  The permissions window is placed only when it is not already showing, so
  docking beside System Settings is left alone. Windows and Linux keep the
  OS placement.
- `SettingsView.svelte` — the Settings window: a sidebar of pages
  (*General* / *Appearance* / *Shortcuts*, then *Privacy* / *AI* / *CLI* /
  *Advanced*) that turns into a page menu below 680px, and the selected
  page built from the grouped-row parts in `components/settings/`
  (`SettingsSection`, `SettingsRow`, `SettingsToggle`). While auto-paste is
  on, the *General* auto-paste row says what it still needs: on macOS that
  the Accessibility grant is missing (or could not be checked), with an
  "Allow…" that opens the permissions window below and starts the grant;
  on Linux (Wayland) that the `wtype` helper is missing, with "Check
  again"; on Windows nothing. *Advanced*'s capability list offers the same
  "Allow…" on macOS and keeps the install hint as text elsewhere. Denylists are edited as
  multi-line textareas serialised back into `string[]`; capture kinds,
  paste format, recent ordering, total storage limit, and appearance
  are exposed as structured controls.
- `lib/permissions.ts` — derives the 5-value `PermissionUiState`
  (`NotRequested` / `PromptShownNotGranted` / `Granted` /
  `RevokedAfterGranted` / `Unavailable`) from the `PermissionStatus`
  snapshot, the `OnboardingSettings` sticky markers and the platform tag
  (only macOS ever leaves `Unavailable`), for the palette chip, the
  *General* auto-paste row and the palette's grant toast, plus a one-shot
  `refreshPermissionsOnce` that Settings runs on focus. It holds no poller:
  the permissions window's watch runs in Rust.
- Permissions window wording and steps. The window leads with what the
  permission is for (auto-paste into the app in use) and that copying works
  without it, and names System Settings' own list only inside the steps.
  The steps come as a checklist chosen by the snapshot's `grantFlow`
  (`nagori_platform::PasteGrantFlow`, decided in the platform layer, so the
  page never checks OS versions): before macOS 27.3 *open the Accessibility
  list → drag the icon in → turn the switch on*, with the drag banner and the
  "without dragging" route; from 27.3 *open System & App Protection
  Override → "+" → Choose App… → choose the apps to paste into*, without a
  drag source (the backend offers one only on the older flow) and without
  asking for the whole Mac. A step is ticked only from what needs no further
  permission: System Settings opened (the assist opened it and watches its
  window) and the grant read back: any grant ticks adding the app, but
  choosing the targets ticks only for the whole Mac. A grant per app
  (`limited`) may still have no app at *Always* — a newly added app starts at
  *Ask First*, and `AXIsProcessTrusted()` is already true then while no
  per-app answer is (measured on 27.3) — so that step is neither ticked nor
  left as the next to do: it becomes *Check each app you paste into*, saying
  the app cannot tell *Always* from *Ask First* and that the whole Mac is not
  needed, so a user whose apps are already at *Always* is not pushed further.
  The window, Settings' auto-paste row and *Advanced*'s capability list say
  "Allowed per app" (auto-paste in the apps set to *Always*, a copy in those
  at *Ask First*) with *Change apps…*. That link opens the pane through the
  same launch as the assisted grant (never once the window closed meanwhile);
  when the pane cannot open, the grant stays limited and the window shows the
  failure, a retry and the path to open it by hand. An unknown answer ticks
  nothing past opening. The
  palette chip, the grant toast, the failure hints, the tray item ("Set Up
  Auto-Paste…") and the update note use the same purpose-first wording.
- Permissions window (`routes/PermissionsRoute.svelte`, Rust in
  `src-tauri/src/permission_assist/`, native parts in
  `nagori-platform-macos::permission_assist`) — a small window, label
  `permissions`, created on first use, that grants Accessibility in one
  step. macOS only (`assists_with`: auto-paste must need a permission, not
  a helper tool); elsewhere every way in is a no-op and no check or watch
  runs. It opens from *General*'s and *Advanced*'s "Allow…" (assist starts
  at once), from the palette's chip (window only), from the tray's "Set Up Auto-Paste…" item — present only while auto-paste is on and the last
  definite check (the window's own, or any `get_permissions` read) found
  the grant missing — and, as a welcome, on first launch:
  `surface_first_launch_setup` waits for the persisted settings, and when
  auto-paste is on and neither `onboarding.completedAt` nor
  `onboarding.accessibilityFirstGrantedAt` is set, shows the welcome only
  after a check confirms the grant is missing. Closing the welcome stamps
  `completedAt`, so it shows once. `begin_permission_assist` checks without prompting
  (the runtime's `request_accessibility(false)`; a `probe_timed_out` answer counts as
  "could not tell", not "denied"), opens System Settings on the
  Accessibility list when the grant is missing, and starts two tasks: a
  2 s watch capped at 60 s, and a 300 ms docking loop that finds System
  Settings' main window from the window list (owner pid, layer and bounds
  only — no Screen Recording), keeps the permissions window beside it in the
  screen's visible frame (right, else left, top-aligned), floats it only
  while System Settings or Nagori is in front, and stops following once the
  user moves it or System Settings closes. A transparent `NSView` laid over
  the page's app icon starts a real drag of the `.app` bundle from
  `mouseDragged:` (dropping it on the Accessibility list adds and enables
  the app); the grant is judged by polling, never by the drop. All state
  lives in a Rust session (`SessionState`), and the page only renders the
  snapshots it receives on a `tauri::ipc::Channel` — the webview has no event
  permission — while every command it sends carries the session
  `generation`. Closing (buttons, Esc, the window's close button) ends the
  session: tasks cancelled, drag source removed, always-on-top cleared.

The `stores/settings.svelte.ts` store is the single source for
`captureEnabled()`, `accessibilityState()`, and
`accessibilityGranted()`; status bar and onboarding banner subscribe
to it.

**DTOs** (`apps/desktop/src-tauri/src/dto.rs`):

```ts
type SearchResultDto = {
  id: string;
  kind: "text" | "url" | "code" | "image" | "fileList" | "richText" | "unknown";
  preview: string;
  score: number;
  createdAt: string;
  sourceAppName?: string;
  pinned: boolean;
  sensitivity: "Unknown" | "Public" | "Private" | "Secret" | "Blocked";
  rankReasons: string[];
  // Basename-first projection for fileList rows so the palette leads with
  // filenames + a home-folded location instead of a shared absolute prefix.
  // Hydrated from the canonical paths only for Public/Unknown rows; absent for
  // other kinds and for sensitive file lists (those fall back to `preview`).
  fileSummary?: {
    total: number;
    representativeNames: string[];
    commonParentDisplay?: string;
    locationCount?: number;
  };
};

type EntryDto = {
  id: string; kind: string; text?: string;
  preview: string; createdAt: string; updatedAt: string;
  lastUsedAt?: string; useCount: number; pinned: boolean;
  sourceAppName?: string; sensitivity: string;
};
```

**Sanitized errors.** `CommandError { code, message, recoverable }` is
the only error shape the frontend sees. File system paths, raw OS
errors, and clipboard content never cross this boundary.

## Desktop shell integration

Wired in `apps/desktop/src-tauri/src/lib.rs`, all reacting to a single
`tokio::sync::watch` channel that broadcasts every `AppSettings`
change.

- **Tray (`tauri::tray::TrayIcon`)** — system tray icon (macOS menu
  bar, Windows notification area, Linux StatusNotifierItem /
  `libayatana-appindicator`) with *Show Palette*, *Capture Clipboard*
  (a `CheckMenuItem` whose checkmark tracks `capture_enabled`; the tray
  glyph also dims to a paused variant — the same icon with its alpha
  scaled down — while capture is off, so the state reads at a glance
  without opening the menu), *Settings…*,
  *Clear History* (shows the palette and emits
  `nagori://clear_history_requested` so the palette's confirmation dialog —
  the only one either surface has — always asks first), *Quit Nagori*. The settings entry emits the Tauri event
  `nagori://navigate` with payload `"settings"`; the frontend listens
  via `@tauri-apps/api/event` and switches its route. Visibility is
  gated by `AppSettings.show_in_menu_bar`; toggling the setting hides
  or re-shows the tray icon at runtime. The tray and the palette shortcut
  are the only ways back into the app (there is no Dock / taskbar
  presence), so while the palette shortcut is not bound — a pure Wayland
  session, an accelerator another app holds, a cleared binding — the tray
  stays visible regardless of the setting (`tray_should_be_visible`), and
  Settings locks the toggle with an explanation. Install failures on Linux
  sessions without `StatusNotifierItem` support are logged and the rest
  of the app stays usable through the in-window controls.
- **macOS activation policy** — when `tray::install` succeeds,
  `setup()` calls `app.set_activation_policy(ActivationPolicy::Accessory)`
  on macOS so no Dock icon ever appears and the app is hidden from
  Cmd+Tab, matching the per-window `skipTaskbar: true` intent. The
  Dock entry is controlled per-process by NSApp's activation policy
  (not per-window), so without `Accessory` it would flicker in and
  out every time the palette is shown / hidden. The flip is gated on
  tray install actually succeeding: a session that has neither tray
  nor Dock icon would leave the (hidden) main window reachable only
  through the palette hotkey, which is a poor recovery path if the
  hotkey itself failed to register. The fallback branch returns
  early before this call, leaving the default `Regular` policy in
  place so the error window stays reachable via the Dock and
  Cmd+Tab even though tray installation is skipped there.
- **Auto-launch (`tauri-plugin-autostart`)** — wires the platform-native
  launcher: a `LaunchAgent` plist under `~/Library/LaunchAgents` on
  macOS, an `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
  registry entry on Windows, and a `~/.config/autostart/<bundle>.desktop`
  file on Linux. The settings subscriber keeps the launcher in sync
  with `AppSettings.auto_launch`; toggling the checkbox enables /
  disables the entry without a relaunch.
- **Secondary hotkeys** — `AppSettings.secondary_hotkeys`
  (`SecondaryHotkeyAction → accelerator`) is reconciled by the same
  watch channel. `RepasteLast` re-pastes the most recent entry. Only
  non-destructive actions are eligible: a global shortcut fires with no
  palette open and no confirmation in front of it, so *Clear history* is a
  palette chord (⌘⌥⌫) rather than a global one. A binding stored for it by an
  older build is dropped on load instead of failing the settings row.
  Conflicts surface via the same `nagori://hotkey_register_failed` event used
  by the primary hotkey.
- **Clear-on-quit** — when `AppSettings.clear_on_quit` is true,
  `perform_exit_cleanup` (run from `RunEvent::ExitRequested` — i.e. tray
  Quit, `Cmd`/`Ctrl+Q`, dock-menu Quit, or `nagori daemon stop` against the
  desktop-hosted endpoint) deletes non-pinned entries and purges the
  `nagori-preview/` plaintext temp cache before the tokio runtime tears
  down. Pinned entries are always preserved. The lifecycle itself lives in
  `nagori_daemon::clear_on_quit` and is shared with the standalone daemon
  and the CLI, so every host that owns the store gives the same guarantee:
  * **Quit** — `clear_history_on_quit` writes a
    `<db>.clear-on-quit.pending` marker (a sentinel file beside the DB's
    symlink-resolved path, so every alias of one store shares it) *before*
    the delete and removes it only once the purge completes. The desktop
    bounds the wait at 1 s so a wedged DB cannot freeze the quit path and
    exits right after; the daemon runs the purge after its workers drain on
    `daemon stop`, SIGTERM, or Ctrl-C and waits for it while still holding
    its instance lock, so an abandoned purge can never keep deleting after a
    new owner has started recording.
  * **Open** — `finish_pending_clear_on_quit` finishes the purge fail-closed
    whenever the marker survived (a timed-out / crashed / killed purge),
    before any history is served or captured and under the single-instance
    lock: the desktop runs it during `setup` before any window can show a
    row, `run_daemon` before any worker starts, and the CLI each time it
    opens the store directly (a read takes the lock just for the purge, and
    is refused while a running owner holds it, since that owner is the one
    finishing the purge). Whichever host opens the store next completes the
    purge, so the cleared history is never shown again and nothing recorded
    afterwards is swept by a late purge.
  The marker lives on the filesystem (not in the DB) so it survives even when
  the DB is the contended resource that timed the purge out.
  `WindowEvent::CloseRequested` is *not* a delete trigger: the same
  handler intercepts it on every OS, calls `prevent_close` and hides the
  main window so a `Cmd+W` / `Alt+F4` keystroke keeps the daemon (and the
  webview handle a later palette toggle relies on) alive.
- **Notifications (`tauri-plugin-notification`)** — one-shot "ready"
  alert after setup, plus a state-change toast when `capture_enabled`
  flips. Auto-paste failures emit `nagori://paste_failed`, which
  `emit_paste_failed` always routes to the palette (`"main"`) webview —
  toasts are palette-only, so the Settings window never subscribes. The
  payload carries a classified `reason`
  (`nagori_core::PasteFailureReason` → camelCase token:
  `accessibilityMissing` / `toolMissing` (+ `tool`) / `timeout` /
  `synthUnsupported` / `previousAppLost` / `clipboardChanged` /
  `targetNotAllowed` / `unknown`)
  alongside the curated `error` string. Platform adapters raise
  `AppError::Paste { reason, message }` so the classification survives the
  `AppError → CommandError` collapse (which otherwise genericises
  `Platform` detail); the desktop command layer adds `PreviousAppLost`
  for a focus-restore failure that lives above the adapter. App.svelte
  records every failure in the `pasteDiagnostics` store so the StatusBar
  can leave a persistent diagnostic chip that expands to show localized
  per-reason remediation (e.g. "install `wtype`") and a settings link. A
  separate × button dismisses it; the chip is also cleared on the next successful
  paste or an Accessibility grant. An `accessibilityMissing` reason folds into
  the dedicated accessibility chip rather than stacking a second one. The
  palette has usually hidden by the time a synthesis failure arrives (it
  hides before the keystroke), so when its window does not have focus the
  palette also raises an OS notification through `notify_paste_failure`,
  composed from the same localized per-reason hint. Notifications never take
  focus from the app the user is pasting into. The title separates the two
  outcomes: *Copied, but not pasted* (the clip landed, a manual paste works)
  versus *Nothing was pasted* (`clipboardChanged`: the clipboard holds
  something else now). The command caps the title and body length. The
  palette suppresses the *toast* only for an `accessibilityMissing`
  failure in the not-yet-granted states the StatusBar accessibility chip
  already explains (`NotRequested` / `PromptShownNotGranted`); every other
  reason — and a genuine failure after a passive revoke
  (`RevokedAfterGranted`, whose detection is itself silent) — still
  renders, so the toast stays tied to a real paste attempt. A brief ✓
  toast confirms a fresh grant on the NotGranted→Granted transition,
  seeded from the first *hydrated* state (gated on `settingsState.loaded`)
  so an already-granted cold start does not flash a spurious
  confirmation. No-op silently if notification permission is not granted.
- **Startup fallback window** — when `AppState::try_new()` fails in
  `setup()` (Linux session whose compositor lacks `wlr_data_control` /
  `ext_data_control`, denied data directory, corrupted SQLite file),
  the setup closure builds a small `WebviewWindow` labelled `fallback`
  whose contents are an inline `data:text/html;base64,...` document
  rendered by `fallback::build_fallback_html`. The page surfaces the
  annotated `AppError` (the same wording the CLI's
  `annotate_startup_error` / `annotate_linux_clipboard_error` emit on
  stderr) and links to `docs/platforms.md`. The error string is
  HTML-escaped before embedding so a crafted DB path cannot inject
  markup. `AppState` is intentionally left unmanaged in this branch,
  background tasks / tray / settings subscribers are skipped, and the
  fallback arm of `on_run_event` exits the process via
  `handle.exit(0)` when the user closes the window so the hidden main
  window cannot keep the app alive on macOS.
- **Permissions deep link** — the permissions window opens System
  Settings on the Accessibility list itself (`open(1)` with the
  `x-apple.systempreferences:` URL) instead of asking the OS for its TCC
  dialog. A launch that fails is shown in the window with the manual path
  and a retry rather than swallowed.
- **Updater (`tauri-plugin-updater`)** — registered on every OS so
  `app.updater()` is always wired. `release.yaml` builds bundles for
  macOS arm64, Windows x86_64 (NSIS), and Linux x86_64
  (`deb` + `AppImage`), and a dedicated `updater` job emits one
  consolidated signed `latest.json` covering every row in the matrix,
  so the availability probe runs on every supported OS. Intel macOS is
  not a release target, so the manifest carries no `darwin-x86_64`
  entry. The plugin resolves the host's key in `get_urls` *before* it
  compares versions, so an Intel install from v0.1.1 or earlier gets
  `TargetsNotFound` from `check()` rather than an arm64 bundle it
  cannot launch; `spawn_startup_update_probe` logs that and stays
  quiet, and only the manual check reports it as a failed check. Checking
  never installs anything: bundles the updater can swap in place
  (`.app` / `.dmg`, NSIS, `AppImage`) show an **Install and restart**
  button next to the "View release" link, and only that click runs the
  `commands::install_update` command. It re-runs `updater.check()` and
  refuses when the feed no longer offers the version the user
  confirmed, downloads the bundle (streaming progress to the settings
  webview on `nagori://update_progress`), lets the plugin verify its
  minisign signature, installs it on a blocking thread, and restarts
  through `AppHandle::request_restart`, so the normal
  `RunEvent::ExitRequested` cleanup (worker drain, IPC socket removal,
  `clear_on_quit`) runs first. The Windows NSIS path exits the process
  itself after launching the installer, so the same cleanup is wired
  through the updater's `on_before_exit` hook there; if the installer
  then fails to launch, the command restarts into the current version
  instead of leaving a process whose workers are already stopped. Tauri
  spawns the restarted instance before the old one exits, and the old
  one holds the single-instance lock until the kernel releases it, so
  every restart first writes a `nagori.restart-pending` marker beside the
  lock (`state::restart_handoff`). A launch that finds the lock held and
  a marker younger than a minute waits up to 10 s for it instead of
  showing the "already running" fallback. Only the launch that ends up
  with the lock (or gives up waiting) removes the marker, so a second
  launch racing the restart cannot consume it, and a held lock without
  one is refused at once as before. The bundle swap runs on a blocking
  thread the quit cleanup does not wait for, so a quit requested while
  it runs is prevented and carried out once the swap returns (exiting
  instead of restarting), and a swap is not started once the app is
  already quitting; otherwise a quit could cut an `AppImage` write short
  or, on Windows, exit before the installer launches. On Windows a
  successful swap never returns and the installer's relaunch flag is set
  before it starts, so a quit deferred there still ends with the
  installer starting the updated app. The
  macOS bundle
  is ad-hoc signed, so its designated requirement is the binary's
  cdhash: every update looks like a new app to TCC and the
  Accessibility grant may have to be given again, which the button's
  help text says up front. `deb` installs show "Download manually"
  instead of the button, since the GitHub artefact has to be
  re-installed by hand (no in-app `dpkg` prompt). The release page link
  goes through `commands::open_release_page`, which builds the GitHub
  URL from the version in Rust, because the webview ignores
  `target="_blank"` links. The Homebrew cask declares
  `auto_updates true` so `brew upgrade` does not fight an in-app
  update. The Rust side computes the medium gate
  in `commands::in_place_update_supported()` by delegating to
  `tauri::utils::platform::bundle_type()` — the same signal the
  plugin uses to pick a `latest.json` entry, so the UI advertisement
  and the underlying selection stay aligned — and exposes the result
  as `UpdateInfoDto.download_supported`. The plugin reads its
  endpoint and signing pubkey from `tauri.conf.json`
  (`plugins.updater`); the endpoint resolves
  `https://github.com/mhiro2/nagori/releases/latest/download/latest.json`
  via GitHub's "always points at the newest release asset" redirect,
  so no manifest needs to be edited per release. The bundle config sets
  `createUpdaterArtifacts: true` so the matching `.sig` sidecars land
  next to each bundle. The `bundle` matrix runs in parallel with
  `uploadUpdaterJson: false` on `tauri-action@v1.0.0`, because that
  action's `latest.json` step does an unlocked read-modify-write on a
  single shared release asset and parallel rows would race it; instead
  the downstream `updater` job assembles the manifest once from the
  uploaded signatures, and `publish` depends on `updater`. The `commands::check_for_updates` Tauri command
  wraps `updater.check()` and is surfaced as the "Check for updates
  now" button under Settings → Advanced.
  `AppSettings.auto_update_check`, when enabled, drives the one-shot
  startup probe in `spawn_startup_update_probe`, which surfaces
  availability via an OS notification (the same path used by
  capture/AI state changes). It is also the single network-affecting
  toggle the daemon honours: `nagori doctor` reports it under
  `auto_update_check` so operators can see at a glance whether any
  background network call is permitted. The manual "Check for updates
  now" button bypasses the toggle by design — it is an explicit user
  action.
  `AppSettings.update_channel` (currently fixed to `Stable`) is
  persisted so future Beta/Nightly channels can land without a
  settings migration. The signing keypair is generated once per
  release line via
  `pnpm --dir apps/desktop exec tauri signer generate`; the private
  half lives in the GitHub Actions secrets `TAURI_SIGNING_PRIVATE_KEY`
  / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the public half is committed
  into `tauri.conf.json`. `release.yaml` fails fast when that pubkey
  is empty so an unverifiable bundle never ships. The macOS `.app` /
  `.dmg` are not codesigned (Gatekeeper warns on first launch) and the
  Windows NSIS bundle is not Authenticode-signed (SmartScreen warns on
  first launch), even though the Tauri-side `minisign` signature
  verifies on every platform.
