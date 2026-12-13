import { useEffect } from 'react';
import { isLocalServer, isNativeShell } from '../lib/mobileApp';
import { notifySystem, notifyUpdate } from '../lib/systemNotify';
import { readNotifyPrefs, onNotifyPrefsChange } from '../lib/notifyPrefs';
import { syncNotificationTopics } from '../lib/notificationTopics';

const NOTIFIED_KEY = 'omnitoon_update_notified_v1';
const LAST_CHECK_KEY = 'omnitoon_update_last_check_v1';
const SEEN_KEY = 'omnitoon_library_seen_v1';
const COOLDOWN_KEY = 'omnitoon_chapter_notified_v1';
const INITIAL_DELAY_MS = 3000;
const MIN_GAP_MS = 30 * 60 * 1000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
const LIBRARY_DELAY_MS = 7000;
const LIBRARY_INTERVAL_MS = 15 * 60 * 1000;
const CHAPTER_COOLDOWN_MS = 3 * 60 * 60 * 1000;
const REMINDER_DAYS = 7;

function deviceAbi() {
  try {
    return window.OmnitoonNative?.deviceAbi?.() || '';
  } catch {
    return '';
  }
}

function readJson(key, fallback) {
  try {
    const value = JSON.parse(localStorage.getItem(key) || 'null');
    return value ?? fallback;
  } catch {
    return fallback;
  }
}

function writeJson(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* storage can be unavailable */
  }
}

function truncate(text, max) {
  const clean = String(text || '').trim();
  if (clean.length <= max) return clean;
  return `${clean.slice(0, max - 1).trimEnd()}…`;
}

function parseChapterNumber(label) {
  const match = String(label || '').match(/(\d+(?:\.\d+)?)/g);
  if (!match) return 0;
  return Number(match[match.length - 1]) || 0;
}

async function fetchLatestUpdate() {
  const abi = deviceAbi();
  const response = await fetch(`/api/update?abi=${encodeURIComponent(abi)}`, {
    cache: 'no-store',
  });
  if (!response.ok) return null;
  const data = await response.json().catch(() => null);
  if (!data || !data.update_available) return null;
  return data;
}

/**
 * Rows from the home feed that describe a chapter release. The genre and
 * ranking sections reuse old chapters, so only the two update sections are
 * trusted here.
 */
async function fetchLibraryFeed() {
  const response = await fetch('/api/home', { cache: 'no-store' });
  if (!response.ok) return [];
  const data = await response.json().catch(() => null);
  const sections = Array.isArray(data?.sections) ? data.sections : [];
  const latest = new Map();
  for (const section of sections) {
    const title = String(section?.title || '').toLowerCase();
    if (!title.includes('terbaru') && !title.includes('baru ditambahkan')) continue;
    for (const item of section.mangas || []) {
      const slug = String(item?.slug || '');
      const live = String(item?.chapter || '').trim();
      const cached = String(item?.db_chapter || '').trim();
      const cachedNum = Number(item?.db_chapter_num) || 0;
      const liveNum = parseChapterNumber(live);
      const label = liveNum >= cachedNum && live ? live : (cached || live);
      if (!slug || !label) continue;
      const num = Math.max(liveNum, cachedNum);
      const current = latest.get(slug);
      if (!current || num >= current.num) {
        latest.set(slug, {
          slug,
          title: item.title || slug,
          label,
          num,
        });
      }
    }
  }
  return [...latest.values()];
}

function bookmarkSlugs() {
  const bookmarks = readJson('komiku_bookmarks', []);
  if (!Array.isArray(bookmarks)) return new Set();
  return new Set(bookmarks.map((item) => String(item?.slug || '')).filter(Boolean));
}

async function checkLibrary() {
  const prefs = readNotifyPrefs();
  if (!prefs.chapters) return;
  const bookmarks = bookmarkSlugs();
  if (!bookmarks.size) return;

  const feed = await fetchLibraryFeed();
  if (!feed.length) return;

  const seen = readJson(SEEN_KEY, {});
  const baseline = seen && typeof seen === 'object' ? seen : {};
  const cooldown = readJson(COOLDOWN_KEY, {});
  const cooldowns = cooldown && typeof cooldown === 'object' ? cooldown : {};
  const now = Date.now();
  const changed = [];

  for (const item of feed) {
    if (!bookmarks.has(item.slug)) continue;
    const previous = baseline[item.slug];
    // The first sighting is only a baseline: following a series must not
    // retroactively notify the chapters that were already there.
    if (!previous) {
      baseline[item.slug] = { num: item.num, label: item.label };
      continue;
    }
    if (item.num > (Number(previous.num) || 0)) {
      const last = Number(cooldowns[item.slug]) || 0;
      if (!last || now - last > CHAPTER_COOLDOWN_MS) {
        changed.push(item);
        cooldowns[item.slug] = now;
      }
      baseline[item.slug] = { num: item.num, label: item.label };
    }
  }

  writeJson(SEEN_KEY, baseline);
  writeJson(COOLDOWN_KEY, cooldowns);
  if (!changed.length) return;

  if (changed.length === 1) {
    const [item] = changed;
    await notifySystem({
      title: truncate(item.title, 45),
      body: `${item.label} sudah terbit.`,
      tag: `library-${item.slug}`,
      url: `/manga/${encodeURIComponent(item.slug)}`,
    });
    return;
  }

  const names = changed.slice(0, 2).map((item) => truncate(item.title, 28));
  const rest = changed.length - names.length;
  await notifySystem({
    title: `${changed.length} judul di Pustaka diperbarui`,
    body: rest > 0 ? `${names.join(', ')}, dan ${rest} lainnya.` : `${names.join(', ')}.`,
    tag: 'library-summary',
    url: '/pustaka',
  });
}

/** Android gets its chapter push from FCM; this only runs on desktop/web. */
function useLibraryWatch() {
  useEffect(() => {
    if (isNativeShell()) return undefined;
    let cancelled = false;
    let timer = 0;

    const run = async () => {
      if (cancelled) return;
      try {
        await checkLibrary();
      } catch (error) {
        console.warn('Pemeriksaan Pustaka gagal:', error);
      }
    };

    timer = window.setTimeout(run, LIBRARY_DELAY_MS);
    const interval = window.setInterval(run, LIBRARY_INTERVAL_MS);
    const onVisible = () => {
      if (document.visibilityState === 'visible') run();
    };
    document.addEventListener('visibilitychange', onVisible);
    window.addEventListener('omnitoon:bookmarks', run);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.clearInterval(interval);
      document.removeEventListener('visibilitychange', onVisible);
      window.removeEventListener('omnitoon:bookmarks', run);
    };
  }, []);
}

/** Release banner from /api/update, now delivered as an OS notification only. */
function useReleaseWatch() {
  useEffect(() => {
    // The public site has no installed version to update. Android is handled
    // by FCM and must not run a second update check.
    if (isNativeShell() || !isLocalServer()) return undefined;

    let cancelled = false;
    let timer = 0;

    const check = async (force) => {
      if (!readNotifyPrefs().release) return;
      let last = 0;
      try {
        last = Number(localStorage.getItem(LAST_CHECK_KEY)) || 0;
      } catch {
        /* storage can be unavailable */
      }
      if (!force && Date.now() - last < MIN_GAP_MS) return;
      const data = await fetchLatestUpdate();
      if (cancelled) return;
      try {
        localStorage.setItem(LAST_CHECK_KEY, String(Date.now()));
      } catch {
        /* storage can be unavailable */
      }
      if (!data) return;

      let notified = '';
      try {
        notified = localStorage.getItem(NOTIFIED_KEY) || '';
      } catch {
        /* storage can be unavailable */
      }
      if (data.latest === notified) return;
      notifyUpdate(data).then((shown) => {
        if (!shown) return;
        try {
          localStorage.setItem(NOTIFIED_KEY, data.latest);
        } catch {
          /* storage can be unavailable */
        }
      });
    };

    timer = window.setTimeout(() => check(false), INITIAL_DELAY_MS);
    const interval = window.setInterval(() => check(true), CHECK_INTERVAL_MS);
    const onVisible = () => {
      if (document.visibilityState === 'visible') check(false);
    };
    document.addEventListener('visibilitychange', onVisible);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.clearInterval(interval);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, []);
}

/**
 * Keep FCM subscriptions and the local Android reminder aligned with the
 * settings and the reading history. The reminder is a one-shot WorkManager
 * job: every visit replaces it, so it only fires after a week away.
 */
function useAndroidNotifications() {
  useEffect(() => {
    if (!isNativeShell()) return undefined;
    const bridge = window.OmnitoonNative;

    const apply = () => {
      const prefs = readNotifyPrefs();
      syncNotificationTopics();
      if (!bridge?.scheduleReminder) return;
      if (!prefs.reminder) {
        try {
          bridge.cancelReminder?.();
        } catch {
          /* bridge can fail on an old build */
        }
        return;
      }
      const history = readJson('komiku_history', []);
      const last = Array.isArray(history) ? history[0] : null;
      if (!last?.slug) return;
      const title = truncate(`Lanjutkan ${last.title || last.slug}`, 45);
      const body = last.chapter
        ? truncate(`Kamu berhenti di ${last.chapter}.`, 90)
        : 'Lanjutkan baca dari Pustaka.';
      try {
        bridge.scheduleReminder(
          title,
          body,
          `https://omnitoon.my.id/manga/${encodeURIComponent(last.slug)}`,
          REMINDER_DAYS,
        );
      } catch {
        /* bridge can fail on an old build */
      }
    };

    apply();
    const offPrefs = onNotifyPrefsChange(apply);
    window.addEventListener('omnitoon:bookmarks', apply);
    window.addEventListener('omnitoon:history', apply);
    document.addEventListener('visibilitychange', apply);

    return () => {
      offPrefs();
      window.removeEventListener('omnitoon:bookmarks', apply);
      window.removeEventListener('omnitoon:history', apply);
      document.removeEventListener('visibilitychange', apply);
    };
  }, []);
}

/**
 * Headless notification hub. It renders nothing: every alert is either an OS
 * notification or an FCM push. There is no in-app banner.
 */
export default function NotificationCenter() {
  useReleaseWatch();
  useLibraryWatch();
  useAndroidNotifications();
  return null;
}
