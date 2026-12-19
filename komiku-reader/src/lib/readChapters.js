// Daftar chapter yang sudah pernah dibuka, dipisah dari komiku_history agar
// chapter lama tetap bertanda setelah riwayat bergeser ke chapter berikutnya.
const READ_KEY = 'komiku_read_chapters';
const MAX_CHAPTERS_PER_MANGA = 3000;

const chapterKey = (url) => {
  const clean = String(url || '').split(/[?#]/)[0].replace(/\/+$/, '');
  return clean.split('/').filter(Boolean).pop()?.toLowerCase() || '';
};

const readStore = () => {
  try {
    const parsed = JSON.parse(localStorage.getItem(READ_KEY) || '{}');
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
};

export function readChapterSet(slug) {
  const keys = readStore()[slug];
  return new Set(Array.isArray(keys) ? keys : []);
}

export function markChapterRead(slug, url) {
  const key = chapterKey(url);
  if (!slug || !key) return;

  const store = readStore();
  const keys = Array.isArray(store[slug]) ? store[slug] : [];
  if (keys.includes(key)) return;

  store[slug] = [...keys, key].slice(-MAX_CHAPTERS_PER_MANGA);
  try {
    localStorage.setItem(READ_KEY, JSON.stringify(store));
    window.dispatchEvent(new Event('toonamora:read-chapters'));
  } catch {
    // localStorage penuh atau diblokir: penanda tidak tersimpan.
  }
}
