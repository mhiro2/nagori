import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';

import { offersSourceAppIcon } from '../lib/sourceAppIcon';
import { capabilitiesState } from '../stores/capabilities.svelte';
import { sampleSearchResult } from '../test-helpers/fixtures';
import ResultItem from './ResultItem.svelte';
import SourceAppIcon from './SourceAppIcon.svelte';

const glyph = createRawSnippet(() => ({ render: () => '<span data-testid="glyph"></span>' }));

afterEach(() => {
  cleanup();
  capabilitiesState.capabilities = undefined;
});

describe('offersSourceAppIcon', () => {
  it('asks only on macOS, for a non-Blocked entry with a recorded source', () => {
    const item = { sensitivity: 'Public', sourceAppName: 'Slack' } as const;
    expect(offersSourceAppIcon(item, 'macos')).toBe(true);
    expect(offersSourceAppIcon({ ...item, sensitivity: 'Secret' }, 'macos')).toBe(true);
    expect(offersSourceAppIcon(item, 'windows')).toBe(false);
    expect(offersSourceAppIcon(item, undefined)).toBe(false);
    expect(offersSourceAppIcon({ ...item, sensitivity: 'Blocked' }, 'macos')).toBe(false);
    expect(offersSourceAppIcon({ sensitivity: 'Public' }, 'macos')).toBe(false);
  });
});

describe('SourceAppIcon', () => {
  it('keeps the fallback until the icon has loaded', async () => {
    const { getByTestId, queryByTestId } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 22, fallback: glyph },
    });
    const img = getByTestId('source-app-icon') as HTMLImageElement;
    expect(img.src).toBe('nagori-image://localhost/app-icon/a');
    expect(img.classList.contains('loaded')).toBe(false);
    expect(getByTestId('glyph')).toBeTruthy();
    await fireEvent.load(img);
    expect(img.classList.contains('loaded')).toBe(true);
    expect(queryByTestId('glyph')).toBeNull();
  });

  it('never carries a loaded icon over to the next entry', async () => {
    const { getByTestId, rerender } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 22, fallback: glyph },
    });
    await fireEvent.load(getByTestId('source-app-icon'));
    await rerender({ entryId: 'b', source: 'Slack', size: 22, fallback: glyph });
    const img = getByTestId('source-app-icon') as HTMLImageElement;
    expect(img.src).toBe('nagori-image://localhost/app-icon/b');
    expect(img.classList.contains('loaded')).toBe(false);
    expect(getByTestId('glyph')).toBeTruthy();
  });

  it('drops an icon that cannot be loaded and keeps the fallback', async () => {
    const { getByTestId, queryByTestId } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 22, fallback: glyph },
    });
    await fireEvent.error(getByTestId('source-app-icon'));
    expect(queryByTestId('source-app-icon')).toBeNull();
    expect(getByTestId('glyph')).toBeTruthy();
  });
  it('tries again when the user comes back to an entry whose icon failed', async () => {
    const { getByTestId, queryByTestId, rerender } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 22, fallback: glyph },
    });
    await fireEvent.error(getByTestId('source-app-icon'));
    expect(queryByTestId('source-app-icon')).toBeNull();
    await rerender({ entryId: 'b', source: 'Slack', size: 22, fallback: glyph });
    await rerender({ entryId: 'a', source: 'Slack', size: 22, fallback: glyph });
    expect((getByTestId('source-app-icon') as HTMLImageElement).src).toBe(
      'nagori-image://localhost/app-icon/a',
    );
  });

  it('asks again when the entry is recaptured from another app', async () => {
    const { getByTestId, rerender } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 22, fallback: glyph },
    });
    await fireEvent.load(getByTestId('source-app-icon'));
    await rerender({ entryId: 'a', source: 'Mail', size: 22, fallback: glyph });
    const img = getByTestId('source-app-icon');
    expect(img.classList.contains('loaded')).toBe(false);
    expect(getByTestId('glyph')).toBeTruthy();
  });

  it('leaves no empty slot behind a failed icon without a fallback', async () => {
    const { container, getByTestId } = render(SourceAppIcon, {
      props: { entryId: 'a', source: 'Slack', size: 16 },
    });
    await fireEvent.error(getByTestId('source-app-icon'));
    expect(container.querySelector('.app-icon')).toBeNull();
  });
});

describe('ResultItem source-app icon', () => {
  const props = { index: 0, selected: false, onSelect: () => {}, onConfirm: () => {} };

  it('leads with the source app on macOS and the kind glyph elsewhere', () => {
    const item = sampleSearchResult({ id: 'x', sourceAppName: 'Slack' });
    capabilitiesState.capabilities = { platform: 'macos' } as NonNullable<
      typeof capabilitiesState.capabilities
    >;
    const { getByTestId, unmount } = render(ResultItem, { props: { ...props, item } });
    expect(getByTestId('source-app-icon')).toBeTruthy();
    unmount();
    capabilitiesState.capabilities = { platform: 'windows' } as NonNullable<
      typeof capabilitiesState.capabilities
    >;
    const { queryByTestId, getByTestId: get } = render(ResultItem, { props: { ...props, item } });
    expect(queryByTestId('source-app-icon')).toBeNull();
    expect(get('row-kind-icon')).toBeTruthy();
  });

  it('keeps a loaded icon when a refreshed list hands the same entry over again', async () => {
    capabilitiesState.capabilities = { platform: 'macos' } as NonNullable<
      typeof capabilitiesState.capabilities
    >;
    const item = sampleSearchResult({ id: 'x', sourceAppName: 'Slack' });
    const { getByTestId, rerender } = render(ResultItem, { props: { ...props, item } });
    await fireEvent.load(getByTestId('source-app-icon'));
    // A filter or a new capture re-runs the search: same entry, new object.
    await rerender({ ...props, item: { ...item } });
    expect(getByTestId('source-app-icon').classList.contains('loaded')).toBe(true);
  });

  it('keeps a picture ahead of the app icon', () => {
    capabilitiesState.capabilities = { platform: 'macos' } as NonNullable<
      typeof capabilitiesState.capabilities
    >;
    const item = sampleSearchResult({ id: 'c', preview: '#91B4DF', sourceAppName: 'Figma' });
    const { getByTestId, queryByTestId } = render(ResultItem, { props: { ...props, item } });
    expect(getByTestId('row-swatch')).toBeTruthy();
    expect(queryByTestId('source-app-icon')).toBeNull();
  });
});
