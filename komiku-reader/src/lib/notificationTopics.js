import { isNativeShell } from './mobileApp';
import { readNotifyPrefs } from './notifyPrefs';

const SUBS_KEY = 'toonamora_topic_subs_v1';
const MAX_SERIES_TOPICS = 400;

export const RELEASE_TOPIC = 'toonamora-release';
export const NEW_SERIES_TOPIC = 'toonamora-new-series';

function readBookmarks() {
  try {
    return JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
  } catch {
    return [];
  }
}

function bookmarkSlugs() {
  const list = readBookmarks();
  if (!Array.isArray(list)) return [];
  const slugs = [];
  const seen = new Set();
  for (const bookmark of list) {
    const slug = String(bookmark?.slug || '').trim();
    if (!slug || seen.has(slug)) continue;
    seen.add(slug);
    slugs.push(slug);
    if (slugs.length >= MAX_SERIES_TOPICS) break;
  }
  return slugs;
}

function seriesTopic(slug) {
  const clean = String(slug || '').trim();
  if (!/^[a-zA-Z0-9._~-]{1,160}$/.test(clean)) return '';
  return `m-${clean.toLowerCase()}`;
}

function desiredTopics(prefs, slugs) {
  const topics = new Set();
  if (prefs.release) topics.add(RELEASE_TOPIC);
  if (prefs.newSeries) topics.add(NEW_SERIES_TOPIC);
  if (prefs.chapters) {
    for (const slug of slugs) {
      const topic = seriesTopic(slug);
      if (topic) topics.add(topic);
    }
  }
  return topics;
}

/**
 * Keep the FCM subscriptions and the on-device library checker in step with
 * the Pustaka and the notification settings. Android only: the desktop app
 * checks locally while it runs, and the public site stays on the browser
 * notification API.
 */
export function syncNotificationTopics() {
  if (!isNativeShell()) return;
  const bridge = window.ToonAmoraNative;
  if (!bridge) return;
  const prefs = readNotifyPrefs();
  const slugs = bookmarkSlugs();
  const desired = desiredTopics(prefs, slugs);
  let previous = [];
  try {
    const saved = JSON.parse(localStorage.getItem(SUBS_KEY) || '[]');
    if (Array.isArray(saved)) previous = saved.filter((topic) => typeof topic === 'string');
  } catch {
    /* storage can be unavailable */
  }

  if (typeof bridge.syncNotificationPrefs === 'function') {
    // Migrate subscriptions left by a build that only stored the desired
    // list locally: drop topics that are no longer selected.
    for (const topic of previous) {
      if (!desired.has(topic) && typeof bridge.unsubscribeTopic === 'function') {
        try {
          bridge.unsubscribeTopic(topic);
        } catch {
          /* bridge can fail on an old build */
        }
      }
    }
    try {
      bridge.syncNotificationPrefs(JSON.stringify({
        chapters: Boolean(prefs.chapters),
        newSeries: Boolean(prefs.newSeries),
        release: Boolean(prefs.release),
        bookmarks: slugs,
        topics: [...desired],
      }));
      try {
        localStorage.setItem(SUBS_KEY, JSON.stringify([...desired]));
      } catch {
        /* storage can be unavailable */
      }
      return;
    } catch {
      /* Fall through to the older per-topic bridge if this call fails. */
    }
  }

  if (!bridge.subscribeTopic || !bridge.unsubscribeTopic) return;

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
