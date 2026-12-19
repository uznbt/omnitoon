import { useState, useEffect } from 'react';
import { Link } from 'react-router-dom';
import { Download } from 'lucide-react';
import { isLocalServer, isMobileBrowser } from '../lib/mobileApp';

export default function AgeGate() {
  const [isOpen, setIsOpen] = useState(false);
  const [offerApp] = useState(() => isLocalServer() && isMobileBrowser());
  const [age, setAge] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    const verified = localStorage.getItem('komiku_age_verified');
    if (!verified) {
      setIsOpen(true);
      document.body.style.overflow = 'hidden';
    }

    return () => {
      document.body.style.overflow = '';
    };
  }, []);

  const handleSubmit = (e) => {
    e.preventDefault();
    const ageNum = parseInt(age, 10);
    if (!ageNum || ageNum < 5 || ageNum > 100) {
      setError('Masukkan umur antara 5 dan 100 tahun.');
      return;
    }

    setError('');
    localStorage.setItem('komiku_age_verified', 'true');
    localStorage.setItem('komiku_user_age', ageNum.toString());

    if (ageNum < 18) {
      const strictFilter = ["harem", "ecchi", "adult", "smut", "doujinshi", "gore", "yaoi", "yuri", "mature", "seinen", "hentai"];
      let stored = [];
      try {
        const parsed = JSON.parse(localStorage.getItem('hidden_genres') || '[]');
        if (Array.isArray(parsed)) stored = parsed;
      } catch (e) {}
      localStorage.setItem('hidden_genres', JSON.stringify([...new Set([...stored, ...strictFilter])]));
    } else {
      const defaultFilter = ["harem", "ecchi", "adult", "smut", "doujinshi", "gore", "yaoi", "yuri", "hentai", "mature"];
      if (!localStorage.getItem('hidden_genres')) {
        localStorage.setItem('hidden_genres', JSON.stringify(defaultFilter));
      }
    }

    window.dispatchEvent(new Event('toonamora:settings'));
    setIsOpen(false);
    document.body.style.overflow = '';
    sessionStorage.clear();
    window.location.reload();
  };

  if (!isOpen) return null;

  return (
    <div className="age-gate" role="dialog" aria-modal="true" aria-labelledby="age-gate-title">
      <div className="age-gate-grid">
        <div>
          <p className="kicker">ToonAmora / Konfirmasi</p>
          <h1 id="age-gate-title" className="age-gate-display">
            Umur<span>.</span>
          </h1>
          <p className="age-gate-lede">
            Sebagian judul punya batasan umur. Kami menanyakan umur sekali saja untuk menyesuaikan filter konten sebelum kamu mulai membaca.
          </p>
        </div>

        <div>
          <form onSubmit={handleSubmit} className="age-gate-form">
            <p className="kicker">Satu langkah</p>
            <label htmlFor="age-gate-input" className="mt-3 block text-sm font-bold text-slate-100">
              Berapa umurmu?
            </label>
            <input
              id="age-gate-input"
              type="number"
              inputMode="numeric"
              autoComplete="off"
              value={age}
              onChange={(e) => {
                setAge(e.target.value);
                if (error) setError('');
              }}
              placeholder="18"
              min="5"
              max="100"
              aria-describedby="age-gate-help"
              aria-invalid={Boolean(error)}
              required
            />
            <p id="age-gate-help" className="mt-2 text-[11px] leading-relaxed text-slate-500">
              Masukkan angka 5–100. Di bawah 18, genre sensitif otomatis disembunyikan.
            </p>

            {error && (
              <p role="alert" className="mt-4 border-l-2 border-red-500 bg-red-500/10 px-3 py-2 text-xs text-red-300">
                {error}
              </p>
            )}

            <button type="submit" disabled={!age} className="btn-primary mt-6 w-full disabled:cursor-not-allowed disabled:opacity-30">
              Mulai membaca
            </button>
          </form>

          <p className="mt-5 max-w-[42ch] text-[11px] leading-relaxed text-slate-500">
            Bisa diubah kapan saja lewat Pengaturan. Tidak ada data umur yang dikirim ke server.
          </p>

          {offerApp && (
            <div className="age-gate-app">
              <div>
                <p className="kicker">Aplikasi Android</p>
                <p className="age-gate-app-copy">
                  Buka ToonAmora tanpa browser. APK diunduh langsung dari server ini.
                </p>
              </div>
              <Link to="/download" className="btn-secondary age-gate-app-btn">
                <Download className="h-4 w-4" aria-hidden="true" />
                Unduh APK
              </Link>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
