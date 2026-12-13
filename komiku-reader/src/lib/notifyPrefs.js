const PREFS_KEY = 'omnitoon_notify_prefs_v1';

export const DEFAULT_NOTIFY_PREFS = {
  release: true,
  chapters: true,
  newSeries: true,
  reminder: true,
};

export function readNotifyPrefs() {
  try {
    const saved = JSON.parse(localStorage.getItem(PREFS_KEY) || '{}');
    return { ...DEFAULT_NOTIFY_PREFS, ...saved };
  } catch {
    return { ...DEFAULT_NOTIFY_PREFS };
  }
}

export function writeNotifyPrefs(prefs) {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ ...DEFAULT_NOTIFY_PREFS, ...prefs }));
  } catch {
    /* storage can be unavailable */
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new Event('omnitoon:notify-prefs'));
  }
}

export function onNotifyPrefsChange(handler) {
  if (typeof window === 'undefined') return () => {};
  window.addEventListener('omnitoon:notify-prefs', handler);
  return () => window.removeEventListener('omnitoon:notify-prefs', handler);
}
