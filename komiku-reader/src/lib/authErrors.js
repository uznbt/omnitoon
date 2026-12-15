const BY_CODE = {
  invalid_credentials: 'Email atau kata sandi salah.',
  email_not_confirmed: 'Email belum dikonfirmasi. Buka tautan di email, lalu coba masuk lagi.',
  user_already_exists: 'Email ini sudah terdaftar. Coba masuk.',
  user_not_found: 'Akun dengan email itu tidak ditemukan.',
  weak_password: 'Kata sandi terlalu lemah. Gunakan minimal 8 karakter.',
  same_password: 'Kata sandi baru harus berbeda dari yang lama.',
  otp_expired: 'Kode sudah kedaluwarsa. Minta kode baru.',
  over_email_send_rate_limit: 'Terlalu banyak email dikirim. Tunggu beberapa menit, lalu coba lagi.',
  over_request_rate_limit: 'Terlalu banyak percobaan. Tunggu sebentar, lalu coba lagi.',
  signup_disabled: 'Pendaftaran akun sedang dimatikan.',
  email_address_invalid: 'Format email tidak valid.',
  email_address_not_authorized: 'Email itu tidak diizinkan untuk mendaftar.',
  session_not_found: 'Sesi sudah berakhir. Silakan masuk lagi.',
  refresh_token_not_found: 'Sesi sudah berakhir. Silakan masuk lagi.',
};

const BY_PATTERN = [
  [/invalid login credentials/i, 'Email atau kata sandi salah.'],
  [/email not confirmed/i, 'Email belum dikonfirmasi. Buka tautan di email, lalu coba masuk lagi.'],
  [/user already registered/i, 'Email ini sudah terdaftar. Coba masuk.'],
  [/password should be at least/i, 'Kata sandi terlalu pendek. Gunakan minimal 8 karakter.'],
  [/token has expired or is invalid/i, 'Kode salah atau sudah kedaluwarsa.'],
  [/for security purposes/i, 'Tunggu sebentar sebelum meminta kode lagi.'],
  [/rate limit/i, 'Terlalu banyak percobaan. Tunggu sebentar, lalu coba lagi.'],
  [/failed to fetch|networkerror|load failed|fetch failed/i, 'Tidak bisa menghubungi server. Periksa koneksi internet.'],
  [/signups not allowed/i, 'Pendaftaran akun sedang dimatikan.'],
  [/email address .* is invalid/i, 'Format email tidak valid.'],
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
