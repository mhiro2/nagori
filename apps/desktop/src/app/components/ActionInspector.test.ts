import { cleanup, render, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// The fill form refuses text past the fixed entry ceiling; tests shrink it so
// they need no megabyte fixtures.
const limits = vi.hoisted(() => ({ MAX_TEXT_ENTRY_SIZE_BYTES: 512 * 1024 }));
vi.mock('../lib/limits', () => limits);

vi.mock('../lib/tauri', () => ({
  isTauri: vi.fn(() => true),
}));

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

// AI surfaces gate on a wired backend. Default to supported (macOS) so the
// AI-action tests render the buttons; the gating test flips it to false.
vi.mock('../stores/capabilities.svelte', () => ({
  // macOS, where Ctrl+N / Ctrl+P step the menus, whatever host runs the tests.
  capabilitiesState: { capabilities: { platform: 'macos' }, loaded: true },
  aiActionsSupported: vi.fn(() => true),
  imageTextRecognitionSupported: vi.fn(() => false),
}));

// Naming and updating an entry refresh the palette list; the list itself is
// out of scope here.
vi.mock('../stores/searchPages.svelte', () => ({
  refreshCurrent: vi.fn(async () => undefined),
}));
vi.mock('../stores/searchPreview.svelte', () => ({
  reloadPreview: vi.fn(async () => undefined),
}));

import {
  cancelAiAction,
  copySelectionFromPalette,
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
import { isTauri } from '../lib/tauri';
import type {
  AiActionId,
  AiAvailability,
  AiStreamEvent,
  EditableEntryText,
  EntryDto,
  SearchResultDto,
} from '../lib/types';
import { forgetActionResult } from '../stores/actionResult.svelte';
import { aiActionsSupported, imageTextRecognitionSupported } from '../stores/capabilities.svelte';
import { refreshCurrent } from '../stores/searchPages.svelte';
import { reloadPreview } from '../stores/searchPreview.svelte';
import { settingsState } from '../stores/settings.svelte';
import { sampleSearchResult } from '../test-helpers/fixtures';
import ActionInspector from './ActionInspector.svelte';

const sample = (overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sampleSearchResult({ id: 'entry-id', preview: 'value', rankReasons: [], ...overrides });

const sampleEntry = (overrides: Partial<EntryDto> = {}): EntryDto => ({
  id: 'saved-1',
  kind: 'text',
  preview: 'result body',
  createdAt: '2026-05-05T00:00:00Z',
  updatedAt: '2026-05-05T00:00:00Z',
  useCount: 0,
  pinned: false,
  sensitivity: 'Public',
  representationSummary: [],
  ...overrides,
});

const REVIEW =
  '{{対象}} のレビューをお願いします。希望日は {{期限}} です。気になる点は {{対象}} の PR にコメントしてください。';
const namedPin = (overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sample({ pinned: true, label: 'レビュー依頼', ...overrides });

const editable = (text: string): EditableEntryText => ({ text, contentHash: 'hash-opened' });

// The streaming text actions the inspector surfaces.
const TEXT_ACTIONS: AiActionId[] = [
  'Summarize',
  'Translate',
  'Rewrite',
  'FormatMarkdown',
  'ExtractTasks',
  'ExplainCode',
];

const availability = (actionsAvailable: boolean): AiAvailability => ({
  overallStatus: actionsAvailable ? 'available' : 'disabled',
  actions: TEXT_ACTIONS.map((action) => {
    const entry: AiAvailability['actions'][number] = {
      action,
      // Unavailable here means the OS side (Apple Intelligence off), which
      // keeps the actions listed with a reason; turned off in Nagori's own
      // settings is covered separately.
      status: actionsAvailable ? 'available' : 'os_unavailable',
      available: actionsAvailable,
    };
    if (!actionsAvailable) {
      entry.remediation = 'ai.unavailable.apple_intelligence_not_enabled';
    }
    return entry;
  }),
});

beforeEach(() => {
  forgetActionResult();
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(getAiAvailability).mockResolvedValue(availability(true));
  vi.mocked(aiActionsSupported).mockReturnValue(true);
});

afterEach(cleanup);

const flush = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

// Deliver one message on the channel the latest `startAiAction` call opened,
// as the backend does for a streaming run.
const aiEvent = (event: AiStreamEvent): void => {
  vi.mocked(startAiAction).mock.calls.at(-1)?.[2]?.(event);
};

// The backend starts streaming before `startAiAction` returns its id, so a
// fast run can deliver its events — including its only terminal one — first.
const startAfterEvents = (): ((id: string) => void) => {
  let resolveStart: ((id: string) => void) | undefined;
  vi.mocked(startAiAction).mockReturnValue(
    new Promise<string>((r) => {
      resolveStart = r;
    }),
  );
  return (id) => resolveStart?.(id);
};

/// Select part of a text node and dispatch the copy the webview would.
const copySelection = (node: Node, start: number, end: number): Event => {
  window.getSelection()?.setBaseAndExtent(node, start, node, end);
  const copy = new Event('copy', { bubbles: true, cancelable: true });
  node.parentElement?.dispatchEvent(copy);
  return copy;
};

describe('ActionInspector', () => {
  it('renders nothing when open is false', () => {
    const { container } = render(ActionInspector, {
      props: { open: false, target: sample(), onClose: () => {} },
    });
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();
  });

  it('renders the docked panel with the deterministic and AI actions in one list', () => {
    const { getByTestId, getByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    expect(getByTestId('action-inspector')).toBeTruthy();
    // Deterministic actions.
    expect(getByText('Summarize (first sentence)')).toBeTruthy();
    expect(getByText('Format JSON')).toBeTruthy();
    expect(getByText('Extract tasks')).toBeTruthy();
    expect(getByText('Redact secrets')).toBeTruthy();
    // AI actions: no `AI:` prefix; surfaced with a badge instead. The AI
    // "extract tasks" reads as "Organize tasks" so it no longer collides with
    // the deterministic entry.
    expect(getByText('Summarize')).toBeTruthy();
    expect(getByText('Rewrite')).toBeTruthy();
    expect(getByText('Format as Markdown')).toBeTruthy();
    expect(getByText('Organize tasks')).toBeTruthy();
    expect(getByText('Explain code')).toBeTruthy();
  });

  it('hides AI actions (and the unavailable footnote) when no backend is wired', async () => {
    vi.mocked(aiActionsSupported).mockReturnValue(false);
    const { getByTestId, queryByTestId, queryByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush(); // let any availability effect settle
    // Quick actions still render.
    expect(getByTestId('quick-FormatJson')).toBeTruthy();
    // No AI action buttons.
    for (const action of TEXT_ACTIONS) {
      expect(queryByTestId(`ai-${action}`)).toBeNull();
    }
    // The "AI unavailable" footnote is suppressed, not just empty.
    expect(queryByText('AI actions are unavailable right now.')).toBeNull();
    // And the probe is never even issued.
    expect(getAiAvailability).not.toHaveBeenCalled();
  });

  it('names the target in a form view, its kind in the interface language', async () => {
    const user = userEvent.setup();
    vi.mocked(getEntryLabel).mockResolvedValueOnce(null);
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ preview: 'hello there' }), onClose: () => {} },
    });
    // The menu leaves the target to the list behind it.
    expect(queryByTestId('action-target')).toBeNull();
    await user.click(getByTestId('entry-name'));
    await flush();
    const target = getByTestId('action-target');
    expect(within(target).getByText('hello there')).toBeTruthy();
    // The kind is named in the interface language, as in the preview.
    expect(within(target).getByText('Text')).toBeTruthy();
  });

  it('shows a transform result beside the original body', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: '{\n  "a": 1\n}', warnings: [] });
    const { getByTestId, findByTestId, queryByTestId } = render(ActionInspector, {
      props: {
        open: true,
        target: sample({ preview: '{"a":1}' }),
        sourceText: '{"a":1}',
        onClose: () => {},
      },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await findByTestId('action-result');
    expect(getByTestId('action-source').textContent).toContain('{"a":1}');
    // The entry's own body in the editor has no "before" to compare with.
    await user.click(getByTestId('action-back'));
    vi.mocked(getEditableEntryText).mockResolvedValueOnce(editable('{"a":1}'));
    await user.click(getByTestId('entry-edit'));
    await findByTestId('action-result-editor');
    expect(queryByTestId('action-source')).toBeNull();
  });

  it('invokes onClose from the close button of the work view', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'done', warnings: [] });
    const { getByTestId, container } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose },
    });
    await user.click(getByTestId('quick-FormatJson'));
    const closeBtn = container.querySelector('.close');
    expect(closeBtn).toBeTruthy();
    expect(getByTestId('action-inspector')).toBeTruthy();
    await user.click(closeBtn as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('dispatches runQuickAction with the target id and renders the result', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({
      text: 'first sentence.',
      warnings: [],
    });

    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'abc' }), onClose: () => {} },
    });
    await user.click(getByTestId('quick-SummarizeFirstSentence'));
    expect(runQuickAction).toHaveBeenCalledWith('SummarizeFirstSentence', 'abc');
    expect(await findByText('first sentence.')).toBeTruthy();
  });

  it('surfaces the error message when a quick action rejects', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockRejectedValue(new Error('bad json'));

    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    expect(await findByText('bad json')).toBeTruthy();
  });

  it('disables every action button while a request is in flight', async () => {
    const user = userEvent.setup();
    let resolve: ((value: { text: string; warnings: string[] }) => void) | undefined;
    vi.mocked(runQuickAction).mockReturnValue(
      new Promise((r) => {
        resolve = r;
      }),
    );

    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    const picker = getByTestId('action-picker');
    const actionButtons = within(picker).getAllByRole('button');
    expect(actionButtons.length).toBeGreaterThan(0);
    for (const btn of actionButtons) {
      expect((btn as HTMLButtonElement).disabled).toBe(true);
    }
    resolve?.({ text: 'done', warnings: [] });
  });

  it('streams an AI summary via the request-scoped events', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-1');

    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'abc' }), onClose: () => {} },
    });
    await flush(); // let the availability probe resolve
    await user.click(getByTestId('ai-Summarize'));
    expect(startAiAction).toHaveBeenCalledWith('Summarize', 'abc', expect.any(Function), undefined);
    await flush(); // let startAiAction resolve so aiRequestId is set

    aiEvent({ kind: 'delta', payload: { requestId: 'req-1', seq: 0, text: 'Hello ' } });
    aiEvent({
      kind: 'done',
      payload: {
        requestId: 'req-1',
        finalText: 'Hello world',
        warnings: [],
      },
    });
    expect(await findByText('Hello world')).toBeTruthy();
  });

  it('starts a non-summarize AI action with its own id', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-2');

    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'xyz' }), onClose: () => {} },
    });
    await flush(); // let the availability probe resolve
    await user.click(getByTestId('ai-Rewrite'));
    expect(startAiAction).toHaveBeenCalledWith('Rewrite', 'xyz', expect.any(Function), undefined);
  });

  it('asks for the language before translating, the one Nagori is shown in first', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-3');
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'abc' }), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Translate'));
    expect(startAiAction).not.toHaveBeenCalled();
    expect(getByTestId('translate-to')).toBeTruthy();
    expect(queryByTestId('ai-Summarize')).toBeNull();
    await flush();
    expect(document.activeElement).toBe(getByTestId('translate-en'));

    await user.keyboard('{ArrowDown}{Enter}');
    expect(startAiAction).toHaveBeenCalledWith('Translate', 'abc', expect.any(Function), 'ja');
    await flush();
    expect(getByTestId('action-inspector').dataset.view).toBe('work');
  });

  it('drops the languages when translating is turned off meanwhile', async () => {
    const user = userEvent.setup();
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Translate'));
    settingsState.settings = {
      ai: { enabled: false, allowedActions: [] },
    } as unknown as NonNullable<typeof settingsState.settings>;
    try {
      await flush();
      expect(queryByTestId('translate-to')).toBeNull();
      expect(getByTestId('action-inspector').contains(document.activeElement)).toBe(true);
    } finally {
      settingsState.settings = undefined;
    }
  });

  it('steps back from the languages to the action they belong to', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose },
    });
    await flush();
    await user.click(getByTestId('ai-Translate'));
    await flush();
    await user.keyboard('{Escape}');
    await flush();
    expect(onClose).not.toHaveBeenCalled();
    expect(queryByTestId('translate-to')).toBeNull();
    expect(document.activeElement).toBe(getByTestId('ai-Translate'));
  });

  it('says where to get a language macOS does not have yet', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-4');
    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Translate'));
    await user.click(getByTestId('translate-ko'));
    await flush();
    aiEvent({
      kind: 'error',
      payload: {
        requestId: 'req-4',
        code: 'asset_missing',
        message: 'internal wording',
        remediation: 'ai.unavailable.asset_missing',
      },
    });
    expect(await findByText(/Translation Languages/)).toBeTruthy();
  });

  it('disables the AI button with a reason when it is unavailable', async () => {
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    expect((getByTestId('ai-Summarize') as HTMLButtonElement).disabled).toBe(true);
    // The remediation hint for the disabled state is surfaced once under the
    // list (and as each row's tooltip), not repeated on every row.
    expect(getByTestId('actions-ai-reason').textContent).toBe(
      'Enable Apple Intelligence in System Settings to use AI actions.',
    );
    expect(within(getByTestId('ai-Summarize')).queryByText(/Enable Apple Intelligence/)).toBeNull();
    expect(getByTestId('ai-Summarize').getAttribute('title')).toBe(
      'Enable Apple Intelligence in System Settings to use AI actions.',
    );
  });

  it('lists only the actions that apply to an image target', async () => {
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'image' }), onClose: () => {} },
    });
    await flush();
    const keys = within(getByTestId('action-picker'))
      .getAllByRole('button')
      .map((btn) => btn.dataset.testid);
    // Any entry can be named, an image included; the text actions are left
    // out rather than listed as disabled.
    expect(keys).toEqual(['entry-name']);
    expect((getByTestId('entry-name') as HTMLButtonElement).disabled).toBe(false);
  });

  it('opens straight into the editor and leaves it on Escape', async () => {
    const user = userEvent.setup();
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('draft'));
    const onClose = vi.fn();
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose, startWith: 'entry-edit' },
    });
    // The work view shows at once; the menu never does.
    expect(queryByTestId('entry-edit')).toBeNull();
    await flush();
    expect(getEditableEntryText).toHaveBeenCalledWith('entry-id');
    const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;
    expect(editor.value).toBe('draft');
    editor.focus();
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('opens a named pin straight into its fields', async () => {
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
    const { getByTestId } = render(ActionInspector, {
      props: {
        open: true,
        target: namedPin(),
        onClose: () => {},
        startWith: 'entry-fill-template',
      },
    });
    await flush();
    expect(getByTestId('template-field')).toBeTruthy();
  });

  it('edits a named pin whose whole body turns out to have no fields', async () => {
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('No fields here'));
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: namedPin(), onClose: () => {}, startWith: 'entry-edit' },
    });
    await flush();
    expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe(
      'No fields here',
    );
  });

  it('fills in a named pin whose fields lie past the shown preview', async () => {
    vi.mocked(getEditableEntryText).mockResolvedValue(editable(`${'x'.repeat(10)} {{name}}`));
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: namedPin(), onClose: () => {}, startWith: 'entry-edit' },
    });
    await flush();
    expect(getByTestId('template-field')).toBeTruthy();
  });

  it('falls back to the menu when the entry may not be edited', async () => {
    const { getByTestId } = render(ActionInspector, {
      props: {
        open: true,
        target: sample({ sensitivity: 'Secret' }),
        onClose: () => {},
        startWith: 'entry-edit',
      },
    });
    await flush();
    expect(getEditableEntryText).not.toHaveBeenCalled();
    expect((getByTestId('entry-edit') as HTMLButtonElement).disabled).toBe(true);
  });

  it('edits the entry body, pastes the edit once, and can update the item', async () => {
    const user = userEvent.setup();
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('SELECT * FROM t WHERE id = 1'));
    const { getByTestId, getByRole, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('entry-edit'));
    expect(getEditableEntryText).toHaveBeenCalledWith('entry-id');
    const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;
    expect(editor.value).toBe('SELECT * FROM t WHERE id = 1');

    await user.clear(editor);
    await user.type(editor, 'SELECT * FROM t WHERE id = 42');
    await user.click(getByRole('button', { name: /^Paste$/ }));
    expect(pasteTextFromPalette).toHaveBeenLastCalledWith(
      'SELECT * FROM t WHERE id = 42',
      undefined,
    );
    expect(updateEntryText).not.toHaveBeenCalled();

    await user.click(getByTestId('action-update-entry'));
    expect(updateEntryText).toHaveBeenCalledWith(
      'entry-id',
      'hash-opened',
      'SELECT * FROM t WHERE id = 42',
    );
    expect(refreshCurrent).toHaveBeenCalledWith(['entry-id']);
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');
    expect(getByTestId('action-update-entry').textContent).toBe('Updated');

    // Typing while an update is in flight: the saved text is not what the
    // editor shows, so it must not read as updated.
    let finish: ((contentHash: string) => void) | undefined;
    vi.mocked(updateEntryText).mockImplementationOnce(
      () => new Promise<string>((resolve) => (finish = resolve)),
    );
    await user.type(editor, ' LIMIT 1');
    await user.click(getByTestId('action-update-entry'));
    await user.type(editor, '0');
    finish?.('hash-second');
    await flush();
    expect(getByTestId('action-update-entry').textContent).toBe('Update item');
    // Each update goes on from the body the one before it stored.
    expect(vi.mocked(updateEntryText).mock.lastCall?.[1]).toBe('hash-updated');
    await user.click(getByTestId('action-update-entry'));
    expect(vi.mocked(updateEntryText).mock.lastCall?.[1]).toBe('hash-second');

    // A transform result is editable too, but it is not the entry's body, so
    // it can only be pasted, copied or saved as a new item.
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('quick-FormatJson'));
    expect(queryByTestId('action-update-entry')).toBeNull();
    await user.click(getByRole('button', { name: /^Edit$/ }));
    expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe('result body');
    expect(queryByTestId('action-update-entry')).toBeNull();
  });

  it('keeps the edit on screen when the entry changed since it was opened', async () => {
    const user = userEvent.setup();
    vi.mocked(reloadPreview).mockClear();
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('old body'));
    vi.mocked(updateEntryText).mockRejectedValueOnce({
      code: 'entries_changed',
      message: 'changed',
      recoverable: true,
    });
    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('entry-edit'));
    await user.type(getByTestId('action-result-editor'), ' edited');
    await user.click(getByTestId('action-update-entry'));
    expect(await findByText(/It changed since you opened it/)).toBeTruthy();
    expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe(
      'old body edited',
    );
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');
  });

  it('clears the previous edit while the entry body reloads', async () => {
    const user = userEvent.setup();
    vi.mocked(getEditableEntryText).mockResolvedValueOnce(editable('first body'));
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('entry-edit'));
    await user.type(getByTestId('action-result-editor'), ' edited');
    let finish: ((body: EditableEntryText) => void) | undefined;
    vi.mocked(getEditableEntryText).mockImplementationOnce(
      () => new Promise<EditableEntryText>((resolve) => (finish = resolve)),
    );
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('entry-edit'));
    expect(queryByTestId('action-result-editor')).toBeNull();
    expect(queryByTestId('action-result')).toBeNull();
    finish?.(editable('first body'));
    await flush();
    expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe('first body');
  });

  it.each([
    ['the menu closes', { open: false, target: sample() }],
    ['the selection moves to another row', { open: true, target: sample({ id: 'other' }) }],
  ])('drops the old body of an update that lands after %s', async (_label, next) => {
    vi.mocked(reloadPreview).mockClear();
    vi.mocked(refreshCurrent).mockClear();
    const user = userEvent.setup();
    vi.mocked(getEditableEntryText).mockResolvedValue(editable('old body'));
    const { getByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('entry-edit'));
    await user.type(getByTestId('action-result-editor'), ' edited');
    let finish: ((contentHash: string) => void) | undefined;
    vi.mocked(updateEntryText).mockImplementationOnce(
      () => new Promise<string>((resolve) => (finish = resolve)),
    );
    await user.click(getByTestId('action-update-entry'));
    await rerender({ ...next, onClose: () => {} });
    expect(reloadPreview).not.toHaveBeenCalled();
    finish?.('hash-updated');
    await flush();
    // The saved body replaced the old one, so the old one may not stay
    // cached for the next Enter to paste.
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');
    expect(refreshCurrent).toHaveBeenCalledWith(['entry-id']);
  });

  it('drops the old preview of an image whose text lands after the menu closed', async () => {
    vi.mocked(reloadPreview).mockClear();
    vi.mocked(refreshCurrent).mockClear();
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(true);
    let finish: ((value: { text: string; lines: []; masked: boolean }) => void) | undefined;
    vi.mocked(recognizeImageText).mockImplementationOnce(
      () => new Promise((resolve) => (finish = resolve)),
    );
    const user = userEvent.setup();
    const { getByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'image' }), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('entry-extract-text'));
    await rerender({ open: false, target: sample({ kind: 'image' }), onClose: () => {} });
    finish?.({ text: 'token [REDACTED]', lines: [], masked: true });
    await flush();
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');
    expect(refreshCurrent).toHaveBeenCalledWith(['entry-id']);
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(false);
  });

  it('extracts the text of an image into an editable result', async () => {
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(true);
    vi.mocked(recognizeImageText).mockResolvedValue({
      text: 'error: connection refused',
      lines: [],
      masked: false,
    });
    const user = userEvent.setup();
    const { getByTestId, getByRole } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'image' }), onClose: () => {} },
    });
    await flush();
    const extract = getByTestId('entry-extract-text') as HTMLButtonElement;
    expect(extract.disabled).toBe(false);
    await user.click(extract);
    expect(recognizeImageText).toHaveBeenCalledWith('entry-id');
    expect(getByTestId('action-result').textContent).toBe('error: connection refused');
    await user.click(getByRole('button', { name: /^Copy$/ }));
    expect(copyTextFromPalette).toHaveBeenLastCalledWith('error: connection refused', undefined);

    // The stored text changed, so the preview (and any cached copy) is read
    // again, masked or not.
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');

    // An image with no text says so instead of showing an empty result.

    vi.mocked(recognizeImageText).mockResolvedValue({ text: '  ', lines: [], masked: false });
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('entry-extract-text'));
    expect(getByRole('alert').textContent).toBe('No text was found in this image.');

    // Text that masked the image refreshes the list and the preview.
    vi.mocked(recognizeImageText).mockResolvedValue({
      text: 'token [REDACTED]',
      lines: [],
      masked: true,
    });
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('entry-extract-text'));
    expect(refreshCurrent).toHaveBeenCalledWith(['entry-id']);
    expect(reloadPreview).toHaveBeenCalledWith('entry-id');
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(false);
  });

  it('offers text extraction only for readable images on a supporting host', async () => {
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(true);
    const { getByTestId, queryByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    const extract = (): HTMLButtonElement => getByTestId('entry-extract-text') as HTMLButtonElement;
    // Not an image: the action is left out.
    expect(queryByTestId('entry-extract-text')).toBeNull();
    await rerender({
      open: true,
      target: sample({ kind: 'image', sensitivity: 'Private' }),
      onClose: () => {},
    });
    expect(extract().disabled).toBe(true);
    expect(extract().getAttribute('title')).toBe("Masked images aren't read.");
    vi.mocked(imageTextRecognitionSupported).mockReturnValue(false);
  });

  describe('filling in a named pin', () => {
    afterEach(() => {
      limits.MAX_TEXT_ENTRY_SIZE_BYTES = 512 * 1024;
    });

    it('asks once per field and opens the filled text as a one-off output', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable(REVIEW));
      const { getByTestId, getAllByTestId, getByRole, queryByTestId, queryByRole } = render(
        ActionInspector,
        { props: { open: true, target: namedPin(), onClose: () => {} } },
      );
      await user.click(getByTestId('entry-fill-template'));
      const inputs = getAllByTestId('template-field');
      expect(inputs).toHaveLength(2);
      const submit = getByTestId('template-fill-submit') as HTMLButtonElement;
      expect(submit.disabled).toBe(true);

      await user.type(inputs[0]!, 'nagori#12{Shift>}{Enter}{/Shift}本文');
      // A blank field blocks filling.
      expect(submit.disabled).toBe(true);
      await user.type(inputs[1]!, '金曜');
      await user.click(submit);

      const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;
      expect(editor.value).toBe(
        'nagori#12\n本文 のレビューをお願いします。希望日は 金曜 です。気になる点は nagori#12\n本文 の PR にコメントしてください。',
      );
      expect(queryByTestId('template-fill-form')).toBeNull();
      // Neither replacing the pin nor keeping the filled text is offered.
      expect(queryByTestId('action-update-entry')).toBeNull();
      expect(queryByRole('button', { name: 'Save as new entry' })).toBeNull();

      await user.click(getByRole('button', { name: /^Copy$/ }));
      expect(copyTextFromPalette).toHaveBeenLastCalledWith(editor.value, undefined);
      await user.click(getByRole('button', { name: /^Paste$/ }));
      expect(pasteTextFromPalette).toHaveBeenLastCalledWith(editor.value, undefined);
      expect(updateEntryText).not.toHaveBeenCalled();
      expect(saveAiResult).not.toHaveBeenCalled();
    });

    it('does not remember the filled text for the session', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const target = namedPin();
      const { getByTestId, queryByTestId, rerender } = render(ActionInspector, {
        props: { open: true, target, onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      await user.type(getByTestId('action-result-editor'), '!');
      await rerender({ open: false, target, onClose: () => {} });
      await rerender({ open: true, target, onClose: () => {} });
      await flush();
      expect(queryByTestId('action-result-editor')).toBeNull();
      expect(getByTestId('action-inspector').textContent).not.toContain('Ada');
    });

    it('discards the typed values on cancel without touching the clipboard', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const { getByTestId, getByRole, queryByTestId } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByRole('button', { name: 'Cancel' }));
      expect(queryByTestId('template-fill-form')).toBeNull();
      await user.click(getByTestId('entry-fill-template'));
      expect((getByTestId('template-field') as HTMLTextAreaElement).value).toBe('');
      expect(copyTextFromPalette).not.toHaveBeenCalled();
      expect(pasteTextFromPalette).not.toHaveBeenCalled();
    });

    it('drops the form when re-targeted to another entry', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const { getByTestId, queryByTestId, rerender } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await rerender({ open: true, target: namedPin({ id: 'other' }), onClose: () => {} });
      expect(queryByTestId('template-fill-form')).toBeNull();
    });

    it('says so when the pin has no fields, leaving unclosed braces alone', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('fn main() { {{ }} {{open'));
      const { getByTestId, queryByTestId, getByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      expect(queryByTestId('template-fill-form')).toBeNull();
      expect(getByRole('alert').textContent).toContain('no {{field}} placeholders');
    });

    it('refuses a filled text larger than the entry size limit', async () => {
      const user = userEvent.setup();
      limits.MAX_TEXT_ENTRY_SIZE_BYTES = 16;
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const { getByTestId, queryByTestId, getByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'a much longer name');
      await user.click(getByTestId('template-fill-submit'));
      expect(getByRole('alert').textContent).toContain('size limit');
      expect(queryByTestId('action-result-editor')).toBeNull();
    });

    it('keeps an edited fill within the size limit on copy and paste', async () => {
      const user = userEvent.setup();
      limits.MAX_TEXT_ENTRY_SIZE_BYTES = 16;
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const { getByTestId, getByRole, getAllByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      await user.type(getByTestId('action-result-editor'), ' and a much longer tail');
      await user.click(getByRole('button', { name: /^Copy$/ }));
      await user.click(getByRole('button', { name: /^Paste$/ }));
      expect(copyTextFromPalette).not.toHaveBeenCalled();
      expect(pasteTextFromPalette).not.toHaveBeenCalled();
      expect(getAllByRole('alert').some((el) => el.textContent?.includes('size limit'))).toBe(true);
    });

    it('drops the filled text as soon as another action starts', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValueOnce(editable('Hi {{name}}'));
      const { getByTestId, queryByTestId, queryByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      // Edit text: its body is still loading when the work area resets.
      let finish: ((body: EditableEntryText) => void) | undefined;
      vi.mocked(getEditableEntryText).mockImplementationOnce(
        () => new Promise<EditableEntryText>((resolve) => (finish = resolve)),
      );
      await user.click(getByTestId('action-back'));
      await user.click(getByTestId('entry-edit'));
      expect(queryByTestId('action-result-editor')).toBeNull();
      expect(queryByRole('button', { name: 'Save as new entry' })).toBeNull();
      finish?.(editable('Hi {{name}}'));
      await flush();
      expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe(
        'Hi {{name}}',
      );
    });

    it('refuses a pin with more fields than the form offers', async () => {
      const user = userEvent.setup();
      const text = Array.from({ length: 40 }, (_, index) => `{{f${index}}}`).join(' ');
      vi.mocked(getEditableEntryText).mockResolvedValue(editable(text));
      const { getByTestId, queryByTestId, getByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      expect(queryByTestId('template-fill-form')).toBeNull();
      expect(getByRole('alert').textContent).toContain('more than 32');
    });

    it('routes the editor copy and cut of a filled text through the app clipboard path', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}!'));
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;
      editor.setSelectionRange(3, 6);
      const copy = new Event('copy', { bubbles: true, cancelable: true });
      editor.dispatchEvent(copy);
      expect(copy.defaultPrevented).toBe(true);
      expect(copySelectionFromPalette).toHaveBeenLastCalledWith('Ada', 'Hi Ada!', undefined);
      editor.setSelectionRange(0, 3);
      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      expect(copySelectionFromPalette).toHaveBeenLastCalledWith('Hi ', 'Hi Ada!', undefined);
      await flush();
      expect(editor.value).toBe('Ada!');
    });

    it('keeps the cut text in the editor when the copy fails or is refused', async () => {
      const user = userEvent.setup();
      limits.MAX_TEXT_ENTRY_SIZE_BYTES = 16;
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}!'));
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;

      vi.mocked(copySelectionFromPalette).mockRejectedValueOnce(new Error('clipboard busy'));
      editor.setSelectionRange(0, 3);
      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      await flush();
      expect(editor.value).toBe('Hi Ada!');

      // Grown past the limit: the cut is refused before anything is removed.
      await user.type(editor, ' and a much longer tail');
      const grown = editor.value;
      editor.setSelectionRange(0, grown.length);
      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      await flush();
      expect(editor.value).toBe(grown);
    });

    it('does not revive a filled text when a slow cut lands after the inspector closed', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}!'));
      const target = namedPin();
      const { getByTestId, queryByTestId, rerender } = render(ActionInspector, {
        props: { open: true, target, onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada');
      await user.click(getByTestId('template-fill-submit'));
      const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;
      let finish: (() => void) | undefined;
      vi.mocked(copySelectionFromPalette).mockImplementationOnce(
        () => new Promise<void>((resolve) => (finish = resolve)),
      );
      editor.setSelectionRange(0, 3);
      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      await rerender({ open: false, target, onClose: () => {} });
      finish?.();
      await flush();
      await rerender({ open: true, target, onClose: () => {} });
      await flush();
      expect(queryByTestId('action-result-editor')).toBeNull();
      expect(queryByTestId('action-result')).toBeNull();
    });

    it('routes the copy and cut of an edited item through the app clipboard path', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('key: token-123'));
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-edit'));
      await flush();
      const editor = getByTestId('action-result-editor') as HTMLTextAreaElement;

      editor.setSelectionRange(5, 14);
      const copy = new Event('copy', { bubbles: true, cancelable: true });
      editor.dispatchEvent(copy);
      expect(copy.defaultPrevented).toBe(true);
      expect(copySelectionFromPalette).toHaveBeenCalledExactlyOnceWith(
        'token-123',
        'key: token-123',
        undefined,
      );
      await flush();
      expect(editor.value).toBe('key: token-123');

      vi.mocked(copySelectionFromPalette).mockRejectedValueOnce(new Error('clipboard busy'));
      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      await flush();
      expect(editor.value).toBe('key: token-123');

      editor.dispatchEvent(new Event('cut', { bubbles: true, cancelable: true }));
      await flush();
      expect(copySelectionFromPalette).toHaveBeenLastCalledWith(
        'token-123',
        'key: token-123',
        undefined,
      );
      expect(editor.value).toBe('key: ');
      // The cut is an edit: *Update item* stores what is left.
      await user.click(getByTestId('action-update-entry'));
      expect(vi.mocked(updateEntryText).mock.lastCall?.[2]).toBe('key: ');
    });

    it('keeps focus inside the panel after filling or cancelling', async () => {
      const user = userEvent.setup();
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('Hi {{name}}'));
      const { getByTestId, getByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      await user.type(getByTestId('template-field'), 'Ada{Meta>}{Enter}{/Meta}');
      await flush();
      expect(document.activeElement).toBe(getByTestId('action-result-editor'));

      await user.click(getByTestId('action-back'));
      await user.click(getByTestId('entry-fill-template'));
      await user.click(getByRole('button', { name: 'Cancel' }));
      await flush();
      // Cancelling returns to the menu, on its first action.
      expect(document.activeElement).toBe(getByTestId('entry-name'));
    });

    it('accepts a whitespace-only value and clears a stale size error on input', async () => {
      const user = userEvent.setup();
      limits.MAX_TEXT_ENTRY_SIZE_BYTES = 16;
      vi.mocked(getEditableEntryText).mockResolvedValue(editable('a{{sep}}b'));
      const { getByTestId, queryByRole } = render(ActionInspector, {
        props: { open: true, target: namedPin(), onClose: () => {} },
      });
      await user.click(getByTestId('entry-fill-template'));
      const field = getByTestId('template-field');
      await user.type(field, 'x'.repeat(20));
      await user.click(getByTestId('template-fill-submit'));
      expect(queryByRole('alert')?.textContent).toContain('size limit');
      await user.clear(field);
      expect(queryByRole('alert')).toBeNull();
      await user.type(field, ' ');
      expect((getByTestId('template-fill-submit') as HTMLButtonElement).disabled).toBe(false);
      await user.click(getByTestId('template-fill-submit'));
      expect((getByTestId('action-result-editor') as HTMLTextAreaElement).value).toBe('a b');
    });

    it('is offered only for named pins, and not for masked ones', async () => {
      const { queryByTestId, rerender } = render(ActionInspector, {
        props: { open: true, target: sample({ pinned: true }), onClose: () => {} },
      });
      expect(queryByTestId('entry-fill-template')).toBeNull();
      await rerender({ open: true, target: sample({ label: 'x' }), onClose: () => {} });
      expect(queryByTestId('entry-fill-template')).toBeNull();
      await rerender({
        open: true,
        target: namedPin({ sensitivity: 'Private' }),
        onClose: () => {},
      });
      expect((queryByTestId('entry-fill-template') as HTMLButtonElement).disabled).toBe(true);
    });
  });

  it('does not offer editing for a masked entry', async () => {
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ sensitivity: 'Private' }), onClose: () => {} },
    });
    await flush();
    const edit = getByTestId('entry-edit') as HTMLButtonElement;
    expect(edit.disabled).toBe(true);
    expect(edit.getAttribute('title')).toBe("Masked items can't be edited.");
  });

  it('names an entry with aliases and can remove the name', async () => {
    const user = userEvent.setup();
    const { getByTestId, getByRole, queryByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('entry-name'));
    expect(getEntryLabel).toHaveBeenCalledWith('entry-id');
    expect(getByTestId('entry-label-form').textContent).toContain('Naming an item also pins it.');
    await user.type(getByTestId('entry-label-name'), 'PR review request');
    await user.type(getByTestId('entry-label-aliases'), 'レビュー依頼、 review ,');
    await user.click(getByRole('button', { name: 'Save name' }));
    expect(setEntryLabel).toHaveBeenCalledWith('entry-id', 'PR review request', [
      'レビュー依頼',
      'review',
    ]);
    expect(queryByTestId('entry-label-form')).toBeNull();
    expect(refreshCurrent).toHaveBeenCalledWith(['entry-id']);

    // A save still in flight when the form is reopened leaves the new form
    // usable.
    vi.mocked(setEntryLabel).mockImplementationOnce(() => new Promise<void>(() => {}));
    await user.click(getByTestId('entry-name'));
    await user.type(getByTestId('entry-label-name'), 'x');
    await user.click(getByRole('button', { name: 'Save name' }));
    await user.click(getByRole('button', { name: 'Cancel' }));
    await user.click(getByTestId('entry-name'));
    await user.type(getByTestId('entry-label-name'), 'y');
    expect((getByRole('button', { name: 'Save name' }) as HTMLButtonElement).disabled).toBe(false);

    // Reopening the form on a named entry starts from its name and offers
    // removal.
    vi.mocked(getEntryLabel).mockResolvedValue({ name: 'PR review request', aliases: ['review'] });
    await rerender({ open: true, target: sample({ id: 'other' }), onClose: () => {} });
    await user.click(getByTestId('entry-name'));
    expect((getByTestId('entry-label-name') as HTMLInputElement).value).toBe('PR review request');
    expect((getByTestId('entry-label-aliases') as HTMLInputElement).value).toBe('review');
    await user.click(getByRole('button', { name: 'Remove name' }));
    expect(setEntryLabel).toHaveBeenLastCalledWith('other', null, []);
  });

  it('suppresses the AI-unavailable footnote when the kind gates every AI action off', async () => {
    // AI is unavailable *and* the target is an image: the per-button reason
    // already explains the image case, so the AI-availability footnote (which
    // would say "enable Apple Intelligence") must not also appear.
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const { queryByText } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'image' }), onClose: () => {} },
    });
    await flush();
    expect(
      queryByText('Enable Apple Intelligence in System Settings to use AI actions.'),
    ).toBeNull();
    expect(queryByText('AI actions are unavailable right now.')).toBeNull();
  });

  it('leaves only Redact secrets runnable for a URL target', async () => {
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'url' }), onClose: () => {} },
    });
    await flush();
    // Redacting a token-bearing URL is meaningful, so that one stays enabled.
    expect((getByTestId('quick-RedactSecrets') as HTMLButtonElement).disabled).toBe(false);
    // The text transforms would mangle a bare URL, so they are left out.
    expect(queryByTestId('quick-FormatJson')).toBeNull();
    for (const action of TEXT_ACTIONS) {
      expect(queryByTestId(`ai-${action}`)).toBeNull();
    }
  });

  it('cancels the in-flight AI run from the work area', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-9');

    const { getByTestId, getByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Summarize'));
    await flush();
    await user.click(getByText('Cancel'));
    expect(cancelAiAction).toHaveBeenCalledWith('req-9');
  });

  it('cancels an in-flight stream on Escape instead of closing', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.mocked(startAiAction).mockResolvedValue('req-esc');

    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose },
    });
    await flush();
    await user.click(getByTestId('ai-Summarize'));
    await flush();
    await user.keyboard('{Escape}');
    expect(cancelAiAction).toHaveBeenCalledWith('req-esc');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('cancels an AI run requested during startup once the id arrives', async () => {
    const user = userEvent.setup();
    let resolveStart: ((id: string) => void) | undefined;
    vi.mocked(startAiAction).mockReturnValue(
      new Promise<string>((r) => {
        resolveStart = r;
      }),
    );

    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush(); // let the availability probe resolve
    await user.click(getByTestId('ai-Summarize'));
    // The request id hasn't resolved yet, so there is nothing to cancel.
    await user.keyboard('{Escape}');
    expect(cancelAiAction).not.toHaveBeenCalled();
    // Once startAiAction resolves, the deferred cancel fires with the new id.
    resolveStart?.('req-late');
    await flush();
    expect(cancelAiAction).toHaveBeenCalledWith('req-late');
  });

  it('settles a run whose done event arrives before its start response', async () => {
    const user = userEvent.setup();
    const resolveStart = startAfterEvents();
    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'fast' }), onClose: () => {} },
    });
    await flush(); // let the availability probe resolve
    await user.click(getByTestId('ai-Summarize'));

    aiEvent({ kind: 'delta', payload: { requestId: 'req-fast', seq: 0, text: 'Quick ' } });
    aiEvent({
      kind: 'done',
      payload: {
        requestId: 'req-fast',
        finalText: 'Quick answer',
        warnings: [],
      },
    });
    resolveStart('req-fast');
    await flush();

    expect(await findByText('Quick answer')).toBeTruthy();
    // The run is over, so the actions are usable again.
    await user.click(getByTestId('action-back'));
    expect((getByTestId('ai-Summarize') as HTMLButtonElement).disabled).toBe(false);
  });

  it('surfaces an error event that arrives before its start response', async () => {
    const user = userEvent.setup();
    const resolveStart = startAfterEvents();
    const { getByTestId, container } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'fails-fast' }), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Summarize'));

    aiEvent({
      kind: 'error',
      payload: {
        requestId: 'req-err',
        code: 'internal',
        message: 'model failed',
      },
    });
    resolveStart('req-err');
    await flush();

    expect(container.querySelector('[role="alert"]')?.textContent).toContain('model failed');
    await user.click(getByTestId('action-back'));
    expect((getByTestId('ai-Summarize') as HTMLButtonElement).disabled).toBe(false);
  });

  it('ignores early events that belong to another request', async () => {
    const user = userEvent.setup();
    const resolveStart = startAfterEvents();
    const { getByTestId, queryByText } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'mine' }), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Summarize'));

    aiEvent({
      kind: 'done',
      payload: { requestId: 'req-other', finalText: 'not mine', warnings: [] },
    });
    resolveStart('req-mine');
    await flush();

    expect(queryByText('not mine')).toBeNull();
    // Still waiting on its own run.
    expect(getByTestId('action-run').textContent).toContain('Generating');
    aiEvent({ kind: 'done', payload: { requestId: 'req-mine', finalText: 'mine', warnings: [] } });
    await flush();
    expect(queryByText('mine')).toBeTruthy();
  });

  it('drops held events when the inspector closes before the start response', async () => {
    const user = userEvent.setup();
    const resolveStart = startAfterEvents();
    const { getByTestId, queryByText, rerender } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'a' }), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Summarize'));
    aiEvent({
      kind: 'done',
      payload: { requestId: 'req-closed', finalText: 'too late', warnings: [] },
    });

    await rerender({ open: false, target: sample({ id: 'a' }), onClose: () => {} });
    resolveStart('req-closed');
    await flush();
    await rerender({ open: true, target: sample({ id: 'a' }), onClose: () => {} });

    expect(cancelAiAction).toHaveBeenCalledWith('req-closed');
    expect(queryByText('too late')).toBeNull();
  });

  it('does not commit a quick-action result after the inspector has closed', async () => {
    const user = userEvent.setup();
    let resolveRun: ((value: { text: string; warnings: string[] }) => void) | undefined;
    vi.mocked(runQuickAction).mockReturnValue(
      new Promise((r) => {
        resolveRun = r;
      }),
    );

    const { getByTestId, queryByText, rerender } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'a' }), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    // Close before the IPC resolves, then let it resolve into the closed panel.
    await rerender({ open: false, target: sample({ id: 'a' }), onClose: () => {} });
    resolveRun?.({ text: 'stale output', warnings: [] });
    await flush();
    // Reopen on a different target; the superseded result must not appear.
    await rerender({ open: true, target: sample({ id: 'b' }), onClose: () => {} });
    expect(queryByText('stale output')).toBeNull();
  });

  it('clears the work area when re-targeted to another entry while open', async () => {
    // Docked, not modal: clicking another palette row re-targets the live
    // inspector. A result from the previous entry must not linger against the
    // new one, so a target-id change clears the work area back to idle.
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'first sentence.', warnings: [] });

    const { getByTestId, findByText, queryByText, queryByTestId, rerender } = render(
      ActionInspector,
      { props: { open: true, target: sample({ id: 'a' }), onClose: () => {} } },
    );
    await user.click(getByTestId('quick-SummarizeFirstSentence'));
    expect(await findByText('first sentence.')).toBeTruthy();

    await rerender({ open: true, target: sample({ id: 'b' }), onClose: () => {} });
    expect(queryByText('first sentence.')).toBeNull();
    // The work area is gone entirely (idle), not just emptied.
    expect(queryByTestId('action-run')).toBeNull();
  });

  it('cancels an AI run still starting up when re-targeted, and never adopts it', async () => {
    // The startup window has no request id yet, so close/re-target cannot cancel
    // by id at the time. The `runToken` fence must make the late `startAiAction`
    // resolution cancel the orphaned backend run instead of binding it (and its
    // stream) to the now-current target.
    const user = userEvent.setup();
    let resolveStart: ((id: string) => void) | undefined;
    vi.mocked(startAiAction).mockReturnValue(
      new Promise<string>((r) => {
        resolveStart = r;
      }),
    );

    const { getByTestId, queryByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'a' }), onClose: () => {} },
    });
    await flush(); // let the availability probe resolve
    await user.click(getByTestId('ai-Summarize'));
    // Close (no id to cancel yet) then reopen on a different target.
    await rerender({ open: false, target: sample({ id: 'a' }), onClose: () => {} });
    await rerender({ open: true, target: sample({ id: 'b' }), onClose: () => {} });
    // The orphaned startup finally resolves: cancel it, don't adopt it.
    resolveStart?.('req-orphan');
    await flush();
    expect(cancelAiAction).toHaveBeenCalledWith('req-orphan');
    // No stream was adopted, so the work area stayed idle.
    expect(queryByTestId('action-run')).toBeNull();
  });

  it('includes the AI badge in the accessible name of AI actions', () => {
    const { getByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    // The deterministic "Summarize (first sentence)" and the AI "Summarize"
    // both exist; the AI entry carries the badge in its accessible name so a
    // screen reader still hears that it is the model-backed action.
    expect(getByRole('button', { name: 'Summarize, AI' })).toBeTruthy();
  });

  it('shows the tauriRequired hint when the runtime is unavailable', () => {
    vi.mocked(isTauri).mockReturnValue(false);
    const { getByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    expect(getByText('Quick actions require the Tauri runtime.')).toBeTruthy();
  });

  it('focuses the first action when opened, and walks the rows with the arrow keys', async () => {
    const user = userEvent.setup();
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    expect(document.activeElement).toBe(getByTestId('entry-name'));
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(getByTestId('entry-edit'));
    await user.keyboard('{ArrowUp}{ArrowUp}');
    expect(document.activeElement).toBe(getByTestId('entry-name'));
    // End stops on the last action that can run: the unavailable AI ones
    // are listed after it but skipped.
    await user.keyboard('{End}');
    expect(document.activeElement).toBe(getByTestId('quick-RedactSecrets'));
    await user.keyboard('{Home}');
    expect(document.activeElement).toBe(getByTestId('entry-name'));
  });

  it('walks the rows with Ctrl+N / Ctrl+P, one row per press', async () => {
    const user = userEvent.setup();
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: sample(), onClose: () => {} },
      });
      await flush();
      expect(document.activeElement).toBe(getByTestId('entry-name'));
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByTestId('entry-edit'));
      await user.keyboard('{Control>}p{/Control}');
      expect(document.activeElement).toBe(getByTestId('entry-name'));
      // The list behind the menu never sees the chord.
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('walks the rows with the cursor keys set in Settings', async () => {
    const user = userEvent.setup();
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    settingsState.settings = {
      paletteHotkeys: { 'select-next': 'Alt+J', 'select-previous': 'Alt+K' },
    } as unknown as NonNullable<typeof settingsState.settings>;
    try {
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: sample(), onClose: () => {} },
      });
      await flush();
      expect(document.activeElement).toBe(getByTestId('entry-name'));
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByTestId('entry-name'));
      await user.keyboard('{Alt>}j{/Alt}');
      expect(document.activeElement).toBe(getByTestId('entry-edit'));
      await user.keyboard('{Alt>}k{/Alt}');
      expect(document.activeElement).toBe(getByTestId('entry-name'));
    } finally {
      settingsState.settings = undefined;
    }
  });

  it('does not take the toggle chord an editor inside handled, or one still composing', async () => {
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const onClose = vi.fn();
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose, matchesToggle: () => true },
    });
    await flush();
    const panel = getByTestId('action-inspector');
    // A template form fills on ⌘/Ctrl+Enter and marks the key handled.
    const handled = new KeyboardEvent('keydown', {
      key: 'Enter',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    handled.preventDefault();
    panel.dispatchEvent(handled);
    panel.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true, isComposing: true }),
    );
    expect(onClose).not.toHaveBeenCalled();
    panel.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('steps with a cursor key built on Escape instead of closing', async () => {
    const user = userEvent.setup();
    vi.mocked(getAiAvailability).mockResolvedValue(availability(false));
    const onClose = vi.fn();
    settingsState.settings = {
      paletteHotkeys: { 'select-next': 'Ctrl+Escape' },
    } as unknown as NonNullable<typeof settingsState.settings>;
    try {
      const { getByTestId } = render(ActionInspector, {
        props: { open: true, target: sample(), onClose },
      });
      await flush();
      expect(document.activeElement).toBe(getByTestId('entry-name'));
      await user.keyboard('{Control>}{Escape}{/Control}');
      expect(document.activeElement).toBe(getByTestId('entry-edit'));
      expect(onClose).not.toHaveBeenCalled();
    } finally {
      settingsState.settings = undefined;
    }
  });

  it('moves into the editor when a result is edited, and keeps Tab inside', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'formatted', warnings: [] });
    const { getByTestId, getByRole, findByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await findByText('formatted');
    getByRole('button', { name: /^Edit$/ }).focus();
    await user.keyboard('{Enter}');
    await flush();
    expect(document.activeElement).toBe(getByTestId('action-result-editor'));
    // Tab from the last control wraps to the first one in the view.
    getByRole('button', { name: /^Paste$/ }).focus();
    await user.tab();
    expect(document.activeElement).toBe(getByTestId('action-back'));
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(getByRole('button', { name: /^Paste$/ }));
  });

  it('lets a pending form give way to the previous result', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'kept', warnings: [] });
    let finishLabel: ((label: null) => void) | undefined;
    vi.mocked(getEntryLabel).mockImplementationOnce(
      () => new Promise((resolve) => (finishLabel = resolve)),
    );
    const { getByTestId, findByText, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await findByText('kept');
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('entry-name'));
    await user.click(getByTestId('entry-previous-result'));
    finishLabel?.(null);
    await flush();
    expect(getByTestId('action-result').textContent).toBe('kept');
    expect(queryByTestId('entry-label-form')).toBeNull();
  });

  it('comes back to the menu on the AI action whose stream was cancelled', async () => {
    const user = userEvent.setup();
    vi.mocked(startAiAction).mockResolvedValue('req-cancel');
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    await user.click(getByTestId('ai-Rewrite'));
    await flush();
    await user.keyboard('{Escape}');
    expect(cancelAiAction).toHaveBeenCalledWith('req-cancel');
    aiEvent({ kind: 'cancelled', payload: { requestId: 'req-cancel' } });
    await flush();
    expect(getByTestId('action-inspector').dataset.view).toBe('menu');
    expect(document.activeElement).toBe(getByTestId('ai-Rewrite'));
  });

  it('runs the focused action on Enter and steps back to the menu on Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'formatted', warnings: [] });
    const { getByTestId, findByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose },
    });
    await flush();
    getByTestId('quick-FormatJson').focus();
    await user.keyboard('{Enter}');
    expect(await findByText('formatted')).toBeTruthy();
    expect(getByTestId('action-inspector').dataset.view).toBe('work');
    expect(document.getElementById('action-inspector-title')?.textContent).toBe('Format JSON');
    await user.keyboard('{Escape}');
    await flush();
    expect(getByTestId('action-inspector').dataset.view).toBe('menu');
    expect(onClose).not.toHaveBeenCalled();
    // Back on the action it came from.
    expect(document.activeElement).toBe(getByTestId('quick-FormatJson'));
  });

  it('invokes onClose when Escape is pressed while idle', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose },
    });
    await flush();
    expect(getByTestId('action-inspector').contains(document.activeElement)).toBe(true);
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes via onClose when the open-actions chord is pressed while focused', async () => {
    // The inspector swallows its own keydowns, so it recognises the same chord
    // that opened it (via `matchesToggle`) and toggles itself shut.
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { getByTestId } = render(ActionInspector, {
      props: {
        open: true,
        target: sample(),
        onClose,
        matchesToggle: (e: KeyboardEvent) => e.key === 'k' && e.metaKey,
      },
    });
    await flush();
    expect(getByTestId('action-inspector').contains(document.activeElement)).toBe(true);
    await user.keyboard('{Meta>}k{/Meta}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('routes a copy of selected result text through the app clipboard path', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'key: token-123', warnings: [] });
    const { findByText, getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    const result = await findByText('key: token-123');
    expect(copySelection(result.firstChild as Node, 5, 14).defaultPrevented).toBe(true);
    expect(copySelectionFromPalette).toHaveBeenCalledExactlyOnceWith(
      'token-123',
      'key: token-123',
      undefined,
    );

    // Text selected elsewhere stays the webview's own copy.
    const title = document.getElementById('action-inspector-title');
    expect(copySelection(title?.firstChild as Node, 0, 1).defaultPrevented).toBe(false);
    expect(copySelectionFromPalette).toHaveBeenCalledTimes(1);
  });

  it('forwards the result body to saveAiResult on save', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
    vi.mocked(saveAiResult).mockResolvedValue(sampleEntry());

    const { findByText, getByTestId, getByText } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await findByText('result body');
    await user.click(getByText('Save as new entry'));
    expect(saveAiResult).toHaveBeenCalledWith('result body');
  });

  it('keeps the result visible after a copy failure and clears the error when retried', async () => {
    const user = userEvent.setup();
    const writeText = vi.mocked(copyTextFromPalette);
    writeText.mockRejectedValueOnce(new Error('Clipboard access denied'));
    writeText.mockResolvedValueOnce(undefined);
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });

    const { getByTestId, getByRole, findByRole, queryByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: /^Copy$/ }));

    expect((await findByRole('alert')).textContent).toBe(
      'Could not copy the result. Clipboard access denied',
    );
    expect(getByTestId('action-result').textContent).toBe('result body');
    await user.click(getByRole('button', { name: /^Copy$/ }));

    expect(await findByRole('button', { name: /^Copied$/ })).toBeTruthy();
    expect(queryByRole('alert')).toBeNull();
    expect(writeText).toHaveBeenLastCalledWith('result body', undefined);
  });

  it('keeps the result visible after a save failure and allows saving it again', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
    vi.mocked(saveAiResult).mockRejectedValueOnce(new Error('Storage unavailable'));
    vi.mocked(saveAiResult).mockResolvedValueOnce(sampleEntry({ id: 'saved' }));

    const { getByTestId, getByRole, findByRole, queryByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: 'Save as new entry' }));

    expect((await findByRole('alert')).textContent).toBe(
      'Could not save the result. Storage unavailable',
    );
    expect(getByTestId('action-result').textContent).toBe('result body');
    const save = getByRole('button', { name: 'Save as new entry' }) as HTMLButtonElement;
    expect(save.disabled).toBe(false);
    await user.click(save);

    expect(await findByRole('button', { name: /^Saved$/ })).toBeTruthy();
    expect(queryByRole('alert')).toBeNull();
    expect(saveAiResult).toHaveBeenLastCalledWith('result body');
  });

  it.each(['quick-FormatJson', 'ai-Summarize'])(
    'clears result errors when starting %s',
    async (action) => {
      const user = userEvent.setup();
      vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
      vi.mocked(saveAiResult).mockRejectedValueOnce(new Error('Storage unavailable'));
      vi.mocked(startAiAction).mockResolvedValue('next-run');

      const { getByTestId, getByRole, findByRole, queryByRole } = render(ActionInspector, {
        props: { open: true, target: sample(), onClose: () => {} },
      });
      await user.click(getByTestId('quick-FormatJson'));
      await user.click(getByRole('button', { name: 'Save as new entry' }));
      await findByRole('alert');
      await user.click(getByTestId('action-back'));
      await user.click(getByTestId(action));

      expect(queryByRole('alert')).toBeNull();
    },
  );

  it.each(['retarget', 'reopen'])('ignores an old copy failure after %s', async (transition) => {
    const user = userEvent.setup();
    let rejectCopy: ((reason: Error) => void) | undefined;
    vi.mocked(copyTextFromPalette).mockReturnValueOnce(
      new Promise<void>((_, reject) => {
        rejectCopy = reject;
      }),
    );
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });

    const { getByTestId, getByRole, queryByRole, rerender } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'a' }), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: /^Copy$/ }));
    if (transition === 'reopen') {
      await rerender({ open: false, target: sample({ id: 'a' }), onClose: () => {} });
    }
    await rerender({
      open: true,
      target: sample({ id: transition === 'retarget' ? 'b' : 'a' }),
      onClose: () => {},
    });
    await user.click(getByTestId('quick-FormatJson'));
    rejectCopy?.(new Error('Stale clipboard failure'));
    await flush();

    expect(queryByRole('alert')).toBeNull();
    expect(getByTestId('action-result').textContent).toBe('result body');
  });

  it('stays quiet when the copy is dropped because the palette was dismissed', async () => {
    const user = userEvent.setup();
    vi.mocked(copyTextFromPalette).mockRejectedValueOnce({
      code: 'cancelled',
      message: 'cancelled',
      recoverable: true,
    });
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });

    const { getByTestId, getByRole, queryByRole } = render(ActionInspector, {
      props: { open: true, target: sample({ id: 'a' }), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: /^Copy$/ }));
    await flush();

    expect(copyTextFromPalette).toHaveBeenLastCalledWith('result body', undefined);
    expect(queryByRole('alert')).toBeNull();
  });

  it('does not replace a successful copy retry with an older failure', async () => {
    const user = userEvent.setup();
    let rejectCopy: ((reason: Error) => void) | undefined;
    const writeText = vi.mocked(copyTextFromPalette);
    writeText.mockReturnValueOnce(
      new Promise<void>((_, reject) => {
        rejectCopy = reject;
      }),
    );
    writeText.mockResolvedValueOnce(undefined);
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });

    const { getByTestId, getByRole, findByRole, queryByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: /^Copy$/ }));
    await user.click(getByRole('button', { name: /^Copy$/ }));
    await findByRole('button', { name: /^Copied$/ });
    rejectCopy?.(new Error('Stale clipboard failure'));
    await flush();

    expect(queryByRole('alert')).toBeNull();
    expect(getByRole('button', { name: /^Copied$/ })).toBeTruthy();
  });

  it('keeps the last result for the session and copies or pastes it without saving', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
    const props = { open: true, target: sample({ id: 'a' }), onClose: () => {} };
    const { getByTestId, getByRole, findByText, rerender, queryByTestId } = render(
      ActionInspector,
      { props },
    );
    await user.click(getByTestId('quick-FormatJson'));
    await findByText('result body');

    // Closing and reopening on the same entry offers the result back as the
    // menu's first row...
    await rerender({ ...props, open: false });
    await rerender(props);
    expect(queryByTestId('action-result')).toBeNull();
    await user.click(getByTestId('entry-previous-result'));
    expect(getByTestId('action-result').textContent).toBe('result body');
    expect(getByTestId('action-result-status').textContent).toBe('Previous result');
    // ...another entry has nothing to offer, and stepping back offers it again.
    await rerender({ ...props, target: sample({ id: 'b' }) });
    expect(queryByTestId('action-result')).toBeNull();
    expect(queryByTestId('entry-previous-result')).toBeNull();
    await rerender(props);
    await user.click(getByTestId('entry-previous-result'));
    expect(getByTestId('action-result').textContent).toBe('result body');

    await user.click(getByRole('button', { name: /^Copy$/ }));
    expect(copyTextFromPalette).toHaveBeenLastCalledWith('result body', undefined);
    await user.click(getByRole('button', { name: /^Paste$/ }));
    expect(pasteTextFromPalette).toHaveBeenLastCalledWith('result body', undefined);
    expect(saveAiResult).not.toHaveBeenCalled();
  });

  it('shows a paste failure next to the result', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'result body', warnings: [] });
    vi.mocked(pasteTextFromPalette).mockRejectedValueOnce(new Error('focus lost'));
    const { getByTestId, getByRole, findByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: /^Paste$/ }));
    expect((await findByRole('alert')).textContent).toBe('Could not paste the result. focus lost');
    expect(getByTestId('action-result').textContent).toBe('result body');
  });

  it('leaves the AI actions out when they are turned off in Settings', async () => {
    const off = availability(false);
    for (const entry of off.actions) {
      delete entry.remediation;
      entry.status = 'disabled_by_settings';
    }
    vi.mocked(getAiAvailability).mockResolvedValue(off);
    const { queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    for (const action of TEXT_ACTIONS) expect(queryByTestId(`ai-${action}`)).toBeNull();
    expect(queryByTestId('actions-ai-reason')).toBeNull();
  });

  it('says the AI actions are being checked until the probe answers', async () => {
    let answer: ((value: AiAvailability) => void) | undefined;
    vi.mocked(getAiAvailability).mockReturnValue(
      new Promise<AiAvailability>((resolve) => {
        answer = resolve;
      }),
    );
    const { getByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await flush();
    expect(getByTestId('ai-Summarize').getAttribute('title')).toBe(
      'Checking whether AI actions are available…',
    );
    answer?.(availability(true));
    await flush();
    expect((getByTestId('ai-Summarize') as HTMLButtonElement).disabled).toBe(false);
  });

  it('lists the actions that apply to the target first', () => {
    const { getAllByRole } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'url' }), onClose: () => {} },
    });
    const actions = getAllByRole('button').filter((b) => b.dataset.testid?.match(/^(quick|ai)-/));
    // Only Redact secrets runs on a bare URL, so it leads the list.
    expect(actions[0]?.dataset.testid).toBe('quick-RedactSecrets');
    expect(actions.slice(1).every((b) => (b as HTMLButtonElement).disabled)).toBe(true);
  });

  it('leaves AI actions turned off in Settings out before the probe answers', async () => {
    // The probe never answers here: the rows must not appear as *checking*
    // and vanish later, shifting the menu under the pointer.
    vi.mocked(getAiAvailability).mockReturnValue(new Promise(() => {}));
    settingsState.settings = {
      ai: { enabled: true, allowedActions: ['Summarize'] },
    } as unknown as NonNullable<typeof settingsState.settings>;
    const { getByTestId, queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    expect(getByTestId('ai-Summarize')).toBeTruthy();
    expect(queryByTestId('ai-Rewrite')).toBeNull();
    settingsState.settings = {
      ai: { enabled: false, allowedActions: [] },
    } as unknown as NonNullable<typeof settingsState.settings>;
    await flush();
    expect(queryByTestId('ai-Summarize')).toBeNull();
    settingsState.settings = undefined;
  });

  it('adds no note when the actions that do not apply are left out', async () => {
    const { queryByTestId } = render(ActionInspector, {
      props: { open: true, target: sample({ kind: 'image' }), onClose: () => {} },
    });
    await flush();
    expect(queryByTestId('actions-none-applicable')).toBeNull();
    expect(queryByTestId('actions-ai-reason')).toBeNull();
  });

  it('marks a cut-down original in the work view', async () => {
    const user = userEvent.setup();
    vi.mocked(runQuickAction).mockResolvedValue({ text: 'done', warnings: [] });
    const { getByTestId, findByTestId, queryByTestId, rerender } = render(ActionInspector, {
      props: { open: true, target: sample(), sourceText: 'whole body', onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await findByTestId('action-result');
    expect(queryByTestId('action-source-partial')).toBeNull();
    await rerender({
      open: true,
      target: sample(),
      sourceText: 'head … tail',
      sourceTruncated: true,
      onClose: () => {},
    });
    expect(getByTestId('action-source-partial').textContent).toBe('Partly shown');
  });

  it('does not let an old save completion unlock a save for a newer result', async () => {
    const user = userEvent.setup();
    let resolveOldSave: ((value: EntryDto) => void) | undefined;
    let rejectNewSave: ((reason: Error) => void) | undefined;
    vi.mocked(saveAiResult).mockReturnValueOnce(
      new Promise<EntryDto>((resolve) => {
        resolveOldSave = resolve;
      }),
    );
    vi.mocked(saveAiResult).mockReturnValueOnce(
      new Promise<EntryDto>((_, reject) => {
        rejectNewSave = reject;
      }),
    );
    vi.mocked(runQuickAction).mockResolvedValueOnce({ text: 'old result', warnings: [] });
    vi.mocked(runQuickAction).mockResolvedValueOnce({ text: 'new result', warnings: [] });

    const { getByTestId, getByRole, findByRole, queryByRole } = render(ActionInspector, {
      props: { open: true, target: sample(), onClose: () => {} },
    });
    await user.click(getByTestId('quick-FormatJson'));
    await user.click(getByRole('button', { name: 'Save as new entry' }));
    await user.click(getByTestId('action-back'));
    await user.click(getByTestId('quick-FormatJson'));
    const save = getByRole('button', { name: 'Save as new entry' }) as HTMLButtonElement;
    expect(save.disabled).toBe(false);
    await user.click(save);
    resolveOldSave?.(sampleEntry({ id: 'saved-old' }));
    await flush();

    expect(save.disabled).toBe(true);
    expect(queryByRole('button', { name: /^Saved$/ })).toBeNull();
    expect(getByTestId('action-result').textContent).toBe('new result');
    rejectNewSave?.(new Error('Current save failed'));
    expect((await findByRole('alert')).textContent).toContain('Current save failed');
    expect(save.disabled).toBe(false);
  });
});
