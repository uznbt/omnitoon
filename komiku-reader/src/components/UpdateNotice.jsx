import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { Download, X } from 'lucide-react';
import { isLocalServer, isNativeShell } from '../lib/mobileApp';

const DISMISS_KEY = 'omnitoon_update_dismissed_v1';
const LAST_CHECK_KEY = 'omnitoon_update_last_check_v1';
const INITIAL_DELAY_MS = 3000;
const MIN_GAP_MS = 30 * 60 * 1000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

function readDismissed() {
  try {
    return localStorage.getItem(DISMISS_KEY) || '';
  } catch {
    return '';
  }
}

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
 * Startup update notice. The settings page already checks on demand; this
 * makes the app speak up on its own without a background service, which would
 * need push credentials and would keep the phone awake.
 */
export default function UpdateNotice() {
  const navigate = useNavigate();
  const location = useLocation();
  const supported = isNativeShell() || isLocalServer();
  const [info, setInfo] = useState(null);
  const [dismissed, setDismissed] = useState(readDismissed);

  useEffect(() => {
    if (!supported) return undefined;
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
      if (data) setInfo(data);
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
  }, [supported]);

  const hidden = location.pathname.startsWith('/read/')
    || location.pathname === '/download';
  if (!supported || hidden || !info || info.latest === dismissed) return null;

  const native = isNativeShell();
  const target = info.page_url || 'https://github.com/uznbt/omnitoon/releases/latest';

  const dismiss = () => {
    try {
      localStorage.setItem(DISMISS_KEY, info.latest);
    } catch {
      /* storage can be unavailable */
    }
    setDismissed(info.latest);
    setInfo(null);
  };

  return (
    <aside className="update-notice" role="status" aria-label="Pembaruan aplikasi">
      <span className="update-notice-icon" aria-hidden="true">
        <Download />
      </span>
      <div className="update-notice-body">
        <p className="update-notice-title">Versi v{info.latest} tersedia</p>
        <p className="update-notice-copy">
          {native
            ? `Kamu memakai v${info.current}. Pasang pembaruan lewat Pengaturan.`
            : `Kamu memakai v${info.current}. Unduh paket terbaru dari halaman rilis.`}
        </p>
      </div>
      <div className="update-notice-actions">
        {native ? (
          <button
            type="button"
            className="update-notice-open"
            onClick={() => navigate('/?mobile_view=settings')}
          >
            Perbarui
          </button>
        ) : (
          <a
            className="update-notice-open"
            href={target}
            target="_blank"
            rel="noopener noreferrer"
          >
            Unduh
          </a>
        )}
        <button
          type="button"
          className="update-notice-close"
          onClick={dismiss}
          aria-label="Tutup notifikasi pembaruan"
        >
          <X aria-hidden="true" />
        </button>
      </div>
    </aside>
  );
}
