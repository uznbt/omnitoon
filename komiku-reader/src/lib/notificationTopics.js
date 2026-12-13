import { isNativeShell } from './mobileApp';
import { readNotifyPrefs } from './notifyPrefs';

const SUBS_KEY = 'omnitoon_topic_subs_v1';
const MAX_SERIES_TOPICS = 400;

export const RELEASE_TOPIC = 'omnitoon-release';
export const NEW_SERIES_TOPIC = 'omnitoon-new-series';

function readBookmarks() {
  try {
    return JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
  } catch {
    return [];
  }
}

function seriesTopic(slug) {
  const clean = String(slug || '').trim();
  if (!/^[a-zA-Z0-9._~-]{1,160}$/.test(clean)) return '';
  return `m-${clean.toLowerCase()}`;
}

function desiredTopics(prefs) {
  const topics = new Set();
  if (prefs.release) topics.add(RELEASE_TOPIC);
  if (prefs.newSeries) topics.add(NEW_SERIES_TOPIC);
  if (prefs.chapters) {
    let added = 0;
    for (const bookmark of readBookmarks()) {
      if (added >= MAX_SERIES_TOPICS) break;
      const topic = seriesTopic(bookmark?.slug);
      if (!topic || topics.has(topic)) continue;
      topics.add(topic);
      added += 1;
    }
  }
  return topics;
}

/**
 * Keep the FCM subscriptions in step with the Pustaka and the notification
 * settings. Android only: the desktop app checks locally while it runs, and
 * the public site stays on the browser notification API.
 */
export function syncNotificationTopics() {
  if (!isNativeShell()) return;
  const bridge = window.OmnitoonNative;
  if (!bridge?.subscribeTopic || !bridge?.unsubscribeTopic) return;

  const desired = desiredTopics(readNotifyPrefs());
  let previous = [];
  try {
    const saved = JSON.parse(localStorage.getItem(SUBS_KEY) || '[]');
    if (Array.isArray(saved)) previous = saved.filter((topic) => typeof topic === 'string');
  } catch {
    /* storage can be unavailable */
  }

  for (const topic of previous) {
    if (!desired.has(topic)) {
      try {
        bridge.unsubscribeTopic(topic);
      } catch {
        /* bridge can fail on an old build */
      }
    }
  }
  for (const topic of desired) {
    if (previous.includes(topic)) continue;
    try {
      bridge.subscribeTopic(topic);
    } catch {
      /* bridge can fail on an old build */
    }
  }

  try {
    localStorage.setItem(SUBS_KEY, JSON.stringify([...desired]));
  } catch {
    /* storage can be unavailable */
  }
}
