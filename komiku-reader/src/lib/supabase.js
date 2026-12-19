// Vite menanam nilai ini saat build. Publishable key memang dirancang untuk
// dikirim ke client; yang membatasi data adalah RLS di sisi Postgres.
const rawUrl = import.meta.env.VITE_SUPABASE_URL;
const rawKey =
  import.meta.env.VITE_SUPABASE_PUBLISHABLE_KEY
  || import.meta.env.VITE_SUPABASE_ANON_KEY;

// Terima Project URL apa adanya, termasuk kalau ada yang menempelkan endpoint
// REST/Auth dari dashboard. supabase-js butuh origin project saja.
const url = typeof rawUrl === 'string'
  ? rawUrl.trim()
    .replace(/\/+$/, '')
    .replace(/\/(rest|auth)\/v1$/i, '')
  : '';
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
  // terlihat aktif lalu gagal saat pengguna mencoba masuk.
  && !/PROJECT_REF|YOUR_|example\.supabase\.co|x{8,}/i.test(`${url} ${key}`),
);

export const SUPABASE_TABLE = 'user_sync_items';

// Akun ToonAmora tidak memakai email sungguhan. Supabase Auth tetap butuh
// identitas berbentuk email, jadi username dipetakan ke alamat internal ini.
// Alamat tersebut tidak pernah ditampilkan dan tidak untuk dikirimi pesan.
export const USERNAME_EMAIL_DOMAIN = 'users.toonamora.my.id';

const USERNAME_PATTERN = /^[a-z0-9](?!.*\.\.)[a-z0-9._-]{1,22}[a-z0-9]$/;

export function normalizeUsername(value) {
  return String(value ?? '').trim().toLowerCase();
}

export function isValidUsername(value) {
  return USERNAME_PATTERN.test(normalizeUsername(value));
}

export function usernameToEmail(value) {
  return `${normalizeUsername(value)}@${USERNAME_EMAIL_DOMAIN}`;
}

let supabaseClient = null;
let supabaseClientPromise = null;

export function getSupabase() {
  return supabaseClient;
}

// Muat @supabase/supabase-js terpisah dari bundel utama dan buat client hanya
// saat dibutuhkan (setelah paint pertama atau ketika pengguna menekan aksi
// akun), supaya pengunjung tamu tidak membayar biaya parse library ini.
export function ensureSupabase() {
  if (!isSupabaseConfigured) return Promise.resolve(null);
  if (supabaseClient) return Promise.resolve(supabaseClient);
  if (!supabaseClientPromise) {
    supabaseClientPromise = import('@supabase/supabase-js')
      .then(({ createClient }) => {
        if (!supabaseClient) {
          supabaseClient = createClient(url, key, {
            auth: {
              persistSession: true,
              autoRefreshToken: true,
              detectSessionInUrl: true,
              flowType: 'pkce',
              storageKey: 'toonamora_auth_v1',
            },
          });
        }
        return supabaseClient;
      })
      .catch((error) => {
        supabaseClientPromise = null;
        throw error;
      });
  }
  return supabaseClientPromise;
}
