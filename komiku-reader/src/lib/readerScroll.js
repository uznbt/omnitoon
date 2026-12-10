// Posisi baca disimpan per chapter supaya membuka ulang chapter yang sama
// langsung kembali ke halaman terakhir, bukan ke atas. Ukuran gambar ikut
// dicatat agar tinggi halaman sudah pasti sebelum gambarnya selesai dimuat.
const POSITIONS_KEY = 'komiku_reader_positions_v1';
const SIZES_KEY = 'komiku_reader_page_sizes_v1';
const MAX_POSITIONS = 120;
const MAX_SIZE_CHAPTERS = 40;

const chapterKey = (url) => {
  const clean = String(url || '').split(/[?#]/)[0].replace(/\/+$/, '');
  return clean.split('/').filter(Boolean).pop()?.toLowerCase() || '';
};

const entryKey = (slug, url) => `${slug}::${chapterKey(url)}`;

const readMap = (key) => {
  try {
    const parsed = JSON.parse(localStorage.getItem(key) || '{}');
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
};

const writeMap = (key, store, limit) => {
  const keys = Object.keys(store);
  for (const stale of keys.slice(0, Math.max(0, keys.length - limit))) {
    delete store[stale];
  }
  try {
    localStorage.setItem(key, JSON.stringify(store));
  } catch {
    // localStorage penuh atau diblokir: posisi hanya berlaku untuk sesi ini.
  }
};

export function readReaderPosition(slug, url) {
  const entry = readMap(POSITIONS_KEY)[entryKey(slug, url)];
  if (!entry || !Number.isInteger(entry.page) || entry.page < 0) return null;
  return {
    page: entry.page,
    ratio: Math.min(1, Math.max(0, Number(entry.ratio) || 0)),
  };
}

export function saveReaderPosition(slug, url, page, ratio) {
  if (!Number.isInteger(page) || page < 0) return;

  const store = readMap(POSITIONS_KEY);
  const key = entryKey(slug, url);
  delete store[key];
  store[key] = {
    page,
    ratio: Math.round(Math.min(1, Math.max(0, ratio)) * 1000) / 1000,
    at: Date.now(),
  };
  writeMap(POSITIONS_KEY, store, MAX_POSITIONS);
}

export function clearReaderPosition(slug, url) {
  const store = readMap(POSITIONS_KEY);
  const key = entryKey(slug, url);
  if (!(key in store)) return;
  delete store[key];
  try {
    localStorage.setItem(POSITIONS_KEY, JSON.stringify(store));
  } catch {
    // localStorage penuh atau diblokir: tidak ada yang perlu dibersihkan.
  }
}

export function readPageSizes(slug, url) {
  const sizes = readMap(SIZES_KEY)[entryKey(slug, url)];
  return Array.isArray(sizes) ? sizes : null;
}

export function savePageSizes(slug, url, sizes) {
  if (!Array.isArray(sizes) || sizes.length === 0) return;

  const store = readMap(SIZES_KEY);
  const key = entryKey(slug, url);
  delete store[key];
  store[key] = sizes;
  writeMap(SIZES_KEY, store, MAX_SIZE_CHAPTERS);
}
