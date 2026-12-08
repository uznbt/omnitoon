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
 * The feed ships 240x150 thumbnails, which turn into mush when used as a
 * desktop hero plate. Ask the source for a larger crop when the host supports
 * a resize parameter, and leave every other URL untouched.
 */
export function coverHeroSize(src = '') {
  if (!src) return src;
  try {
    const url = new URL(src, window.location.origin);
    const innerParam = url.searchParams.get('url');
    if (url.pathname.endsWith('/api/proxy_image') && innerParam) {
      const inner = new URL(innerParam);
      if (!inner.hostname.includes('komiku')) return src;
      inner.searchParams.set('resize', '1200,900');
      inner.searchParams.set('quality', '85');
      url.searchParams.set('url', inner.toString());
      return url.toString();
    }
    if (!url.hostname.includes('komiku')) return src;
    url.searchParams.set('resize', '1200,900');
    url.searchParams.set('quality', '85');
    return url.toString();
  } catch (e) {
    return src;
  }
}
