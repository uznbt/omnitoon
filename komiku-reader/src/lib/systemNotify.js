import { isDesktopShell, isNativeShell } from './mobileApp';

let desktopActions = null;
let desktopIcon = '';

/**
 * Linux resolves the notification icon by executable name, which does not
 * match the mark shipped in the packages. Hand the plugin an absolute path to
 * the bundled icon instead.
 */
async function desktopNotificationIcon() {
  if (desktopIcon) return desktopIcon;
  try {
    const { resolveResource } = await import('@tauri-apps/api/path');
    const path = await resolveResource('icons/notification.png');
    if (path) desktopIcon = path;
  } catch (error) {
    console.warn('Ikon notifikasi desktop tidak ditemukan:', error);
  }
  return desktopIcon;
}

/**
 * Desktop notifications keep their target in the extra payload. The listener
 * has to exist before the notification is shown, so register it lazily on the
 * first alert and reuse it afterwards.
 */
async function ensureDesktopActions() {
  if (!desktopActions) {
    desktopActions = (async () => {
      const { onAction } = await import('@tauri-apps/plugin-notification');
      await onAction((event) => {
        if (event.actionId !== 'tap') return;
        const url = event.notification?.extra?.url;
        if (typeof url !== 'string' || !url.startsWith('/')) return;
        window.focus();
        window.location.assign(url);
      });
    })().catch((error) => {
      console.warn('Aksi notifikasi desktop tidak tersedia:', error);
      desktopActions = null;
    });
  }
  return desktopActions;
}

async function sendSystemNotification(title, body, tag, url) {
  try {
    if (isDesktopShell()) {
      const {
        isPermissionGranted,
        requestPermission,
        sendNotification,
      } = await import('@tauri-apps/plugin-notification');
      let granted = await isPermissionGranted();
      if (!granted) {
        granted = (await requestPermission()) === 'granted';
      }
      if (!granted) return false;
      await ensureDesktopActions();
      const icon = await desktopNotificationIcon();
      const options = { title, body, extra: url ? { url } : undefined };
      if (icon) options.icon = icon;
      sendNotification(options);
      return true;
    }

    if (typeof Notification !== 'undefined') {
      if (Notification.permission === 'default') {
        await Notification.requestPermission();
      }
      if (Notification.permission === 'granted') {
        const notification = new Notification(title, { body, tag });
        if (url) {
          notification.onclick = () => {
            window.focus();
            window.location.assign(url);
          };
        }
        return true;
      }
    }
  } catch (error) {
    console.warn('Notifikasi sistem gagal:', error);
  }
  return false;
}

/**
 * System notification for the desktop app and the plain web. Android is
 * excluded on purpose: its push comes from FCM, which also arrives after the
 * task is swiped away, so this path must not show a second notification.
 */
export async function notifyUpdate(info) {
  if (isNativeShell()) return false;
  return sendSystemNotification(
    `ToonAmora v${info.latest} tersedia`,
    `Versi baru sudah bisa dipasang. Kamu memakai v${info.current}.`,
    `toonamora-${info.latest}`,
    '/?mobile_view=settings',
  );
}

/** Library chapter, new-series, and reminder alerts share this entry point. */
export async function notifySystem({ title, body, tag, url }) {
  if (isNativeShell()) return false;
  return sendSystemNotification(title, body, tag, url);
}

/** Manual check from Settings so browser users can verify the OS permission. */
export async function notifyTest() {
  if (isNativeShell()) return false;
  return sendSystemNotification(
    'Notifikasi ToonAmora aktif',
    'Kabar chapter dan rilis baru akan muncul seperti ini.',
    'toonamora-test',
  );
}
