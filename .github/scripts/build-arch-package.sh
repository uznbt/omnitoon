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
binary="$(find "$work/payload" -maxdepth 2 -type f -name 'omnitoon-desktop*' -perm -u+x | head -n1)"
if [ -z "$binary" ]; then
  echo "binary desktop tidak ditemukan di $archive" >&2
  exit 1
fi
chmod 755 "$binary"
cp "$binary" "$work/payload/omnitoon"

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
    chmod 755 /home/builder/build/root/omnitoon

    cat > /home/builder/build/omnitoon.desktop <<"DESKTOP"
[Desktop Entry]
Type=Application
Name=Omnitoon
Comment=Manga reader dan node katalog Komiku/Wurmz/CGBUM
Exec=omnitoon
StartupWMClass=omnitoon
Icon=omnitoon-mark
Terminal=false
Categories=Network;Viewer;
DESKTOP

    cat > /home/builder/build/PKGBUILD <<EOF
pkgname=omnitoon-bin
pkgver=${PKGVER}
pkgrel=1
pkgdesc="Omnitoon manga reader dan node katalog Komiku/Wurmz/CGBUM"
arch=(x86_64)
url="https://omnitoon.my.id"
license=(MIT)
depends=(webkit2gtk-4.1 gtk3 librsvg libayatana-appindicator)
options=("!strip")
package() {
  install -Dm755 /home/builder/build/root/omnitoon "\$pkgdir/usr/lib/omnitoon/omnitoon"
  if [ -x /home/builder/build/root/bin/cloudflared ]; then
    install -Dm755 /home/builder/build/root/bin/cloudflared "\$pkgdir/usr/lib/omnitoon/bin/cloudflared"
  fi
  if [ -f /home/builder/build/root/vault/manifest.json ]; then
    install -Dm644 /home/builder/build/root/vault/manifest.json "\$pkgdir/usr/lib/omnitoon/vault/manifest.json"
    install -Dm644 /home/builder/build/root/vault/tkn_*.bin "\$pkgdir/usr/lib/omnitoon/vault/"
  fi
  mkdir -p "\$pkgdir/usr/bin"
  ln -s /usr/lib/omnitoon/omnitoon "\$pkgdir/usr/bin/omnitoon"
  install -Dm644 /icon-128.png "\$pkgdir/usr/share/icons/hicolor/128x128/apps/omnitoon-mark.png"
  install -Dm644 /icon-256.png "\$pkgdir/usr/share/icons/hicolor/256x256/apps/omnitoon-mark.png"
  install -Dm644 /home/builder/build/omnitoon.desktop "\$pkgdir/usr/share/applications/omnitoon.desktop"
}
EOF

    chown -R builder:builder /home/builder/build
    cd /home/builder/build
    su builder -c "makepkg -f --nodeps --noconfirm"
    cp ./*.pkg.tar.zst /out/
  '

echo "Paket Arch:"
ls -lh "$outdir"/*.pkg.tar.zst
