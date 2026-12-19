const TOONAMORA_HOSTS = new Set(['toonamora.my.id']);
const KOMIKU_HOSTS = new Set(['komiku.org', 'm.komiku.org']);
const WURMZ_HOSTS = new Set(['wurmz.net']);
const CGBUM_HOSTS = new Set(['cgbum.com']);

const KOMIKU_RESERVED = new Set([
  'api', 'baca', 'berita', 'daftar-komik', 'genre', 'komik', 'manga', 'pustaka', 'search',
]);

function extractUrl(raw) {
  const text = String(raw || '').trim();
  if (!text) return null;
  if (/^https?:\/\//i.test(text)) return text.replace(/[)\]}>.,!?;:'"]+$/, '');
  const match = text.match(/https?:\/\/[^\s<>"']+/i);
  if (!match) return null;
  return match[0].replace(/[)\]}>.,!?;:'"]+$/, '');
}

function decodeSegment(segment) {
  try {
    return decodeURIComponent(segment);
  } catch (error) {
    return segment;
  }
}

/**
 * Turn a link shared from Komiku, Wurmz, or CGBUM into an in-app route.
 * Returns null when the text is not a link we can open.
 */
export function parseDeepLinkRoute(raw) {
  const candidate = extractUrl(raw);
  if (!candidate) return null;

  let url;
  try {
    url = new URL(candidate);
  } catch (error) {
    return null;
  }

  const host = url.hostname.toLowerCase().replace(/^www\./, '');
  const segments = url.pathname
    .split('/')
    .filter(Boolean)
    .map(decodeSegment);

  if (TOONAMORA_HOSTS.has(host)) {
    if (segments.length === 0) return '/';
    if (segments[0] === 'manga' && segments[1]) {
      return `/manga/${encodeURIComponent(segments[1])}`;
    }
    if (segments[0] === 'read' && segments[1] && segments[2]) {
      return `/read/${encodeURIComponent(segments[1])}/${encodeURIComponent(segments[2])}`;
    }
    if (segments.length === 1 && ['pustaka', 'bookmark', 'cari', 'unduhan', 'download'].includes(segments[0])) {
      return `/${segments[0]}`;
    }
    if (segments.length === 1 && ['settings', 'pengaturan'].includes(segments[0])) {
      return '/?mobile_view=settings';
    }
    return null;
  }

  if (KOMIKU_HOSTS.has(host)) {
    const search = url.searchParams.get('s') || url.searchParams.get('q');
    if (search) return `/?s=${encodeURIComponent(search)}`;
    if (segments[0] === 'manga' && segments[1]) {
      return `/manga/${encodeURIComponent(segments[1])}`;
    }
    if (segments[0] === 'pustaka' || segments[0] === 'genre') {
      const genre = segments[0] === 'genre'
        ? segments[1]
        : segments[1] === 'genre' ? segments[2] : segments[1];
      if (!genre) return '/pustaka';
      return `/?genre=${encodeURIComponent(genre)}`;
    }
    if (segments.length === 1 && !KOMIKU_RESERVED.has(segments[0].toLowerCase())) {
      const chapterSlug = segments[0];
      const chapterMatch = chapterSlug.match(/^(.+)-ch(?:apter)?-\d+.*$/i);
      if (chapterMatch) {
        return `/read/${encodeURIComponent(chapterMatch[1])}/${encodeURIComponent(chapterSlug)}`;
      }
      return `/manga/${encodeURIComponent(chapterSlug)}`;
    }
    return '/';
  }

  if (WURMZ_HOSTS.has(host)) {
    if (segments[0] === 'detail' && segments[1] && segments[2]) {
      const mangaSlug = `wurmz~${segments[1]}~${segments[2]}`;
      if (segments[3] === 'chapter' && segments[4]) {
        return `/read/${encodeURIComponent(mangaSlug)}/${encodeURIComponent(segments[4])}`;
      }
      return `/manga/${encodeURIComponent(mangaSlug)}`;
    }
    return '/';
  }

  if (CGBUM_HOSTS.has(host)) {
    if (segments[0] === 'komik' && segments[1]) {
      return `/manga/${encodeURIComponent(`cgbum~${segments[1]}`)}`;
    }
    if (segments[0] === 'baca' && segments[1]) {
      const mangaSlug = `cgbum~${segments[1]}`;
      if (segments[2] === 'chapter' && segments[3]) {
        return `/read/${encodeURIComponent(mangaSlug)}/${encodeURIComponent(segments[3])}`;
      }
      return `/manga/${encodeURIComponent(mangaSlug)}`;
    }
    return '/';
  }

  return null;
}
