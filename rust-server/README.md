# ToonAmora core

`rust-server/` berisi dua target:

- **library `omnitoon`** — seluruh handler, scraper, database, cache, PDF, dan proxy gambar.
- **binary `omnitoon-server`** — shell web mandiri; juga dipakai `run.sh` dan `run.bat`.
- **binary `omnitoon-preload`** — pemanas cache metadata dan tautan chapter.

Binary hanyalah pembungkus tipis. Shell Tauri desktop dan Android memakai
library yang sama, jadi perilaku backend tidak perlu ditulis dua kali.

## Inisialisasi untuk shell baru

```rust
use omnitoon::{CoreConfig, init, router, start_background_tasks};

fn main() -> Result<(), String> {
    // Folder data aplikasi, bukan folder proyek.
    init(CoreConfig::new("/path/ke/data"))?;
    start_background_tasks();

    // Desktop: bind hanya ke loopback.
    // let app = router();
    // axum::serve(listener, app)...
    Ok(())
}
```

Urutannya penting:

1. `init` — menentukan folder data, membuat `cache/`, membuka schema SQLite.
2. `start_background_tasks` — genre counts dan warmup home eksternal.
3. `router` — baru boleh melayani request.

`init` hanya boleh dipanggil sekali per proses. Memanggil dengan path berbeda
akan mengembalikan error, bukan diam-diam memakai path lama.

## Konfigurasi path

Semua path data bisa diatur lewat `CoreConfig` atau environment:

| Kebutuhan | `CoreConfig` | Environment |
|---|---|---|
| Folder data | `base_dir` | `OMNITOON_BASE_DIR` |
| File SQLite | `db_path` | `OMNITOON_DB` |
| Folder frontend | `dist_dir` | `OMNITOON_DIST` |
| Frontend ter-embed | `assets` | — |

Nama `MANGATERMUX_*` juga diterima sebagai alias, tetapi nama resmi aplikasi
tetap **ToonAmora**.

Path relatif diselesaikan dari folder kerja. Untuk aplikasi terpasang, selalu
berikan path absolut dari shell.

## Isi folder data

```
<base_dir>/
  play.db                 # database utama
  cache/                  # cache metadata internal
  downloads/              # chapter offline (opsional)
```

## Menjalankan shell web

```sh
cargo build --release
./target/release/omnitoon-server
```

Server membaca `.env` opsional dari folder proyek. Gambar chapter diambil
lewat endpoint proxy dan tidak disimpan ke disk.

Environment yang didukung:

- `PORT`, `OMNITOON_PORT`, atau `MANGATERMUX_PORT` — default `8080`
- `OMNITOON_HOST` atau `MANGATERMUX_HOST` — default `127.0.0.1` (hanya perangkat
  ini). Set `0.0.0.0` secara eksplisit hanya bila ingin membuka server ke LAN.
  Tunnel Cloudflare/ngrok tetap bekerja lewat loopback.
- `OMNITOON_APP_ONLY=1` atau `MANGATERMUX_APP_ONLY=1` — wajibkan token sesi acak
  untuk semua route. Shell desktop dan Android selalu menyalakan mode ini:
  WebView dibuka ke `/?token=...`, server menukarnya dengan cookie HttpOnly lalu
  redirect ke `/`. Browser lain di perangkat yang sama mendapat 403. Pemanggil
  native yang tidak punya cookie jar WebView (DownloadManager Android) memakai
  header `X-Omnitoon-Token`. Request mirror publik yang datang lewat Cloudflare
  atau ngrok (Host publik + header proxy) tetap dilayani selama mirror memang
  dinyalakan.

Untuk desktop, shell memakai `127.0.0.1` dan port tetap `47821` supaya origin
WebView (localStorage bookmark, riwayat, tema) bertahan antar peluncuran. Port
acak hanya dipakai bila `47821` sedang terpakai.

## Frontend ter-embed

Di Android dan build desktop terpaket, `dist` berada di dalam binary aplikasi
dan tidak bisa dibaca lewat `tokio::fs`. Shell Tauri mengisi
`CoreConfig::assets` dengan resolver dari `tauri::AssetResolver`; handler
statis mencoba disk lebih dulu, lalu resolver. Standalone server tidak mengisi
field itu dan tetap membaca `dist_dir`.

Build desktop wajib mengaktifkan fitur `custom-protocol` supaya `dist` ikut
ter-embed:

```sh
cd komiku-reader
npm run build
cd src-tauri
cargo build --release --features custom-protocol
```

`cargo build --release` tanpa fitur itu hanya cocok bila folder `dist` selalu
ada di samping executable. Android tidak perlu langkah manual: `tauri android
build` menambahkan fitur tersebut sendiri.

## Test

```sh
cargo test
```

Test live DNS ditandai `ignored` karena membutuhkan jaringan.
