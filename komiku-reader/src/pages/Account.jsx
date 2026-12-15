import { useEffect, useMemo, useState } from 'react';
import { Link, Navigate, useNavigate, useSearchParams } from 'react-router-dom';
import {
  Cloud,
  KeyRound,
  LogOut,
  MailCheck,
  RefreshCw,
  ShieldCheck,
  UserRound,
} from 'lucide-react';
import { useAuth } from '../lib/auth';
import { useSync } from '../lib/SyncProvider';
import { SetupNotice } from '../components/auth/AuthFields';

const PHASE_LABEL = {
  idle: 'Siap',
  syncing: 'Menyinkronkan…',
  synced: 'Tersinkron',
  offline: 'Menunggu koneksi',
  error: 'Perlu perhatian',
};

function formatRelative(timestamp) {
  if (!timestamp) return 'Belum pernah';
  const diff = Math.max(0, Date.now() - timestamp);
  if (diff < 60_000) return 'Baru saja';
  const minutes = Math.floor(diff / 60_000);
  if (minutes < 60) return `${minutes} menit lalu`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} jam lalu`;
  return new Date(timestamp).toLocaleDateString('id-ID', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
  });
}

export default function Account() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const {
    user,
    loading,
    configured,
    displayName,
    initial,
    signOut,
    updatePassword,
  } = useAuth();
  const sync = useSync();

  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState(
    searchParams.get('welcome') === '1' ? 'Akun dibuat. Data lokalmu mulai disinkronkan.' : '',
  );
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [, setTick] = useState(0);

  useEffect(() => {
    const timer = setInterval(() => setTick((value) => value + 1), 30_000);
    return () => clearInterval(timer);
  }, []);

  const memberSince = useMemo(() => {
    if (!user?.created_at) return '—';
    return new Date(user.created_at).toLocaleDateString('id-ID', {
      day: 'numeric',
      month: 'long',
      year: 'numeric',
    });
  }, [user?.created_at]);

  if (!configured) {
    return (
      <main className="account-page">
        <div className="account-card account-setup-card">
          <p className="kicker">Akun</p>
          <h1 className="page-title">Login belum dikonfigurasi</h1>
          <SetupNotice />
          <p className="account-muted">
            Reader tetap bisa dipakai tanpa akun. Setelah kredensial Supabase
            diisi dan build ulang, halaman masuk dan sinkronisasi akan aktif.
          </p>
          <Link to="/" className="btn-primary">Kembali ke beranda</Link>
        </div>
      </main>
    );
  }

  if (loading) {
    return (
      <main className="account-page" aria-busy="true">
        <div className="account-card account-setup-card">
          <p className="account-muted">Memeriksa sesi…</p>
        </div>
      </main>
    );
  }

  if (!user) {
    return <Navigate to="/masuk?next=/akun" replace />;
  }

  const syncing = sync.phase === 'syncing';

  async function handleSync() {
    setError('');
    setNotice('');
    await sync.syncNow();
  }

  async function handleLogout() {
    setError('');
    if (sync.pending > 0) {
      const ok = window.confirm(
        `${sync.pending} perubahan belum terkirim. Keluar sekarang? Data tetap tersimpan di perangkat dan dikirim saat kamu masuk lagi.`,
      );
      if (!ok) return;
    }

    setBusy('logout');
    try {
      // Jangan menahan logout kalau jaringan lambat. Sisa perubahan tetap di
      // perangkat dan akan dikirim saat akun ini masuk lagi.
      await Promise.race([
        sync.syncNow(),
        new Promise((resolve) => setTimeout(resolve, 5000)),
      ]);
      await signOut();
      navigate('/', { replace: true });
    } catch (logoutError) {
      setError(logoutError.message);
    } finally {
      setBusy('');
    }
  }

  async function handlePassword(event) {
    event.preventDefault();
    setError('');
    setNotice('');

    if (password.length < 8) {
      setError('Kata sandi minimal 8 karakter.');
      return;
    }
    if (password !== confirm) {
      setError('Konfirmasi kata sandi belum sama.');
      return;
    }

    setBusy('password');
    try {
      await updatePassword(password);
      setPassword('');
      setConfirm('');
      setPasswordOpen(false);
      setNotice('Kata sandi diperbarui. Gunakan kata sandi baru saat masuk berikutnya.');
    } catch (passwordError) {
      setError(passwordError.message);
    } finally {
      setBusy('');
    }
  }

  return (
    <main className="account-page">
      <header className="account-head">
        <div>
          <p className="kicker">Akun</p>
          <h1 className="page-title">Profil & sinkronisasi</h1>
          <p className="page-lede">
            Atur akun, pantau sinkronisasi, dan ubah kata sandi. Katalog manga
            tetap disimpan di perangkat ini.
          </p>
        </div>
        <Link to="/bookmark" className="btn-secondary">Buka koleksi</Link>
      </header>

      {notice ? (
        <div className="account-alert is-success" role="status">
          <MailCheck aria-hidden="true" />
          <span>{notice}</span>
        </div>
      ) : null}
      {error ? (
        <div className="account-alert is-error" role="alert">
          <span>{error}</span>
        </div>
      ) : null}

      <div className="account-grid">
        <aside className="account-card account-profile">
          <div className="account-avatar" aria-hidden="true">{initial}</div>
          <h2>{displayName}</h2>
          <p className="account-email">{user.email}</p>
          <span className={`account-badge${user.email_confirmed_at ? ' is-ok' : ''}`}>
            {user.email_confirmed_at ? 'Email terverifikasi' : 'Email belum diverifikasi'}
          </span>

          <dl className="account-facts">
            <div>
              <dt>Anggota sejak</dt>
              <dd>{memberSince}</dd>
            </div>
            <div>
              <dt>Perangkat ini</dt>
              <dd>{sync.deviceId ? sync.deviceId.slice(0, 8) : '—'}</dd>
            </div>
          </dl>

          <button
            type="button"
            className="btn-secondary account-wide"
            onClick={handleLogout}
            disabled={busy === 'logout'}
          >
            <LogOut aria-hidden="true" />
            {busy === 'logout' ? 'Menyimpan…' : 'Keluar'}
          </button>
          <p className="account-fine">
            Hanya perangkat ini yang keluar. Sesi di HP lain tetap aktif dan data
            lokal tidak dihapus.
          </p>
        </aside>

        <div className="account-column">
          <section className="account-card" aria-labelledby="account-sync">
            <header className="account-card-head">
              <div>
                <p className="kicker">Sinkronisasi</p>
                <h2 id="account-sync">Data akun</h2>
              </div>
              <span className={`account-status is-${sync.phase}`}>
                <span className="account-dot" aria-hidden="true" />
                {PHASE_LABEL[sync.phase] || 'Siap'}
              </span>
            </header>

            <div className="account-stats">
              <div>
                <strong>{sync.summary.bookmarks}</strong>
                <span>Bookmark</span>
              </div>
              <div>
                <strong>{sync.summary.history}</strong>
                <span>Riwayat</span>
              </div>
              <div>
                <strong>{sync.summary.chapters}</strong>
                <span>Chapter terbaca</span>
              </div>
            </div>

            <div className="account-sync-meta">
              <p>
                <Cloud aria-hidden="true" />
                Terakhir sync: <strong>{formatRelative(sync.lastSyncAt)}</strong>
              </p>
              {sync.pending > 0 ? (
                <p className="is-pending">{sync.pending} perubahan menunggu dikirim</p>
              ) : (
                <p>Semua perubahan lokal sudah terkirim.</p>
              )}
              {sync.error ? <p className="is-error">{sync.error}</p> : null}
            </div>

            <button
              type="button"
              className="btn-primary"
              onClick={handleSync}
              disabled={syncing}
            >
              <RefreshCw className={syncing ? 'auth-spin' : undefined} aria-hidden="true" />
              {syncing ? 'Menyinkronkan…' : 'Sinkronkan sekarang'}
            </button>
          </section>

          <section className="account-card" aria-labelledby="account-security">
            <header className="account-card-head">
              <div>
                <p className="kicker">Keamanan</p>
                <h2 id="account-security">Kata sandi</h2>
              </div>
              <span className="account-card-icon" aria-hidden="true"><ShieldCheck /></span>
            </header>

            {passwordOpen ? (
              <form className="account-form" onSubmit={handlePassword} noValidate>
                <label className="account-label" htmlFor="account-password">
                  Kata sandi baru
                  <input
                    id="account-password"
                    type="password"
                    className="account-input"
                    value={password}
                    onChange={(event) => setPassword(event.target.value)}
                    autoComplete="new-password"
                    placeholder="Minimal 8 karakter"
                    disabled={busy === 'password'}
                  />
                </label>
                <label className="account-label" htmlFor="account-confirm">
                  Ulangi kata sandi baru
                  <input
                    id="account-confirm"
                    type="password"
                    className="account-input"
                    value={confirm}
                    onChange={(event) => setConfirm(event.target.value)}
                    autoComplete="new-password"
                    placeholder="Ketik ulang"
                    disabled={busy === 'password'}
                  />
                </label>
                <div className="account-form-actions">
                  <button type="submit" className="btn-primary" disabled={busy === 'password'}>
                    <KeyRound aria-hidden="true" />
                    {busy === 'password' ? 'Menyimpan…' : 'Simpan kata sandi'}
                  </button>
                  <button
                    type="button"
                    className="btn-secondary"
                    onClick={() => {
                      setPasswordOpen(false);
                      setPassword('');
                      setConfirm('');
                    }}
                    disabled={busy === 'password'}
                  >
                    Batal
                  </button>
                </div>
              </form>
            ) : (
              <>
                <p className="account-muted">
                  Gunakan kata sandi yang kuat dan unik. Kalau akun ini dibuat
                  lewat kode email, kamu bisa mengatur kata sandi di sini.
                </p>
                <button
                  type="button"
                  className="btn-secondary"
                  onClick={() => setPasswordOpen(true)}
                >
                  <KeyRound aria-hidden="true" />
                  Ubah / atur kata sandi
                </button>
              </>
            )}
          </section>

          <section className="account-card" aria-labelledby="account-device">
            <header className="account-card-head">
              <div>
                <p className="kicker">Perangkat</p>
                <h2 id="account-device">Data lokal</h2>
              </div>
              <span className="account-card-icon" aria-hidden="true"><UserRound /></span>
            </header>
            <p className="account-muted">
              Bookmark dan riwayat tetap bisa dibaca tanpa internet. Perubahan
              disimpan lokal dulu, lalu dikirim ke akun saat online. File
              chapter offline tidak ikut disinkronkan.
            </p>
            <p className="account-fine">
              {sync.summary.settings} pengaturan ikut disinkronkan. Cache gambar,
              unduhan chapter, dan verifikasi umur tetap di perangkat ini.
            </p>
          </section>
        </div>
      </div>
    </main>
  );
}
