import { createClient } from '@supabase/supabase-js';

// Vite menanam nilai ini saat build. Publishable key memang dirancang untuk
// dikirim ke client; yang membatasi data adalah RLS di sisi Postgres.
const rawUrl = import.meta.env.VITE_SUPABASE_URL;
const rawKey =
  import.meta.env.VITE_SUPABASE_PUBLISHABLE_KEY
  || import.meta.env.VITE_SUPABASE_ANON_KEY;

const url = typeof rawUrl === 'string' ? rawUrl.trim().replace(/\/+$/, '') : '';
const key = typeof rawKey === 'string' ? rawKey.trim() : '';

function jwtRole(value) {
  const parts = value.split('.');
  if (parts.length !== 3) return '';
  try {
    const base64 = parts[1].replace(/-/g, '+').replace(/_/g, '/');
    const padded = base64.padEnd(Math.ceil(base64.length / 4) * 4, '=');
    const payload = JSON.parse(atob(padded));
    return typeof payload?.role === 'string' ? payload.role : '';
  } catch {
    return '';
  }
}

// Jangan pernah mengirim secret/service key ke client. Publishable key baru
// berawalan `sb_publishable_`; anon key lama berbentuk JWT dengan role anon.
const looksLikeSecret = /^sb_secret_/i.test(key) || jwtRole(key) === 'service_role';

if (looksLikeSecret && typeof console !== 'undefined') {
  console.error(
    'VITE_SUPABASE_PUBLISHABLE_KEY berisi secret/service key. '
    + 'Ganti dengan publishable atau anon key; login dinonaktifkan.',
  );
}

export const isSupabaseConfigured = Boolean(
  url
  && key
  && !looksLikeSecret
  && /^https?:\/\//i.test(url)
  // Tolak placeholder dari .env.example supaya build yang belum diisi tidak
  // terlihat aktif lalu gagal saat minta kode email.
  && !/PROJECT_REF|YOUR_|example\.supabase\.co|x{8,}/i.test(`${url} ${key}`),
);

export const SUPABASE_TABLE = 'user_sync_items';

export const supabase = isSupabaseConfigured
  ? createClient(url, key, {
      auth: {
        persistSession: true,
        autoRefreshToken: true,
        detectSessionInUrl: true,
        flowType: 'pkce',
        storageKey: 'omnitoon_auth_v1',
      },
    })
  : null;

export function authRedirectUrl(path = '/akun') {
  if (typeof window === 'undefined') return path;
  return `${window.location.origin}${path}`;
}
