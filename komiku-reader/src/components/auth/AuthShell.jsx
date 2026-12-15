import { Link } from 'react-router-dom';
import { ArrowLeft, ArrowRight, Cloud, ShieldCheck, WifiOff } from 'lucide-react';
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
            Bookmark, riwayat, dan pengaturan ikut pindah perangkat.
          </p>

          <ul className="auth-points">
            <li>
              <span className="auth-point-icon"><Cloud aria-hidden="true" /></span>
              <span>
                <strong>Sync otomatis</strong>
                Data lokal dikirim saat online.
              </span>
            </li>
            <li>
              <span className="auth-point-icon"><ShieldCheck aria-hidden="true" /></span>
              <span>
                <strong>Aman</strong>
                Data dilindungi RLS.
              </span>
            </li>
            <li>
              <span className="auth-point-icon"><WifiOff aria-hidden="true" /></span>
              <span>
                <strong>Offline</strong>
                Reader tetap jalan tanpa internet.
              </span>
            </li>
          </ul>
        </div>

        <div className="auth-aside-foot">
          <Link to="/" className="auth-back">Kembali ke beranda</Link>
          <span>Tanpa akun tetap bisa dipakai.</span>
        </div>
      </aside>

      <section className="auth-panel">
        <div className="auth-panel-inner">
          <div className="auth-mobile-bar">
            <Link to="/" className="auth-mobile-close" aria-label="Kembali ke beranda">
              <ArrowLeft aria-hidden="true" />
              <span>Kembali</span>
            </Link>
            <Link to="/" className="auth-mobile-brand" aria-label="Omnitoon, ke beranda">
              <BrandMark className="brand-o" />
              <span>mni<em>toon</em></span>
            </Link>
          </div>
          <div className="auth-content">{children}</div>
          <Link to="/" className="auth-mobile-skip">
            <span>Lanjut tanpa akun</span>
            <ArrowRight aria-hidden="true" />
          </Link>
        </div>
      </section>
    </main>
  );
}
