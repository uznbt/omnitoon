const SITE_ORIGIN = 'https://toonamora.my.id';

export function mangaShareUrl(slug) {
  return `${SITE_ORIGIN}/manga/${encodeURIComponent(slug)}`;
}

export function chapterShareUrl(slug, chapterUrl) {
  return `${SITE_ORIGIN}/read/${encodeURIComponent(slug)}/${encodeURIComponent(chapterUrl)}`;
}

/**
 * Share a link through the Android chooser when the native bridge is present,
 * then fall back to the Web Share API or the clipboard. Returns how the link
 * left the app so the caller can show feedback when nothing opened.
 */
export async function shareLink({ title, text, url }) {
  const bridge = window.ToonAmoraNative;
  if (bridge && typeof bridge.shareText === 'function') {
    try {
      const body = [title, url].filter(Boolean).join('\n');
      bridge.shareText(body);
      return 'shared';
    } catch (error) {
      // Fall through to the web APIs.
    }
  }

  if (typeof navigator !== 'undefined' && typeof navigator.share === 'function') {
    try {
      await navigator.share({ title, text, url });
      return 'shared';
    } catch (error) {
      if (error?.name === 'AbortError') return 'cancelled';
    }
  }

  try {
    await navigator.clipboard.writeText(url);
    return 'copied';
  } catch (error) {
    return 'failed';
  }
}
