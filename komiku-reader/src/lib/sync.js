import { SUPABASE_TABLE, getSupabase, isSupabaseConfigured } from './supabase';
import {
  SYNC_COLLECTIONS,
  diffAgainstBaseline,
  hashSnapshot,
  mergePayload,
  mergeSnapshots,
  stableStringify,
} from './syncMerge';

const OWNER_KEY = 'toonamora_local_owner_v1';
const BACKUP_PREFIX = 'toonamora_local_backup_v1:';
const STATE_PREFIX = 'toonamora_sync_state_v1:';
const DEVICE_KEY = 'toonamora_device_id_v1';
const LAST_SYNC_PREFIX = 'toonamora_sync_last_v1:';

const PAGE_SIZE = 500;
const PUSH_CHUNK = 200;
// Jaring pengaman saat websocket Realtime putus. Selama Realtime tersambung,
// tidak ada tarik data berkala.
const SYNC_INTERVAL_MS = 60_000;
const LOCAL_DEBOUNCE_MS = 2_500;
// Hindari tarik data berulang saat pengguna bolak-balik tab dalam waktu dekat.
const VISIBILITY_SYNC_COOLDOWN_MS = 15_000;
const MAX_READ_CHAPTERS = 3000;

const BOOKMARKS_KEY = 'komiku_bookmarks';
const HISTORY_KEY = 'komiku_history';
const READ_KEY = 'komiku_read_chapters';

const SETTINGS = {
  theme: {
    storageKey: 'komiku-theme',
    defaultValue: 'dark',
    read: (raw) => (raw === 'light' ? 'light' : 'dark'),
    write: (value) => writeRaw('komiku-theme', value === 'light' ? 'light' : 'dark'),
  },
  age: {
    storageKey: 'komiku_user_age',
    defaultValue: 18,
    read: (raw) => {
      const parsed = Number.parseInt(raw, 10);
      return Number.isFinite(parsed) ? parsed : 18;
    },
    write: (value) => writeRaw('komiku_user_age', String(Number(value) || 18)),
  },
  hiddenGenres: {
    storageKey: 'hidden_genres',
    defaultValue: [],
    read: (raw) => {
      const parsed = readJSONValue(raw, []);
      return Array.isArray(parsed) ? parsed.filter((item) => typeof item === 'string') : [];
    },
    write: (value) => writeRaw('hidden_genres', JSON.stringify(Array.isArray(value) ? value : [])),
  },
  smartRecommendation: {
    storageKey: 'komiku_smart_recommendation',
    defaultValue: true,
    read: (raw) => raw !== 'false',
    write: (value) => writeRaw('komiku_smart_recommendation', value === false ? 'false' : 'true'),
  },
  downloadRetention: {
    storageKey: 'toonamora_download_retention_days',
    defaultValue: '0',
    read: (raw) => String(raw ?? '0'),
    write: (value) => writeRaw('toonamora_download_retention_days', String(value ?? '0')),
  },
  autoDownloadNext: {
    storageKey: 'toonamora_auto_download_next',
    defaultValue: '0',
    read: (raw) => String(raw ?? '0'),
    write: (value) => writeRaw('toonamora_auto_download_next', String(value ?? '0')),
  },
  autoscrollSpeed: {
    storageKey: 'komiku_autoscroll_speed',
    defaultValue: 2,
    read: (raw) => {
      const parsed = Number.parseInt(raw, 10);
      return Number.isFinite(parsed) ? parsed : 2;
    },
    write: (value) => writeRaw('komiku_autoscroll_speed', String(Number(value) || 2)),
  },
  notifyPrefs: {
    storageKey: 'toonamora_notify_prefs_v1',
    defaultValue: { release: true, chapters: true, newSeries: true, reminder: true },
    read: (raw) => {
      const parsed = readJSONValue(raw, {});
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
    },
    write: (value) => writeRaw('toonamora_notify_prefs_v1', JSON.stringify(value && typeof value === 'object' ? value : {})),
  },
};

function readRaw(key, fallback = '') {
  try {
    return localStorage.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
}

function writeRaw(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* localStorage penuh atau diblokir */
  }
}

function removeRaw(key) {
  try {
    localStorage.removeItem(key);
  } catch {
    /* ignore */
  }
}

function readJSONValue(raw, fallback) {
  if (raw === null || raw === undefined || raw === '') return fallback;
  try {
    return JSON.parse(raw);
  } catch {
    return fallback;
  }
}

function readJSON(key, fallback) {
  return readJSONValue(readRaw(key, ''), fallback);
}

function writeJSON(key, value) {
  writeRaw(key, JSON.stringify(value));
}

function deviceId() {
  let id = readRaw(DEVICE_KEY, '');
  if (!id) {
    id = typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `dev-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
    writeRaw(DEVICE_KEY, id);
  }
  return id;
}

function laterTimestamp(left, right) {
  if (!left) return right || null;
  if (!right) return left;
  return String(right) > String(left) ? right : left;
}

function clampText(value, max = 300) {
  return typeof value === 'string' ? value.slice(0, max) : '';
}

function safeTimestamp(value) {
  const time = Number(value);
  return Number.isFinite(time) && time > 0 ? time : 0;
}

function sanitizeBookmark(item, slug) {
  return {
    slug,
    title: clampText(item?.title, 300) || slug,
    cover: clampText(item?.cover, 1000),
    type: clampText(item?.type, 40),
    timestamp: safeTimestamp(item?.timestamp),
  };
}

function sanitizeHistory(item, slug) {
  const progress = Number(item?.progress);
  return {
    slug,
    title: clampText(item?.title, 300) || slug,
    cover: clampText(item?.cover, 1000),
    chapter: clampText(item?.chapter, 300),
    chapterUrl: clampText(item?.chapterUrl, 1000),
    timestamp: safeTimestamp(item?.timestamp),
    progress: Number.isFinite(progress) ? Math.min(100, Math.max(0, Math.round(progress))) : 0,
    genres: Array.isArray(item?.genres) ? item.genres.slice(0, 30).filter((g) => typeof g === 'string') : [],
    type: clampText(item?.type, 40),
    source: clampText(item?.source, 80),
    sourceLabel: clampText(item?.sourceLabel, 120),
  };
}

function sanitizeChapterKeys(keys) {
  if (!Array.isArray(keys)) return [];
  return [...new Set(keys.filter((key) => typeof key === 'string' && key.trim()).map((key) => key.trim().slice(0, 200)))].slice(-MAX_READ_CHAPTERS);
}

function sanitizePayload(collection, key, payload) {
  if (!payload || typeof payload !== 'object') return null;

  if (collection === 'bookmarks') {
    return sanitizeBookmark(payload, key);
  }
  if (collection === 'history') {
    return sanitizeHistory(payload, key);
  }
  if (collection === 'read') {
    const chapters = sanitizeChapterKeys(payload.chapters);
    return chapters.length ? { chapters } : null;
  }
  if (collection === 'settings' && SETTINGS[key]) {
    const updatedAt = safeTimestamp(payload.updatedAt);
    return updatedAt > 0 ? { value: payload.value, updatedAt } : { value: payload.value };
  }
  return null;
}

function readSettingsSnapshot() {
  const settings = {};
  for (const [name, adapter] of Object.entries(SETTINGS)) {
    const raw = readRaw(adapter.storageKey, null);
    const updatedAt = safeTimestamp(state.settingUpdatedAt?.[name]);
    settings[name] = updatedAt > 0
      ? { value: raw === null ? adapter.defaultValue : adapter.read(raw), updatedAt }
      : { value: raw === null ? adapter.defaultValue : adapter.read(raw) };
  }
  return settings;
}

export function localSnapshot() {
  const snapshot = { bookmarks: {}, history: {}, read: {}, settings: readSettingsSnapshot() };

  const bookmarks = readJSON(BOOKMARKS_KEY, []);
  if (Array.isArray(bookmarks)) {
    for (const item of bookmarks) {
      if (!item || typeof item.slug !== 'string' || !item.slug) continue;
      const next = sanitizeBookmark(item, item.slug);
      const previous = snapshot.bookmarks[item.slug];
      snapshot.bookmarks[item.slug] = previous && previous.timestamp > next.timestamp ? previous : next;
    }
  }

  const history = readJSON(HISTORY_KEY, []);
  if (Array.isArray(history)) {
    for (const item of history) {
      if (!item || typeof item.slug !== 'string' || !item.slug) continue;
      const next = sanitizeHistory(item, item.slug);
      const previous = snapshot.history[item.slug];
      snapshot.history[item.slug] = previous && previous.timestamp > next.timestamp ? previous : next;
    }
  }

  const readStore = readJSON(READ_KEY, {});
  if (readStore && typeof readStore === 'object' && !Array.isArray(readStore)) {
    for (const [slug, keys] of Object.entries(readStore)) {
      const chapters = sanitizeChapterKeys(keys);
      if (slug && chapters.length) snapshot.read[slug] = { chapters };
    }
  }

  return snapshot;
}

function applySettings(settings) {
  let changed = false;

  for (const [name, adapter] of Object.entries(SETTINGS)) {
    const item = settings[name];
    if (!item || item.value === undefined) continue;

    const stamp = safeTimestamp(item.updatedAt);
    if (stamp > 0) state.settingUpdatedAt[name] = stamp;
    else delete state.settingUpdatedAt[name];

    const raw = readRaw(adapter.storageKey, null);
    const current = raw === null ? undefined : adapter.read(raw);
    if (stableStringify(current) === stableStringify(item.value)) continue;

    adapter.write(item.value);
    changed = true;
  }

  const theme = settings.theme?.value;
  if (theme === 'light' || theme === 'dark') {
    document.documentElement.classList.toggle('light', theme === 'light');
    document.documentElement.style.colorScheme = theme;
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', theme === 'light' ? '#ffffff' : '#0d0d0f');
  }

  if (changed && typeof window !== 'undefined') {
    window.dispatchEvent(new Event('toonamora:notify-prefs'));
    window.dispatchEvent(new Event('toonamora:settings'));
  }
}

function applySnapshot(snapshot, collections = new Set(SYNC_COLLECTIONS)) {
  applyingRemote = true;
  try {
    applySnapshotUnsafe(snapshot, collections);
  } finally {
    applyingRemote = false;
    lastLocalSnapshot = localSnapshot();
  }
}

function applySnapshotUnsafe(snapshot, collections) {
  if (collections.has('bookmarks')) {
    const items = Object.values(snapshot.bookmarks || {})
      .sort((left, right) => (right.timestamp || 0) - (left.timestamp || 0));
    writeJSON(BOOKMARKS_KEY, items);
    window.dispatchEvent(new Event('toonamora:bookmarks'));
  }

  if (collections.has('history')) {
    const items = Object.values(snapshot.history || {})
      .sort((left, right) => (right.timestamp || 0) - (left.timestamp || 0))
      .slice(0, 30);
    writeJSON(HISTORY_KEY, items);
    window.dispatchEvent(new Event('toonamora:history'));
  }

  if (collections.has('read')) {
    const store = {};
    for (const [slug, payload] of Object.entries(snapshot.read || {})) {
      const chapters = sanitizeChapterKeys(payload?.chapters);
      if (chapters.length) store[slug] = chapters;
    }
    writeJSON(READ_KEY, store);
    window.dispatchEvent(new Event('toonamora:read-chapters'));
  }

  if (collections.has('settings')) {
    applySettings(snapshot.settings || {});
  }

  window.dispatchEvent(new Event('toonamora:sync-applied'));
}

function captureLocalPayload() {
  return {
    bookmarks: readRaw(BOOKMARKS_KEY, null),
    history: readRaw(HISTORY_KEY, null),
    read: readRaw(READ_KEY, null),
    settings: Object.fromEntries(
      Object.values(SETTINGS).map((adapter) => [adapter.storageKey, readRaw(adapter.storageKey, null)]),
    ),
  };
}

function clearLocalPayload() {
  removeRaw(BOOKMARKS_KEY);
  removeRaw(HISTORY_KEY);
  removeRaw(READ_KEY);
  for (const adapter of Object.values(SETTINGS)) removeRaw(adapter.storageKey);
}

function restoreLocalPayload(payload) {
  if (!payload || typeof payload !== 'object') return;
  for (const [key, value] of Object.entries(payload.settings || {})) {
    if (value !== null) writeRaw(key, value);
  }
  if (payload.bookmarks !== null) writeRaw(BOOKMARKS_KEY, payload.bookmarks);
  if (payload.history !== null) writeRaw(HISTORY_KEY, payload.history);
  if (payload.read !== null) writeRaw(READ_KEY, payload.read);
}

function prepareLocalForUser(userId) {
  const owner = readRaw(OWNER_KEY, '');
  if (!owner) {
    writeRaw(OWNER_KEY, userId);
    return;
  }
  if (owner === userId) return;

  // Akun berbeda di perangkat yang sama: simpan data akun lama, lalu muat
  // snapshot akun baru bila pernah dipakai di perangkat ini.
  const backupKey = BACKUP_PREFIX + owner;
  try {
    writeJSON(backupKey, captureLocalPayload());
  } catch {
    /* kuota penuh: data cloud tetap aman */
  }
  clearLocalPayload();

  const nextBackup = readJSON(BACKUP_PREFIX + userId, null);
  if (nextBackup) restoreLocalPayload(nextBackup);
  writeRaw(OWNER_KEY, userId);
}

function freshState() {
  return { initialized: false, cursor: null, baseline: {}, dirty: {}, settingUpdatedAt: {} };
}

function loadState(userId) {
  const saved = readJSON(STATE_PREFIX + userId, null);
  const state = freshState();
  if (!saved || typeof saved !== 'object') return state;

  state.initialized = saved.initialized === true;
  state.cursor = typeof saved.cursor === 'string' ? saved.cursor : null;
  if (saved.settingUpdatedAt && typeof saved.settingUpdatedAt === 'object') {
    for (const [name, value] of Object.entries(saved.settingUpdatedAt)) {
      const stamp = safeTimestamp(value);
      if (stamp > 0) state.settingUpdatedAt[name] = stamp;
    }
  }
  for (const collection of SYNC_COLLECTIONS) {
    const baseline = saved.baseline?.[collection];
    if (baseline && typeof baseline === 'object') {
      state.baseline[collection] = Object.fromEntries(
        Object.entries(baseline).filter(([, hash]) => typeof hash === 'string'),
      );
    }
    const dirty = saved.dirty?.[collection];
    if (dirty && typeof dirty === 'object') {
      state.dirty[collection] = Object.fromEntries(
        Object.entries(dirty).filter(([, kind]) => kind === 'upsert' || kind === 'delete'),
      );
    }
  }
  return state;
}

function saveState() {
  if (!activeUserId) return;
  writeJSON(STATE_PREFIX + activeUserId, state);
}

function markDirty(collection, key, kind) {
  if (!state.dirty[collection]) state.dirty[collection] = {};
  state.dirty[collection][key] = kind;
}

function nextSettingTimestamp(key) {
  const previous = safeTimestamp(state.settingUpdatedAt?.[key]);
  return Math.max(Date.now(), previous + 1);
}

function markLocalChange(snapshot, change, previousSnapshot = null) {
  // Riwayat sengaja dipangkas ke 30 entri di perangkat. Jangan anggap entri
  // lama sebagai penghapusan, atau cloud ikut kehilangan riwayat.
  if (change.kind === 'delete' && change.collection !== 'bookmarks') return;

  if (change.collection === 'settings') {
    if (change.kind !== 'upsert') return;
    const current = snapshot.settings?.[change.key];
    if (!current) return;
    const existing = safeTimestamp(state.settingUpdatedAt?.[change.key]);
    const pending = state.dirty.settings?.[change.key] === 'upsert';
    const previousItem = previousSnapshot?.settings?.[change.key];
    // Tanpa snapshot pembanding (deteksi lewat baseline), perubahan yang belum
    // masuk antrean pasti edit lokal baru dan harus mendapat cap waktu baru.
    // Kalau sudah antre, cap waktu lama dipertahankan agar tidak terus maju
    // setiap sync dan menang atas edit perangkat lain.
    const valueChanged = previousSnapshot
      ? stableStringify(previousItem?.value) !== stableStringify(current.value)
      : !pending;
    if (valueChanged || existing <= 0) {
      const stamp = nextSettingTimestamp(change.key);
      state.settingUpdatedAt[change.key] = stamp;
      snapshot.settings[change.key] = { ...current, updatedAt: stamp };
    } else if (safeTimestamp(current.updatedAt) !== existing) {
      snapshot.settings[change.key] = { ...current, updatedAt: existing };
    }
  }

  markDirty(change.collection, change.key, change.kind);
}

function detectLocalChanges(snapshot, previousSnapshot = null) {
  const reference = previousSnapshot ? hashSnapshot(previousSnapshot) : state.baseline;
  const changes = diffAgainstBaseline(snapshot, reference);
  for (const change of changes) markLocalChange(snapshot, change, previousSnapshot);
}

function recordEventChanges(snapshot) {
  detectLocalChanges(snapshot, lastLocalSnapshot);
  lastLocalSnapshot = snapshot;
}

function pendingCount() {
  return SYNC_COLLECTIONS.reduce(
    (total, collection) => total + Object.keys(state.dirty[collection] || {}).length,
    0,
  );
}

function rowsToSnapshot(rows) {
  const snapshot = { bookmarks: {}, history: {}, read: {}, settings: {} };

  for (const row of rows) {
    if (!row || row.deleted_at) continue;
    if (!SYNC_COLLECTIONS.includes(row.collection)) continue;
    const payload = sanitizePayload(row.collection, row.item_key, row.payload);
    if (payload) snapshot[row.collection][row.item_key] = payload;
  }

  return snapshot;
}

function applyRemoteRow(row, snapshot, touched) {
  if (!row || !SYNC_COLLECTIONS.includes(row.collection)) return;
  const { collection, item_key: key } = row;
  if (!key) return;

  const kind = state.dirty[collection]?.[key];

  if (row.deleted_at) {
    // Perubahan lokal yang belum terkirim menang sampai berhasil di-push.
    if (kind === 'upsert') return;
    if (snapshot[collection] && key in snapshot[collection]) {
      delete snapshot[collection][key];
      touched.add(collection);
    }
    if (state.baseline[collection]) delete state.baseline[collection][key];
    if (collection === 'settings' && state.settingUpdatedAt) delete state.settingUpdatedAt[key];
    return;
  }

  if (kind === 'delete') return;

  const payload = sanitizePayload(collection, key, row.payload);
  if (!payload) return;

  if (kind === 'upsert') {
    const current = snapshot[collection]?.[key];
    const merged = mergePayload(collection, current, payload);
    const currentText = stableStringify(current);
    const mergedText = stableStringify(merged);
    const payloadText = stableStringify(payload);
    if (mergedText === currentText) {
      // Edit cloud sama dengan edit lokal yang belum terkirim: antrean sudah
      // terpenuhi tanpa perlu menulis ulang baris.
      if (payloadText === currentText) {
        delete state.dirty[collection]?.[key];
        if (!state.baseline[collection]) state.baseline[collection] = {};
        state.baseline[collection][key] = currentText;
      }
      return;
    }
    snapshot[collection][key] = merged;
    if (mergedText === payloadText) {
      // Edit cloud lebih baru (misalnya diedit di perangkat lain saat offline).
      // Terima nilai cloud dan batalkan antrean lokal yang sudah kedaluwarsa.
      delete state.dirty[collection]?.[key];
      if (!state.baseline[collection]) state.baseline[collection] = {};
      state.baseline[collection][key] = payloadText;
    }
    // Hasil merge harus ikut ditulis ke localStorage. Kalau hanya disimpan di
    // memori, sync berikutnya melihat data lokal lama sebagai perubahan dan
    // menimpa hasil merge di cloud.
    touched.add(collection);
    return;
  }

  // Kursor pull memakai `gte`, jadi baris di batas waktu ikut terbaca lagi.
  // Baris yang isinya sama tidak boleh dianggap perubahan: kalau dianggap
  // perubahan, event lokal memicu sync lagi tanpa henti.
  const serialized = stableStringify(payload);
  const current = snapshot[collection]?.[key];
  if (state.baseline[collection]?.[key] === serialized
      && stableStringify(current) === serialized) {
    return;
  }

  if (collection === 'settings' && current) {
    const localTime = safeTimestamp(current.updatedAt);
    const remoteTime = safeTimestamp(payload.updatedAt);
    // Baris realtime lama bisa tiba terlambat setelah edit lokal yang lebih
    // baru. Jangan biarkan baris itu mengembalikan nilai ke versi lama.
    if (localTime > remoteTime) return;
    if (localTime > 0 && localTime === remoteTime) {
      const merged = mergePayload('settings', current, payload);
      const mergedText = stableStringify(merged);
      if (mergedText === stableStringify(current) && mergedText !== serialized) {
        markDirty('settings', key, 'upsert');
        return;
      }
    }
  }

  snapshot[collection][key] = payload;
  if (!state.baseline[collection]) state.baseline[collection] = {};
  state.baseline[collection][key] = serialized;
  touched.add(collection);
}

async function pullRows(userId, cursor) {
  const client = getSupabase();
  if (!client) throw new Error('Supabase belum siap.');
  const rows = [];
  let from = 0;

  while (true) {
    let query = client
      .from(SUPABASE_TABLE)
      .select('user_id,collection,item_key,payload,updated_at,deleted_at,device_id')
      .eq('user_id', userId)
      .order('updated_at', { ascending: true })
      .order('collection', { ascending: true })
      .order('item_key', { ascending: true });

    if (cursor) query = query.gte('updated_at', cursor);

    const { data, error } = await query.range(from, from + PAGE_SIZE - 1);
    if (error) throw error;

    rows.push(...(data || []));
    if (!data || data.length < PAGE_SIZE) break;
    from += PAGE_SIZE;
    if (from > 20_000) break;
  }

  return rows;
}

async function pushDirty(snapshot, userId = activeUserId) {
  if (!userId) return;
  const client = getSupabase();
  if (!client) return;
  const rows = [];

  for (const collection of SYNC_COLLECTIONS) {
    for (const [key, kind] of Object.entries(state.dirty[collection] || {})) {
      const payload = snapshot[collection]?.[key];
      if (kind === 'delete' || !payload) {
        const userDeleted = collection === 'bookmarks'
          || (collection === 'history' && kind === 'delete');
        if (!userDeleted) {
          // Riwayat yang dipangkas di perangkat dan chapter terbaca bukan
          // penghapusan pengguna. Jangan kirim tombstone; bersihkan antrean saja.
          delete state.dirty[collection]?.[key];
          continue;
        }
        rows.push({
          user_id: userId,
          collection,
          item_key: key,
          payload: null,
          deleted_at: new Date().toISOString(),
          device_id: deviceId(),
        });
      } else {
        rows.push({
          user_id: userId,
          collection,
          item_key: key,
          payload,
          deleted_at: null,
          device_id: deviceId(),
        });
      }
    }
  }

  for (let index = 0; index < rows.length; index += PUSH_CHUNK) {
    // Akun bisa berganti saat request berjalan. Jangan pernah menulis snapshot
    // akun lama ke akun baru.
    if (activeUserId !== userId) return;
    const chunk = rows.slice(index, index + PUSH_CHUNK);
    const { error } = await client
      .from(SUPABASE_TABLE)
      .upsert(chunk, { onConflict: 'user_id,collection,item_key' });
    if (error) throw error;
    if (activeUserId !== userId) return;

    // Pengguna bisa mengubah pengaturan lagi saat request push masih berjalan.
    // Hanya bersihkan antrean kalau nilai terbaru memang sama dengan yang baru
    // saja terkirim; kalau berubah, biarkan tetap dirty untuk sync berikutnya.
    const live = localSnapshot();
    for (const row of chunk) {
      const current = live[row.collection]?.[row.item_key];
      if (row.deleted_at) {
        if (!current && state.dirty[row.collection]?.[row.item_key] === 'delete') {
          delete state.dirty[row.collection]?.[row.item_key];
          delete state.baseline[row.collection]?.[row.item_key];
        }
      } else if (current && stableStringify(current) === stableStringify(row.payload)) {
        if (!state.baseline[row.collection]) state.baseline[row.collection] = {};
        state.baseline[row.collection][row.item_key] = stableStringify(current);
        if (state.dirty[row.collection]?.[row.item_key] !== 'delete') {
          delete state.dirty[row.collection]?.[row.item_key];
        }
      }
    }
    saveState();
    emit();
  }
}

async function initialSync(userId) {
  const rows = await pullRows(userId, null);
  if (activeUserId !== userId) return;
  const remote = rowsToSnapshot(rows);
  const deleted = new Set(
    rows
      .filter((row) => row.deleted_at)
      .map((row) => `${row.collection}\u0000${row.item_key}`),
  );

  const local = localSnapshot();
  const merged = mergeSnapshots(local, remote, { localSettingsWin: false });

  // Penghapusan manual yang belum terkirim (misalnya dilakukan saat sync
  // pertama masih berjalan) harus tetap menang atas data cloud.
  const pendingDeletes = [];
  for (const collection of SYNC_COLLECTIONS) {
    for (const [key, kind] of Object.entries(state.dirty[collection] || {})) {
      if (kind !== 'delete') continue;
      pendingDeletes.push([collection, key]);
      if (merged[collection]) delete merged[collection][key];
    }
  }

  // Tombstone hanya menang kalau bookmark lokal tidak lebih baru. Bookmark
  // yang disimpan lagi setelah dihapus di perangkat lain tidak boleh hilang
  // saat login pertama.
  const tombstoneTimes = new Map(
    rows
      .filter((row) => row.deleted_at)
      .map((row) => [`${row.collection}\u0000${row.item_key}`, row.updated_at]),
  );
  for (const compound of deleted) {
    const [collection, key] = compound.split('\u0000');
    const item = merged[collection]?.[key];
    if (collection === 'bookmarks' && item) {
      const savedAt = Number(item.timestamp) || 0;
      const deletedAt = Date.parse(tombstoneTimes.get(compound) || '') || 0;
      if (savedAt > deletedAt) continue;
    }
    if (merged[collection]) delete merged[collection][key];
  }

  applySnapshot(merged);
  state.baseline = hashSnapshot(merged);

  // Hanya kirim item yang memang berbeda dari cloud. Edit lokal yang sudah
  // tersimpan selama offline tetap ikut karena nilainya (dan cap waktunya)
  // berasal dari snapshot lokal di atas.
  state.dirty = {};
  for (const collection of SYNC_COLLECTIONS) {
    const mergedItems = merged[collection] || {};
    const remoteItems = remote[collection] || {};
    for (const key of new Set([...Object.keys(mergedItems), ...Object.keys(remoteItems)])) {
      const mergedItem = mergedItems[key];
      const remoteItem = remoteItems[key];
      if (mergedItem !== undefined && (
        remoteItem === undefined
        || stableStringify(mergedItem) !== stableStringify(remoteItem)
      )) {
        markDirty(collection, key, 'upsert');
      }
    }
  }
  for (const [collection, key] of pendingDeletes) markDirty(collection, key, 'delete');

  state.initialized = true;
  state.cursor = rows.reduce((cursor, row) => laterTimestamp(cursor, row.updated_at), null);
  saveState();
  emit();

  await pushDirty(merged, userId);
}

async function regularSync(userId) {
  const rows = await pullRows(userId, state.cursor);
  if (activeUserId !== userId) return;

  // Baca ulang setelah request selesai: pengguna bisa saja menambah bookmark
  // atau membuka chapter selama pull. Deteksi perubahan itu sebelum remote
  // diterapkan supaya edit lokal tidak tertimpa snapshot yang lebih lama.
  const local = localSnapshot();
  detectLocalChanges(local);
  lastLocalSnapshot = localSnapshot();
  saveState();
  emit();

  const touched = new Set();
  let cursor = state.cursor;

  for (const row of rows) {
    cursor = laterTimestamp(cursor, row.updated_at);
    applyRemoteRow(row, local, touched);
  }

  if (touched.size) applySnapshot(local, touched);

  detectLocalChanges(local);
  lastLocalSnapshot = localSnapshot();
  // Simpan antrean sebelum push: perubahan tetap aman kalau jaringan putus
  // di tengah pengiriman atau aplikasi ditutup.
  saveState();
  emit();

  await pushDirty(local, userId);
  if (activeUserId !== userId) return;

  state.cursor = cursor;
  state.initialized = true;
  saveState();
}

let activeUserId = null;
let state = freshState();
let status = { phase: 'idle', lastSyncAt: null, error: null, pending: 0 };
let timer = null;
let debounceTimer = null;
let running = false;
let queued = false;
let channel = null;
let realtimeQueue = Promise.resolve();
let realtimeConnected = false;
let realtimeDropped = false;
let applyingRemote = false;
let lastLocalSnapshot = null;
const listeners = new Set();

function emit() {
  const next = {
    ...status,
    pending: pendingCount(),
    configured: isSupabaseConfigured,
    deviceId: typeof localStorage !== 'undefined' ? deviceId() : '',
  };
  for (const listener of listeners) {
    try {
      listener(next);
    } catch {
      /* listener rusak tidak boleh menghentikan sync */
    }
  }
}

function setPhase(phase, error = null) {
  status = { ...status, phase, error };
  emit();
}

function syncErrorMessage(error) {
  const message = error?.message || '';
  if (error?.code === '42P01' || /relation .* does not exist/i.test(message)) {
    return 'Tabel sync belum ada. Jalankan SQL di supabase/migrations.';
  }
  if (error?.code === '42501' || /row-level security|permission denied/i.test(message)) {
    return 'Akses ditolak. Periksa policy RLS tabel user_sync_items.';
  }
  if (/failed to fetch|network|load failed/i.test(message)) {
    return 'Tidak bisa menghubungi Supabase. Data tetap tersimpan lokal.';
  }
  return message || 'Sinkronisasi gagal. Data tetap tersimpan lokal.';
}

async function runSync() {
  if (!getSupabase() || !activeUserId) return;
  if (running) {
    queued = true;
    return;
  }

  const userId = activeUserId;
  running = true;
  setPhase('syncing');

  try {
    if (!state.initialized) await initialSync(userId);
    else await regularSync(userId);

    if (activeUserId !== userId) return;
    status.lastSyncAt = Date.now();
    writeRaw(LAST_SYNC_PREFIX + userId, String(status.lastSyncAt));
    setPhase('synced');
  } catch (error) {
    if (activeUserId !== userId) return;
    const offline = typeof navigator !== 'undefined' && navigator.onLine === false;
    setPhase(offline ? 'offline' : 'error', offline ? null : syncErrorMessage(error));
  } finally {
    running = false;
    if (queued) {
      queued = false;
      setTimeout(() => {
        if (activeUserId) syncNow();
      }, 300);
    }
  }
}

export function syncNow() {
  if (!getSupabase() || !activeUserId) return Promise.resolve(getSyncStatus());
  return runSync().then(() => getSyncStatus());
}

function scheduleSync() {
  if (!activeUserId || !getSupabase()) return;
  clearTimeout(debounceTimer);
  debounceTimer = setTimeout(() => { syncNow(); }, LOCAL_DEBOUNCE_MS);
}

function handleRealtimeRow(payload) {
  realtimeQueue = realtimeQueue.then(() => {
    if (!activeUserId) return;
    const row = payload?.new && Object.keys(payload.new).length ? payload.new : payload?.old;
    if (!row || row.user_id !== activeUserId) return;
    if (payload.eventType === 'DELETE') {
      row.deleted_at = new Date().toISOString();
    }

    const local = localSnapshot();
    const touched = new Set();
    detectLocalChanges(local);
    applyRemoteRow(row, local, touched);
    state.cursor = laterTimestamp(state.cursor, row.updated_at);

    if (touched.size) applySnapshot(local, touched);
    detectLocalChanges(local);
    lastLocalSnapshot = localSnapshot();
    saveState();
    if (pendingCount() > 0) scheduleSync();
    emit();
  }).catch(() => {});
}

function subscribeRealtime() {
  const client = getSupabase();
  if (!client || !activeUserId) return;
  const nextChannel = client
    .channel(`toonamora-sync-${activeUserId}`)
    .on(
      'postgres_changes',
      {
        event: '*',
        schema: 'public',
        table: SUPABASE_TABLE,
        filter: `user_id=eq.${activeUserId}`,
      },
      handleRealtimeRow,
    );
  channel = nextChannel;
  nextChannel.subscribe((subscribeStatus) => {
    // Abaikan status dari channel lama yang sedang dilepas, supaya
    // penutupan channel sebelumnya tidak menandai koneksi baru sebagai putus.
    if (!activeUserId || channel !== nextChannel) return;
    const connected = subscribeStatus === 'SUBSCRIBED';
    // Setelah sempat putus, tarik perubahan yang terlewat. Saat koneksi
    // pertama kali, initial sync sudah menanganinya.
    if (connected && realtimeDropped) syncNow();
    realtimeDropped = !connected;
    realtimeConnected = connected;
  });
}

const onLocalChange = () => {
  // Event dari applySnapshot berasal dari cloud, bukan dari pengguna. Jangan
  // jadwalkan sync baru untuk perubahan yang baru saja diterapkan.
  if (applyingRemote || !activeUserId) return;
  // Catat perubahan dan cap waktunya secara sinkron. Kalau aplikasi langsung
  // ditutup atau jaringan putus, antrean sudah tersimpan di localStorage dan
  // akan dikirim saat aplikasi dibuka lagi.
  const snapshot = localSnapshot();
  recordEventChanges(snapshot);
  saveState();
  emit();
  scheduleSync();
};
const onHistoryRemove = (event) => {
  if (!activeUserId) return;
  const slug = event?.detail?.slug;
  if (typeof slug !== 'string' || !slug) return;
  markDirty('history', slug, 'delete');
  lastLocalSnapshot = localSnapshot();
  saveState();
  emit();
  scheduleSync();
};
const canReachNetwork = () => typeof navigator === 'undefined' || navigator.onLine !== false;
const onVisibility = () => {
  if (document.visibilityState !== 'visible' || !canReachNetwork()) return;
  const justSynced = status.lastSyncAt
    && Date.now() - status.lastSyncAt < VISIBILITY_SYNC_COOLDOWN_MS;
  if (justSynced && pendingCount() === 0) return;
  syncNow();
};
const onOnline = () => syncNow();

export function startSync(userId) {
  if (!getSupabase() || !userId) return;
  if (activeUserId === userId && timer) return;

  stopSync();
  activeUserId = userId;
  prepareLocalForUser(userId);
  state = loadState(userId);
  // Antrean lama dari versi sebelumnya mungkin belum punya cap waktu. Beri
  // cap sekarang agar edit offline itu tetap menang atas data cloud lama.
  for (const [key, kind] of Object.entries(state.dirty.settings || {})) {
    if (kind === 'upsert' && safeTimestamp(state.settingUpdatedAt[key]) <= 0) {
      state.settingUpdatedAt[key] = Date.now();
    }
  }
  // Akun yang sudah pernah tersinkron bisa menyimpan perubahan lokal tanpa
  // antrean (misalnya tulisan sebelum listener terpasang atau dari versi
  // lama). Bandingkan dengan baseline sekarang juga, sebelum online/offline
  // sempat memengaruhi urutan kejadian.
  if (state.initialized) detectLocalChanges(localSnapshot());
  lastLocalSnapshot = localSnapshot();
  saveState();
  status = {
    phase: 'idle',
    lastSyncAt: Number(readRaw(LAST_SYNC_PREFIX + userId, '0')) || null,
    error: null,
    pending: pendingCount(),
  };

  window.addEventListener('toonamora:bookmarks', onLocalChange);
  window.addEventListener('toonamora:history', onLocalChange);
  window.addEventListener('toonamora:history-remove', onHistoryRemove);
  window.addEventListener('toonamora:read-chapters', onLocalChange);
  window.addEventListener('toonamora:settings', onLocalChange);
  window.addEventListener('toonamora:notify-prefs', onLocalChange);
  window.addEventListener('online', onOnline);
  document.addEventListener('visibilitychange', onVisibility);

  subscribeRealtime();
  emit();
  syncNow();

  timer = setInterval(() => {
    if (!realtimeConnected && document.visibilityState === 'visible' && canReachNetwork()) {
      syncNow();
    }
  }, SYNC_INTERVAL_MS);
}

export function stopSync() {
  clearInterval(timer);
  clearTimeout(debounceTimer);
  timer = null;
  debounceTimer = null;
  queued = false;

  window.removeEventListener('toonamora:bookmarks', onLocalChange);
  window.removeEventListener('toonamora:history', onLocalChange);
  window.removeEventListener('toonamora:history-remove', onHistoryRemove);
  window.removeEventListener('toonamora:read-chapters', onLocalChange);
  window.removeEventListener('toonamora:settings', onLocalChange);
  window.removeEventListener('toonamora:notify-prefs', onLocalChange);
  window.removeEventListener('online', onOnline);
  document.removeEventListener('visibilitychange', onVisibility);

  activeUserId = null;
  realtimeConnected = false;
  realtimeDropped = false;

  if (channel) {
    getSupabase()?.removeChannel(channel);
    channel = null;
  }

  state = freshState();
  lastLocalSnapshot = null;
  status = { phase: 'idle', lastSyncAt: null, error: null, pending: 0 };
  emit();
}

export function subscribeSync(listener) {
  listeners.add(listener);
  listener(getSyncStatus());
  return () => listeners.delete(listener);
}

export function getSyncStatus() {
  return {
    ...status,
    pending: pendingCount(),
    configured: isSupabaseConfigured,
    deviceId: typeof localStorage !== 'undefined' ? deviceId() : '',
  };
}

export function getLocalSummary() {
  const snapshot = localSnapshot();
  const chapters = Object.values(snapshot.read)
    .reduce((total, item) => total + (item.chapters?.length || 0), 0);
  return {
    bookmarks: Object.keys(snapshot.bookmarks).length,
    history: Object.keys(snapshot.history).length,
    chapters,
    settings: Object.keys(snapshot.settings).length,
  };
}
