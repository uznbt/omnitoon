import { isNativeShell } from './mobileApp';

/**
 * System notification for the desktop and the plain web. Android is excluded
 * on purpose: its release push comes from FCM, which also arrives after the
 * task is swiped away, so this path must not show a second notification.
 */
export async function notifyUpdate(info) {
  const title = `Omnitoon v${info.latest} tersedia`;
  const body = `Versi baru sudah bisa dipasang. Kamu memakai v${info.current}.`;

  if (isNativeShell()) return false;

  try {
    if (typeof Notification !== 'undefined') {
      if (Notification.permission === 'default') {
        await Notification.requestPermission();
      }
      if (Notification.permission === 'granted') {
        new Notification(title, { body, tag: `omnitoon-${info.latest}` });
        return true;
      }
    }
  } catch (error) {
    console.warn('Notifikasi sistem gagal:', error);
  }
  return false;
}
