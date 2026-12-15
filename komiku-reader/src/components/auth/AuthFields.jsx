import { useState } from 'react';
import { AlertCircle, CheckCircle2, Eye, EyeOff, Loader2 } from 'lucide-react';

export function AuthField({
  id,
  label,
  icon: Icon,
  error,
  hint,
  action,
  children,
}) {
  return (
    <div className={`auth-field${error ? ' has-error' : ''}`}>
      <div className="auth-field-label">
        <label htmlFor={id}>{label}</label>
        {action}
      </div>
      <div className="auth-control">
        {Icon ? <Icon className="auth-control-icon" aria-hidden="true" /> : null}
        {children}
      </div>
      {error ? (
        <p className="auth-field-note is-error" id={`${id}-note`}>{error}</p>
      ) : hint ? (
        <p className="auth-field-note" id={`${id}-note`}>{hint}</p>
      ) : null}
    </div>
  );
}

export function PasswordField({
  id,
  label,
  value,
  onChange,
  autoComplete = 'current-password',
  placeholder = 'Kata sandi',
  error,
  hint,
  action,
  disabled = false,
}) {
  const [visible, setVisible] = useState(false);

  return (
    <AuthField
      id={id}
      label={label}
      icon={null}
      error={error}
      hint={hint}
      action={action}
    >
      <input
        id={id}
        type={visible ? 'text' : 'password'}
        value={value}
        onChange={onChange}
        autoComplete={autoComplete}
        placeholder={placeholder}
        disabled={disabled}
        aria-invalid={error ? 'true' : undefined}
        aria-describedby={error || hint ? `${id}-note` : undefined}
      />
      <button
        type="button"
        className="auth-reveal"
        onClick={() => setVisible((next) => !next)}
        aria-label={visible ? 'Sembunyikan kata sandi' : 'Tampilkan kata sandi'}
        aria-pressed={visible}
        tabIndex={-1}
      >
        {visible ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
      </button>
    </AuthField>
  );
}

export function AuthAlert({ tone = 'error', children }) {
  const Icon = tone === 'success' ? CheckCircle2 : AlertCircle;
  return (
    <div className={`auth-alert is-${tone}`} role={tone === 'error' ? 'alert' : 'status'}>
      <Icon aria-hidden="true" />
      <span>{children}</span>
    </div>
  );
}

export function AuthSubmit({ children, busy = false, disabled = false, type = 'submit', onClick }) {
  return (
    <button
      type={type}
      className="btn-primary auth-submit"
      disabled={disabled || busy}
      onClick={onClick}
    >
      {busy ? <Loader2 className="auth-spin" aria-hidden="true" /> : null}
      {children}
    </button>
  );
}

export function SetupNotice() {
  return (
    <div className="auth-setup" role="note">
      <strong>Login belum aktif di build ini.</strong>
      <p>
        Isi <code>VITE_SUPABASE_URL</code> dan <code>VITE_SUPABASE_PUBLISHABLE_KEY</code>,
        lalu build ulang. Panduan lengkap ada di <code>docs/SUPABASE.md</code>.
      </p>
    </div>
  );
}

export function Spinner() {
  return <Loader2 className="auth-spin" aria-hidden="true" />;
}
