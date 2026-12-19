import { useEffect } from 'react';
import { isLocalServer, isNativeShell } from '../lib/mobileApp';
import { notifySystem, notifyUpdate } from '../lib/systemNotify';
import { readNotifyPrefs, onNotifyPrefsChange } from '../lib/notifyPrefs';
import { syncNotificationTopics } from '../lib/notificationTopics';

const NOTIFIED_KEY = 'toonamora_update_notified_v1';
const LAST_CHECK_KEY = 'toonamora_update_last_check_v1';
const SEEN_KEY = 'toonamora_library_seen_v1';
const COOLDOWN_KEY = 'toonamora_chapter_notified_v1';
const NEW_SEEN_KEY = 'toonamora_new_series_seen_v1';
const NEW_LAST_KEY = 'toonamora_new_series_last_v1';
const INITIAL_DELAY_MS = 3000;
const MIN_GAP_MS = 30 * 60 * 1000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
const LIBRARY_DELAY_MS = 7000;
const LIBRARY_INTERVAL_MS = 15 * 60 * 1000;
const CHAPTER_COOLDOWN_MS = 3 * 60 * 60 * 1000;
const NEW_DELAY_MS = 11000;
const NEW_INTERVAL_MS = 30 * 60 * 1000;
const NEW_KEEP_MS = 60 * 24 * 60 * 60 * 1000;
const REMINDER_DAYS = 7;

function deviceAbi() {
  try {
    return window.ToonAmoraNative?.deviceAbi?.() || '';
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
async function fetchHomeSections() {
  const response = await fetch('/api/home', { cache: 'no-store' });
  if (!response.ok) return [];
  const data = await response.json().catch(() => null);
  return Array.isArray(data?.sections) ? data.sections : [];
}

function isExternal(item) {
  return Boolean(item?.source) || /^(wurmz|cgbum)~/.test(String(item?.slug || ''));
}

function genreOf(item) {
  const first = String(item?.desc || '').split('·')[0].trim();
  return first || 'Manga';
}

async function fetchLibraryFeed() {
  const sections = await fetchHomeSections();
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

async function fetchNewSeries() {
  const sections = await fetchHomeSections();
  const fresh = [];
  for (const section of sections) {
    const title = String(section?.title || '').toLowerCase();
    if (!title.includes('baru ditambahkan')) continue;
    for (const item of section.mangas || []) {
      if (!item?.slug || isExternal(item)) continue;
      fresh.push({
        slug: String(item.slug),
        title: item.title || item.slug,
        genre: genreOf(item),
      });
    }
  }
  return fresh;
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

/**
 * New titles get one digest per WIB day, no earlier than 10.00. The first
 * sighting of the catalog only records a baseline, so installing the update
 * does not announce every title that already existed.
 */
async function checkNewSeries() {
  const feed = await fetchNewSeries();
  if (!feed.length) return;

  const saved = readJson(NEW_SEEN_KEY, {});
  const baseline = saved && typeof saved === 'object' ? saved : {};
  const firstRun = Object.keys(baseline).length === 0;
  const now = Date.now();
  const nowIso = new Date(now).toISOString();

  for (const item of feed) {
    if (!baseline[item.slug]) {
      baseline[item.slug] = firstRun ? 'baseline' : nowIso;
    }
  }
  for (const [slug, at] of Object.entries(baseline)) {
    if (at === 'baseline') continue;
    if (!(now - Date.parse(at) < NEW_KEEP_MS)) delete baseline[slug];
  }
  writeJson(NEW_SEEN_KEY, baseline);

  if (firstRun || !readNotifyPrefs().newSeries) return;

  // Shift to WIB before reading the clock so the digest lands at 10.00 local
  // time no matter where the device or browser thinks it is.
  const wib = new Date(now + 7 * 60 * 60 * 1000);
  const day = wib.toISOString().slice(0, 10);
  if (wib.getUTCHours() < 10) return;

  const lastPush = readJson(NEW_LAST_KEY, null);
  const lastDay = String(lastPush?.day || '');
  if (lastDay === day) return;
  const lastAt = Number(lastPush?.at) || 0;

  const recent = feed.filter((item) => {
    const at = baseline[item.slug];
    if (!at || at === 'baseline') return false;
    const firstSeen = Date.parse(at);
    return Number.isFinite(firstSeen) && firstSeen > lastAt;
  });
  if (!recent.length) return;

  let title;
  let body;
  let url = '/';
  if (recent.length === 1) {
    const [item] = recent;
    title = truncate(item.title, 45);
    body = truncate(`${item.genre} · Chapter 1 · baru di ToonAmora.`, 90);
    url = `/manga/${encodeURIComponent(item.slug)}`;
  } else {
    const picks = recent.slice(0, 3).map((item) => truncate(item.title, 20));
    const rest = recent.length - picks.length;
    title = `${recent.length} judul baru di ToonAmora`;
    body = truncate(`${picks.join(', ')}${rest > 0 ? `, +${rest} lagi.` : '.'}`, 90);
  }

  // One digest per day even when the OS permission is still missing, so the
  // same summary does not try to appear on every check.
  writeJson(NEW_LAST_KEY, { day, at: now });
  await notifySystem({ title, body, tag: 'new-series', url });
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
    window.addEventListener('toonamora:bookmarks', run);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.clearInterval(interval);
      document.removeEventListener('visibilitychange', onVisible);
      window.removeEventListener('toonamora:bookmarks', run);
    };
  }, []);
}

/** Daily new-title digest for desktop and the public site. */
function useNewSeriesWatch() {
  useEffect(() => {
    if (isNativeShell()) return undefined;
    let cancelled = false;
    let timer = 0;

    const run = async () => {
      if (cancelled) return;
      try {
        await checkNewSeries();
      } catch (error) {
        console.warn('Pemeriksaan judul baru gagal:', error);
      }
    };

    timer = window.setTimeout(run, NEW_DELAY_MS);
    const interval = window.setInterval(run, NEW_INTERVAL_MS);
    const onVisible = () => {
      if (document.visibilityState === 'visible') run();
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
    const bridge = window.ToonAmoraNative;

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
          `https://toonamora.my.id/manga/${encodeURIComponent(last.slug)}`,
          REMINDER_DAYS,
        );
      } catch {
        /* bridge can fail on an old build */
      }
    };

    apply();
    const offPrefs = onNotifyPrefsChange(apply);
    window.addEventListener('toonamora:bookmarks', apply);
    window.addEventListener('toonamora:history', apply);
    document.addEventListener('visibilitychange', apply);

    return () => {
      offPrefs();
      window.removeEventListener('toonamora:bookmarks', apply);
      window.removeEventListener('toonamora:history', apply);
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
  useNewSeriesWatch();
  useAndroidNotifications();
  return null;
}
