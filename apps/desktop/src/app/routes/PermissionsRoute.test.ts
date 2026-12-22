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
  grantFlow: 'accessibilityList',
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

const step = (view: Awaited<ReturnType<typeof mount>>, key: string) =>
  view.getByTestId(`grant-step-${key}`);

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

  describe('setup checklist', () => {
    it('walks the list before macOS 27.3: open, drag in, switch on', async () => {
      const view = await mount(snapshot());
      const keys = [...view.getByTestId('grant-checklist').querySelectorAll('li')].map(
        (li) => li.dataset.testid,
      );
      expect(keys).toEqual(['grant-step-open', 'grant-step-add', 'grant-step-switch']);
      expect(step(view, 'open').textContent).toContain(t.steps.open(t.panes.accessibilityList));
      expect(step(view, 'open').getAttribute('aria-current')).toBe('step');
      // Before System Settings opens, only the first step says how.
      expect(step(view, 'add').textContent).not.toContain(t.steps.dragIntoListDetail);
      push(snapshot({ revision: 2, assist: 'assisting' }));
      await waitFor(() => expect(step(view, 'open').classList.contains('done')).toBe(true));
      expect(step(view, 'add').getAttribute('aria-current')).toBe('step');
      expect(step(view, 'add').textContent).toContain(t.steps.dragIntoListDetail);
    });

    it('guides "+" and choosing apps on macOS 27.3, without a drag banner', async () => {
      const view = await mount(snapshot({ grantFlow: 'protectionOverride', assist: 'assisting' }));
      expect(view.queryByTestId('assist-banner')).toBeNull();
      expect(step(view, 'open').textContent).toContain(t.steps.open(t.panes.protectionOverride));
      expect(step(view, 'add').textContent).toContain(t.steps.addApp);
      expect(step(view, 'add').textContent).toContain(t.steps.addAppDetail);
      expect(step(view, 'targets').textContent).toContain(t.steps.chooseApps);
      // Both steps left tick together, so both say how.
      expect(step(view, 'targets').textContent).toContain(t.steps.chooseAppsDetail);
    });

    it('ticks nothing past opening while the answer is unknown', async () => {
      const view = await mount(
        snapshot({ grantFlow: 'protectionOverride', assist: 'assisting', permission: 'unknown' }),
      );
      expect(step(view, 'open').classList.contains('done')).toBe(true);
      expect(step(view, 'add').classList.contains('done')).toBe(false);
      expect(step(view, 'targets').classList.contains('done')).toBe(false);
    });

    it('asks a per-app grant to check its apps, without pressing for the whole Mac', async () => {
      // A per-app grant may have every app the user pastes into at "Always"
      // (done) or none (a new app starts at "Ask First"); the OS does not say
      // which. The last step is neither ticked nor left as the next to do.
      const view = await mount(
        snapshot({ grantFlow: 'protectionOverride', permission: 'limited' }),
      );
      expect(view.getByText(t.limited, { selector: '.granted' })).toBeTruthy();
      expect(view.getByTestId('limited-note').textContent).toContain(t.limitedNote);
      expect(step(view, 'open').classList.contains('done')).toBe(true);
      expect(step(view, 'add').classList.contains('done')).toBe(true);
      expect(step(view, 'targets').classList.contains('done')).toBe(false);
      expect(step(view, 'targets').classList.contains('per-app')).toBe(true);
      expect(step(view, 'targets').getAttribute('aria-current')).toBeNull();
      expect(step(view, 'targets').textContent).toContain(t.steps.checkPerApp);
      expect(step(view, 'targets').textContent).toContain(t.steps.checkPerAppDetail);
      expect(step(view, 'targets').textContent).not.toContain(t.steps.chooseApps);
      expect(view.queryByText(t.copyOnlyNote)).toBeNull();
      await fireEvent.click(view.getByRole('button', { name: t.changeApps }));
      expect(beginPermissionAssist).toHaveBeenCalledWith(1);
      await fireEvent.click(view.getByRole('button', { name: t.done }));
      expect(closePermissionsWindow).toHaveBeenCalledWith(1, 'done');
    });

    it('keeps the grant limited and offers a retry when changing the apps cannot open System Settings', async () => {
      const view = await mount(
        snapshot({ grantFlow: 'protectionOverride', permission: 'limited', assist: 'paneFailed' }),
      );
      expect(view.getByText(t.limited, { selector: '.granted' })).toBeTruthy();
      expect(view.getByTestId('limited-pane-failed').textContent).toContain(t.paneFailed);
      expect(view.getByTestId('limited-pane-failed').textContent).toContain(
        t.manualPath(t.panes.protectionOverride),
      );
      expect(view.queryByRole('button', { name: t.changeApps })).toBeNull();
      await fireEvent.click(view.getByRole('button', { name: t.retry }));
      expect(beginPermissionAssist).toHaveBeenCalledWith(1);
      // Auto-paste still works in the chosen apps.
      expect(view.getByRole('button', { name: t.done })).toBeTruthy();
    });

    it('closes while Change apps is still opening System Settings', async () => {
      vi.mocked(beginPermissionAssist).mockImplementationOnce(() => new Promise(() => {}));
      const view = await mount(
        snapshot({ grantFlow: 'protectionOverride', permission: 'limited' }),
      );
      await fireEvent.click(view.getByRole('button', { name: t.changeApps }));
      await fireEvent.keyDown(window, { key: 'Escape' });
      expect(closePermissionsWindow).toHaveBeenCalledWith(1, 'close');
    });

    it('ticks every step once the whole Mac is allowed', async () => {
      const view = await mount(
        snapshot({ grantFlow: 'protectionOverride', permission: 'granted' }),
      );
      for (const key of ['open', 'add', 'targets']) {
        expect(step(view, key).classList.contains('done')).toBe(true);
      }
    });

    it('tells that copying works without the permission until it is given', async () => {
      const view = await mount(snapshot());
      expect(view.getByText(t.copyOnlyNote)).toBeTruthy();
    });
  });
});
