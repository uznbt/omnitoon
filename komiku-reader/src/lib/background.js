// Android keeps the reader alive with a foreground service. The bridge is
// only exposed by the native shell; the web build and desktop simply report
// the feature as unsupported.

function androidBridge() {
  const bridge = window.ToonAmoraNative;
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
  batteryOptimized: true,
  notificationsBlocked: false,
  notificationVisible: true,
  chapterNotificationsBlocked: false,
  newSeriesNotificationsBlocked: false,
  releaseNotificationsBlocked: false,
  reminderNotificationsBlocked: false,
  oem: 'other',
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
      batteryOptimized: Boolean(data.batteryOptimized),
      notificationsBlocked: Boolean(data.notificationsBlocked),
      notificationVisible: data.notificationVisible !== false,
      chapterNotificationsBlocked: Boolean(data.chapterNotificationsBlocked),
      newSeriesNotificationsBlocked: Boolean(data.newSeriesNotificationsBlocked),
      releaseNotificationsBlocked: Boolean(data.releaseNotificationsBlocked),
      reminderNotificationsBlocked: Boolean(data.reminderNotificationsBlocked),
      oem: typeof data.oem === 'string' && data.oem ? data.oem : 'other',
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

export function openBatterySettings() {
  try {
    window.ToonAmoraNative?.openBatterySettings?.();
  } catch {
    /* The settings button still works as a no-op on older builds. */
  }
}

export function openNotificationSettings() {
  try {
    window.ToonAmoraNative?.openNotificationSettings?.();
  } catch {
    /* Older shells ignore the call. */
  }
}

export function testNativeNotification() {
  const bridge = window.ToonAmoraNative;
  if (!bridge || typeof bridge.testNotification !== 'function') {
    return { ok: false, blocked: false };
  }
  try {
    const data = parseJson(bridge.testNotification());
    return { ok: Boolean(data.ok), blocked: Boolean(data.blocked) };
  } catch {
    return { ok: false, blocked: false };
  }
}

export function openAutostartSettings() {
  try {
    window.ToonAmoraNative?.openAutostartSettings?.();
  } catch {
    /* Older shells ignore the call. */
  }
}

const OEM_NAMES = {
  xiaomi: 'MIUI/HyperOS',
  oppo: 'ColorOS/realme UI',
  vivo: 'Funtouch OS',
  oneplus: 'OxygenOS',
  huawei: 'EMUI/HarmonyOS',
  samsung: 'One UI',
};

export function oemName(oem) {
  return OEM_NAMES[oem] || '';
}

function detectOemFromUa() {
  if (typeof navigator === 'undefined') return 'other';
  const ua = navigator.userAgent || '';
  if (/Xiaomi|Redmi|POCO/i.test(ua)) return 'xiaomi';
  if (/OPPO|realme/i.test(ua)) return 'oppo';
  if (/vivo|iQOO/i.test(ua)) return 'vivo';
  if (/OnePlus/i.test(ua)) return 'oneplus';
  if (/HUAWEI|Honor/i.test(ua)) return 'huawei';
  if (/Samsung/i.test(ua)) return 'samsung';
  return 'other';
}

/**
 * OEM task killers need an extra manual step even after the battery
 * optimisation dialog. Match the native brand tag first; fall back to the
 * user agent on older shells that do not report it.
 */
export function batteryHint(oem) {
  const tag = oem && oem !== 'other' ? oem : detectOemFromUa();
  switch (tag) {
    case 'xiaomi':
      return 'Di MIUI/HyperOS, aktifkan Autostart, pilih baterai Tanpa batasan, lalu kunci kartu ToonAmora di Recent Apps (tahan kartu, ketuk ikon kunci). Tanpa kunci itu, MIUI menghentikan paksa aplikasi saat di-swipe.';
    case 'oppo':
      return 'Di ColorOS/realme UI, aktifkan Autostart, pilih baterai Tanpa batasan, lalu kunci kartu ToonAmora di Recent Apps.';
    case 'vivo':
      return 'Di Funtouch OS, aktifkan Autostart, izinkan aktivitas latar belakang, lalu kunci kartu ToonAmora di Recent Apps.';
    case 'oneplus':
      return 'Di OxygenOS, pilih baterai Tanpa batasan dan kunci kartu ToonAmora di Recent Apps.';
    case 'huawei':
      return 'Di EMUI/HarmonyOS, aktifkan Kelola otomatis/Manual management untuk ToonAmora dan kunci kartunya di Recent Apps.';
    case 'samsung':
      return 'Di One UI, pilih baterai Tanpa batasan agar ToonAmora tidak dimatikan saat di-swipe dari Recent Apps.';
    default:
      return '';
  }
}
