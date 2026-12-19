// The native Android shell must never be offered its own APK. The APK itself
// is only served to loopback clients, so the public site hides it too.
export function isNativeShell() {
  return typeof window !== 'undefined' && Boolean(window.ToonAmoraNative);
}

export function isDesktopShell() {
  if (typeof window === 'undefined') return false;
  // Android also exposes Tauri internals; the native bridge is the reliable
  // way to tell the two shells apart.
  if (isNativeShell()) return false;
  return Boolean(
    window.__TAURI__?.core?.invoke
    || window.__TAURI_INTERNALS__?.invoke,
  );
}

// Offline chapter storage needs a local device filesystem. The public website
// falls back to PDF downloads instead.
export function supportsOfflineDownloads() {
  return isNativeShell() || isDesktopShell();
}

const LOOPBACK_HOSTNAMES = new Set(['127.0.0.1', 'localhost', '[::1]', '::1']);

export function isLocalServer() {
  if (typeof window === 'undefined') return false;
  return LOOPBACK_HOSTNAMES.has(window.location.hostname);
}

export function isMobileBrowser() {
  if (isNativeShell()) return false;
  if (typeof navigator === 'undefined') return false;

  const ua = navigator.userAgent || '';
  if (/Android|iPhone|iPod|iPad|IEMobile|Opera Mini|Windows Phone|webOS|BlackBerry/i.test(ua)) {
    return true;
  }
  // iPadOS 13+ reports a desktop Macintosh UA.
  if (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1) {
    return true;
  }
  return Boolean(
    window.matchMedia?.('(max-width: 767px) and (pointer: coarse)').matches,
  );
}
