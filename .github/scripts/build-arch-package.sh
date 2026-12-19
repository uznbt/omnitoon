#!/usr/bin/env bash
# Build a native Arch package from the portable Linux binary produced by the
# desktop job. Runs inside an `archlinux:base-devel` container so the package
# metadata and compression match what `makepkg` emits on Arch.
set -euo pipefail

archive="${1:?portable tar.gz}"
icon="${2:?icon png}"
icon256="${3:?icon 256 png}"
version="${4:?version without leading v}"
outdir="${5:?output dir}"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/payload" "$outdir"
tar -xzf "$archive" -C "$work/payload"
binary="$(find "$work/payload" -maxdepth 2 -type f -name 'toonamora-desktop*' -perm -u+x | head -n1)"
if [ -z "$binary" ]; then
  echo "binary desktop tidak ditemukan di $archive" >&2
  exit 1
fi
chmod 755 "$binary"
cp "$binary" "$work/payload/toonamora"

work="$(cd "$work" && pwd)"
outdir="$(cd "$outdir" && pwd)"
icon="$(cd "$(dirname "$icon")" && pwd)/$(basename "$icon")"
icon256="$(cd "$(dirname "$icon256")" && pwd)/$(basename "$icon256")"

docker run --rm \
  -v "$work/payload:/src:ro" \
  -v "$icon:/icon-128.png:ro" \
  -v "$icon256:/icon-256.png:ro" \
  -v "$outdir:/out" \
  -e PKGVER="$version" \
  archlinux:base-devel \
  bash -lc '
    set -euo pipefail
    pacman -Syu --noconfirm --needed zstd >/dev/null
    useradd -m builder

    mkdir -p /home/builder/build/root
    cp -r /src/. /home/builder/build/root/
    chmod 755 /home/builder/build/root/toonamora

    cat > /home/builder/build/ToonAmora.desktop <<"DESKTOP"
[Desktop Entry]
Type=Application
Name=ToonAmora
Comment=Rak baca manga dan node katalog Komiku/Wurmz/CGBUM
Exec=toonamora
StartupWMClass=toonamora
Icon=toonamora-mark
Terminal=false
Categories=Network;Viewer;
DESKTOP

    cat > /home/builder/build/PKGBUILD <<EOF
pkgname=toonamora-bin
pkgver=${PKGVER}
pkgrel=1
pkgdesc="ToonAmora — rak baca manga dan node katalog Komiku/Wurmz/CGBUM"
arch=(x86_64)
url="https://toonamora.my.id"
license=(MIT)
depends=(webkit2gtk-4.1 gtk3 librsvg libayatana-appindicator)
options=("!strip")
package() {
  install -Dm755 /home/builder/build/root/toonamora "\$pkgdir/usr/lib/toonamora/toonamora"
  if [ -x /home/builder/build/root/bin/cloudflared ]; then
    install -Dm755 /home/builder/build/root/bin/cloudflared "\$pkgdir/usr/lib/toonamora/bin/cloudflared"
  fi
  if [ -f /home/builder/build/root/vault/manifest.json ]; then
    install -Dm644 /home/builder/build/root/vault/manifest.json "\$pkgdir/usr/lib/toonamora/vault/manifest.json"
    install -Dm644 /home/builder/build/root/vault/tkn_*.bin "\$pkgdir/usr/lib/toonamora/vault/"
  fi
  mkdir -p "\$pkgdir/usr/bin"
  ln -s /usr/lib/toonamora/toonamora "\$pkgdir/usr/bin/toonamora"
  install -Dm644 /icon-128.png "\$pkgdir/usr/share/icons/hicolor/128x128/apps/toonamora-mark.png"
  install -Dm644 /icon-256.png "\$pkgdir/usr/share/icons/hicolor/256x256/apps/toonamora-mark.png"
  install -Dm644 /home/builder/build/ToonAmora.desktop "\$pkgdir/usr/share/applications/ToonAmora.desktop"
}
EOF

    chown -R builder:builder /home/builder/build
    cd /home/builder/build
    su builder -c "makepkg -f --nodeps --noconfirm"
    cp ./*.pkg.tar.zst /out/
  '

echo "Paket Arch:"
ls -lh "$outdir"/*.pkg.tar.zst
