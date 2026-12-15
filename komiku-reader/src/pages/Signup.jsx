import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { Mail, MailCheck, UserRound } from 'lucide-react';
import AuthShell from '../components/auth/AuthShell';
import {
  AuthAlert,
  AuthField,
  AuthSubmit,
  PasswordField,
  SetupNotice,
} from '../components/auth/AuthFields';
import { useAuth } from '../lib/auth';

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const USERNAME_PATTERN = /^[a-zA-Z0-9._-]+$/;
const RESEND_COOLDOWN_SECONDS = 60;

export default function Signup() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const {
    user,
    loading,
    configured,
    signUp,
    resendConfirmation,
  } = useAuth();

  const nextPath = useMemo(() => {
    const raw = searchParams.get('next') || '';
    return raw.startsWith('/') && !raw.startsWith('//') ? raw : '/akun';
  }, [searchParams]);

  const [username, setUsername] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [sent, setSent] = useState(false);
  const [cooldown, setCooldown] = useState(0);

  useEffect(() => {
    if (!loading && user) navigate(nextPath, { replace: true });
  }, [loading, user, navigate, nextPath]);

  useEffect(() => {
    if (cooldown <= 0) return undefined;
    const timer = setTimeout(() => setCooldown((value) => Math.max(0, value - 1)), 1000);
    return () => clearTimeout(timer);
  }, [cooldown]);

  async function handleSubmit(event) {
    event.preventDefault();
    setError('');
    setNotice('');

    const cleanUsername = username.trim();
    if (cleanUsername.length < 3 || cleanUsername.length > 24) {
      setError('Nama pengguna harus 3–24 karakter.');
      return;
    }
    if (!USERNAME_PATTERN.test(cleanUsername)) {
      setError('Nama pengguna hanya boleh huruf, angka, titik, garis bawah, atau tanda hubung.');
      return;
    }
    if (!EMAIL_PATTERN.test(email.trim())) {
      setError('Masukkan alamat email yang valid.');
      return;
    }
    if (password.length < 8) {
      setError('Kata sandi minimal 8 karakter.');
      return;
    }
    if (password !== confirm) {
      setError('Konfirmasi kata sandi belum sama.');
      return;
    }

    setBusy('signup');
    try {
      const result = await signUp({
        email,
        password,
        username: cleanUsername,
      });

      if (result.alreadyRegistered) {
        setError('Email ini sudah terdaftar. Coba masuk dengan kata sandi atau kode email.');
        return;
      }
      if (result.needsConfirmation) {
        setSent(true);
        setCooldown(RESEND_COOLDOWN_SECONDS);
        return;
      }
      navigate(nextPath, { replace: true });
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy('');
    }
  }

  async function resend() {
    setError('');
    setNotice('');
    setBusy('resend');
    try {
      await resendConfirmation(email);
      setCooldown(RESEND_COOLDOWN_SECONDS);
      setNotice('Email konfirmasi dikirim ulang. Cek kotak masuk dan folder spam.');
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy('');
    }
  }

  const disabled = !configured || Boolean(busy);

  return (
    <AuthShell>
      <div className="auth-card">
        {sent ? (
          <>
            <div className="auth-sent-icon" aria-hidden="true">
              <MailCheck />
            </div>
            <header className="auth-card-head">
              <p className="kicker">Satu langkah lagi</p>
              <h1>Cek emailmu.</h1>
              <p>
                Tautan konfirmasi dikirim ke <strong>{email.trim()}</strong>.
                Buka tautan itu, lalu masuk kembali ke Omnitoon.
              </p>
            </header>

            {notice ? <AuthAlert tone="success">{notice}</AuthAlert> : null}
            {error ? <AuthAlert>{error}</AuthAlert> : null}

            <div className="auth-form">
              <button
                type="button"
                className="btn-secondary auth-submit"
                onClick={resend}
                disabled={disabled || cooldown > 0}
              >
                {cooldown > 0 ? `Kirim ulang dalam ${cooldown} detik` : 'Kirim ulang email'}
              </button>
              <Link to={`/masuk?next=${encodeURIComponent(nextPath)}`} className="btn-primary auth-submit">
                Sudah dikonfirmasi, masuk
              </Link>
            </div>

            <p className="auth-form-note">
              Di aplikasi Android, buka tautan konfirmasi lewat browser, lalu
              kembali ke aplikasi untuk masuk. Kalau email tidak datang, cek
              folder spam atau kirim ulang setelah satu menit.
            </p>
          </>
        ) : (
          <>
            <header className="auth-card-head">
              <p className="kicker">Daftar</p>
              <h1>Buat akun Omnitoon.</h1>
              <p>
                Gratis. Bookmark, riwayat, dan pengaturan akan disinkronkan ke
                perangkat lain setelah masuk.
              </p>
            </header>

            {!configured ? <SetupNotice /> : null}
            {error ? <AuthAlert>{error}</AuthAlert> : null}

            <form className="auth-form" onSubmit={handleSubmit} noValidate>
              <AuthField
                id="signup-username"
                label="Nama pengguna"
                icon={UserRound}
                hint="3–24 karakter. Muncul di halaman akun."
              >
                <input
                  id="signup-username"
                  type="text"
                  value={username}
                  onChange={(event) => setUsername(event.target.value)}
                  autoComplete="username"
                  placeholder="pembaca_kamu"
                  maxLength={24}
                  disabled={disabled}
                />
              </AuthField>

              <AuthField id="signup-email" label="Email" icon={Mail}>
                <input
                  id="signup-email"
                  type="email"
                  value={email}
                  onChange={(event) => setEmail(event.target.value)}
                  autoComplete="email"
                  inputMode="email"
                  placeholder="nama@email.com"
                  disabled={disabled}
                />
              </AuthField>

              <PasswordField
                id="signup-password"
                label="Kata sandi"
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                autoComplete="new-password"
                placeholder="Minimal 8 karakter"
                hint="Gunakan minimal 8 karakter."
                disabled={disabled}
              />

              <PasswordField
                id="signup-confirm"
                label="Ulangi kata sandi"
                value={confirm}
                onChange={(event) => setConfirm(event.target.value)}
                autoComplete="new-password"
                placeholder="Ketik ulang kata sandi"
                disabled={disabled}
              />

              <AuthSubmit busy={busy === 'signup'} disabled={disabled}>
                Buat akun
              </AuthSubmit>
            </form>

            <p className="auth-form-note">
              Data akun disimpan di Supabase. Kata sandi dienkripsi oleh
              Supabase Auth; aplikasi tidak pernah menyimpannya.
            </p>

            <div className="auth-card-foot">
              <span>Sudah punya akun?</span>
              <Link to={`/masuk?next=${encodeURIComponent(nextPath)}`}>Masuk</Link>
            </div>
          </>
        )}
      </div>

      <p className="auth-legal">
        Katalog manga tetap di perangkat. Yang disinkronkan hanya bookmark,
        riwayat baca, chapter terbaca, dan pengaturan.
      </p>
    </AuthShell>
  );
}
