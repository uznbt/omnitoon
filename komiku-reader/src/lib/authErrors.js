const BY_CODE = {
  invalid_credentials: 'Username atau kata sandi salah.',
  email_not_confirmed: 'Akun belum aktif. Matikan konfirmasi email di Supabase, lalu aktifkan akun ini.',
  user_already_exists: 'Username sudah dipakai. Coba masuk.',
  email_exists: 'Username sudah dipakai. Coba masuk.',
  user_not_found: 'Akun tidak ditemukan.',
  weak_password: 'Kata sandi terlalu lemah. Gunakan minimal 8 karakter.',
  same_password: 'Kata sandi baru harus berbeda dari yang lama.',
  over_email_send_rate_limit: 'Terlalu banyak permintaan. Tunggu beberapa menit, lalu coba lagi.',
  over_request_rate_limit: 'Terlalu banyak percobaan. Tunggu sebentar, lalu coba lagi.',
  signup_disabled: 'Pendaftaran akun sedang dimatikan.',
  email_address_invalid: 'Username tidak valid untuk akun.',
  session_not_found: 'Sesi sudah berakhir. Silakan masuk lagi.',
  refresh_token_not_found: 'Sesi sudah berakhir. Silakan masuk lagi.',
};

const BY_PATTERN = [
  [/invalid login credentials/i, 'Username atau kata sandi salah.'],
  [/email not confirmed/i, 'Akun belum aktif. Matikan konfirmasi email di Supabase, lalu aktifkan akun ini.'],
  [/user already registered/i, 'Username sudah dipakai. Coba masuk.'],
  [/error sending (confirmation|email)|smtp/i, 'Konfirmasi email masih aktif di Supabase. Matikan opsi Confirm email di provider Email, lalu coba daftar lagi.'],
  [/password should be at least/i, 'Kata sandi terlalu pendek. Gunakan minimal 8 karakter.'],
  [/for security purposes/i, 'Tunggu sebentar sebelum mencoba lagi.'],
  [/rate limit/i, 'Terlalu banyak percobaan. Tunggu sebentar, lalu coba lagi.'],
  [/failed to fetch|networkerror|load failed|fetch failed/i, 'Tidak bisa menghubungi server. Periksa koneksi internet.'],
  [/signups not allowed/i, 'Pendaftaran akun sedang dimatikan.'],
  [/email address .* is invalid|unable to validate email address/i, 'Username tidak valid untuk akun.'],
];

export function authErrorMessage(error) {
  if (!error) return 'Terjadi kesalahan. Coba lagi.';

  const code = typeof error === 'object' ? error.code : '';
  if (code && BY_CODE[code]) return BY_CODE[code];

  const message = typeof error === 'string' ? error : (error.message || '');
  for (const [pattern, text] of BY_PATTERN) {
    if (pattern.test(message)) return text;
  }

  if (typeof console !== 'undefined') {
    console.error('Supabase auth error:', error);
  }
  return 'Terjadi kesalahan. Coba lagi sebentar lagi.';
}
