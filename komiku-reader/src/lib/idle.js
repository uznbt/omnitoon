// Tunda pekerjaan non-kritis sampai setelah paint pertama supaya bundel awal,
// hidrasi, dan interaksi pertama tidak bersaing dengan fitur akun.
export function afterFirstPaint(callback, timeout = 800) {
  if (typeof window !== 'undefined' && typeof window.requestIdleCallback === 'function') {
    const id = window.requestIdleCallback(callback, { timeout });
    return () => window.cancelIdleCallback?.(id);
  }
  const id = setTimeout(callback, 0);
  return () => clearTimeout(id);
}
