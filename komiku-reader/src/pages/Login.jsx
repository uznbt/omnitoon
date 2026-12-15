import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { KeyRound, Mail, MailCheck } from 'lucide-react';
import AuthShell from '../components/auth/AuthShell';
import {
  AuthAlert,
  AuthField,
  AuthSubmit,
  PasswordField,
  SetupNotice,
} from '../components/auth/AuthFields';
import { useAuth } from '../lib/auth';

const OTP_COOLDOWN_SECONDS = 60;
const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export default function Login() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const { user, loading, configured, signIn, sendOtp, verifyOtp } = useAuth();

  const nextPath = useMemo(() => {
    const raw = searchParams.get('next') || '';
    return raw.startsWith('/') && !raw.startsWith('//') ? raw : '/akun';
  }, [searchParams]);

  const [mode, setMode] = useState('password');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [otp, setOtp] = useState('');
  const [otpSent, setOtpSent] = useState(false);
  const [cooldown, setCooldown] = useState(0);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  useEffect(() => {
    if (!loading && user) navigate(nextPath, { replace: true });
  }, [loading, user, navigate, nextPath]);

  useEffect(() => {
    if (cooldown <= 0) return undefined;
    const timer = setTimeout(() => setCooldown((value) => Math.max(0, value - 1)), 1000);
    return () => clearTimeout(timer);
  }, [cooldown]);

  function switchMode(nextMode) {
    setMode(nextMode);
    setError('');
    setNotice('');
    if (nextMode === 'password') setOtpSent(false);
  }

  function resetOtp() {
    setOtpSent(false);
    setOtp('');
    setCooldown(0);
    setError('');
    setNotice('');
  }

  async function handlePasswordSubmit(event) {
    event.preventDefault();
    setError('');
    setNotice('');

    if (!EMAIL_PATTERN.test(email.trim())) {
      setError('Masukkan alamat email yang valid.');
      return;
    }
    if (!password) {
      setError('Masukkan kata sandi.');
      return;
    }

    setBusy('password');
    try {
      await signIn(email, password);
      navigate(nextPath, { replace: true });
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy('');
    }
  }

  async function requestOtp(event) {
    event?.preventDefault();
    setError('');
    setNotice('');

    if (!EMAIL_PATTERN.test(email.trim())) {
      setError('Masukkan alamat email yang valid.');
      return;
    }

    setBusy('otp-send');
    try {
      await sendOtp(email);
      setOtpSent(true);
      setOtp('');
      setCooldown(OTP_COOLDOWN_SECONDS);
      setNotice(`Kode 6 digit sudah dikirim ke ${email.trim()}.`);
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy('');
    }
  }

  async function handleOtpSubmit(event) {
    event.preventDefault();
    setError('');
    setNotice('');

    if (!/^\d{6}$/.test(otp.trim())) {
      setError('Masukkan 6 digit kode dari email.');
      return;
    }

    setBusy('otp-verify');
    try {
      await verifyOtp(email, otp);
      navigate(nextPath, { replace: true });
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
        <header className="auth-card-head">
          <p className="kicker">Masuk</p>
          <h1>Lanjutkan rak bacamu.</h1>
          <p>
            Bookmark, riwayat, dan pengaturan tersimpan di akunmu. Tanpa akun,
            semuanya tetap aman di perangkat ini.
          </p>
        </header>

        {!configured ? <SetupNotice /> : null}
        {notice ? <AuthAlert tone="success">{notice}</AuthAlert> : null}
        {error ? <AuthAlert>{error}</AuthAlert> : null}

        <div className="auth-tabs" role="tablist" aria-label="Cara masuk">
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'password'}
            className={`auth-tab${mode === 'password' ? ' is-active' : ''}`}
            onClick={() => switchMode('password')}
          >
            Kata sandi
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'otp'}
            className={`auth-tab${mode === 'otp' ? ' is-active' : ''}`}
            onClick={() => switchMode('otp')}
          >
            Kode email
          </button>
        </div>

        {mode === 'password' ? (
          <form className="auth-form" onSubmit={handlePasswordSubmit} noValidate>
            <AuthField id="login-email" label="Email" icon={Mail}>
              <input
                id="login-email"
                type="email"
                value={email}
                onChange={(event) => setEmail(event.target.value)}
                autoComplete="email"
                inputMode="email"
                placeholder="nama@email.com"
                disabled={disabled}
                aria-invalid={error ? 'true' : undefined}
              />
            </AuthField>

            <PasswordField
              id="login-password"
              label="Kata sandi"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete="current-password"
              placeholder="Kata sandi"
              disabled={disabled}
              action={(
                <button
                  type="button"
                  className="auth-inline-link"
                  onClick={() => switchMode('otp')}
                >
                  Lupa?
                </button>
              )}
            />

            <AuthSubmit busy={busy === 'password'} disabled={disabled}>
              Masuk
            </AuthSubmit>
          </form>
        ) : otpSent ? (
          <form className="auth-form" onSubmit={handleOtpSubmit} noValidate>
            <div className="auth-email-pill">
              <MailCheck aria-hidden="true" />
              <span>
                <strong>{email.trim()}</strong>
                <small>Kode dikirim ke email ini</small>
              </span>
              <button type="button" className="auth-inline-link" onClick={resetOtp}>
                Ganti
              </button>
            </div>

            <AuthField
              id="login-otp"
              label="Kode 6 digit"
              icon={KeyRound}
              hint="Cek kotak masuk dan folder spam. Kode berlaku beberapa menit."
            >
              <input
                id="login-otp"
                className="auth-otp"
                type="text"
                value={otp}
                onChange={(event) => setOtp(event.target.value.replace(/\D/g, '').slice(0, 6))}
                autoComplete="one-time-code"
                inputMode="numeric"
                pattern="[0-9]*"
                maxLength={6}
                placeholder="000000"
                autoFocus
                disabled={disabled}
                aria-invalid={error ? 'true' : undefined}
              />
            </AuthField>

            <AuthSubmit busy={busy === 'otp-verify'} disabled={disabled}>
              Masuk dengan kode
            </AuthSubmit>

            <button
              type="button"
              className="auth-resend"
              onClick={requestOtp}
              disabled={disabled || cooldown > 0}
            >
              {cooldown > 0 ? `Kirim ulang dalam ${cooldown} detik` : 'Kirim ulang kode'}
            </button>
          </form>
        ) : (
          <form className="auth-form" onSubmit={requestOtp} noValidate>
            <AuthField
              id="login-otp-email"
              label="Email"
              icon={Mail}
              hint="Kami kirim kode 6 digit. Tidak perlu kata sandi."
            >
              <input
                id="login-otp-email"
                type="email"
                value={email}
                onChange={(event) => setEmail(event.target.value)}
                autoComplete="email"
                inputMode="email"
                placeholder="nama@email.com"
                disabled={disabled}
                autoFocus
              />
            </AuthField>

            <AuthSubmit busy={busy === 'otp-send'} disabled={disabled}>
              Kirim kode
            </AuthSubmit>

            <p className="auth-form-note">
              Dengan kode email, akun baru dibuat otomatis kalau emailnya belum terdaftar.
            </p>
          </form>
        )}

        <div className="auth-card-foot">
          <span>Belum punya akun?</span>
          <Link to={`/daftar?next=${encodeURIComponent(nextPath)}`}>Daftar gratis</Link>
        </div>
      </div>

      <p className="auth-legal">
        Dengan masuk, kamu setuju data bookmark dan riwayat disimpan di akun
        Supabase-mu. Katalog manga tetap di perangkat.
      </p>
    </AuthShell>
  );
}
