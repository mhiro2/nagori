import { mount } from 'svelte';

import App from './app/App.svelte';
import { getSettings } from './app/lib/commands';
import { setLocale } from './app/lib/i18n/index.svelte';
import { currentWindowLabel, isTauri } from './app/lib/tauri';
import { applyAppearance, watchSystemTheme } from './app/lib/theme';
import PermissionsRoute from './app/routes/PermissionsRoute.svelte';

import './styles/app.css';

// Resolve the OS-preferred locale for the very first paint so a Japanese
// environment doesn't flash English while settings load. `'system'` does
// the negotiation internally and matches the default `AppSettings.locale`,
// so the round-trip below is a no-op when the user hasn't overridden it.
setLocale('system');

// Tag the root with the window it renders before the first paint, so the
// palette's transparent window can clear the page behind its rounded frame
// without a frame of opaque corners.
const windowLabel = currentWindowLabel();
if (windowLabel !== undefined) document.documentElement.dataset.window = windowLabel;

// The permissions window is deliberately granted almost nothing: no settings
// command, no event listener. It gets its theme and language from the
// snapshots it is sent, and mounts its own root instead of `App`.
const isPermissionsWindow = windowLabel === 'permissions';

if (isTauri() && !isPermissionsWindow) {
  // Track OS light/dark switches up front so `system` appearance follows the
  // OS even before settings load — and on Windows, where the webview's
  // `prefers-color-scheme` only updates the rendered theme on restart.
  watchSystemTheme();
  void getSettings()
    .then((settings) => {
      setLocale(settings.locale);
      applyAppearance(settings.appearance);
      return undefined;
    })
    .catch(() => {
      // Settings load failed — keep the navigator-derived locale.
    });
}

const target = document.getElementById('app');
if (!target) {
  throw new Error('Mount target #app missing.');
}

if (isPermissionsWindow) {
  mount(PermissionsRoute, { target });
} else {
  mount(App, { target });
}
