const ORIGINS = {
  manga: { code: 'JP', label: 'Manga', country: 'Jepang' },
  manhwa: { code: 'KR', label: 'Manhwa', country: 'Korea' },
  manhua: { code: 'CN', label: 'Manhua', country: 'Tiongkok' },
};

export const originInfo = (type) => ORIGINS[(type || 'manga').toLowerCase()] || ORIGINS.manga;

export const originCode = (type) => originInfo(type).code;

export const isColored = (manga) => {
  const hint = `${manga?.type || ''} ${manga?.slug || ''} ${manga?.cover || ''}`.toLowerCase();
  if (hint.includes('manhwa') || hint.includes('manhua')) return true;
  const genres = [
    ...(Array.isArray(manga?.genres) ? manga.genres : []),
    ...(Array.isArray(manga?.db_genres) ? manga.db_genres : []),
  ];
  const haystack = [manga?.title, manga?.desc, ...genres]
    .filter(Boolean)
    .join(' ')
    .toLowerCase();
  return /(?:^|[^a-z])(?:berwarna|warna|full[\s-]?colou?r)(?:[^a-z]|$)/.test(haystack);
};

export const sourceLabelFor = (source) => {
  if (source === 'cgbum') return 'CGBUM';
  if (source === 'wurmz') return 'Wurmz';
  if (source === 'komiku') return 'Komiku';
  return source || '';
};

// Komiku items do not carry a `source` field, while Wurmz/CGBUM do. Local
// entries can also be older than the source field, so fall back to the slug
// and URL host before assuming the default source.
export const sourceFor = (manga) => {
  const raw = String(manga?.source || '').toLowerCase();
  if (raw === 'komiku' || raw === 'wurmz' || raw === 'cgbum') return raw;
  const slug = String(manga?.slug || '');
  if (slug.startsWith('wurmz~')) return 'wurmz';
  if (slug.startsWith('cgbum~')) return 'cgbum';
  const url = String(manga?.url || '').toLowerCase();
  if (url.includes('wurmz.net')) return 'wurmz';
  if (url.includes('cgbum.com')) return 'cgbum';
  return 'komiku';
};

export const cleanChapterLabel = (label) => {
  if (!label) return '';
  const cleaned = label.replace(/terbaru/gi, '').replace(/latest/gi, '').replace(/\s+/g, ' ').trim();
  const chapterMatch = cleaned.match(/(?:chapter|ch\.?)\s*([0-9]+(?:\.[0-9]+)?)/i);
  return chapterMatch ? `Ch. ${chapterMatch[1]}` : cleaned;
};

/**
 * Pisahkan deskripsi peringkat ("Aksi · 180,756 views") menjadi genre dan
 * angka view mentah supaya baris peringkat bisa menampilkan metadatanya
 * sendiri tanpa memotong string di JSX.
 */
export const parseRankingMeta = (desc) => {
  const text = String(desc || '').trim();
  if (!text) return { genre: '', views: 0 };

  const viewMatch = text.match(/([\d.,]+)\s*(rb|jt|k|m|b|thousand|million)?\s*views?/i);
  let views = 0;

  if (viewMatch) {
    const raw = viewMatch[1];
    const lastSep = Math.max(raw.lastIndexOf(','), raw.lastIndexOf('.'));
    const tail = lastSep >= 0 ? raw.slice(lastSep + 1) : '';
    const normalized = lastSep < 0
      ? raw
      : (tail.length === 3
        ? raw.replace(/[.,]/g, '')
        : `${raw.slice(0, lastSep).replace(/[.,]/g, '')}.${tail.replace(/[.,]/g, '')}`);
    const unit = (viewMatch[2] || '').toLowerCase();
    let count = Number(normalized);
    if (unit === 'rb' || unit === 'k' || unit === 'thousand') count *= 1000;
    else if (unit === 'jt' || unit === 'm' || unit === 'million') count *= 1000000;
    else if (unit === 'b') count *= 1000000000;
    if (Number.isFinite(count)) views = Math.round(count);
  }

  let genre = text.split(/\s*[·•]\s*/)[0].trim();
  if (!genre || /views?/i.test(genre)) genre = '';

  return { genre, views };
};

export const cleanDescToGenreAndView = (desc) => {
  if (!desc) return '';

  const separator = desc.includes('·') ? '·' : (desc.includes('•') ? '•' : (desc.includes('-') ? '-' : ''));
  const viewPattern = /(\d+(?:\.\d+)?\s*(?:rb|jt|k|m|b|thousand|million)?\s*views?)/i;
  const timePattern = /(\d+\s*(?:menit|jam|hari|minggu|bulan|detik|minute|hour|day|week|month|second)s?\s*(?:lalu|ago|yang\s+lalu))/i;

  if (separator) {
    const parts = desc.split(separator);
    const genre = (parts[0] || '').trim();
    const secondPart = (parts[1] || '').trim();

    const viewMatch = secondPart.match(viewPattern);
    if (viewMatch) {
      const cleanView = viewMatch[1].toLowerCase().replace(/views/g, 'view');
      return `${genre} ${separator} ${cleanView}`;
    }

    const timeMatch = secondPart.match(timePattern);
    if (timeMatch) return `${genre} ${separator} ${timeMatch[1]}`;
    if (genre.length < 20) return genre;
    return '';
  }

  const viewMatch = desc.match(viewPattern);
  if (viewMatch) {
    const cleanView = viewMatch[1].toLowerCase().replace(/views/g, 'view');
    const firstWord = desc.split(/\s+/)[0];
    if (firstWord && firstWord.length < 20 && !/\d/.test(firstWord)) {
      return `${firstWord} · ${cleanView}`;
    }
    return cleanView;
  }

  const timeMatch = desc.match(timePattern);
  if (timeMatch) {
    const firstWord = desc.split(/\s+/)[0];
    if (firstWord && firstWord.length < 20 && !/\d/.test(firstWord)) {
      return `${firstWord} · ${timeMatch[1]}`;
    }
    return timeMatch[1];
  }

  if (desc.length < 20 && !desc.includes(' ') && !desc.includes('.') && !desc.includes(',')) {
    return desc;
  }

  return '';
};
