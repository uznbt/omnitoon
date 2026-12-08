export const HOME_CACHE_KEY = 'komiku_home_cache_v2';

// Data lama tetap ditampilkan saat aplikasi dibuka, lalu diperbarui diam-diam
// dari /api/home. TTL hanya membatasi berapa lama salinan lokal boleh dipakai
// sebelum dianggap terlalu basi.
const HOME_CACHE_TTL_MS = 7 * 24 * 60 * 60 * 1000;

export function readHomeCache() {
  try {
    const raw = localStorage.getItem(HOME_CACHE_KEY);
    if (!raw) return null;

    const cached = JSON.parse(raw);
    if (!cached || !Array.isArray(cached.sections) || cached.sections.length === 0) {
      return null;
    }

    const savedAt = Number(cached.savedAt) || 0;
    if (!savedAt || Date.now() - savedAt > HOME_CACHE_TTL_MS) {
      localStorage.removeItem(HOME_CACHE_KEY);
      return null;
    }

    return cached.sections;
  } catch {
    return null;
  }
}

export function writeHomeCache(sections) {
  if (!Array.isArray(sections) || sections.length === 0) return;

  try {
    localStorage.setItem(HOME_CACHE_KEY, JSON.stringify({
      savedAt: Date.now(),
      sections,
    }));
  } catch {
    // localStorage penuh atau diblokir: cache hanya berlaku untuk sesi ini.
  }
}
