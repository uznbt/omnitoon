// Fungsi murni untuk merge data sync. Dipisah dari sync.js supaya aturan
// konflik bisa diuji tanpa browser atau Supabase.

export const SYNC_COLLECTIONS = ['bookmarks', 'history', 'read', 'settings'];

const asObject = (value) => (
  value && typeof value === 'object' && !Array.isArray(value) ? value : {}
);

function sortValue(value) {
  if (Array.isArray(value)) return value.map(sortValue);
  if (value && typeof value === 'object') {
    return Object.keys(value).sort().reduce((result, key) => {
      result[key] = sortValue(value[key]);
      return result;
    }, {});
  }
  return value;
}

export function stableStringify(value) {
  try {
    const text = JSON.stringify(sortValue(value));
    return text === undefined ? '' : text;
  } catch {
    return '';
  }
}

export function payloadHash(value) {
  return stableStringify(value);
}

function chapterKey(url) {
  return String(url || '')
    .split(/[?#]/)[0]
    .replace(/\/+$/, '')
    .split('/')
    .filter(Boolean)
    .pop()
    ?.toLowerCase() || '';
}

export function mergeBookmarkPayload(local, remote) {
  if (!local) return remote;
  if (!remote) return local;
  return (Number(remote.timestamp) || 0) > (Number(local.timestamp) || 0) ? remote : local;
}

export function mergeHistoryPayload(local, remote) {
  if (!local) return remote;
  if (!remote) return local;

  const localTime = Number(local.timestamp) || 0;
  const remoteTime = Number(remote.timestamp) || 0;
  const winner = remoteTime > localTime ? remote : local;
  const sameChapter = chapterKey(local.chapterUrl) === chapterKey(remote.chapterUrl)
    && chapterKey(local.chapterUrl) !== '';

  if (!sameChapter) return winner;

  const progress = Math.max(Number(local.progress) || 0, Number(remote.progress) || 0);
  return { ...winner, progress };
}

export function mergeReadPayload(local, remote) {
  const localKeys = Array.isArray(local?.chapters) ? local.chapters : [];
  const remoteKeys = Array.isArray(remote?.chapters) ? remote.chapters : [];
  const merged = [...new Set([...localKeys, ...remoteKeys].filter(Boolean))];
  return { chapters: merged.slice(-3000) };
}

export function mergeSettingPayload(local, remote) {
  if (!local) return remote;
  if (!remote) return local;

  const localTime = Number(local.updatedAt) || 0;
  const remoteTime = Number(remote.updatedAt) || 0;
  if (localTime > remoteTime) return local;
  if (remoteTime > localTime) return remote;
  // Payload lama belum punya updatedAt. Pertahankan perilaku lama: cloud
  // menang saat keduanya sama-sama belum punya cap waktu. Untuk dua edit baru
  // dengan milidetik yang sama, pakai pemenang deterministik agar semua
  // perangkat menyimpulkan nilai yang sama.
  if (localTime === 0) return remote;
  return stableStringify(local) >= stableStringify(remote) ? local : remote;
}

export function mergePayload(collection, local, remote) {
  switch (collection) {
    case 'bookmarks':
      return mergeBookmarkPayload(local, remote);
    case 'history':
      return mergeHistoryPayload(local, remote);
    case 'read':
      return mergeReadPayload(local, remote);
    case 'settings':
      return mergeSettingPayload(local, remote);
    default:
      return local ?? remote;
  }
}

export function mergeSnapshots(localSnapshot, remoteSnapshot, { localSettingsWin = false } = {}) {
  const local = asObject(localSnapshot);
  const remote = asObject(remoteSnapshot);
  const merged = {};

  for (const collection of SYNC_COLLECTIONS) {
    const localItems = asObject(local[collection]);
    const remoteItems = asObject(remote[collection]);
    const items = {};

    for (const key of new Set([...Object.keys(localItems), ...Object.keys(remoteItems)])) {
      const localItem = localItems[key];
      const remoteItem = remoteItems[key];

      if (collection === 'settings') {
        if (localItem === undefined) items[key] = remoteItem;
        else if (remoteItem === undefined || localSettingsWin) items[key] = localItem;
        else items[key] = mergeSettingPayload(localItem, remoteItem);
      } else if (localItem === undefined) {
        items[key] = remoteItem;
      } else if (remoteItem === undefined) {
        items[key] = localItem;
      } else {
        items[key] = mergePayload(collection, localItem, remoteItem);
      }
    }

    merged[collection] = items;
  }

  return merged;
}

export function hashSnapshot(snapshot) {
  const source = asObject(snapshot);
  const result = {};
  for (const collection of SYNC_COLLECTIONS) {
    result[collection] = {};
    for (const [key, payload] of Object.entries(asObject(source[collection]))) {
      result[collection][key] = payloadHash(payload);
    }
  }
  return result;
}

export function diffAgainstBaseline(snapshot, baseline) {
  const source = asObject(snapshot);
  const base = asObject(baseline);
  const changes = [];

  for (const collection of SYNC_COLLECTIONS) {
    const items = asObject(source[collection]);
    const known = asObject(base[collection]);

    for (const [key, payload] of Object.entries(items)) {
      if (known[key] !== payloadHash(payload)) {
        changes.push({ collection, key, kind: 'upsert' });
      }
    }
    for (const key of Object.keys(known)) {
      if (!(key in items)) changes.push({ collection, key, kind: 'delete' });
    }
  }

  return changes;
}
