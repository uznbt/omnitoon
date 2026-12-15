# Akun & sinkronisasi Supabase

Omnitoon tetap reader lokal-first. Tanpa akun, tanpa internet, dan tanpa
konfigurasi Supabase, aplikasi berjalan seperti biasa. Supabase hanya dipakai
untuk akun dan data pengguna:

| Collection | Isi |
| --- | --- |
| `bookmarks` | Satu baris per judul yang disimpan |
| `history` | Riwayat baca terakhir per judul, termasuk progress |
| `read` | Chapter yang pernah dibuka, per judul |
| `settings` | Tema, umur, filter genre, rekomendasi, retensi unduhan, autoscroll, preferensi notifikasi |

Yang **tidak** disinkronkan: katalog `play.db.omz`, file chapter offline, cache
gambar, posisi baca per halaman, verifikasi umur perangkat, status tunnel, dan
`local_blocked_slugs`.

## 1. Buat project Supabase

1. Buat project di <https://supabase.com/dashboard>.
2. Buka **SQL Editor**.
3. Salin seluruh isi `supabase/migrations/202612150001_user_sync.sql`, tempel,
   lalu jalankan. Ulangi file yang sama saat migrasi berubah; perintahnya
   idempotent.
4. Buka **Project Settings → API** dan catat:
   - Project URL, contoh `https://abcdefgh.supabase.co`
   - **Publishable key** (`sb_publishable_...`) atau anon key lama

Jangan memakai `service_role`/secret key di aplikasi. Key itu melewati RLS dan
tidak boleh masuk ke frontend, APK, atau repository.

## 2. Atur autentikasi email

Buka **Authentication → Providers → Email**. Aktifkan Email. Ada dua jalur
masuk yang didukung aplikasi:

### Jalur A — kode email (disarankan untuk HP)

Halaman `/masuk` tab **Kode email** meminta kode 6 digit. Supabase harus
mengirim token, bukan hanya magic link. Buka **Authentication → Email
Templates → Magic Link** dan pastikan isinya memuat `{{ .Token }}`, misalnya:

```html
<h2>Kode masuk Omnitoon</h2>
<p>Masukkan kode ini di aplikasi:</p>
<p style="font-size: 28px; letter-spacing: 6px;"><strong>{{ .Token }}</strong></p>
<p>Kode ini berlaku sebentar. Abaikan email ini kalau kamu tidak meminta kode.</p>
```

Jalur ini tidak membutuhkan deep link atau redirect, sehingga cocok untuk
Android WebView. Verifikasi OTP juga menandai email sebagai terkonfirmasi.

### Jalur B — email + kata sandi

Halaman `/daftar` membuat akun dengan kata sandi. Kalau **Confirm email**
menyala, pengguna harus membuka tautan konfirmasi sebelum bisa masuk. Tautan
konfirmasi membuka browser, bukan aplikasi Android, jadi ada dua pilihan:

- **Disarankan untuk build aplikasi:** matikan **Confirm email** selama masa
  pengembangan, atau
- biarkan menyala dan arahkan pengguna memakai tab **Kode email**; akun yang
  dibuat lewat OTP langsung terkonfirmasi.

Untuk pengembangan web, isi **Authentication → URL Configuration**:

- Site URL: `http://localhost:5173`
- Redirect URLs:
  - `http://localhost:5173/akun`
  - `http://127.0.0.1:47821/akun` (shell desktop/Android Omnitoon)
  - URL produksi web, kalau ada

Tautan email tidak bisa membuka aplikasi Android secara langsung. Itu sebabnya
OTP menjadi jalur utama di perangkat.

## 3. Isi kredensial saat build

Untuk build lokal:

```bash
cd komiku-reader
cp .env.example .env.local
# edit .env.local
npm run build
```

Untuk rilis lewat GitHub Actions, buka **Settings → Secrets and variables →
Actions → Variables** dan tambahkan:

| Variable | Nilai |
| --- | --- |
| `VITE_SUPABASE_URL` | Project URL |
| `VITE_SUPABASE_PUBLISHABLE_KEY` | Publishable/anon key |

Workflow release membaca kedua variable itu saat build Android, Linux, macOS,
dan Windows. Kalau variable belum diisi, build tetap berhasil dan halaman login
menampilkan catatan "Login belum aktif di build ini".

## 4. Cara kerja sinkronisasi

- Data selalu ditulis ke `localStorage` lebih dulu. Reader tidak menunggu
  jaringan.
- Saat pengguna masuk, aplikasi menarik data akun, menggabungkannya dengan data
  lokal, lalu mengirim hasilnya. Data lokal pengguna lama tidak hilang.
- Setelah itu sync berjalan saat aplikasi dibuka, saat kembali ke foreground,
  saat online, setiap 30 detik selama terlihat, dan lewat Realtime bila aktif.
- Perubahan lokal dideteksi dengan membandingkan snapshot terhadap baseline
  hash. Hanya item yang berubah yang dikirim.
- Bookmark yang dihapus mengirim tombstone (`deleted_at`) supaya tidak muncul
  lagi di perangkat lain.
- Riwayat dan chapter terbaca yang dipangkas karena batas perangkat **tidak**
  dianggap penghapusan; cloud menyimpan versi yang lebih lengkap.
- Konflik diselesaikan per item: bookmark memakai timestamp terbaru, riwayat
  memakai chapter dengan timestamp terbaru (progress tertinggi untuk chapter
  yang sama), chapter terbaca digabung, pengaturan memakai nilai yang lebih
  baru saat sync rutin.
- Satu perangkat bisa berpindah akun. Data akun lama dibackup di perangkat
  dengan kunci `omnitoon_local_backup_v1:<user-id>` dan dipulihkan saat akun
  itu dipakai lagi. Data akun berbeda tidak digabung.

## 5. Uji cepat

1. Build dengan env terisi, buka `/masuk`, minta kode email, masukkan 6 digit.
2. Simpan satu bookmark dan baca satu chapter.
3. Buka `/akun`, pastikan status berubah menjadi **Tersinkron** dan jumlah data
   masuk akal.
4. Masuk dengan akun yang sama di perangkat/browser lain. Bookmark dan riwayat
   harus muncul.
5. Matikan internet, tambah bookmark, lalu nyalakan lagi. Perubahan harus
   terkirim tanpa kehilangan data lokal.

## 6. Keamanan

- Semua tabel memakai RLS. Policy hanya mengizinkan `auth.uid() = user_id`.
- Publishable/anon key memang dirancang untuk client. Yang melindungi data
  adalah JWT pengguna dan policy Postgres, bukan kerahasiaan key.
- Jangan menambahkan policy `using (true)` pada `user_sync_items`.
- Jangan pernah menaruh secret key di `.env` yang di-commit, APK, atau workflow.
- Sesi disimpan di `localStorage` dengan kunci `omnitoon_auth_v1`. Logout hanya
  menghapus sesi perangkat ini; data lokal tetap ada.

## 7. Troubleshooting

| Gejala | Penyebab umum |
| --- | --- |
| "Tabel sync belum ada" | SQL migration belum dijalankan |
| "Akses ditolak. Periksa policy RLS" | Policy/RPC tidak lengkap atau sesi kedaluwarsa |
| Kode email tidak pernah datang | Template belum memuat `{{ .Token }}`, email masuk spam, atau rate limit Supabase |
| "Terlalu banyak email dikirim" | Batas email bawaan Supabase; pasang SMTP sendiri di project settings |
| Login berhasil di web tetapi tidak di APK | Redirect URL/origin `127.0.0.1:47821` belum diizinkan, atau email confirmation dipakai lewat tautan |
| Data tidak muncul di perangkat lain | Realtime belum aktif; tunggu sync 30 detik, buka ulang aplikasi, atau tekan **Sinkronkan sekarang** di `/akun` |

Untuk produksi, pasang SMTP kustom dan pertimbangkan CAPTCHA agar kuota email
Supabase tidak cepat habis.
