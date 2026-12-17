import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());
vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import {
  beginPermissionAssist,
  closePermissionsWindow,
  openShortcutSettings,
  recheckPermission,
  watchPermissionAssist,
} from '../lib/commands';
import { en } from '../lib/i18n/locales/en';
import type { PermissionAssistSnapshot } from '../lib/types';
import PermissionsRoute from './PermissionsRoute.svelte';

const t = en.permissionsWindow;

const snapshot = (over: Partial<PermissionAssistSnapshot> = {}): PermissionAssistSnapshot => ({
  generation: 1,
  revision: 1,
  mode: 'manage',
  platform: 'macos',
  permission: 'missing',
  assist: 'idle',
  docked: false,
  dragAvailable: true,
  expandManual: false,
  paletteShortcut: null,
  locale: 'en',
  appearance: 'dark',
  ...over,
});

// The channel callback `watchPermissionAssist` was given.
let push: (next: PermissionAssistSnapshot) => void = () => {};

const mount = async (initial: PermissionAssistSnapshot) => {
  vi.mocked(watchPermissionAssist).mockImplementation(async (onUpdate) => {
    push = onUpdate;
    return initial;
  });
  const view = render(PermissionsRoute);
  await waitFor(() => expect(view.container.querySelector('.group')).toBeTruthy());
  return view;
};

describe('PermissionsRoute', () => {
  beforeEach(() => {
    vi.mocked(beginPermissionAssist).mockClear();
    vi.mocked(closePermissionsWindow).mockClear();
    vi.mocked(recheckPermission).mockClear();
    vi.mocked(openShortcutSettings).mockClear();
  });

  afterEach(() => {
    cleanup();
  });

  it('offers Allow… while not granted and starts the assist for this session', async () => {
    const view = await mount(snapshot({ generation: 4 }));
    await fireEvent.click(view.getByRole('button', { name: t.allow }));
    expect(beginPermissionAssist).toHaveBeenCalledWith(4);
    expect(view.queryByTestId('assist-banner')).toBeNull();
  });

  it('keeps the newest snapshot by generation and revision', async () => {
    const view = await mount(snapshot({ revision: 5 }));
    push(snapshot({ revision: 3, permission: 'granted' }));
    await Promise.resolve();
    expect(view.queryByText(t.granted, { selector: '.granted' })).toBeNull();
    push(snapshot({ revision: 6, permission: 'granted' }));
    await waitFor(() => expect(view.getByText(t.granted, { selector: '.granted' })).toBeTruthy());
    push(snapshot({ generation: 2, revision: 1, permission: 'missing' }));
    await waitFor(() => expect(view.getByRole('button', { name: t.allow })).toBeTruthy());
  });

  it('shows the one-line banner while the icon can be dragged', async () => {
    const view = await mount(snapshot({ assist: 'assisting' }));
    expect(view.getByTestId('assist-banner').textContent).toContain(t.bannerTitle);
    expect(view.getByText(t.checking)).toBeTruthy();
    const manual = view.container.querySelector('details.manual') as HTMLDetailsElement;
    expect(manual.open).toBe(false);
  });

  it('says a check failed mid-assist, offers Check again and keeps the drag banner', async () => {
    const view = await mount(snapshot({ assist: 'assisting', permission: 'unknown' }));
    expect(view.getByText(t.unknown)).toBeTruthy();
    expect(view.queryByText(t.checking)).toBeNull();
    expect(view.getByTestId('assist-banner').textContent).toContain(t.bannerTitle);
    await fireEvent.click(view.getByRole('button', { name: t.recheck }));
    expect(recheckPermission).toHaveBeenCalledWith(1, true);
  });

  it('opens the manual steps once after repeated rejected drops, and not again after the user closes them', async () => {
    const view = await mount(snapshot({ assist: 'assisting' }));
    push(snapshot({ revision: 2, assist: 'assisting', expandManual: true }));
    const manual = () => view.container.querySelector('details.manual') as HTMLDetailsElement;
    await waitFor(() => expect(manual().open).toBe(true));
    manual().open = false;
    await fireEvent(manual(), new Event('toggle'));
    push(snapshot({ revision: 3, assist: 'assisting', expandManual: true, docked: true }));
    await Promise.resolve();
    expect(manual().open).toBe(false);
  });

  it('opens the manual steps from the start when nothing can be dragged', async () => {
    const view = await mount(snapshot({ assist: 'assisting', dragAvailable: false }));
    const manual = view.container.querySelector('details.manual') as HTMLDetailsElement;
    await waitFor(() => expect(manual.open).toBe(true));
  });

  it('reports the grant in the row and turns the footer into Done', async () => {
    const view = await mount(snapshot({ permission: 'granted' }));
    expect(view.getByText(t.granted, { selector: '.granted' })).toBeTruthy();
    expect(view.getByRole('status').textContent).toBe(t.granted);
    expect(view.queryByTestId('assist-banner')).toBeNull();
    await fireEvent.click(view.getByRole('button', { name: t.done }));
    expect(closePermissionsWindow).toHaveBeenCalledWith(1, 'done');
  });

  it('welcomes with the shortcut row, the copy-only note and Later', async () => {
    const view = await mount(snapshot({ mode: 'welcome', paletteShortcut: 'CmdOrCtrl+Shift+V' }));
    expect(view.getByRole('heading', { name: t.titleWelcome })).toBeTruthy();
    expect(view.getByText(t.copyOnlyNote)).toBeTruthy();
    await fireEvent.click(view.getByRole('button', { name: t.shortcutChange }));
    expect(openShortcutSettings).toHaveBeenCalledWith(1);
    await fireEvent.click(view.getByRole('button', { name: t.later }));
    expect(closePermissionsWindow).toHaveBeenCalledWith(1, 'later');
  });

  it('closes on Escape', async () => {
    await mount(snapshot());
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(closePermissionsWindow).toHaveBeenCalledWith(1, 'close');
  });

  it('after the watch times out, offers Check again and reopening System Settings without saying denied', async () => {
    const view = await mount(snapshot({ assist: 'timedOut' }));
    expect(view.getByText(t.timedOut)).toBeTruthy();
    expect(view.getByTestId('assist-banner')).toBeTruthy();
    await fireEvent.click(view.getByRole('button', { name: t.recheck }));
    expect(recheckPermission).toHaveBeenCalledWith(1, true);
    await fireEvent.click(view.getByRole('button', { name: t.reopen }));
    expect(beginPermissionAssist).toHaveBeenCalledWith(1);
  });

  it('offers no Check again while the grant is watched automatically', async () => {
    const view = await mount(snapshot({ assist: 'assisting' }));
    expect(view.getByText(t.checking)).toBeTruthy();
    expect(view.queryByRole('button', { name: t.recheck })).toBeNull();
  });

  it('drops the drag banner once System Settings is closed and offers to reopen it', async () => {
    const view = await mount(snapshot({ assist: 'paneClosed' }));
    expect(view.queryByTestId('assist-banner')).toBeNull();
    expect(view.container.querySelector('details.manual')).toBeNull();
    expect(view.getByText(t.paneClosed)).toBeTruthy();
    expect(view.queryByRole('button', { name: t.recheck })).toBeNull();
    await fireEvent.click(view.getByRole('button', { name: t.reopen }));
    expect(beginPermissionAssist).toHaveBeenCalledWith(1);
  });

  it('checks again when the window comes back to the front', async () => {
    await mount(snapshot({ permission: 'granted' }));
    await fireEvent.focus(window);
    expect(recheckPermission).toHaveBeenCalledWith(1, false);
  });

  it('says it could not check instead of showing a missing grant', async () => {
    const view = await mount(snapshot({ permission: 'unknown' }));
    expect(view.getByText(t.unknown)).toBeTruthy();
    expect(view.queryByRole('button', { name: t.allow })).toBeNull();
  });
});
