import { useSyncExternalStore } from 'react';
import { supportsOfflineDownloads } from './mobileApp';

const OFFLINE_ENABLED = supportsOfflineDownloads();
const STORAGE_KEY = 'toonamora_download_queue';
const PAUSE_KEY = 'toonamora_download_queue_paused';
const MAX_ITEMS = 60;

const listeners = new Set();
let items = [];
let paused = false;
let running = false;
let progressTimer = null;
let progressToken = 0;
let snapshot = { items, paused };

const makeId = () => {
  try {
    if (globalThis.crypto?.randomUUID) return globalThis.crypto.randomUUID();
  } catch {
    // Fall through to the timestamp id.
  }
  return `queue_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
};

const readStored = () => {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]');
    if (!Array.isArray(raw)) return [];
    return raw
      .filter((item) => item && typeof item.url === 'string' && item.url)
      .map((item) => {
        // A download that was running when the app closed is safe to retry.
        const interrupted = item.status === 'active';
        return {
          id: item.id || makeId(),
          url: item.url,
          mangaSlug: item.mangaSlug || '',
          mangaTitle: item.mangaTitle || '',
          chapterTitle: item.chapterTitle || '',
          cover: item.cover || '',
          status: interrupted ? 'queued' : item.status || 'queued',
          error: item.error || '',
          addedAt: item.addedAt || Date.now(),
          priority: Boolean(item.priority),
          startedAt: interrupted ? 0 : item.startedAt || 0,
          finishedAt: interrupted ? 0 : item.finishedAt || 0,
          elapsedMs: interrupted ? 0 : item.elapsedMs || 0,
          pagesDone: interrupted ? 0 : item.pagesDone || 0,
          pagesTotal: interrupted ? 0 : item.pagesTotal || 0,
          phase: interrupted ? '' : item.phase || '',
        };
      })
      .filter((item) => ['queued', 'active', 'done', 'error'].includes(item.status));
  } catch {
    return [];
  }
};

const persist = () => {
  if (items.length > MAX_ITEMS) {
    const keep = items.filter((item) => item.status !== 'done');
    const done = items.filter((item) => item.status === 'done').slice(-Math.max(0, MAX_ITEMS - keep.length));
    items = [...keep, ...done].sort((a, b) => a.addedAt - b.addedAt);
  }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
  } catch {
    // Storage can be full or blocked; the queue still works in memory.
  }
};

const emit = () => {
  snapshot = { items, paused };
  listeners.forEach((listener) => listener());
};

const updateItem = (id, patch, persistNow = true) => {
  items = items.map((item) => (item.id === id ? { ...item, ...patch } : item));
  if (persistNow) persist();
  emit();
};

const setStatus = (id, patch) => updateItem(id, patch);

const stopProgressPolling = () => {
  progressToken += 1;
  if (progressTimer) {
    window.clearInterval(progressTimer);
    progressTimer = null;
  }
};

const startProgressPolling = (id, url) => {
  stopProgressPolling();
  const token = progressToken;

  const tick = async () => {
    if (token !== progressToken) return;
    const item = items.find((entry) => entry.id === id);
    if (!item || item.status !== 'active') return;

    const patch = {
      elapsedMs: Math.max(0, Date.now() - (item.startedAt || Date.now())),
    };
    try {
      const res = await fetch(`/api/downloads/progress?url=${encodeURIComponent(url)}`, {
        cache: 'no-store',
      });
      if (res.ok) {
        const data = await res.json();
        if (data?.active) {
          patch.pagesDone = Number(data.pages_done) || 0;
          patch.pagesTotal = Number(data.pages_total) || 0;
          patch.phase = data.phase || 'downloading';
          if (Number.isFinite(Number(data.elapsed_ms))) patch.elapsedMs = Number(data.elapsed_ms);
        }
      }
    } catch {
      // Older servers do not expose progress; the elapsed timer still works.
    }
    if (token !== progressToken) return;
    const current = items.find((entry) => entry.id === id);
    if (!current || current.status !== 'active') return;
    updateItem(id, patch, false);
  };

  tick();
  progressTimer = window.setInterval(tick, 900);
};

const pump = async () => {
  if (!OFFLINE_ENABLED || running || paused) return;
  const next = items.find((item) => item.status === 'queued');
  if (!next) return;

  running = true;
  const startedAt = Date.now();
  setStatus(next.id, {
    status: 'active',
    error: '',
    startedAt,
    finishedAt: 0,
    elapsedMs: 0,
    pagesDone: 0,
    pagesTotal: 0,
    phase: 'preparing',
  });
  startProgressPolling(next.id, next.url);

  try {
    const query = new URLSearchParams({ url: next.url });
    if (next.mangaSlug) query.set('manga_slug', next.mangaSlug);
    if (next.mangaTitle) query.set('manga_title', next.mangaTitle);
    if (next.chapterTitle) query.set('chapter_title', next.chapterTitle);
    if (next.cover) query.set('cover', next.cover);

    const response = await fetch(`/api/downloads?${query.toString()}`, { method: 'POST' });
    const data = await response.json().catch(() => ({}));
    if (!response.ok) {
      throw new Error(data.error || `Server membalas ${response.status}.`);
    }
    stopProgressPolling();
    const finishedAt = Date.now();
    const current = items.find((item) => item.id === next.id);
    const total = Number(data?.download?.page_count) || current?.pagesTotal || 0;
    setStatus(next.id, {
      status: 'done',
      error: '',
      finishedAt,
      elapsedMs: Math.max(0, finishedAt - startedAt),
      pagesDone: total || current?.pagesDone || 0,
      pagesTotal: total,
      phase: 'done',
    });
  } catch (err) {
    stopProgressPolling();
    const finishedAt = Date.now();
    setStatus(next.id, {
      status: 'error',
      error: err.message || 'Unduhan gagal.',
      finishedAt,
      elapsedMs: Math.max(0, finishedAt - startedAt),
      phase: 'error',
    });
  } finally {
    running = false;
    if (!paused) pump();
  }
};

export const addToDownloadQueue = (entries, options = {}) => {
  if (!OFFLINE_ENABLED) return 0;
  const seen = new Set(items.map((item) => item.url));
  const fresh = [];
  const priority = Boolean(options.front);
  (entries || []).forEach((entry) => {
    if (!entry?.url || seen.has(entry.url)) return;
    seen.add(entry.url);
    fresh.push({
      id: makeId(),
      url: entry.url,
      mangaSlug: entry.mangaSlug || '',
      mangaTitle: entry.mangaTitle || '',
      chapterTitle: entry.chapterTitle || '',
      cover: entry.cover || '',
      status: 'queued',
      error: '',
      addedAt: Date.now(),
      priority,
      startedAt: 0,
      finishedAt: 0,
      elapsedMs: 0,
      pagesDone: 0,
      pagesTotal: 0,
      phase: '',
    });
  });

  if (!fresh.length) return 0;
  // Manual saves jump to the front, but never interrupt the chapter that is
  // already downloading.
  items = priority ? [...fresh, ...items] : [...items, ...fresh];
  persist();
  emit();
  pump();
  return fresh.length;
};

export const pauseDownloadQueue = () => {
  if (paused) return;
  paused = true;
  try {
    localStorage.setItem(PAUSE_KEY, '1');
  } catch {
    // Ignore storage failures.
  }
  emit();
};

export const resumeDownloadQueue = () => {
  if (!paused) return;
  paused = false;
  try {
    localStorage.setItem(PAUSE_KEY, '0');
  } catch {
    // Ignore storage failures.
  }
  emit();
  pump();
};

export const retryDownload = (id) => {
  const item = items.find((entry) => entry.id === id);
  if (!item) return;
  setStatus(id, {
    status: 'queued',
    error: '',
    startedAt: 0,
    finishedAt: 0,
    elapsedMs: 0,
    pagesDone: 0,
    pagesTotal: 0,
    phase: '',
  });
  pump();
};

export const removeDownload = (id) => {
  items = items.filter((item) => item.id !== id);
  persist();
  emit();
};

export const removeDownloadByUrl = (url) => {
  const before = items.length;
  items = items.filter((item) => item.url !== url);
  if (items.length === before) return;
  persist();
  emit();
};

export const clearFinishedDownloads = () => {
  const before = items.length;
  items = items.filter((item) => item.status !== 'done');
  if (items.length === before) return;
  persist();
  emit();
};

export const retryFailedDownloads = () => {
  let changed = false;
  items = items.map((item) => {
    if (item.status !== 'error') return item;
    changed = true;
    return {
      ...item,
      status: 'queued',
      error: '',
      startedAt: 0,
      finishedAt: 0,
      elapsedMs: 0,
      pagesDone: 0,
      pagesTotal: 0,
      phase: '',
    };
  });
  if (!changed) return;
  persist();
  emit();
  pump();
};

export const itemElapsedMs = (item, now = Date.now()) => {
  if (!item) return 0;
  if (item.status === 'active' && item.startedAt) {
    return Math.max(0, now - item.startedAt);
  }
  return Math.max(0, item.elapsedMs || 0);
};

export const itemPercent = (item) => {
  if (!item?.pagesTotal) return 0;
  return Math.min(100, Math.round((item.pagesDone / item.pagesTotal) * 100));
};

export const formatDuration = (ms) => {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds} dtk`;
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return rest ? `${minutes} mnt ${rest} dtk` : `${minutes} mnt`;
};

const subscribe = (listener) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

const getSnapshot = () => snapshot;

export const useDownloadQueue = () => useSyncExternalStore(subscribe, getSnapshot, getSnapshot);

// Restore after the module loads so a reload keeps the pending work.
items = readStored();
try {
  paused = localStorage.getItem(PAUSE_KEY) === '1';
} catch {
  paused = false;
}
snapshot = { items, paused };
if (OFFLINE_ENABLED && items.some((item) => item.status === 'queued') && !paused) {
  pump();
}
