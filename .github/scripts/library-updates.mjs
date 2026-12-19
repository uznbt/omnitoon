import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { getAccessToken, loadServiceAccount, sendMessage } from './fcm.mjs';

// Watches the public home feed and pushes one FCM message per series that got
// a new chapter. One topic per bookmarked series keeps the reach narrow: a
// device only receives alerts for the titles it subscribed to.
const API_BASE = (process.env.TOONAMORA_API_BASE || 'https://toonamora.my.id').replace(/\/+$/, '');
const STATE_PATH = process.env.STATE_PATH || '.state/library.json';
const MAX_CHAPTER_PUSHES = Number(process.env.MAX_CHAPTER_PUSHES || 12);
const DAY_MS = 24 * 60 * 60 * 1000;
const COOLDOWN_MS = 3 * 60 * 60 * 1000;
const KEEP_MS = 60 * DAY_MS;

function readState() {
  const empty = {
    version: 1,
    chapters: {},
    newSeen: {},
    lastSent: {},
    lastNewSeriesPush: '',
    lastNewSeriesAt: '',
  };
  try {
    const saved = JSON.parse(readFileSync(STATE_PATH, 'utf8'));
    return { ...empty, ...saved };
  } catch {
    return empty;
  }
}

function writeState(state) {
  mkdirSync(dirname(STATE_PATH), { recursive: true });
  writeFileSync(STATE_PATH, `${JSON.stringify(state, null, 2)}\n`);
}

function truncate(text, max) {
  const clean = String(text || '').trim();
  if (clean.length <= max) return clean;
  return `${clean.slice(0, max - 1).trimEnd()}…`;
}

function parseChapterNumber(label) {
  const numbers = String(label || '').match(/\d+(?:\.\d+)?/g);
  if (!numbers?.length) return 0;
  return Number(numbers[numbers.length - 1]) || 0;
}

function isExternal(item) {
  return Boolean(item?.source) || /^(wurmz|cgbum)~/.test(String(item?.slug || ''));
}

function genreOf(item) {
  const desc = String(item?.desc || '').split('·')[0].trim();
  return desc || 'Manga';
}

function readFeed(data) {
  const updates = [];
  const fresh = [];
  for (const section of data?.sections || []) {
    const title = String(section?.title || '').toLowerCase();
    if (title.includes('baru ditambahkan')) {
      fresh.push(...(section.mangas || []).filter((item) => item?.slug && !isExternal(item)));
    } else if (title.includes('terbaru')) {
      updates.push(...(section.mangas || []).filter((item) => item?.slug && !isExternal(item)));
    }
  }
  return { updates, fresh };
}

async function fetchFeed() {
  let lastError;
  for (let attempt = 1; attempt <= 3; attempt += 1) {
    try {
      const response = await fetch(`${API_BASE}/api/home`, {
        headers: { 'user-agent': 'ToonAmora-Notify/1.0', 'cache-control': 'no-cache' },
        signal: AbortSignal.timeout(30000),
      });
      if (!response.ok) {
        throw new Error(`feed ${response.status}`);
      }
      return await response.json();
    } catch (error) {
      lastError = error;
      if (attempt < 3) {
        console.log(`::warning::Percobaan feed ${attempt} gagal (${error.message}); mencoba lagi.`);
        await new Promise((resolve) => setTimeout(resolve, attempt * 5000));
      }
    }
  }
  throw lastError;
}

async function main() {
  const state = readState();
  let feed;
  try {
    feed = await fetchFeed();
  } catch (error) {
    console.log(`::warning::Feed belum bisa dibaca (${error.message}); coba lagi 30 menit lagi.`);
    return;
  }
  if (feed?.is_fallback) {
    console.log('::warning::Server mengirim katalog cadangan; state tidak diubah.');
    return;
  }

  const { updates, fresh } = readFeed(feed);
  if (!updates.length && !fresh.length) {
    console.log('::warning::Tidak ada bagian pembaruan di feed; state tidak diubah.');
    return;
  }

  const account = loadServiceAccount();
  let accessToken = '';
  if (account) {
    accessToken = await getAccessToken(account);
  } else {
    console.log('::warning::FIREBASE_SERVICE_ACCOUNT belum diisi; state tidak diubah.');
    return;
  }

  const now = Date.now();
  const nowIso = new Date(now).toISOString();
  const today = nowIso.slice(0, 10);
  const firstRun = Object.keys(state.chapters).length === 0;
  const pending = [];

  for (const item of updates) {
    const slug = String(item.slug);
    const live = String(item.chapter || '').trim();
    const cached = String(item.db_chapter || '').trim();
    const cachedNum = Number(item.db_chapter_num) || 0;
    const liveNum = parseChapterNumber(live);
    const label = liveNum >= cachedNum && live ? live : (cached || live);
    if (!label) continue;
    const num = Math.max(liveNum, cachedNum);
    const previous = state.chapters[slug];
    if (!previous) {
      state.chapters[slug] = { num, label, at: nowIso };
      continue;
    }
    if (num > (Number(previous.num) || 0)) {
      const lastSent = Date.parse(state.lastSent?.[slug] || '');
      if (Number.isFinite(lastSent) && now - lastSent < COOLDOWN_MS) {
        // One alert per series every three hours is enough; later chapters
        // still update the baseline so the next alert is not stale.
        state.chapters[slug] = { num, label, at: nowIso };
        continue;
      }
      pending.push({
        slug,
        title: item.title || slug,
        label,
        num,
        url: `${API_BASE}/manga/${encodeURIComponent(slug)}`,
      });
    } else if (num >= (Number(previous.num) || 0)) {
      state.chapters[slug] = { num, label, at: nowIso };
    }
  }

  const chapterPushes = pending.slice(0, MAX_CHAPTER_PUSHES);
  let sent = 0;
  for (const change of chapterPushes) {
    try {
      await sendMessage(account, accessToken, {
        topic: `m-${change.slug.toLowerCase()}`,
        data: {
          kind: 'chapter',
          title: truncate(change.title, 45),
          body: `${change.label} sudah terbit.`,
          url: change.url,
          slug: change.slug,
        },
        android: { priority: 'high' },
      });
      state.chapters[change.slug] = { num: change.num, label: change.label, at: nowIso };
      state.lastSent[change.slug] = nowIso;
      sent += 1;
    } catch (error) {
      console.log(`::warning::Gagal kirim ${change.slug}: ${error.message}`);
    }
  }

  // New titles are grouped into one daily digest at 10.00 WIB (03.00 UTC).
  // The first run records the current catalog as a silent baseline instead of
  // announcing every title that already exists.
  for (const item of fresh) {
    if (!state.newSeen[item.slug]) {
      state.newSeen[item.slug] = firstRun ? 'baseline' : nowIso;
    }
  }
  const lastNewAt = Date.parse(state.lastNewSeriesAt || '');
  const lastNewSeriesAt = Number.isFinite(lastNewAt)
    ? lastNewAt
    : Date.parse(`${state.lastNewSeriesPush || ''}T03:00:00Z`);
  const recent = fresh.filter((item) => {
    const firstSeen = Date.parse(state.newSeen[item.slug] || '');
    return Number.isFinite(firstSeen)
      && now - firstSeen < DAY_MS
      && (!Number.isFinite(lastNewSeriesAt) || firstSeen > lastNewSeriesAt);
  });
  const hourUtc = new Date(now).getUTCHours();
  let newSeriesSent = 0;
  if (hourUtc === 3 && state.lastNewSeriesPush !== today && recent.length && !firstRun) {
    const picks = recent.slice(0, 3);
    const titles = picks.map((item) => truncate(item.title, 20));
    const rest = recent.length - titles.length;
    const body = recent.length === 1
      ? `${genreOf(recent[0])} · Chapter 1 · baru di ToonAmora.`
      : truncate(`${titles.join(', ')}${rest > 0 ? `, +${rest} lagi.` : '.'}`, 90);
    try {
      await sendMessage(account, accessToken, {
        topic: 'toonamora-new-series',
        data: {
          kind: 'new_series',
          title: recent.length === 1 ? truncate(recent[0].title, 45) : `${recent.length} judul baru di ToonAmora`,
          body,
          url: recent.length === 1
            ? `${API_BASE}/manga/${encodeURIComponent(recent[0].slug)}`
            : `${API_BASE}/`,
          slug: picks[0].slug,
        },
        android: { priority: 'high' },
      });
      state.lastNewSeriesPush = today;
      state.lastNewSeriesAt = nowIso;
      newSeriesSent = 1;
    } catch (error) {
      console.log(`::warning::Gagal kirim judul baru: ${error.message}`);
    }
  }

  for (const [slug, info] of Object.entries(state.chapters)) {
    if (!(now - Date.parse(info.at) < KEEP_MS)) delete state.chapters[slug];
  }
  for (const [slug, at] of Object.entries(state.newSeen)) {
    if (at === 'baseline') continue;
    if (!(now - Date.parse(at) < KEEP_MS)) delete state.newSeen[slug];
  }
  for (const [slug, at] of Object.entries(state.lastSent)) {
    if (!(now - Date.parse(at) < KEEP_MS)) delete state.lastSent[slug];
  }

  writeState(state);
  const summary = `Chapter: ${sent}/${chapterPushes.length} terkirim, judul baru: ${newSeriesSent}, ` +
    `dipantau: ${Object.keys(state.chapters).length} judul.`;
  console.log(summary);
  if (process.env.GITHUB_STEP_SUMMARY) {
    const { appendFileSync } = await import('node:fs');
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, `### Notifikasi pustaka\n\n${summary}\n`);
  }
}

await main();
