<p align="center">
  <img src="assets/banner.webp" alt="ToonAmora — manga dan komik reader" width="100%">
</p>

<p align="center">
  <a href="https://github.com/uznbt/toonamora/releases/latest"><img src="https://img.shields.io/github/v/release/uznbt/toonamora?label=rilis&color=ff4e33" alt="Rilis terbaru"></a>
  <a href="https://github.com/uznbt/toonamora/releases"><img src="https://img.shields.io/github/downloads/uznbt/toonamora/total?label=unduhan&color=ff4e33" alt="Total unduhan"></a>
  <a href="https://toonamora.my.id"><img src="https://img.shields.io/badge/Situs_web-toonamora.my.id-ff4e33?logo=googlechrome&logoColor=white" alt="Situs web ToonAmora"></a>
  <img src="https://img.shields.io/badge/Android-7.0%2B-3ddc84?logo=android&logoColor=white" alt="Android 7.0+">
  <img src="https://img.shields.io/badge/Windows-10%2F11-0078d4?logo=windows&logoColor=white" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Linux-x86__64-fcc624?logo=linux&logoColor=black" alt="Linux x86_64">
  <img src="https://img.shields.io/badge/Lisensi-GPL--3.0-3b82f6.svg" alt="Lisensi GPL-3.0">
</p>

<h3 align="center">Rak baca manga dan komik, langsung di perangkatmu.</h3>

<p align="center">
  ToonAmora menyatukan katalog <b>Komiku</b>, <b>Wurmz</b>, dan <b>CGBUM</b> dalam satu aplikasi.
  Lebih dari <b>25.000 judul</b> bisa dijelajahi lewat Pustaka terkurasi, pencarian,
  dan genre pilihan. Backend Rust berjalan lokal, katalog diunduh sekali saat
  pertama jalan, dan chapter bisa dibaca lewat browser, desktop, atau HP Android.
</p>

<p align="center">
  <a href="https://github.com/uznbt/toonamora/releases/latest">
    <img src="https://img.shields.io/badge/Unduh_Rilis_Terbaru-ff4e33?style=for-the-badge&logo=github&logoColor=white" alt="Unduh rilis terbaru">
  </a>
</p>

<p align="center">
  Source reader, backend, dan aplikasi dukungan node tersedia di repositori ini
  di bawah <b>GPL-3.0</b>. Binary siap pakai tetap diterbitkan lewat rilis
  <b>node-data</b>.
</p>

## Kenapa ToonAmora?

| | Fitur | Keterangan |
|:---:|---|---|
| 📚 | **Satu rak, banyak sumber** | Katalog Komiku, Wurmz, dan CGBUM dalam satu antarmuka. |
| 🗂️ | **Pustaka terkurasi** | 34 genre pilihan dengan tab Manga, Manhwa, dan Manhua. Bukan daftar tag mentah seperti situs sumber. |
| 🛡️ | **Filter orang tua** | Umur di bawah 18 otomatis menyembunyikan genre sensitif. Genre dewasa dipisah di Pengaturan dan bisa dinyalakan sendiri. |
| 📖 | **Reader yang nyaman** | Mode baca vertikal, riwayat chapter, dan bookmark tersimpan lokal. Di akhir chapter ada batas dengan meter gulir; chapter berikutnya baru dimuat setelah batas itu ditarik dan dilepas. |
| 🔐 | **Akun opsional** | Daftar dan masuk dengan username dan kata sandi untuk menyinkronkan bookmark, riwayat, dan pengaturan. Reader tetap bisa dipakai tanpa akun. |
| 📥 | **Baca tanpa internet** | Di aplikasi, chapter offline ditandai centang, unduhan massal berjalan berurutan dengan progres halaman, dan simpan manual diprioritaskan. Di browser, tombol unduh langsung menghasilkan PDF. |
| 🖼️ | **Proxy gambar** | Cover dan halaman dimuat lewat backend sendiri agar tidak kena hotlink. |
| ⚡ | **Backend Rust** | Server lokal ringan, cepat, dan tidak butuh server terpisah. |
| 🔄 | **Pembaruan terverifikasi** | Unduhan APK bisa dilanjutkan, dicek SHA-256, lalu dipasang dari cache lokal. |
| 🌐 | **Mirror opsional** | Bagikan rak bacaan lewat Cloudflare Tunnel langsung dari HP atau desktop. |
| 🔋 | **Tetap hidup** | Foreground service menjaga aplikasi Android tetap berjalan setelah keluar atau di-swipe dari Recent Apps. Bisa dimatikan di Pengaturan. |

## Katalog

Katalog bawaan per Desember 2026 berisi **±25.000 judul**: Komiku ±8.200,
Wurmz ±11.900, dan CGBUM ±4.800. Pustaka memakai 34 genre kurasi, sedangkan
`/api/genres` menyediakan 230 genre dengan penanda `sensitive` untuk konten
dewasa. Genre sensitif disembunyikan secara default dan bisa diaktifkan lewat
**Pengaturan → Konten sensitif**.

## Akun & sinkronisasi (opsional)

Login memakai Supabase Auth dan tabel `user_sync_items` dengan RLS. Aplikasi
menyimpan data ke perangkat lebih dulu; akun hanya menambahkan sinkronisasi
antarperangkat. Tanpa `VITE_SUPABASE_URL` dan
`VITE_SUPABASE_PUBLISHABLE_KEY`, build tetap berjalan dan reader tetap normal.

Panduan membuat project, menjalankan migration, mengaktifkan login username,
dan mengisi variable GitHub Actions ada di [`docs/SUPABASE.md`](docs/SUPABASE.md).

## Tampilan

| Beranda desktop | Pustaka |
|:---:|:---:|
| <img src="assets/home-desktop.webp" alt="Beranda ToonAmora di desktop" width="100%"> | <img src="assets/pustaka-desktop.webp" alt="Pustaka dengan genre dan katalog manga" width="100%"> |

| Detail manga | Mode baca |
|:---:|:---:|
| <img src="assets/detail-desktop.webp" alt="Halaman detail manga" width="100%"> | <img src="assets/reader-desktop.webp" alt="Mode baca chapter" width="100%"> |

<table align="center">
  <tr>
    <td align="center"><img src="assets/home-mobile.webp" alt="Beranda ToonAmora di HP" width="300"></td>
    <td align="center"><img src="assets/download-mobile.webp" alt="Halaman unduh APK Android" width="300"></td>
  </tr>
</table>

## Unduhan

> [!TIP]
> Belum tahu harus pilih APK yang mana? Ambil **ToonAmora-universal.apk**.
> APK ini berisi arm64-v8a dan armeabi-v7a, jadi cocok untuk hampir semua HP.

### 🤖 Android

| Berkas | Cocok untuk |
| --- | --- |
| [ToonAmora-universal.apk](https://github.com/uznbt/toonamora/releases/latest/download/ToonAmora-universal.apk) | Hampir semua HP. Pilih ini kalau ragu. |
| [ToonAmora-arm64-v8a.apk](https://github.com/uznbt/toonamora/releases/latest/download/ToonAmora-arm64-v8a.apk) | HP Android 64-bit ARM modern. |
| [ToonAmora-armeabi-v7a.apk](https://github.com/uznbt/toonamora/releases/latest/download/ToonAmora-armeabi-v7a.apk) | HP Android 32-bit ARM yang lebih lama. |
| [ToonAmora-x86_64.apk](https://github.com/uznbt/toonamora/releases/latest/download/ToonAmora-x86_64.apk) | Emulator x86_64. Statusnya eksperimental. |

Ukuran APK lebih kecil karena katalog `play.db.omz` tidak lagi tertanam dan
diunduh sekali saat aplikasi pertama dibuka. Minimal Android 7.0 (`minSdk 24`).
APK dipasang di luar Play Store, jadi Android akan meminta izin pemasangan
sekali.

### 🪟 Windows

| Berkas | Keterangan |
| --- | --- |
| `ToonAmora_<versi>_x64-setup.exe` | Installer NSIS |
| `ToonAmora_<versi>_x64_en-US.msi` | Installer MSI |
| `ToonAmora-<versi>-windows-x64-portable.zip` | Versi portable |
| [toonamora-desktop.exe](https://github.com/uznbt/toonamora/releases/latest/download/toonamora-desktop.exe) | Binary langsung tanpa installer |

> [!WARNING]
> Paket Windows belum ditandatangani. SmartScreen bisa menampilkan peringatan.
> Verifikasi checksum dulu, lalu pilih **More info → Run anyway** hanya jika
> berkasnya cocok.

### 🐧 Linux

| Berkas | Distro |
| --- | --- |
| `ToonAmora_<versi>_amd64.deb` | Debian, Ubuntu, Kali, Linux Mint |
| `ToonAmora-<versi>-1.x86_64.rpm` | Fedora, openSUSE |
| `ToonAmora_<versi>_amd64.AppImage` | Semua distro x86_64 |
| `ToonAmora-<versi>-linux-x86_64-portable.tar.gz` | Semua distro x86_64 |
| `toonamora-bin-<versi>-1-x86_64.pkg.tar.zst` | Arch, Manjaro |

Contoh pemasangan (ganti `1.0.6` dengan versi terbaru):

```sh
# Debian/Ubuntu
sudo apt install ./ToonAmora_1.0.6_amd64.deb

# Fedora/openSUSE
sudo dnf install ./ToonAmora-1.0.6-1.x86_64.rpm

# Arch/Manjaro
sudo pacman -U toonamora-bin-1.0.6-1-x86_64.pkg.tar.zst

# AppImage
chmod +x ToonAmora_1.0.6_amd64.AppImage
./ToonAmora_1.0.6_amd64.AppImage
```

> [!NOTE]
> Jangan jalankan ToonAmora dengan `sudo`. Kalau aplikasi atau `run.sh`
> terlanjur dijalankan lewat `sudo`, ToonAmora akan mengalihkan dirinya ke user
> asal tanpa sudo. Root murni tanpa user asal akan ditolak supaya data tidak
> tertulis ke folder `/root`.

## Memasang di Android

1. Unduh `ToonAmora-universal.apk` dari halaman rilis.
2. Izinkan browser atau pengelola berkas memasang aplikasi dari sumber tidak dikenal.
3. Buka APK dan tunggu proses pemasangan selesai.
4. Untuk pembaruan berikutnya, buka **Pengaturan → Periksa pembaruan**.

Mulai rilis setelah v0.1.8, APK ditandatangani **release key ToonAmora**.
Karena v0.1.8 dan sebelumnya memakai debug key, pengguna lama harus
mencadangkan data lalu **uninstall sekali** sebelum memasang APK baru. Data
lokal (bookmark, riwayat, dan unduhan) ikut terhapus. Rilis setelahnya memakai
kunci yang sama, jadi pembaruan biasa kembali berjalan.

> [!WARNING]
> Kunci tanda tangan berubah setelah v0.1.8. Jangan memasang APK baru di atas
> v0.1.8 tanpa uninstall; Android akan menolak pemasangan karena sertifikatnya
> berbeda.

> [!NOTE]
> Pengguna v0.1.7 perlu memasang v0.1.8 secara manual satu kali. Setelah itu
> pembaruan dalam aplikasi memakai server lokal yang mendukung resume dan
> verifikasi SHA-256.

## Verifikasi checksum

Setiap rilis menyertakan dua berkas checksum:

- [SHA256SUMS.txt](https://github.com/uznbt/toonamora/releases/latest/download/SHA256SUMS.txt) untuk semua aset rilis
- [SHA256SUMS-apk.txt](https://github.com/uznbt/toonamora/releases/latest/download/SHA256SUMS-apk.txt) khusus keempat APK Android

Linux dan macOS:

```sh
sha256sum -c SHA256SUMS.txt
sha256sum -c SHA256SUMS-apk.txt
```

Windows PowerShell:

```powershell
Get-FileHash .\ToonAmora-universal.apk -Algorithm SHA256
```

Bandingkan hasilnya dengan isi berkas checksum. Jangan pasang berkas yang
hash-nya tidak cocok.

## Pembaruan aplikasi

- **v0.1.8 dan setelahnya:** aplikasi meminta server lokal mengunduh APK dari
  repositori ini. Unduhan bisa dilanjutkan setelah terputus, disimpan per tag,
  diverifikasi SHA-256, lalu disajikan ke Android lewat loopback.
- **v0.1.7 dan sebelumnya:** pembaruan masih memakai jalur langsung GitHub.
  Jika unduhan terpotong, pasang APK v0.1.8 secara manual satu kali.
- **Rilis setelah v0.1.8:** APK memakai release key baru. Update dari v0.1.8
  harus lewat uninstall manual sekali; setelah itu pembaruan otomatis berjalan
  normal lagi.
- **Notifikasi:** Android menerima push Firebase walau aplikasi ditutup,
  ditambah pemeriksaan chapter dan judul baru langsung di HP tiap ±15 menit
  selama aplikasi pernah dibuka dan Pustaka tersinkron. Langganan topik yang
  gagal dicoba ulang saat aplikasi dibuka kembali, jadi chapter dari judul di
  Pustaka tetap terpantau walau push tertunda. Jenis yang tersedia: rilis
  aplikasi, chapter baru dari judul di Pustaka, ringkasan judul baru (sekali
  sehari), dan pengingat setelah 7 hari tidak membuka aplikasi. Ketuk
  notifikasi untuk membuka halaman terkait; semuanya bisa diatur di
  **Pengaturan → Notifikasi**, lengkap dengan tombol tes dan peringatan bila
  kanal chapter/judul baru diblokir. Aplikasi desktop menampilkan notifikasi
  sistem selama aplikasi berjalan.

Endpoint pembaruan dan `/api/apk` hanya melayani loopback, bukan dari domain
publik.

## Keamanan

> [!WARNING]
> Rilis `node-data` menyertakan vault token Cloudflare Tunnel yang terenkripsi.
> Token tidak disimpan sebagai teks, tetapi tetap bisa diekstrak dari perangkat
> setelah vault dibuka. Rilis `catalog-data` bersifat publik dan berisi katalog
> manga.

- Simpan salinan komponen node hanya di perangkat tepercaya. Jika vault atau
  token bocor, segera ganti token tunnel.
- Tunnel tidak menyala saat aplikasi pertama dibuka. Aktifkan mirror node
  lewat **Pengaturan** saat ingin membagikan situs. Setelah itu, mirror menyala
  lagi saat aplikasi Android dibuka, termasuk setelah HP reboot. Aplikasi
  Android memakai foreground service dengan notifikasi permanen agar tetap
  hidup setelah keluar atau di-swipe dari Recent Apps. Notifikasi layanan
  dipasang ulang berkala selama layanan aktif, dipulihkan otomatis setelah HP
  reboot, setelah aplikasi diperbarui, dan bila Android menutupnya; saat kartu
  di-swipe, notifikasi dipasang ulang cepat selama beberapa detik dan memakai
  flag anti-hapus agar jedanya sekecil mungkin. Tunnel sendiri tetap menunggu
  aplikasi dibuka. Mode ini menyala otomatis sejak awal dan bisa dimatikan di
  **Pengaturan → Latar belakang** (muncul setelah vault dibuka). Pengaturan
  juga menyediakan tombol langsung ke Autostart serta panduan untuk
  MIUI/HyperOS, ColorOS/realme UI, Funtouch OS, OxygenOS, dan EMUI: aktifkan
  Autostart, pilih baterai tanpa batasan, lalu kunci kartu ToonAmora di Recent
  Apps. Di MIUI/HyperOS, aplikasi yang kartunya tidak dikunci akan dihentikan
  paksa saat di-swipe. Tombol "Matikan sementara" di notifikasi hanya
  menghentikan sesi itu; notifikasi kembali saat aplikasi dibuka lagi. Kartu
  Recent Apps selalu tampil.
  Aplikasi desktop mematikan tunnel saat ditutup, jadi nyalakan lagi setelah
  dibuka.
- Server lokal aplikasi desktop dan Android berjalan dalam mode app-only:
  setiap request wajib membawa token sesi acak yang hanya diketahui WebView
  aplikasi. Browser lain di perangkat yang sama, perangkat LAN, dan aplikasi
  Android lain mendapat 403. Mirror publik tetap opsional dan hanya terbuka
  setelah kunci tunnel dinyalakan.
- Ingress Cloudflare harus diarahkan ke `http://127.0.0.1:8080`.
- Katalog `play.db.omz` tidak lagi tertanam di APK/binary. Saat pertama
  dijalankan, aplikasi mengunduhnya sekali dari rilis `catalog-data` dengan
  progres dan verifikasi SHA-256, lalu menyimpannya di folder data. Setelah
  itu aplikasi bisa dibuka tanpa internet; instalasi lama yang sudah punya
  katalog tetap jalan tanpa unduh ulang.

## Dibangun dengan

<p>
  <img src="https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Tauri_2-24C8DB?logo=tauri&logoColor=white" alt="Tauri 2">
  <img src="https://img.shields.io/badge/React-20232A?logo=react&logoColor=61DAFB" alt="React">
  <img src="https://img.shields.io/badge/SQLite-003B57?logo=sqlite&logoColor=white" alt="SQLite">
</p>

Server lokal berjalan di `http://127.0.0.1:47821`. Aplikasi desktop juga
membuka `127.0.0.1:8080` untuk cloudflared. Binary mandiri `toonamora-server`
dan server pengembangan Vite juga bind ke loopback secara default; buka ke LAN
hanya secara sadar dengan `TOONAMORA_HOST=0.0.0.0` atau `npm run dev -- --host 0.0.0.0`.

## Source code

Repositori ini berisi source **reader** (React/Vite + Tauri), **backend Rust**,
dan **aplikasi dukungan node Android**. Binary siap pakai (APK dukungan,
cloudflared, dan vault) tetap diterbitkan lewat rilis
[`node-data`](https://github.com/uznbt/toonamora/releases/tag/node-data).

### Build dari source

Prasyarat: Node.js 22+, Rust stable, dan dependensi Tauri untuk platformmu.

```sh
git clone https://github.com/uznbt/toonamora.git
cd toonamora

# Frontend
cd komiku-reader
npm ci
npm run build

# Desktop
cd src-tauri
cargo build --release --features custom-protocol
```

Backend web saja:

```sh
cd rust-server
cargo run --release
```

Aplikasi dukungan node Android dibangun dari `komiku-reader/node-helper`.
Letakkan cloudflared di `src/main/jniLibs/<abi>/libcloudflared.so`, lalu:

```sh
cd komiku-reader/node-helper
../src-tauri/gen/android/gradlew assembleRelease -PtoonamoraAbi=arm64-v8a
```

Build resmi memakai release key dan secret tunnel; instruksi lengkap ada di
[`komiku-reader/src-tauri/README.md`](komiku-reader/src-tauri/README.md).

Workflow rilis membangun `play.db.omz` dari repo menjadi rilis
`catalog-data` (`play.db.omz` + `catalog-manifest.json`), jadi Aplikasi tidak
perlu membawa katalog di dalam paket. Untuk pengembangan web, jalankan
`npm run dev` di `komiku-reader` dan backend Rust di port `8080`; salin
container ke folder data atau biarkan aplikasi mengunduhnya dari rilis
`catalog-data`.

### Struktur repositori

- `komiku-reader/` — frontend React/Vite dan shell Tauri.
- `komiku-reader/node-helper/` — aplikasi dukungan node Android (tanpa ikon peluncur).
- `rust-server/` — backend Rust, API, proxy gambar, dan katalog.
- `run.sh` / `run.bat` — launcher Linux/Windows.
- `.github/workflows/` — pemeriksaan build, rilis reader, rilis data katalog, dan rilis data node.

## Lisensi

Source reader, backend, dan aplikasi dukungan node dilisensikan under
**GNU General Public License v3.0 (GPL-3.0)**. Lihat [LICENSE](LICENSE).

Rilis [`catalog-data`](https://github.com/uznbt/toonamora/releases/tag/catalog-data)
memuat container katalog `play.db.omz` beserta manifest ukuran/SHA-256 yang
diunduh aplikasi sekali saat pertama jalan. Rilis
[`node-data`](https://github.com/uznbt/toonamora/releases/tag/node-data)
juga memuat komponen terpisah: binary cloudflared (karya Cloudflare,
Apache-2.0) dan vault token terenkripsi. APK dukungan node dibangun dari source
GPL-3.0 di repo ini; cloudflared dan materi pihak ketiga tidak dilisensikan
ulang di bawah GPL-3.0.

Manga, cover, dan materi pihak ketiga tetap milik sumber masing-masing.
