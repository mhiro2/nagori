import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());
vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { previewEntriesCombined } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import type { AppSettings, CombinedPreview as Preview, SearchResultDto } from '../lib/types';
import {
  combineState,
  refreshCombinedPreview,
  resetCombinedPreview,
} from '../stores/combine.svelte';
import { settingsState } from '../stores/settings.svelte';
import { samplePart, sampleSearchResult } from '../test-helpers/fixtures';
import CombinedPreview from './CombinedPreview.svelte';

const row = (id: string, overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sampleSearchResult({ id, preview: id, ...overrides });

const answer = (overrides: Partial<Preview> = {}): Preview => ({
  text: 'a\nb',
  truncated: false,
  included: 2,
  overLimit: false,
  ...overrides,
});

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
});

afterEach(() => {
  cleanup();
  resetCombinedPreview();
  combineState.separator = 'newline';
  combineState.reversed = false;
});

describe('CombinedPreview', () => {
  it('shows the daemon join with its line breaks and indentation', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(
      answer({ text: 'fn main() {\n    run();\n}\nnote' }),
    );
    const rows = [row('a'), row('b')];
    await refreshCombinedPreview(rows);
    const { getByTestId } = render(CombinedPreview, { props: { rows } });
    expect(getByTestId('combined-preview-text').textContent).toBe(
      'fn main() {\n    run();\n}\nnote',
    );
    expect(getByTestId('combined-preview').getAttribute('aria-label')).toBe('Joining 2');
  });

  it('asks again with the new order and separator', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer());
    const rows = [row('a'), row('b')];
    await refreshCombinedPreview(rows);
    const { getByTestId } = render(CombinedPreview, { props: { rows } });
    await fireEvent.click(getByTestId('combine-order'));
    await fireEvent.click(getByTestId('combine-separator-space'));
    expect(getByTestId('combine-order').getAttribute('aria-pressed')).toBe('true');
    await refreshCombinedPreview(rows);
    expect(previewEntriesCombined).toHaveBeenLastCalledWith(
      [samplePart('b'), samplePart('a')],
      'space',
    );
  });

  it('says the preview is cut short', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer({ text: 'abc', truncated: true }));
    const rows = [row('a'), row('b')];
    await refreshCombinedPreview(rows);
    const { getByTestId } = render(CombinedPreview, { props: { rows } });
    expect(getByTestId('combined-preview-truncated').textContent).toContain('3');
  });

  it('counts what the join leaves out and explains a selection it cannot join', () => {
    const { getByTestId, queryByTestId } = render(CombinedPreview, {
      props: { rows: [row('img', { kind: 'image' }), row('s', { sensitivity: 'Secret' })] },
    });
    expect(getByTestId('combined-preview').getAttribute('aria-label')).toBe('Joining 0');
    expect(getByTestId('combined-preview-blocked').textContent).toContain('images, files');
    expect(getByTestId('combined-preview-left-out').textContent?.trim()).toBe(
      '1 image, 1 masked item left out',
    );
    expect(queryByTestId('combine-order')).toBeNull();
  });

  it('warns when the join would be refused for size', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer({ overLimit: true }));
    const rows = [row('a'), row('b')];
    await refreshCombinedPreview(rows);
    const { getByTestId } = render(CombinedPreview, { props: { rows } });
    expect(getByTestId('combined-preview-blocked').textContent).toContain('size limit');
  });

  it('asks again once the settings change', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer({ overLimit: true }));
    await refreshCombinedPreview([row('a'), row('b')]);
    settingsState.settings = { revision: 2 } as AppSettings;
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer({ overLimit: false }));
    await refreshCombinedPreview([row('a'), row('b')]);
    expect(previewEntriesCombined).toHaveBeenCalledTimes(2);
    settingsState.settings = undefined;
  });

  it('asks again once a selected body changed, showing nothing of the old join', async () => {
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer());
    await refreshCombinedPreview([row('a'), row('b')]);
    await refreshCombinedPreview([row('a'), row('b')]);
    expect(previewEntriesCombined).toHaveBeenCalledTimes(1);
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer({ text: 'shorter' }));
    const edited = [row('a'), row('b', { contentHash: 'edited' })];
    const pending = refreshCombinedPreview(edited);
    const { getByTestId, queryByTestId } = render(CombinedPreview, { props: { rows: edited } });
    expect(queryByTestId('combined-preview-text')).toBeNull();
    await pending;
    expect(previewEntriesCombined).toHaveBeenCalledTimes(2);
    await vi.waitFor(() =>
      expect(getByTestId('combined-preview-text').textContent).toBe('shorter'),
    );
  });

  it('asks again after a failed answer', async () => {
    vi.mocked(previewEntriesCombined).mockRejectedValueOnce(new Error('busy'));
    await refreshCombinedPreview([row('a'), row('b')]);
    vi.mocked(previewEntriesCombined).mockResolvedValue(answer());
    await refreshCombinedPreview([row('a'), row('b')]);
    expect(previewEntriesCombined).toHaveBeenCalledTimes(2);
  });

  it('drops a slow answer for an older selection', async () => {
    const old = Promise.withResolvers<Preview>();
    vi.mocked(previewEntriesCombined)
      .mockImplementationOnce(() => old.promise)
      .mockResolvedValueOnce(answer({ text: 'new' }));
    const stale = refreshCombinedPreview([row('a'), row('b')]);
    await refreshCombinedPreview([row('a'), row('c')]);
    old.resolve(answer({ text: 'old' }));
    await stale;
    const { getByTestId } = render(CombinedPreview, { props: { rows: [row('a'), row('c')] } });
    expect(getByTestId('combined-preview-text').textContent).toBe('new');
  });
});
