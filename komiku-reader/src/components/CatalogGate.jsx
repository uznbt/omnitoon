import { useEffect, useRef, useState } from 'react';
import { CircleAlert, Download, RefreshCw, ShieldCheck } from 'lucide-react';
import BrandMark from './BrandMark';
import Wordmark from './Wordmark';

const PHASE_LABELS = {
  pending: 'Menyiapkan katalog',
  checking: 'Memeriksa katalog',
  fetching_manifest: 'Menghubungi server katalog',
  downloading: 'Mengunduh katalog',
  verifying: 'Memeriksa keutuhan data',
  installing: 'Memasang katalog',
  ready: 'Katalog siap',
  error: 'Unduhan katalog gagal',
};

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(1).replace('.', ',')} MB`;
}

function phasePercent(status) {
  if (!status) return 0;
  if (status.phase === 'verifying' || status.phase === 'installing') return 100;
  if (typeof status.percent === 'number') return Math.max(0, Math.min(100, Math.round(status.percent)));
  if (status.total > 0) {
    return Math.max(0, Math.min(100, Math.round((status.downloaded / status.total) * 100)));
  }
  return 0;
}

export default function CatalogGate({ children }) {
  const [status, setStatus] = useState(null);
  const [connectionError, setConnectionError] = useState(null);
  const [retrying, setRetrying] = useState(false);
  const [pollKey, setPollKey] = useState(0);
  const readyNotified = useRef(false);

  const ready = status?.ready === true;

  useEffect(() => {
    try {
      if (localStorage.getItem('komiku-theme') === 'light') {
        document.documentElement.classList.add('light');
      }
    } catch {
      /* localStorage can be unavailable; keep the default theme. */
    }
  }, []);

  useEffect(() => {
    if (!ready || readyNotified.current) return;
    readyNotified.current = true;
    window.dispatchEvent(new Event('toonamora:catalog-ready'));
  }, [ready]);

  useEffect(() => {
    let cancelled = false;
    let timer = null;

    const tick = async () => {
      try {
        const response = await fetch('/api/catalog/status', { cache: 'no-store' });
        if (!response.ok) throw new Error(`status ${response.status}`);
        const data = await response.json();
        if (cancelled) return;
        setStatus(data);
        setConnectionError(null);
        if (data.ready || data.phase === 'error') return;
        timer = setTimeout(tick, data.phase === 'downloading' ? 500 : 900);
      } catch {
        if (cancelled) return;
        setConnectionError('Tidak dapat menghubungi server ToonAmora di perangkat ini.');
        timer = setTimeout(tick, 2000);
      }
    };

    tick();
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
    };
  }, [pollKey]);

  async function handleRetry() {
    if (retrying) return;
    setRetrying(true);
    try {
      const response = await fetch('/api/catalog/download', { method: 'POST' });
      if (!response.ok) throw new Error(`status ${response.status}`);
      const data = await response.json();
      setStatus(data);
      setConnectionError(null);
    } catch {
      setConnectionError('Tidak dapat menghubungi server ToonAmora di perangkat ini.');
    } finally {
      setRetrying(false);
      setPollKey((value) => value + 1);
    }
  }

  if (ready) return children;

  const phase = connectionError && !status ? 'checking' : status?.phase || 'pending';
  const isError = Boolean(connectionError) || phase === 'error';
  const isFinishing = phase === 'verifying' || phase === 'installing';
  const isIndeterminate = !isError && !isFinishing && (
    phase === 'pending' || phase === 'checking' || phase === 'fetching_manifest'
  );
  const percent = isFinishing ? 100 : phasePercent(status);
  const showPercent = !isError && !isIndeterminate && (status?.total > 0 || isFinishing);
  const label = isError ? PHASE_LABELS.error : PHASE_LABELS[phase] || PHASE_LABELS.pending;
  const errorMessage = connectionError
    || status?.error
    || 'Unduhan katalog belum berhasil. Periksa koneksi internet lalu coba lagi.';
  const showBytes = !isError && status?.total > 0 && phase === 'downloading';
  const headline = isError
    ? 'Katalog belum terpasang.'
    : isFinishing
      ? 'Hampir selesai.'
      : 'Siapkan rak bacamu.';
  const copy = isError
    ? 'ToonAmora membutuhkan katalog untuk menampilkan judul. Setelah tersambung, unduhan dilanjutkan dari bagian terakhir.'
    : isFinishing
      ? 'Data katalog sudah terunduh. ToonAmora sedang memasangnya ke folder data aplikasi.'
      : 'ToonAmora mengunduh katalog Komiku, Wurmz, dan CGBUM sekali ke perangkat ini. Setelah selesai, semua judul bisa dijelajahi tanpa internet.';
  const PhaseIcon = isError ? CircleAlert : phase === 'downloading' ? Download : RefreshCw;

  return (
    <main className="auth-page catalog-page">
      <div className="auth-glow" aria-hidden="true" />

      <section className="catalog-panel">
        <div className="catalog-inner">
          <div className="catalog-brand" aria-label="ToonAmora">
            <BrandMark className="catalog-mark" />
            <span className="catalog-word">
              <Wordmark />
            </span>
          </div>

          <div className="auth-card catalog-card">
            <header className="auth-card-head">
              <p className="kicker">Katalog pertama</p>
              <h1>{headline}</h1>
              <p>{copy}</p>
            </header>

            {isError ? (
              <div className="catalog-error" role="alert">
                <CircleAlert aria-hidden="true" />
                <span>{errorMessage}</span>
              </div>
            ) : null}

            <div className={`catalog-phase${isError ? ' is-error' : ''}`}>
              <span className="catalog-phase-label" role="status" aria-live="polite">
                <PhaseIcon
                  className={!isError && PhaseIcon === RefreshCw ? 'is-spinning' : ''}
                  aria-hidden="true"
                />
                {label}
              </span>
              {showPercent ? (
                <span className="catalog-percent">{percent}%</span>
              ) : null}
            </div>

            {!isError ? (
              <>
                <div
                  className={`catalog-track${isIndeterminate ? ' is-indeterminate' : ''}`}
                  role="progressbar"
                  aria-label={label}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={isIndeterminate ? undefined : percent}
                >
                  <div
                    className="catalog-fill"
                    style={isIndeterminate ? undefined : { width: `${percent}%` }}
                  />
                </div>
                <div className="catalog-bytes">
                  <span>
                    {showBytes
                      ? `${formatBytes(status.downloaded)} dari ${formatBytes(status.total)}`
                      : phase === 'fetching_manifest'
                        ? 'Mengambil informasi katalog...'
                        : isFinishing
                          ? 'Memasang ke folder data...'
                          : 'Menyiapkan unduhan...'}
                  </span>
                  <span>{showBytes ? 'Sekali unduh' : ''}</span>
                </div>
              </>
            ) : (
              <button
                type="button"
                className="catalog-retry"
                onClick={handleRetry}
                disabled={retrying}
              >
                <RefreshCw
                  className={retrying ? 'is-spinning' : ''}
                  aria-hidden="true"
                />
                {retrying ? 'Memulai ulang...' : 'Coba unduh lagi'}
              </button>
            )}

            <div className="catalog-note">
              <ShieldCheck aria-hidden="true" />
              <span>
                Katalog diunduh sekali dari rilis resmi ToonAmora dan diperiksa
                checksum-nya sebelum dipasang. Setelah tersimpan, aplikasi bisa
                dibuka tanpa internet.
              </span>
            </div>
          </div>

          <p className="catalog-foot">
            Unduhan pertama membutuhkan koneksi internet. Data bacamu tetap di perangkat ini.
          </p>
        </div>
      </section>
    </main>
  );
}
