# ToonAmora: arah desain

Dokumen ini adalah sumber arah visual untuk ToonAmora. Filter antislop dipakai di atas dokumen ini, bukan sebagai pengganti arah.

## Design Read

Reading this as: aplikasi rak baca manga untuk pembaca Indonesia, dengan bahasa visual editorial cetak (tinta di atas kertas), dial **ENERGY 2 / RHYTHM 2 / MOTION 1**.

- **ENERGY 2**: judul besar dan aksen vermilion memberi karakter, tanpa gradien, neon, atau glow.
- **RHYTHM 2**: hero, rail, grid katalog, dan halaman unduhan punya komposisi yang konsisten dengan beberapa variasi, bukan satu template berulang.
- **MOTION 1**: hanya hover, focus, dan fade 160 sampai 180 ms. Tidak ada animasi loop, parallax, atau bounce.

## Identitas

ToonAmora adalah rak baca yang tenang untuk sesi membaca panjang. Nuansa yang dituju adalah halaman komik cetak: kertas hangat, tinta cokelat gelap, dan satu aksen merah vermilion seperti stempel editor.

Nama, logo teks, dan aksen tidak boleh terasa seperti produk lain. Kalau nama diganti, kombinasi warna, tipografi, dan ritme halaman harus tetap terasa milik ToonAmora.

## Palet

| Peran | Gelap (Ink) | Terang (Paper) | Alasan |
|---|---|---|---|
| Latar | `#0f0d0a` | `#f2ece1` | Cokelat tinta dan kertas hangat, nyaman untuk membaca lama. |
| Permukaan | `#18140f` | `#fbf7ef` | Membedakan panel dari latar tanpa bayangan. |
| Teks | `#f1e8dc` | `#17130f` | Kontras tinggi untuk teks utama. |
| Muted | `#b8a995` | `#5e5549` | Metadata tetap terbaca, tidak bersaing dengan judul. |
| Aksen | `#e05a3a` | `#b53a24` | Vermilion dipakai di satu momen penting per layar. |
| Sekunder | `#c9a46a` | `#7a5822` | Ochre hanya untuk penanda sumber dan detail kecil. |

Maksimal dua warna inti plus satu aksen. Tidak ada gradien biru-ungu, orb, atau glow.

## Tipografi

- **Bricolage Grotesque** untuk judul dan nama merek. Dipilih karena bentuk hurufnya punya karakter editorial dan tidak jatuh ke Inter, Geist, atau Space Grotesk.
- **Manrope** untuk body dan UI. Dipilih karena angka dan huruf kecilnya jelas di ukuran 13 sampai 16 px.
- Label kecil memakai huruf kapital dengan tracking 0.06 sampai 0.1 em, bukan 0.15 em ke atas.
- Body minimal 16 px di perangkat sentuh. Metadata minimal 11 sampai 12 px.

## Bentuk dan bahan

- Radius 2, 4, 6, dan 10 px. Tidak ada tombol atau kartu berbentuk pil.
- Tanpa glassmorphism. Navbar dan rail memakai permukaan solid.
- Tanpa shadow dekoratif. Elevasi hanya untuk toast sementara, dan itu pun memakai border, bukan bayangan.
- Tanpa background grid, noise, atau pola dot.

## Shell dan navigasi

- Rail desktop 248 px, ciut 80 px. Grup "Menu" dan "Jelajahi" adalah label biasa, bukan eyebrow dekoratif.
- Item aktif memakai latar aksen lembut dan bar 3 px di tepi kiri. Bar itu menandai lokasi nyata dan tetap terlihat saat rail ciut.
- Setiap tujuan rail punya halaman nyata. Tidak ada tautan mati.
- Mobile memakai bottom nav empat tujuan utama: Beranda, Cari, Koleksi, Unduhan. Konten memberi ruang untuk bar dan safe area.
- Hamburger hanya muncul di desktop dan mengubah state rail. Di mobile, tujuan utama sudah terlihat di bottom nav.

## Ikon

Ikon memakai set Lucide karena stroke-nya konsisten dan setiap glif punya hubungan langsung dengan tujuan: House untuk beranda, Search untuk cari, Bookmark untuk koleksi, Download untuk unduhan, LibraryBig untuk pustaka. Tidak ada sparkle, star, magic, atau orb.

## Copy

- Bahasa Indonesia, spesifik, tanpa kata seperti seamless, revolusioner, atau AI powered.
- Tidak ada angka, statistik, atau testimoni karangan.
- Sumber yang disebut hanya yang benar-benar dipakai: Komiku, Wurmz, CGBUM.
- Tidak ada em dash di teks UI.
- Tombol menyebut aksinya: "Jelajahi pustaka", "Simpan chapter", "Coba lagi".

## State

Setiap layar data punya empat state: loading, kosong, error, dan terisi. Empty state menyebut sebab dan langkah berikutnya. Error state menyebut apa yang gagal dan menyediakan tombol coba lagi.

## Keputusan yang mudah disalahpahami

- Panah pada tombol utama dihapus. Panah hanya dipakai untuk arah yang nyata: scroll ke bawah dan navigasi chapter sebelumnya atau berikutnya.
- Bar aksen di rail bukan dekorasi. Itu penanda halaman aktif.
- Rail memakai latar permukaan solid, bukan blur, supaya teks tetap tajam dan tidak ada biaya komposit saat toggle.
- Transisi lebar rail dihapus total. Yang bertransisi hanya warna hover.
