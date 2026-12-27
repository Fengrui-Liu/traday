const STORAGE_KEY = 'color-scheme';
const VALID = new Set(['light', 'dark']);

function readQueryTheme() {
  try {
    const value = new URLSearchParams(location.search).get('theme');
    return VALID.has(value) ? value : null;
  } catch {
    return null;
  }
}

export function readStoredTheme() {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return VALID.has(value) ? value : null;
  } catch {
    return null;
  }
}

export function writeStoredTheme(value) {
  try {
    if (value) localStorage.setItem(STORAGE_KEY, value);
    else localStorage.removeItem(STORAGE_KEY);
  } catch {
    // Ignore storage errors (e.g. private browsing / blocked storage);
    // the active document theme still updates via <meta name="color-scheme">.
  }
}

/**
 * Pure two-state transition following the system-reverting color-scheme model:
 * - Toggling switches to the opposite of the currently rendered scheme.
 * - If the target differs from the current system preference, persist it literally.
 * - If the target matches the system preference, clear storage and return to "light dark".
 */
export function nextThemeState(rendered, system) {
  const target = rendered === 'dark' ? 'light' : 'dark';
  if (target !== system) {
    return { stored: target, meta: target, resolved: target };
  }
  return { stored: null, meta: 'light dark', resolved: system };
}

export function createThemeController() {
  const media = matchMedia('(prefers-color-scheme: dark)');
  const meta = document.querySelector('meta[name="color-scheme"]');
  const listeners = new Set();
  let queryOverride = readQueryTheme();

  const getSystem = () => (media.matches ? 'dark' : 'light');
  const getExplicit = () => queryOverride ?? readStoredTheme();
  const getResolved = () => getExplicit() ?? getSystem();
  const isDark = () => getResolved() === 'dark';

  function syncMeta() {
    const explicit = getExplicit();
    const content = explicit ?? 'light dark';
    if (meta && meta.content !== content) meta.content = content;
    document.documentElement.dataset.theme = getResolved();
  }

  function notify() {
    syncMeta();
    const dark = isDark();
    for (const listener of listeners) listener(dark);
  }

  function toggle() {
    const next = nextThemeState(getResolved(), getSystem());
    queryOverride = null;
    writeStoredTheme(next.stored);
    notify();
    return next.resolved;
  }

  media.addEventListener('change', () => {
    // Never clear an explicit stored override when the OS schedule coincides with it.
    notify();
  });

  window.addEventListener('storage', (event) => {
    if (event.key === STORAGE_KEY || event.key === null) {
      queryOverride = null;
      notify();
    }
  });

  syncMeta();

  return {
    isDark,
    getResolved,
    toggle,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
