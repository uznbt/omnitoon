# ToonAmora desktop

Shell Tauri 2 untuk ToonAmora. Frontend React tetap di `komiku-reader/`, core
Rust tetap di `rust-server/` sebagai crate `toonamora`.

## Cara kerja

Saat aplikasi dibuka:

1. Core diinisialisasi dengan folder data milik OS.
2. Server axum dijalankan di `127.0.0.1:47821`.
3. Jendela Tauri diarahkan ke server lokal itu dan ditampilkan.
4. Saat aplikasi ditutup, server dimatikan.

Port tetap dipakai agar origin WebView (localStorage bookmark, histori, tema)
bertahan antar peluncuran. Bila `47821` sedang terpakai, aplikasi memakai port
acak. Port lokal tidak pernah dibuka ke jaringan dan tidak terlihat pengguna.

Frontend di-embed ke binary lewat fitur `custom-protocol`. Shell juga tetap
membaca folder `dist` di samping executable atau resource bundle, sehingga
build portabel Windows bisa diperbarui tanpa kompilasi ulang.

## Katalog

Paket desktop dan Android tidak lagi membawa `play.db.omz` di dalam binary.
Jika folder data belum memiliki katalog, core membiarkan route API tertutup
(503 `catalog_required`) sambil mengunduh `catalog-manifest.json` dan
`play.db.omz` sekali dari rilis GitHub `catalog-data`. Frontend menampilkan
gerbang katalog dengan progres unduhan, fase verifikasi/pemasangan, dan tombol
coba lagi. Unduhan memakai retry + resume (`Range`) dan memeriksa ukuran serta
SHA-256 sebelum disemai ke folder data. Setelah container valid tersimpan,
peluncuran berikutnya tidak mengunduh ulang.

Untuk pengujian tanpa jaringan, `TOONAMORA_SEED_ONLY=1` bersama
`TOONAMORA_CATALOG_FILE=/path/ke/play.db.omz` (dan `TOONAMORA_BASE_DIR`)
menyemai katalog lokal lalu keluar. `TOONAMORA_CATALOG_MANIFEST_URL` dapat
diarahkan ke server HTTP lokal untuk menguji alur unduh penuh.

## Build Linux

```sh
cd komiku-reader
npm install
npx tauri build --no-bundle
```

Binary hasil build:

```
src-tauri/target/release/toonamora-desktop
```

Untuk paket `.deb`/AppImage:

```sh
npx tauri build
```

Paket AppImage membutuhkan `patchelf`. Jika belum ada dan tidak bisa memakai
`sudo`, build `.deb` saja atau pasang `patchelf` portable lebih dulu.

## Build Windows

Jalankan dari Windows:

```powershell
cd komiku-reader
npm install
npx tauri build
```

Installer ada di `src-tauri\target\release\bundle\`.

## Build macOS

Jalankan dari macOS:

```sh
cd komiku-reader
npm install
npx tauri build --target x86_64-apple-darwin --bundles app,dmg    # Intel
npx tauri build --target aarch64-apple-darwin --bundles app,dmg   # Apple Silicon
npx tauri build --target universal-apple-darwin --bundles app,dmg # Universal
```

Hasilnya ada di `src-tauri/target/<target>/release/bundle/dmg/`: satu DMG
Intel, satu Apple Silicon, dan satu universal.

Build CI memakai ad-hoc signing (`signingIdentity: "-"`) karena tidak ada
sertifikat Apple Developer. Pada peluncuran pertama, klik kanan aplikasi lalu
pilih **Open** untuk melewati Gatekeeper.

## Data aplikasi

| OS | Lokasi |
|---|---|
| Linux | `~/.local/share/com.toonamora.reader/` |
| Windows | `%APPDATA%\com.toonamora.reader\` |
| macOS | `~/Library/Application Support/com.toonamora.reader/` |

Isinya: `play.db` atau container `play.db.omz` (beserta penanda
`.installed`), `cache/` (termasuk `cache/catalog/` untuk sisa unduhan), dan
`.env` opsional. Pada instalasi baru, container katalog diunduh dari rilis
`catalog-data` saat pertama jalan.

## Kunci tunnel di desktop

Jendela desktop memuat UI dari `http://127.0.0.1:47821`, jadi Tauri
menganggapnya sebagai origin remote. IPC dari origin remote hanya diizinkan
kalau capability menyebut command-nya. Command tunnel didaftarkan di
`permissions/tunnel.toml` dan dipakai lewat `allow-tunnel` pada
`capabilities/default.json`. Tanpa izin itu, `invoke('unlock_tunnel')` ditolak
ACL dan kotak pencarian tampak tidak melakukan apa-apa. Pola remote memakai
`http://127.0.0.1:*` karena core pindah ke port acak bila `47821` terpakai.

Kata sandi tunnel peka huruf besar-kecil. Ketik `kunci 12fauzan` dengan huruf
kecil, bukan `KUNCI 12FAUZAN`.

## Android

Toolchain portable:

```sh
bash ../rust-server/scripts/setup-android-portable.sh
source ~/Android/ToonAmora/env.sh
npx tauri android init
npx tauri android build --apk --target aarch64
```

APK debug:

```
src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

Frontend Android ikut ter-embed di `libtoonamora_desktop_lib.so`; tidak ada
folder `dist` di perangkat. Build ini sudah diuji di Redmi Note 9 Pro
(Android 12): beranda, detail komik, tema terang/gelap, dan status bar.

### Catatan jaringan

Beberapa jaringan memblokir IPv4 ke Google/Maven/Gradle sementara IPv6 lancar.
`curl` dan Node memilih IPv6 otomatis, tetapi JVM memilih IPv4 dan menggantung.
Jika unduhan Gradle atau `sdkmanager` macet, jalankan:

```sh
export _JAVA_OPTIONS="-Djava.net.preferIPv6Addresses=true"
```

Script `setup-android-portable.sh` mendeteksi kondisi ini sendiri.

### HTTP loopback di Android

WebView Android memblokir HTTP biasa secara default. Setelah `android init`,
pastikan manifest aplikasi memuat `android:usesCleartextTraffic="true"` agar
UI bisa memuat server loopback internal.

### Node mirror Android

Ada dua paket Android terpisah:

- **APK utama** (`com.toonamora.reader`) — reader-only, tanpa cloudflared dan
  tanpa vault. Ini yang diunduh dari `/api/apk`, situs, dan rilis utama.
- **Aplikasi dukungan node** (`com.toonamora.reader.node`) — APK terpisah tanpa
  activity dan tanpa ikon peluncur, jadi tidak muncul di daftar aplikasi.
  Isinya hanya `NodeTunnelService` dan `libcloudflared.so`; tidak ada vault,
  token, atau UI. Hanya bisa diikat oleh APK utama yang ditandatangani dengan
  release key yang sama lewat izin signature
  `com.toonamora.reader.permission.CONTROL_NODE`.

Alurnya:

1. Pengguna mengetik `kunci <kata sandi>` di kotak pencarian.
2. `TokenVault` mengunduh `vault.json` terbaru dari rilis publik `node-data`,
   lalu menurunkan kunci AES dari kata sandi dengan PBKDF2-HMAC-SHA256
   600.000 iterasi dan mendekripsi token ke memori. Saat offline, salinan
   terenkripsi di cache dipakai.
3. `NodeManifest` membaca `node-manifest.json`, memilih aplikasi dukungan
   sesuai ABI perangkat, lalu meneruskannya ke DownloadManager. Pemasang
   Android terbuka; setelah update, token tetap tersedia lewat Android
   Keystore dan tunnel dinyalakan otomatis sekali.
4. `NodeService` di APK utama mengikat `NodeTunnelService` di aplikasi
   dukungan, mengirim token lewat Binder, dan menjaga foreground service.
   Aplikasi dukungan menjalankan cloudflared dari
   `applicationInfo.nativeLibraryDir`. Binary tidak pernah diunduh ke folder
   data dan tidak pernah dieksekusi dari sana.
5. Pembaruan aplikasi dukungan juga diambil dari `node-data` (dengan
   `versionCode` di manifest), supaya update tidak menimpa aplikasi utama.
   Aplikasi dukungan mati saat APK utama berhenti mengikatnya, jadi tunnel
   tidak bisa hidup tanpa server loopback yang dilayaninya. cloudflared juga
   dijalankan lewat pengawas kecil yang mematikan connector bila proses
   aplikasi dukungan hilang tanpa sempat menjalankan `onDestroy`, misalnya
   saat aplikasi dicopot.
6. APK pembaruan disimpan per paket di folder unduhan aplikasi. Kalau pengguna
   menutup pemasang Android sebelum menekan Install, tombol pembaruan memakai
   berkas yang sudah diverifikasi itu alih-alih mengunduh ulang.

Vault adalah satu berkas JSON berisi salt, nonce, jumlah iterasi PBKDF2, dan
`chunks` base64 dari ciphertext AES-256-GCM. Tidak ada token atau kata sandi
dalam bentuk teks, baik di APK maupun di cache. Cache vault disimpan di
`filesDir/node/vault.json`; token yang sudah dibuka disegel Android Keystore
dan dihapus saat `kunci` dikunci ulang.

Membangun aplikasi dukungan secara lokal:

```properties
# src-tauri/gen/android/local.properties
sdk.dir=/path/ke/android-sdk
```

Binary `cloudflared` diletakkan di
`node-helper/src/main/jniLibs/<abi>/libcloudflared.so`. File itu diabaikan git.
Unduh sekali sebelum build:

```sh
base=komiku-reader/node-helper/src/main/jniLibs
mkdir -p "$base/arm64-v8a" "$base/armeabi-v7a" "$base/x86_64"
curl -L https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm64 \
  -o "$base/arm64-v8a/libcloudflared.so"
curl -L https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm \
  -o "$base/armeabi-v7a/libcloudflared.so"
curl -L https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64 \
  -o "$base/x86_64/libcloudflared.so"
```

Lalu build per ABI. Wrapper Gradle di proyek Tauri dipakai ulang supaya tidak
ada salinan kedua:

```sh
cd komiku-reader/node-helper
../src-tauri/gen/android/gradlew assembleRelease -PtoonamoraAbi=arm64-v8a
```

Untuk build bertanda tangan rilis, isi `TOONAMORA_ANDROID_KEYSTORE`,
`TOONAMORA_ANDROID_KEYSTORE_PASSWORD`, `TOONAMORA_ANDROID_KEY_ALIAS`, dan
`TOONAMORA_ANDROID_KEY_PASSWORD`. Tanpa itu build jatuh ke debug key dan tidak
bisa diikat oleh APK utama rilis.

APK utama selalu reader-only; tidak ada lagi `TOONAMORA_NODE_MODE` atau
`libcloudflared.so` di proyek `gen/android/app`.

Workflow rilis reader (`.github/workflows/release.yml`) membuat APK utama untuk
`universal`, `arm64-v8a`, `armeabi-v7a`, dan `x86_64`. Workflow
`.github/workflows/node-release.yml` membangun aplikasi dukungan
(`arm64-v8a`, `armeabi-v7a`, `x86_64`) dari `node-helper`, lalu
menggabungkannya dengan vault dan cloudflared desktop menjadi rilis
`node-data`. APK universal tidak dibuat untuk dukungan karena ukurannya
akan menggandakan cloudflared arm64 + armv7.

Catatan x86_64: Cloudflare tidak merilis cloudflared Android x86_64, jadi APK
emulator memakai binary `linux-amd64` statis. Kalau kernel/SELinux emulator
menolaknya, katalog tetap bisa dibaca tetapi tunnel tidak tersambung.

Saat mirror node diaktifkan dari Pengaturan:

1. `NodeService` menjadi foreground service dengan notifikasi tetap, lalu
   mengikat `NodeTunnelService` di aplikasi dukungan.
2. Core Rust melayani WebView di `127.0.0.1:47821` dan trafik tunnel di
   `127.0.0.1:8080` dari router yang sama.
3. `cloudflared` dijalankan oleh aplikasi dukungan dengan token yang sama;
   ingress Cloudflare harus memakai `http://localhost:8080` atau
   `http://127.0.0.1:8080`.
4. Saat default network Android berubah (WiFi ↔ data), service di aplikasi
   dukungan me-restart `cloudflared` supaya socket lama tidak macet dan
   resolver DNS jaringan baru dipakai.
5. `cloudflared` adalah binary Go statis dan tidak bisa memakai resolver netd
   Android. Karena Android tidak punya `/etc/resolv.conf`, resolver Go-nya
   gagal. Service me-resolve `region1/region2.v2.argotunnel.com` lewat resolver
   Android lalu menyerahkan IP-nya ke `cloudflared --edge`.
6. Service tetap hidup setelah task di-swipe. Saat aplikasi dibuka lagi,
   activity baru memasang WebView biasa ke core yang masih berjalan; origin
   `127.0.0.1:47821` tetap sama sehingga localStorage tidak hilang.
7. Setelah reboot, buka aplikasi lalu aktifkan lagi Mirror node di Pengaturan;
   core Rust hanya bisa start dari activity Tauri dan tunnel tidak menyala
   otomatis.

Karena `node-data` publik, siapa pun bisa mengunduh vault terenkripsi itu.
Token hanya bisa dipulihkan dengan kata sandi yang benar; PBKDF2 600.000
iterasi memperlambat brute-force, tetapi kata sandi pendek tetap lebih lemah
daripada frasa panjang. Jangan membagikan kata sandi tunnel.

APK utama tidak memuat vault maupun cloudflared sama sekali. Aplikasi
dukungan baru bisa dipasang setelah kunci dimasukkan dan tidak punya ikon
peluncur; tanpa APK utama yang menandatangani dan mengikatnya, service itu
tidak melakukan apa pun.

### Tunnel desktop

Paket desktop tidak lagi membawa cloudflared atau vault. Saat pengguna
mengetik `kunci <kata sandi>`:

1. `tunnel.rs` mengunduh `node-manifest.json` dari rilis `node-data`
   (menggunakan cache bila offline).
2. `vault.json` diunduh, ukuran + SHA-256 diperiksa, lalu token didekripsi di
   memori dengan PBKDF2-HMAC-SHA256 600.000 iterasi.
3. Saat tunnel dinyalakan, cloudflared untuk platform ini diunduh dari
   `node-data`, checksum-nya diverifikasi, lalu disimpan di
   `<app data>/node/cloudflared` (Windows: `cloudflared.exe`). Salinan cache
   dipakai lagi pada unlock berikutnya.
4. Token hanya berada di memori setelah kata sandi benar, dan cloudflared
   dijalankan dengan `TUNNEL_TOKEN` di environment, bukan argumen proses.

`src-tauri/src/tunnel.rs` mengekspos empat command Tauri (`tunnel_status`,
`unlock_tunnel`, `lock_tunnel`, `set_tunnel_enabled`). WebView desktop
memanggilnya lewat `window.__TAURI__` karena `tauri.conf.json` menyalakan
`withGlobalTauri`; capability `default.json` mengizinkan IPC dari origin
loopback `http://127.0.0.1:47821`.

Build desktop tidak membutuhkan secret. Workflow
`.github/workflows/node-release.yml` yang membuat vault dari
`TOONAMORA_TUNNEL_TOKEN` + `TOONAMORA_TUNNEL_PASSPHRASE`, mengunduh cloudflared
resmi untuk Linux/Windows/macOS, dan mempublikasikan semuanya ke rilis
`node-data`. Build lokal tanpa akses ke rilis itu tetap bisa membaca katalog;
perintah tunnel akan melaporkan kegagalan unduh saat `kunci` dipakai.

### Halaman unduh APK

Halaman `/download` dan tautannya hanya muncul di host loopback
(`127.0.0.1`/`localhost`). Situs publik `toonamora.my.id` tidak menampilkan
tautan unduhan, dan deep link `/download` langsung dialihkan ke beranda.
Pilihan "Lanjut baca di browser" disimpan di localStorage
(`toonamora_app_prompt`), dan aplikasi native tidak pernah menampilkan halaman
ini.

`/api/apk` menyajikan APK yang sedang berjalan sebagai streaming tanpa cache.
Endpoint ini menolak semua request yang datang lewat tunnel: `Host` harus
loopback dan header Cloudflare (`CF-Ray`, `CF-Connecting-IP`,
`X-Forwarded-For`) harus tidak ada. Request publik mendapat 404 biasa. Sumber
berkas dicari berurutan:

1. environment `TOONAMORA_APK` atau `MANGATERMUX_APK`
2. `<base_dir>/toonamora.apk`
3. path yang tertulis di `<base_dir>/apk.path`

Di Android, `MainActivity` menulis `applicationInfo.sourceDir` ke `apk.path`
setiap activity dibuat, jadi APK dasar tidak perlu disalin ke folder data. Di
desktop, letakkan `toonamora.apk` di folder data atau set `TOONAMORA_APK`.

Peringatan:

- Rilis `node-data` bersifat publik dan berisi vault terenkripsi. Keamanan
  token bergantung pada kekuatan kata sandi; gunakan frasa panjang.
- cloudflared diunduh saat runtime di desktop. Jangan menaruh token di
  argumen proses atau berkas teks.
- `cloudflared` bukan binary resmi Android. Uji di HP nyata; beberapa OEM
  mematikan foreground service saat penghemat baterai agresif.
- Kalau ingress tunnel memakai port selain 8080, sesuaikan ingress atau port
  node di `src-tauri/src/lib.rs`.

