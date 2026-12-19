import { Link } from 'react-router-dom';
import { ArrowLeft, ArrowRight } from 'lucide-react';
import Wordmark from '../Wordmark';
import '../../Auth.css';

export default function AuthShell({ children }) {
  return (
    <main className="auth-page">
      <div className="auth-glow" aria-hidden="true" />

      <section className="auth-panel">
        <div className="auth-panel-inner">
          <Link to="/" className="auth-brand" aria-label="ToonAmora, ke beranda">
            <span className="auth-brand-word">
              <Wordmark />
            </span>
          </Link>

          <div className="auth-mobile-bar">
            <Link to="/" className="auth-mobile-close" aria-label="Kembali ke beranda">
              <ArrowLeft aria-hidden="true" />
              <span>Kembali</span>
            </Link>
            <Link to="/" className="auth-mobile-brand" aria-label="ToonAmora, ke beranda">
              <span className="auth-mobile-brand-word">
                <Wordmark />
              </span>
            </Link>
          </div>

          <div className="auth-content">{children}</div>

          <Link to="/" className="auth-mobile-skip">
            <span>Lanjut tanpa akun</span>
            <ArrowRight aria-hidden="true" />
          </Link>
        </div>
      </section>

      <aside className="auth-showcase" aria-hidden="true">
        <img
          src="/assets/brand/auth-cover-wall.webp"
          alt=""
          width="1362"
          height="1320"
          decoding="async"
          fetchPriority="high"
        />
      </aside>
    </main>
  );
}
