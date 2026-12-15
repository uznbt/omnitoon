import { Link } from 'react-router-dom';
import { Cloud, ShieldCheck, WifiOff } from 'lucide-react';
import BrandMark from '../BrandMark';

export default function AuthShell({ children }) {
  return (
    <main className="auth-page">
      <div className="auth-glow" aria-hidden="true" />

      <aside className="auth-aside">
        <Link to="/" className="auth-brand" aria-label="Omnitoon, ke beranda">
          <BrandMark className="brand-o" />
          <span className="auth-brand-word">mni<em>toon</em></span>
        </Link>

        <div className="auth-pitch">
          <p className="kicker">Akun Omnitoon</p>
          <h1>Baca di mana saja. Lanjut di mana pun.</h1>
          <p className="auth-lede">
            Bookmark, riwayat, dan pengaturan ikut pindah perangkat. Katalog tetap
            tersimpan di perangkat, jadi membaca tidak menunggu internet.
          </p>

          <ul className="auth-points">
            <li>
              <span className="auth-point-icon"><Cloud aria-hidden="true" /></span>
              <span>
                <strong>Sync tanpa menunggu</strong>
                Perubahan disimpan lokal dulu, lalu dikirim saat online.
              </span>
            </li>
            <li>
              <span className="auth-point-icon"><ShieldCheck aria-hidden="true" /></span>
              <span>
                <strong>Hanya milikmu</strong>
                Setiap baris dilindungi RLS. Akun lain tidak bisa membacanya.
              </span>
            </li>
            <li>
              <span className="auth-point-icon"><WifiOff aria-hidden="true" /></span>
              <span>
                <strong>Tetap bisa dibaca offline</strong>
                Tanpa internet, reader dan data lokal tetap jalan seperti biasa.
              </span>
            </li>
          </ul>
        </div>

        <div className="auth-aside-foot">
          <Link to="/" className="auth-back">Kembali ke beranda</Link>
          <span>Tanpa akun pun reader tetap bisa dipakai.</span>
        </div>
      </aside>

      <section className="auth-panel">
        <div className="auth-panel-inner">
          <Link to="/" className="auth-mobile-brand" aria-label="Omnitoon, ke beranda">
            <BrandMark className="brand-o" />
            <span>mni<em>toon</em></span>
          </Link>
          {children}
        </div>
      </section>
    </main>
  );
}
