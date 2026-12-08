export const RECOMMENDATION_STORAGE_KEY = 'komiku_recommendations';

export function recommendationSeed(date = Date.now()) {
  return Math.floor(date / 86400000);
}

/**
 * Sidik jari profil pembaca. Dipakai agar cache rekomendasi tidak bertahan
 * padahal histori baca/kunjungan/bookmark sudah berubah.
 */
export function buildProfileSignature(history = [], bookmarks = [], visits = []) {
  const normalize = (items) => items
    .map(item => `${item?.slug || ''}:${Number(item?.visitCount) || 0}`)
    .sort()
    .join('|');
  return `${normalize(history)}#${normalize(bookmarks)}#${normalize(visits)}`;
}

/**
 * Cache rekomendasi disimpan di localStorage dengan bentuk:
 * { seed, signature, data: { genre, list } }.
 * Mengembalikan null jika kosong, rusak, atau sudah beda hari.
 */
export function readRecommendationCache() {
  try {
    const raw = localStorage.getItem(RECOMMENDATION_STORAGE_KEY);
    if (!raw) return null;

    const cached = JSON.parse(raw);
    if (!cached || cached.seed !== recommendationSeed() || !cached.data) return null;

    return cached;
  } catch {
    return null;
  }
}

export function writeRecommendationCache(data, signature) {
  try {
    localStorage.setItem(RECOMMENDATION_STORAGE_KEY, JSON.stringify({
      seed: recommendationSeed(),
      signature,
      data,
    }));
  } catch {
    // localStorage penuh / diblokir: rekomendasi tetap tampil untuk sesi ini.
  }
}
