import { isDesktopShell, isNativeShell } from './mobileApp';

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
      sendNotification({ title, body });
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
    `Omnitoon v${info.latest} tersedia`,
    `Versi baru sudah bisa dipasang. Kamu memakai v${info.current}.`,
    `omnitoon-${info.latest}`,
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
    'Notifikasi Omnitoon aktif',
    'Kabar chapter dan rilis baru akan muncul seperti ini.',
    'omnitoon-test',
  );
}
