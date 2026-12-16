// Android keeps the reader alive with a foreground service. The bridge is
// only exposed by the native shell; the web build and desktop simply report
// the feature as unsupported.

function androidBridge() {
  const bridge = window.OmnitoonNative;
  if (!bridge || typeof bridge.backgroundStatus !== 'function') return null;
  return bridge;
}

function parseJson(value) {
  if (typeof value !== 'string') return value || {};
  try {
    return JSON.parse(value);
  } catch {
    return {};
  }
}

const EMPTY_STATUS = {
  supported: false,
  keepAlive: false,
  serviceActive: false,
  hideRecents: false,
  batteryOptimized: true,
};

export function backgroundStatus() {
  const bridge = androidBridge();
  if (!bridge) return { ...EMPTY_STATUS };
  try {
    const data = parseJson(bridge.backgroundStatus());
    return {
      supported: Boolean(data.supported),
      keepAlive: Boolean(data.keepAlive),
      serviceActive: Boolean(data.serviceActive),
      hideRecents: Boolean(data.hideRecents),
      batteryOptimized: Boolean(data.batteryOptimized),
    };
  } catch {
    return { ...EMPTY_STATUS, supported: true };
  }
}

export function setKeepAliveEnabled(enabled) {
  const bridge = androidBridge();
  if (!bridge || typeof bridge.setKeepAlive !== 'function') {
    return { ok: false, error: 'build ini belum mendukung mode latar belakang' };
  }
  try {
    const result = parseJson(bridge.setKeepAlive(Boolean(enabled)));
    return result.ok ? { ok: true } : { ok: false, error: result.error || 'gagal' };
  } catch (error) {
    return { ok: false, error: String(error) };
  }
}

export function setHideRecentsEnabled(enabled) {
  const bridge = androidBridge();
  if (!bridge || typeof bridge.setHideRecents !== 'function') {
    return { ok: false, error: 'build ini belum mendukung mode latar belakang' };
  }
  try {
    const result = parseJson(bridge.setHideRecents(Boolean(enabled)));
    return result.ok ? { ok: true } : { ok: false, error: result.error || 'gagal' };
  } catch (error) {
    return { ok: false, error: String(error) };
  }
}

export function openBatterySettings() {
  try {
    window.OmnitoonNative?.openBatterySettings?.();
  } catch {
    /* The settings button still works as a no-op on older builds. */
  }
}

/**
 * OEM task killers need an extra manual step even after the battery
 * optimisation dialog. Match the common Indonesian phone brands.
 */
export function batteryHint() {
  if (typeof navigator === 'undefined') return '';
  const ua = navigator.userAgent || '';
  if (/Xiaomi|Redmi|POCO/i.test(ua)) {
    return 'Di MIUI/HyperOS, buka Recent Apps, tahan kartu Omnitoon, lalu pilih ikon kunci. Aktifkan juga Autostart di pengaturan aplikasi.';
  }
  if (/OPPO|realme/i.test(ua)) {
    return 'Di ColorOS/realme UI, aktifkan Autostart dan kunci kartu Omnitoon di Recent Apps.';
  }
  if (/vivo|iQOO/i.test(ua)) {
    return 'Di Funtouch OS, aktifkan Autostart dan kunci kartu Omnitoon di Recent Apps.';
  }
  if (/OnePlus/i.test(ua)) {
    return 'Di OxygenOS, kunci kartu Omnitoon di Recent Apps dan izinkan aktivitas latar belakang.';
  }
  return '';
}
