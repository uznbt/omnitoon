// Feed covers arrive pre-cropped (resize=240,150). The hero needs the full
// poster, so drop that resize hint from the proxied source.
export function coverFullSize(src = '') {
  if (!src) return src;
  try {
    const url = new URL(src, window.location.origin);
    if (!url.pathname.endsWith('/api/proxy_image')) return src;
    const inner = url.searchParams.get('url');
    if (!inner) return src;
    const target = new URL(inner);
    target.searchParams.delete('resize');
    url.searchParams.set('url', target.toString());
    return url.toString();
  } catch (e) {
    return src;
  }
}

/**
 * Phone hero keeps the v0.1.38 4:3 crop (`resize=1200,900`). The source now
 * rejects the old `quality=85` value, so let it use its default quality.
 */
export function coverHeroPhoneSize(src = '') {
  if (!src) return src;
  try {
    const url = new URL(src, window.location.origin);
    const innerParam = url.searchParams.get('url');
    if (url.pathname.endsWith('/api/proxy_image') && innerParam) {
      const inner = new URL(innerParam);
      if (!inner.hostname.includes('komiku')) return src;
      inner.searchParams.set('resize', '1200,900');
      inner.searchParams.delete('quality');
      url.searchParams.set('url', inner.toString());
      return url.toString();
    }
    if (!url.hostname.includes('komiku')) return src;
    url.searchParams.set('resize', '1200,900');
    url.searchParams.delete('quality');
    return url.toString();
  } catch (e) {
    return src;
  }
}

/**
 * The feed ships tiny cropped thumbnails, which turn into mush when used as a
 * hero plate. Ask the CDN for a wider version with `w` (aspect preserved)
 * instead of a fixed crop, so portrait covers keep the art phones need.
 */
export function coverHeroSize(src = '') {
  if (!src) return src;
  try {
    const url = new URL(src, window.location.origin);
    const innerParam = url.searchParams.get('url');
    if (url.pathname.endsWith('/api/proxy_image') && innerParam) {
      const inner = new URL(innerParam);
      if (!inner.hostname.includes('komiku')) return src;
      inner.searchParams.delete('resize');
      inner.searchParams.set('w', '900');
      url.searchParams.set('url', inner.toString());
      return url.toString();
    }
    if (!url.hostname.includes('komiku')) return src;
    url.searchParams.delete('resize');
    url.searchParams.set('w', '900');
    return url.toString();
  } catch (e) {
    return src;
  }
}
