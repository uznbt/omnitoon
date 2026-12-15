import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { AlertCircle, UserRound } from 'lucide-react';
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

export default function Signup() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const {
    user,
    loading,
    configured,
    signUp,
  } = useAuth();

  const nextPath = useMemo(() => {
    const raw = searchParams.get('next') || '';
    return raw.startsWith('/') && !raw.startsWith('//') ? raw : '/akun';
  }, [searchParams]);

  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [setupIssue, setSetupIssue] = useState(false);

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
    if (password.length < 8) {
      setError('Kata sandi minimal 8 karakter.');
      return;
    }
    if (password !== confirm) {
      setError('Konfirmasi kata sandi belum sama.');
      return;
    }

    setBusy(true);
    try {
      const result = await signUp({ username, password });

      if (result.alreadyRegistered) {
        setError('Username ini sudah dipakai. Coba masuk.');
        return;
      }
      if (result.needsConfirmation) {
        setSetupIssue(true);
        return;
      }
      navigate(`/akun?welcome=1`, { replace: true });
    } catch (submitError) {
      setError(submitError.message);
    } finally {
      setBusy(false);
    }
  }

  const disabled = !configured || busy;

  if (setupIssue) {
    return (
      <AuthShell>
        <div className="auth-card">
          <div className="auth-sent-icon is-warning" aria-hidden="true">
            <AlertCircle />
          </div>
          <header className="auth-card-head">
            <p className="kicker">Konfigurasi</p>
            <h1>Konfirmasi email masih aktif.</h1>
            <p>
              Supabase membuat akun ini, tetapi belum mengaktifkannya karena
              opsi <strong>Confirm email</strong> menyala. Mode username tidak
              memakai email sungguhan, jadi konfirmasi lewat email tidak akan
              pernah sampai.
            </p>
          </header>

          <ol className="auth-setup-steps">
            <li>Buka Supabase Dashboard → <strong>Authentication</strong> → <strong>Users</strong>.</li>
            <li>Cari akun username yang barusan dibuat. Hapus, atau konfirmasi manual.</li>
            <li>Buka <strong>Authentication → Providers → Email</strong>, lalu matikan <strong>Confirm email</strong>.</li>
            <li>Kembali ke Omnitoon dan daftar lagi.</li>
          </ol>

          <div className="auth-form">
            <Link to={`/masuk?next=${encodeURIComponent(nextPath)}`} className="btn-primary auth-submit">
              Ke halaman masuk
            </Link>
          </div>
        </div>

        <p className="auth-legal">
          Ini hanya perlu diatur sekali saat menyiapkan project Supabase.
        </p>
      </AuthShell>
    );
  }

  return (
    <AuthShell>
      <div className="auth-card">
        <header className="auth-card-head">
          <p className="kicker">Daftar</p>
          <h1>Buat akun Omnitoon.</h1>
          <p>
            Tanpa email. Cukup username dan kata sandi. Bookmark, riwayat, dan
            pengaturan akan disinkronkan setelah masuk.
          </p>
        </header>

        {!configured ? <SetupNotice /> : null}
        {error ? <AuthAlert>{error}</AuthAlert> : null}

        <form className="auth-form" onSubmit={handleSubmit} noValidate>
          <AuthField
            id="signup-username"
            label="Username"
            icon={UserRound}
            hint="3–24 karakter. Huruf besar/kecil dianggap sama."
          >
            <input
              id="signup-username"
              type="text"
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              autoComplete="username"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              placeholder="pembaca_kamu"
              maxLength={24}
              disabled={disabled}
              aria-invalid={error ? 'true' : undefined}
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

          <AuthSubmit busy={busy} disabled={disabled}>
            Buat akun
          </AuthSubmit>
        </form>

        <p className="auth-form-note">
          Tidak ada pemulihan kata sandi lewat email. Simpan kata sandi
          baik-baik; kata sandi masih bisa diganti selama kamu masuk.
        </p>

        <div className="auth-card-foot">
          <span>Sudah punya akun?</span>
          <Link to={`/masuk?next=${encodeURIComponent(nextPath)}`}>Masuk</Link>
        </div>
      </div>

      <p className="auth-legal">
        Username dipakai untuk masuk. Kata sandi di-hash oleh Supabase Auth dan
        tidak pernah disimpan di perangkat ini.
      </p>
    </AuthShell>
  );
}
