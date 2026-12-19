# Halaman unduh ToonAmora

Halaman statis untuk mengunduh ToonAmora. Daftar paket diambil dari GitHub Releases lewat satu fungsi serverless di Vercel, jadi tombol unduhan tidak perlu diperbarui setiap rilis.

## Isi

```
site/
├── index.html
├── android.html        # /android
├── windows.html        # /windows
├── macos.html          # /macos
├── linux.html          # /linux
├── pasang.html         # /pasang
├── faq.html            # /faq
├── sumber.html         # /sumber
├── styles.css
├── app.js
├── sitemap.xml
├── robots.txt
├── api/releases.js     # proxy GitHub Releases
├── assets/
│   ├── brand/          # wordmark
│   ├── fonts/          # Bricolage Grotesque, Manrope (woff2)
│   ├── icons/          # favicon dan ikon sentuh
│   └── shots/          # tangkapan layar
└── vercel.json
```

Vercel memakai `cleanUrls`, jadi `android.html` dilayani di `/android`.
Semua canonical, `og:url`, dan entri `sitemap.xml` memakai URL tanpa
trailing slash. Kalau menambah halaman baru, tambahkan juga ke
`sitemap.xml` dan tautkan dari navigasi atau footer.

## Jalankan lokal

API tidak jalan dengan server statis biasa. Pakai Vercel CLI supaya rute `/api/releases` ikut hidup.

```sh
cd site
npx vercel dev
```

Buka alamat yang dicetak CLI, biasanya `http://localhost:3000`.

## Deploy

### Dari dashboard Vercel

1. Import repo `uznbt/toonamora`.
2. Set **Root Directory** ke `site`.
3. Pilih framework preset **Other**.
4. Kosongkan Build Command dan Output Directory.
5. Deploy.

### Dari CLI

```sh
cd site
npx vercel --prod
```

## Variabel lingkungan

Semua opsional:

| Nama | Kegunaan |
|---|---|
| `GITHUB_TOKEN` | Menambah kuota GitHub API dari 60 menjadi 5.000 permintaan per jam. Tidak butuh scope khusus untuk repo publik. |

Tambahkan di Project Settings → Environment Variables, lalu redeploy. Tanpa token, halaman tetap jalan dengan cache edge 10 menit. Kalau kuota habis, halaman menampilkan pesan error dan tautan ke GitHub Releases.

## Catatan

- Tangkapan layar dan wordmark disalin dari `promo/assets`. Kalau tampilan aplikasi berubah, ganti file di `assets/shots` dan `assets/brand` lalu deploy ulang.
- Situs produksi berjalan di `https://download.toonamora.my.id`. `canonical`, `og:url`, dan `og:image` menunjuk ke domain itu. Kalau domainnya berubah, perbarui ketiganya di `index.html`.
- Aset di `/assets` di-cache seminggu. Nama file sengaja tidak memakai hash, jadi setelah mengganti gambar, pertimbangkan mengganti nama file atau menunggu cache kedaluwarsa.
