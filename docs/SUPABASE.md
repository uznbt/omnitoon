# Akun & sinkronisasi Supabase

ToonAmora tetap reader lokal-first. Tanpa akun, tanpa internet, dan tanpa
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

## 2. Aktifkan login username

ToonAmora tidak memakai email sungguhan. Supabase Auth tetap menjadi pengelola
akun, jadi username dipetakan ke alamat internal:

```text
<username>@users.toonamora.my.id
```

Akun yang dibuat sebelum rename memakai alamat internal lama
`<username>@users.omnitoon.my.id`. Saat masuk, aplikasi mencoba alamat baru
lebih dulu lalu otomatis mencoba alamat lama bila kredensial baru tidak
ditemukan, jadi pengguna tetap cukup memasukkan username dan kata sandi yang
sama. Pendaftaran baru selalu memakai alamat baru.

Alamat itu tidak pernah ditampilkan ke pengguna dan tidak untuk dikirimi pesan.
Password tetap di-hash oleh Supabase Auth (bcrypt dengan salt otomatis).

Buka **Authentication → Sign In / Providers → Email**, lalu:

1. Aktifkan provider **Email**.
2. Pastikan **Allow new users to sign up** menyala.
3. **Matikan `Confirm email`.** Ini wajib untuk mode username. Kalau menyala,
   akun baru tidak langsung aktif dan email konfirmasi dikirim ke alamat
   internal yang tidak bisa dibuka.
4. Template email dan URL redirect tidak diperlukan untuk login.

Aturan username di aplikasi:

- 3–24 karakter.
- Huruf, angka, titik, garis bawah, atau tanda hubung.
- Tidak peka huruf besar/kecil: `Pembaca` dan `pembaca` dianggap sama.
- Tidak boleh diawali/diakhiri titik atau tanda hubung.

Kalau `Confirm email` sempat menyala saat mendaftar, akun akan dibuat tetapi
belum aktif. Buka **Authentication → Users**, hapus akun itu, matikan
`Confirm email`, lalu daftar ulang. Bisa juga mengonfirmasi manual lewat SQL
Editor:

```sql
update auth.users
set email_confirmed_at = now()
where email = 'username@users.toonamora.my.id';
```

### Batasan tanpa email

Tidak ada pemulihan kata sandi otomatis lewat email. Kata sandi bisa diganti
dari halaman `/akun` selama pengguna masih masuk. Kalau lupa, admin harus
mereset akun lewat dashboard Supabase. Jangan menambahkan service key ke
aplikasi untuk membuat fitur reset sendiri.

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
  saat online, dan lewat Realtime. Tidak ada polling berkala selama websocket
  Realtime tersambung; kalau putus, aplikasi menarik data tiap menit sampai
  tersambung lagi.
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
  dengan kunci `toonamora_local_backup_v1:<user-id>` dan dipulihkan saat akun
  itu dipakai lagi. Data akun berbeda tidak digabung.

## 5. Uji cepat

1. Build dengan env terisi, buka `/daftar`, buat akun dengan username dan kata
   sandi dua kali.
2. Buka `/akun`, pastikan status berubah menjadi **Tersinkron** dan jumlah data
   masuk akal.
3. Simpan satu bookmark dan baca satu chapter.
4. Masuk dengan username dan kata sandi yang sama di perangkat/browser lain.
   Bookmark dan riwayat harus muncul.
5. Matikan internet, tambah bookmark, lalu nyalakan lagi. Perubahan harus
   terkirim tanpa kehilangan data lokal.

## 6. Keamanan

- Semua tabel memakai RLS. Policy hanya mengizinkan `auth.uid() = user_id`.
- Publishable/anon key memang dirancang untuk client. Yang melindungi data
  adalah JWT pengguna dan policy Postgres, bukan kerahasiaan key.
- Jangan menambahkan policy `using (true)` pada `user_sync_items`.
- Jangan pernah menaruh secret key di `.env` yang di-commit, APK, atau workflow.
- Password di-hash oleh Supabase Auth memakai bcrypt. Bcrypt membuat salt acak
  untuk setiap password; aplikasi tidak pernah menerima atau menyimpan hash.
- Sesi disimpan di `localStorage` dengan kunci `toonamora_auth_v1`. Logout hanya
  menghapus sesi perangkat ini; data lokal tetap ada.
- Alamat internal `@users.toonamora.my.id` hanya identitas Supabase Auth. Jangan
  mengirim email ke alamat itu dan jangan menampilkannya sebagai kontak.

## 7. Troubleshooting

| Gejala | Penyebab umum |
| --- | --- |
| "Tabel sync belum ada" | SQL migration belum dijalankan |
| "Akses ditolak. Periksa policy RLS" | Policy/RPC tidak lengkap atau sesi kedaluwarsa |
| Layar "Konfirmasi email masih aktif" | `Confirm email` masih menyala di provider Email; matikan lalu hapus/konfirmasi akun yang tertahan |
| "Akun belum aktif" saat masuk | Akun dibuat saat `Confirm email` masih menyala |
| "Username sudah dipakai" | Username sudah terdaftar; masuk atau pilih username lain |
| "Username tidak valid untuk akun" | Karakter/format username tidak sesuai aturan |
| "Kata sandi terlalu pendek" | Minimal 8 karakter |
| Login berhasil di web tetapi tidak di APK | URL/key build berbeda, atau sesi perangkat lama; cek variable build |
| Data tidak muncul di perangkat lain | Realtime belum aktif; tunggu beberapa detik, buka ulang aplikasi, atau tekan **Sinkronkan sekarang** di `/akun` |
| Lupa kata sandi | Tidak ada reset lewat email; reset akun lewat dashboard Supabase |

Untuk produksi, pasang SMTP kustom hanya kalau nanti ingin menambahkan fitur
email. Mode username saat ini tidak mengirim email.
