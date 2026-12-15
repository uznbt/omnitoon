import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { UserRound } from 'lucide-react';
import AuthShell from '../components/auth/AuthShell';
import {
  AuthAlert,
  AuthField,
  AuthSubmit,
  PasswordField,
  SetupNotice,
} from '../components/auth/AuthFields';
import { useAuth } from '../lib/auth';
import { isValidUsername } from '../lib/supabase';

const USERNAME_ERROR = 'Username harus 3–24 karakter: huruf, angka, titik, garis bawah, atau tanda hubung.';

export default function Login() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const { user, loading, configured, signIn } = useAuth();

  const nextPath = useMemo(() => {
    const raw = searchParams.get('next') || '';
    return raw.startsWith('/') && !raw.startsWith('//') ? raw : '/akun';
  }, [searchParams]);

  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!loading && user) navigate(nextPath, { replace: true });
  }, [loading, user, navigate, nextPath]);

  async function handleSubmit(event) {
    event.preventDefault();
    setError('');

    if (!isValidUsername(username)) {
      setError(USERNAME_ERROR);
      return;
    }
    if (!password) {
      setError('Masukkan kata sandi.');
      return;
    }

    setBusy(true);
    try {
      await signIn(username, password);
      navigate(nextPath, { replace: true });
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy(false);
    }
  }

  const disabled = !configured || busy;

  return (
    <AuthShell>
      <div className="auth-card">
        <header className="auth-card-head">
          <p className="kicker">Masuk</p>
          <h1>Lanjutkan rak bacamu.</h1>
          <p>
            Cukup username dan kata sandi. Tanpa email, tanpa kode verifikasi.
            Bookmark, riwayat, dan pengaturan tetap tersimpan di akunmu.
          </p>
        </header>

        {!configured ? <SetupNotice /> : null}
        {error ? <AuthAlert>{error}</AuthAlert> : null}

        <form className="auth-form" onSubmit={handleSubmit} noValidate>
          <AuthField
            id="login-username"
            label="Username"
            icon={UserRound}
            hint="3–24 karakter. Tidak peka huruf besar/kecil."
          >
            <input
              id="login-username"
              type="text"
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              placeholder="pembaca_kamu"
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
          />

          <AuthSubmit busy={busy} disabled={disabled}>
            Masuk
          </AuthSubmit>
        </form>

        <div className="auth-card-foot">
          <span>Belum punya akun?</span>
          <Link to={`/daftar?next=${encodeURIComponent(nextPath)}`}>Daftar gratis</Link>
        </div>
      </div>

      <p className="auth-legal">
        Akun hanya memakai username. Kata sandi diproses dan di-hash oleh
        Supabase Auth; aplikasi tidak menyimpannya di perangkat.
      </p>
    </AuthShell>
  );
}
