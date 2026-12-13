import { isDesktopShell, isNativeShell } from './mobileApp';

async function sendSystemNotification(title, body, tag) {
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
        new Notification(title, { body, tag });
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
 * excluded on purpose: its release push comes from FCM, which also arrives
 * after the task is swiped away, so this path must not show a second
 * notification.
 */
export async function notifyUpdate(info) {
  if (isNativeShell()) return false;
  return sendSystemNotification(
    `Omnitoon v${info.latest} tersedia`,
    `Versi baru sudah bisa dipasang. Kamu memakai v${info.current}.`,
    `omnitoon-${info.latest}`,
  );
}

/** Manual check from Settings so desktop users can verify the OS permission. */
export async function notifyTest() {
  if (isNativeShell()) return false;
  return sendSystemNotification(
    'Notifikasi Omnitoon aktif',
    'Kamu akan menerima kabar rilis baru di sini.',
    'omnitoon-test',
  );
}
