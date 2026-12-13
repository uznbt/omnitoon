import { useEffect, useState } from 'react';
import { Link, Navigate, useNavigate } from 'react-router-dom';
import { ArrowRight, Check, CircleAlert, Download, ShieldCheck, Smartphone } from 'lucide-react';
import BrandMark from '../components/BrandMark';
import { isLocalServer, isNativeShell } from '../lib/mobileApp';

const STEPS = [
  {
    title: 'Unduh berkasnya',
    copy: 'Ketuk tombol unduh. Berkasnya sekitar 61 MB, jadi sebaiknya pakai WiFi.',
  },
  {
    title: 'Izinkan pemasangan',
    copy: 'Buka berkas APK, lalu izinkan "Instal aplikasi tidak dikenal" untuk browser yang kamu pakai.',
  },
  {
    title: 'Buka Omnitoon',
    copy: 'Setelah terpasang, buka aplikasinya. Rak baca tersimpan di HP dan bisa dibuka lagi kapan saja.',
  },
];

function formatSize(bytes) {
  if (!bytes) return null;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export default function DownloadApp() {
  const navigate = useNavigate();
  const [apk, setApk] = useState({ status: 'checking', size: null });

  useEffect(() => {
    if (!isLocalServer()) return undefined;

    let alive = true;
    const controller = new AbortController();

    fetch('/api/apk', { method: 'HEAD', cache: 'no-store', signal: controller.signal })
      .then((res) => {
        if (!alive) return;
        const size = Number(res.headers.get('content-length')) || 0;
        setApk({ status: res.ok ? 'ready' : 'missing', size });
      })
      .catch((err) => {
        if (!alive || err.name === 'AbortError') return;
        setApk({ status: 'missing', size: 0 });
      });

    return () => {
      alive = false;
      controller.abort();
    };
  }, []);

  const continueInBrowser = () => {
    navigate('/', { replace: true });
  };

  // The APK must never offer itself through the public site. Deep links can
  // still reach this route on a phone, so send those visitors home too.
  if (isNativeShell() || !isLocalServer()) return <Navigate to="/" replace />;

  const size = formatSize(apk.size);

  return (
    <main className="download-page">
      <header className="download-top" data-tauri-drag-region>
        <Link to="/" className="download-brand" aria-label="Omnitoon, ke beranda">
          <BrandMark className="download-mark" />
          <span className="download-word">omni<span>toon</span></span>
        </Link>
        <button type="button" className="download-web-link" onClick={continueInBrowser}>
          Buka situs web <ArrowRight className="h-4 w-4" aria-hidden="true" />
        </button>
      </header>

      <section className="download-hero">
        <div className="download-copy">
          <p className="kicker">Aplikasi Android</p>
          <h1 className="download-title">
            Omnitoon,<br />
            langsung di HP.
          </h1>
          <p className="download-lede">
            Pasang aplikasi Android untuk membuka rak baca tanpa browser. Katalog, bookmark,
            riwayat, dan unduhan tersimpan di perangkatmu sendiri.
          </p>

          <div className="download-actions">
            {apk.status === 'missing' ? (
              <p className="download-missing">
                <CircleAlert className="h-4 w-4" aria-hidden="true" />
                APK belum tersedia di server ini.
              </p>
            ) : (
              <a
                className="btn-primary download-button"
                href="/api/apk"
                download="omnitoon.apk"
              >
                <Download className="h-4 w-4" aria-hidden="true" />
                <span>Unduh APK</span>
                <span className="download-size">
                  {apk.status === 'checking' ? 'Android' : size || 'Android'}
                </span>
              </a>
            )}
            <button type="button" className="btn-secondary" onClick={continueInBrowser}>
              Lanjut baca di browser
            </button>
          </div>

          <p className="download-fineprint">
            <ShieldCheck className="h-4 w-4" aria-hidden="true" />
            Berkas ini dipasang di luar Play Store. Android akan meminta izin pemasangan sekali;
            tidak perlu akun atau langganan.
          </p>
        </div>

        <aside className="download-card" aria-label="Ringkasan aplikasi">
          <div className="download-card-top">
            <span className="download-app-icon">
              <Smartphone className="h-5 w-5" aria-hidden="true" />
            </span>
            <div>
              <p className="download-card-name">Omnitoon</p>
              <p className="download-card-meta">Versi Android</p>
            </div>
          </div>

          <ul className="download-facts">
            <li>
              <span>Ukuran</span>
              <strong>{size || '±61 MB'}</strong>
            </li>
            <li>
              <span>Minimal</span>
              <strong>Android 7.0</strong>
            </li>
            <li>
              <span>Sumber</span>
              <strong>APK langsung</strong>
            </li>
          </ul>

          <p className="download-card-note">
            Situs web tetap bisa dipakai seperti biasa. Aplikasi ini pilihan, bukan syarat.
          </p>
        </aside>
      </section>

      <section className="download-steps" aria-labelledby="download-steps-title">
        <p className="kicker">Tiga langkah</p>
        <h2 id="download-steps-title">Dari unduhan ke rak baca</h2>
        <ol>
          {STEPS.map((step, index) => (
            <li key={step.title}>
              <span className="download-step-number" aria-hidden="true">
                {String(index + 1).padStart(2, '0')}
              </span>
              <div>
                <h3>
                  <Check className="h-4 w-4" aria-hidden="true" />
                  {step.title}
                </h3>
                <p>{step.copy}</p>
              </div>
            </li>
          ))}
        </ol>
      </section>

      <footer className="download-foot">
        <span>omni<span>toon</span></span>
        <button type="button" onClick={continueInBrowser}>
          Tidak sekarang, buka situs web
        </button>
      </footer>
    </main>
  );
}
