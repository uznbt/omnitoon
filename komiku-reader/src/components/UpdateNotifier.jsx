import { useEffect } from 'react';
import { isLocalServer, isNativeShell } from '../lib/mobileApp';
import { notifyUpdate } from '../lib/systemNotify';

const NOTIFIED_KEY = 'omnitoon_update_notified_v1';
const LAST_CHECK_KEY = 'omnitoon_update_last_check_v1';
const INITIAL_DELAY_MS = 3000;
const MIN_GAP_MS = 30 * 60 * 1000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

function deviceAbi() {
  try {
    return window.OmnitoonNative?.deviceAbi?.() || '';
  } catch {
    return '';
  }
}

async function fetchLatestUpdate() {
  const abi = deviceAbi();
  const response = await fetch(`/api/update?abi=${encodeURIComponent(abi)}`, {
    cache: 'no-store',
  });
  if (!response.ok) return null;
  const data = await response.json().catch(() => null);
  if (!data || !data.update_available) return null;
  return data;
}

/**
 * Headless update notifier. It never renders a banner: Android gets its push
 * from FCM, while the desktop app sends a native OS notification through the
 * Tauri notification plugin.
 */
export default function UpdateNotifier() {
  useEffect(() => {
    // The public site has no installed version to update. Android is handled
    // by FCM and must not run a second update check.
    if (isNativeShell() || !isLocalServer()) return undefined;

    let cancelled = false;
    let timer = 0;

    const check = async (force) => {
      let last = 0;
      try {
        last = Number(localStorage.getItem(LAST_CHECK_KEY)) || 0;
      } catch {
        /* storage can be unavailable */
      }
      if (!force && Date.now() - last < MIN_GAP_MS) return;
      const data = await fetchLatestUpdate();
      if (cancelled) return;
      try {
        localStorage.setItem(LAST_CHECK_KEY, String(Date.now()));
      } catch {
        /* storage can be unavailable */
      }
      if (!data) return;

      let notified = '';
      try {
        notified = localStorage.getItem(NOTIFIED_KEY) || '';
      } catch {
        /* storage can be unavailable */
      }
      if (data.latest === notified) return;
      notifyUpdate(data).then((shown) => {
        if (!shown) return;
        try {
          localStorage.setItem(NOTIFIED_KEY, data.latest);
        } catch {
          /* storage can be unavailable */
        }
      });
    };

    timer = window.setTimeout(() => check(false), INITIAL_DELAY_MS);
    const interval = window.setInterval(() => check(true), CHECK_INTERVAL_MS);
    const onVisible = () => {
      if (document.visibilityState === 'visible') check(false);
    };
    document.addEventListener('visibilitychange', onVisible);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.clearInterval(interval);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, []);

  return null;
}
