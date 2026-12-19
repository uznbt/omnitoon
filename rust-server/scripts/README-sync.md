# Sync katalog Wurmz & CGBUM

`toonamora-sync` mengisi tabel `web_manga_detail` di `play.db` dengan metadata
dan daftar chapter dari Wurmz dan CGBUM. Gambar chapter **tidak** diunduh.
Daftar chapter langsung ditulis memakai `models::encode_chapters`, jadi
hasilnya sama dengan format ringkas yang dipakai server dan container.
Tidak ada dependensi Python.

## Build

```sh
cd rust-server
cargo build --release --bin toonamora-sync
```

## Pemakaian

Uji beberapa judul:

```sh
./target/release/toonamora-sync --source wurmz --source cgbum --limit 20
```

Atau lewat Cargo:

```sh
cargo run --release --bin toonamora-sync -- \
  --source wurmz --source cgbum --limit 20
```

Sinkronisasi penuh (resume otomatis, aman dihentikan dengan Ctrl+C):

```sh
./target/release/toonamora-sync --source wurmz --source cgbum \
  --workers 4 --delay 0.25
```

Coba lagi URL yang gagal:

```sh
./target/release/toonamora-sync --source wurmz --source cgbum \
  --retry-failed
```

Opsi lain:

- `--db PATH` — database tujuan (default `play.db` di root repo).
- `--workers N` — jumlah request paralel (default 4). Jangan terlalu tinggi.
- `--delay D` — jeda dasar antar request (default 0.25 detik).
- `--refresh-urls` — ambil ulang sitemap, abaikan cache daftar URL.
- `--limit N` — batasi jumlah URL per sumber untuk uji coba.

Daftar URL disimpan di `cache/catalog/`, status per judul di tabel
`catalog_sync_state`, dan ringkasan terakhir di `cache/catalog/last_run.json`.
Program menolak container `play.db.omz`; arahkan `--db` ke database mentah.

## Skema

Program membuat tabel `catalog_sync_state` dan menambahkan dua kolom ke
`web_manga_detail` bila belum ada:

- `source` — `komiku`, `wurmz`, atau `cgbum`.
- `external_url` — URL halaman detail asli.

`slug` memakai prefix yang sama dengan API aplikasi:

- Wurmz: `wurmz~<tipe>/<slug>`
- CGBUM: `cgbum~<slug>`

## Komiku

Komiku belum ditangani di sini karena Cloudflare memblokir akses dari banyak
jaringan. Setelah akses tersedia, jalankan preloader Rust yang sudah ada:

```sh
./run.sh --all
# atau
cd rust-server && cargo run --release --bin toonamora-preload -- --all
```

Preloader menulis ke `play.db` yang sama, sehingga hasilnya otomatis
bergabung dengan data Wurmz/CGBUM.

## Database terkompresi

Repo menyimpan `play.db` mentah (±104 MB) lewat Git LFS, arsip `play.db.xz`
(±10 MB), dan container `play.db.omz` (±16 MB). Ketiganya memakai daftar
chapter ringkas; container memakai chunk zstd 512 KiB dan format lama tetap
bisa dibaca. `play.db.omz` dipublikasikan ke rilis `catalog-data` dan diunduh
sekali oleh aplikasi saat pertama jalan, tidak lagi ditanam di APK/binary.
Jika clone dilakukan tanpa LFS:

```sh
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/uznbt/toonamora.git
cd toonamora
xz -dc play.db.xz > play.db
```

`run.sh` / `run.bat` juga mengekstrak otomatis bila `play.db` belum ada atau
masih berupa pointer LFS. Setelah data diperbarui, buat arsip dan container
baru lalu commit ketiganya:

```sh
cd rust-server
cargo run --release --bin toonamora-dbpack -- compact ../play.db
cargo run --release --bin toonamora-dbpack -- pack ../play.db ../play.db.omz --level 19
cargo run --release --bin toonamora-dbpack -- check ../play.db.omz
cd ..
xz -9 -T0 -c play.db > play.db.xz
git add -f play.db play.db.xz
git add play.db.omz
git commit -m "Perbarui katalog"
```

Rilis `catalog-data` diperbarui oleh job `catalog_data` di
`.github/workflows/release.yml` saat rilis aplikasi dijalankan.

Container memakai chunk zstd 512 KiB dan dibuka lewat VFS `toonamora`, jadi
tidak perlu ekstrak database mentah. Di Android dan desktop, container diunduh
dari rilis `catalog-data` saat pertama jalan lalu disimpan di folder data.
Saat katalog baru dipasang, baris katalog yang belum ada di database lokal
ditambahkan dari katalog baru; baris yang sudah ada dibiarkan agar data lokal
yang lebih baru tidak tertimpa. Baris `offline_downloads` juga tetap
dipertahankan.
