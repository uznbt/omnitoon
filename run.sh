#!/bin/bash

# Ensure script runs in its own directory (fixes alias execution issues)
SCRIPT_DIR="$(cd "$(dirname "$0")" 2>/dev/null && pwd)" || exit 1
SELF="$SCRIPT_DIR/$(basename "$0")"
cd "$SCRIPT_DIR" || exit 1

# Never keep ToonAmora running as root. When sudo/doas/pkexec started this
# script, re-run it as the original user instead of writing root-owned data.
if [ "$(id -u)" -eq 0 ]; then
    RUN_AS="${SUDO_USER:-${DOAS_USER:-}}"
    if [ -z "$RUN_AS" ] && [ -n "${PKEXEC_UID:-}" ]; then
        RUN_AS="$(id -nu "$PKEXEC_UID" 2>/dev/null || true)"
    fi
    if [ -n "$RUN_AS" ] && [ "$RUN_AS" != "root" ]; then
        echo "[*] ToonAmora tidak dijalankan sebagai root. Mengalihkan ke user '$RUN_AS' tanpa sudo..."
        if command -v sudo >/dev/null 2>&1; then
            exec sudo -u "$RUN_AS" -H -- bash "$SELF" "$@"
        elif command -v runuser >/dev/null 2>&1; then
            exec runuser -u "$RUN_AS" -- bash "$SELF" "$@"
        fi
    fi
    echo "[-] Jangan jalankan ToonAmora dengan sudo/root." >&2
    echo "    Jalankan langsung sebagai user biasa: bash \"$SELF\"" >&2
    exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"

# Clear screen
clear

# ANSI Color Codes
GREEN="\033[92m"
YELLOW="\033[93m"
RED="\033[91m"
BLUE="\033[94m"
CYAN="\033[96m"
RESET="\033[0m"
BOLD="\033[1m"

# Backend and preloader are native Rust binaries.
RUST_DIR="rust-server"
RUST_WEB_BIN="$RUST_DIR/target/release/toonamora-server"
PRELOAD_BIN="$RUST_DIR/target/release/toonamora-preload"
MIN_RUST_VERSION="1.85.0"

SERVICES_TYPE="web"
RUN_PRELOADER_ON_START=false
PRELOADER_COMMAND=""

# Load environment variables from .env before anything reads the tunnel
# defaults.
if [ -f ".env" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
        if [[ ! "$line" =~ ^# ]] && [[ -n "$line" ]]; then
            export "$line"
        fi
    done < .env
fi

# The standalone server binds loopback by default. Only expose it to the LAN
# when the user opts in explicitly; tunnels connect through localhost anyway.
WEB_HOST="${TOONAMORA_HOST:-${MANGATERMUX_HOST:-127.0.0.1}}"

log_installed_pkg() {
    PKG_NAME=$1
    PM_USED=$2
    [ -z "$PM_USED" ] && return
    JSON_FILE="installed_apps.json"
    if [ ! -f "$JSON_FILE" ]; then
        echo "[]" > "$JSON_FILE"
    fi
    CONTENT=$(cat "$JSON_FILE")
    if [ "$CONTENT" == "[]" ] || [ -z "$CONTENT" ]; then
        echo "[{\"pkg\": \"$PKG_NAME\", \"pm\": \"$PM_USED\"}]" > "$JSON_FILE"
    else
        NEW_CONTENT="${CONTENT%]}"
        echo "$NEW_CONTENT, {\"pkg\": \"$PKG_NAME\", \"pm\": \"$PM_USED\"}]" > "$JSON_FILE"
    fi
}

rust_version_ok() {
    command -v rustc &>/dev/null || return 1
    RUSTC_VERSION=$(rustc --version 2>/dev/null | awk '{print $2}')
    [ -n "$RUSTC_VERSION" ] || return 1
    [ "$(printf '%s\n%s\n' "$MIN_RUST_VERSION" "$RUSTC_VERSION" | sort -V | head -n 1)" == "$MIN_RUST_VERSION" ]
}

install_c_toolchain() {
    if command -v cc &>/dev/null || command -v gcc &>/dev/null || command -v clang &>/dev/null; then
        return 0
    fi
    echo -e "${YELLOW}[*] Kompiler C belum tersedia. Menginstal...${RESET}"
    if command -v pkg &>/dev/null; then
        pkg install clang -y &>/dev/null
    elif command -v apk &>/dev/null; then
        apk add build-base &>/dev/null
    elif command -v pacman &>/dev/null; then
        sudo pacman -S --noconfirm gcc &>/dev/null
    elif command -v apt &>/dev/null; then
        sudo apt install -y build-essential &>/dev/null
    elif command -v dnf &>/dev/null; then
        sudo dnf install -y gcc &>/dev/null
    elif command -v zypper &>/dev/null; then
        sudo zypper install -y gcc &>/dev/null
    elif command -v brew &>/dev/null; then
        brew install gcc &>/dev/null
    fi
}

install_rust_toolchain() {
    if rust_version_ok; then
        return 0
    fi

    echo -e "${YELLOW}[*] Toolchain Rust >= $MIN_RUST_VERSION belum tersedia. Menginstal otomatis...${RESET}"
    PM_USED=""
    if command -v pkg &>/dev/null; then
        pkg install rust -y && PM_USED="pkg"
    elif command -v brew &>/dev/null; then
        brew install rust && PM_USED="brew"
    elif command -v nix-env &>/dev/null; then
        nix-env -iA nixpkgs.cargo nixpkgs.rustc && PM_USED="nix-env"
    elif command -v pacman &>/dev/null && ! grep -qi "steamos" /etc/os-release 2>/dev/null; then
        sudo pacman -S --noconfirm rust && PM_USED="pacman"
    elif command -v dnf &>/dev/null; then
        sudo dnf install -y cargo rust && PM_USED="dnf"
    elif command -v zypper &>/dev/null; then
        sudo zypper install -y cargo rust && PM_USED="zypper"
    elif command -v apk &>/dev/null; then
        apk add cargo rust && PM_USED="apk"
    fi

    if ! rust_version_ok; then
        echo -e "${CYAN}[*] Memasang Rust stabil melalui rustup (tanpa sudo)...${RESET}"
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
        export PATH="$HOME/.cargo/bin:$PATH"
        PM_USED="rustup"
    fi

    if ! rust_version_ok; then
        echo -e "${RED}[-] Rust >= $MIN_RUST_VERSION tidak dapat dipasang otomatis.${RESET}"
        echo -e "${RED}    Instal manual dari https://rustup.rs lalu jalankan ulang skrip ini.${RESET}"
        exit 1
    fi
    [ -n "$PM_USED" ] && log_installed_pkg "rust" "$PM_USED"
    [ -n "$PM_USED" ] && log_installed_pkg "cargo" "$PM_USED"
    echo -e "${GREEN}[+] Toolchain Rust siap ($(rustc --version)).${RESET}"
}

ensure_rust_ready() {
    install_rust_toolchain
    install_c_toolchain

    if [ ! -f "$RUST_DIR/Cargo.toml" ]; then
        echo -e "${RED}[-] Sumber Rust tidak ditemukan di $RUST_DIR/.${RESET}"
        exit 1
    fi

    local needs_build=false
    for bin in "$RUST_WEB_BIN" "$PRELOAD_BIN"; do
        [ -x "$bin" ] || needs_build=true
    done
    if [ -x "$RUST_WEB_BIN" ]; then
        if [ "$RUST_DIR/Cargo.toml" -nt "$RUST_WEB_BIN" ] || \
           [ -n "$(find "$RUST_DIR/src" -newer "$RUST_WEB_BIN" -print -quit 2>/dev/null)" ]; then
            needs_build=true
        fi
    fi

    if [ "$needs_build" == "true" ]; then
        echo -e "${CYAN}[*] Membangun backend & preloader Rust (release)...${RESET}"
        echo -e "${YELLOW}[!] Build pertama bisa memakan beberapa menit.${RESET}"
        if ! ( cd "$RUST_DIR" && cargo build --release --bins ); then
            echo -e "${RED}[-] Build Rust gagal. Periksa pesan di atas.${RESET}"
            exit 1
        fi
    fi

    for bin in "$RUST_WEB_BIN" "$PRELOAD_BIN"; do
        if [ ! -x "$bin" ]; then
            echo -e "${RED}[-] Binary Rust tidak ditemukan: $bin${RESET}"
            exit 1
        fi
    done
    echo -e "${GREEN}[+] Backend Rust siap.${RESET}"
}

ensure_database_ready() {
    # Repo menyimpan database sebagai play.db.xz (arsip solid) dan
    # play.db.omz (container SQLite baca-tulis). Container dipakai langsung
    # bila play.db belum ada atau masih pointer Git LFS, jadi tidak perlu
    # mengekstrak database mentah ±104 MB ke disk.
    local db="play.db"
    local archive="play.db.xz"
    local container="play.db.omz"

    if [ -s "$db" ] && [ "$(head -c 16 "$db" 2>/dev/null | tr -d '\0')" != "version https://" ]; then
        return 0
    fi

    if [ -f "$container" ]; then
        echo -e "${GREEN}[+] Memakai database terkompresi baca-tulis: $container${RESET}"
        return 0
    fi

    if [ ! -f "$archive" ]; then
        echo -e "${YELLOW}[!] $db dan $archive tidak ditemukan. Server akan mengunduh katalog saat pertama jalan.${RESET}"
        return 0
    fi

    if [ -s "$db" ]; then
        echo -e "${YELLOW}[!] $db masih berupa pointer Git LFS; mengekstrak ulang dari $archive...${RESET}"
    else
        echo -e "${CYAN}[*] Mengekstrak database dari $archive (sekali saja)...${RESET}"
    fi

    local tmp="$db.tmp.$$"
    if command -v xz &>/dev/null; then
        if ! xz -dc "$archive" > "$tmp"; then
            rm -f "$tmp"
            echo -e "${RED}[-] Gagal mengekstrak $archive.${RESET}"
            return 1
        fi
    elif command -v python3 &>/dev/null; then
        if ! python3 - "$archive" "$tmp" <<'PY'
import lzma
import shutil
import sys

with lzma.open(sys.argv[1], "rb") as src, open(sys.argv[2], "wb") as dst:
    shutil.copyfileobj(src, dst, 1024 * 1024)
PY
        then
            rm -f "$tmp"
            echo -e "${RED}[-] Gagal mengekstrak $archive dengan Python.${RESET}"
            return 1
        fi
    else
        echo -e "${RED}[-] xz tidak tersedia. Instal dulu: pkg install xz-utils / apt install xz-utils${RESET}"
        return 1
    fi

    mv "$tmp" "$db"
    echo -e "${GREEN}[+] Database siap: $db ($(du -h "$db" | cut -f1))${RESET}"
}

detect_local_ip() {
    local ip=""
    ip=$(ip route get 1.1.1.1 2>/dev/null | grep -oE 'src ([0-9]{1,3}\.){3}[0-9]{1,3}' | awk '{print $2}' | head -n 1)
    [ -z "$ip" ] && ip=$(ip -4 addr show 2>/dev/null | grep -oE 'inet ([0-9]{1,3}\.){3}[0-9]{1,3}' | awk '{print $2}' | grep -v '^127\.' | head -n 1)
    [ -z "$ip" ] && ip=$(hostname -I 2>/dev/null | tr ' ' '\n' | grep -v '127.0.0.1' | grep -v '^$' | head -n 1)
    [ -z "$ip" ] && ip=$(ifconfig 2>/dev/null | grep -oE 'inet (addr:)?([0-9]{1,3}\.){3}[0-9]{1,3}' | awk '{print $2}' | sed 's/addr://' | grep -v '^127\.' | head -n 1)
    [ -z "$ip" ] && ip="Tidak terdeteksi"
    echo "$ip"
}

# Parse all arguments to find if -f is active
FORCE_REVERSE=""
for arg in "$@"; do
    if [ "$arg" == "-f" ] || [ "$arg" == "--force" ]; then
        FORCE_REVERSE="-f"
        break
    fi
done

# Parse --limit <n>
FORCE_LIMIT=""
ARGS=("$@")
for ((i = 0; i < ${#ARGS[@]}; i++)); do
    if [ "${ARGS[$i]}" == "--limit" ] && [ $((i + 1)) -lt ${#ARGS[@]} ]; then
        LIMIT_VALUE="${ARGS[$((i + 1))]}"
        if [[ ! "$LIMIT_VALUE" =~ ^[0-9]+$ ]]; then
            echo "[-] --limit membutuhkan angka."
            exit 1
        fi
        FORCE_LIMIT="--limit $LIMIT_VALUE"
        break
    fi
done

if [ "$1" == "--help" ] || [ "$1" == "-h" ]; then
    echo "Pemakaian:"
    echo "  ./run.sh                              Menu interaktif"
    echo "  ./run.sh --downloadgenre [-f]         Preload semua genre"
    echo "  ./run.sh --all [-f]                   Preload semua genre"
    echo "  ./run.sh --chapter                    Cari manga interaktif"
    echo "  ./run.sh --genre <nama> [-f]          Preload satu genre"
    echo "  ./run.sh --manga <slug>               Preload satu manga"
    echo "  ./run.sh --<genre/manga>              Deteksi otomatis genre atau manga"
    echo "  ./run.sh --limit <n>                  Batasi judul per halaman genre"
    echo "  ./run.sh --uninstall                  Uninstall build dan data opsional"
    echo ""
    echo "Flag: -f/--force mulai dari halaman terakhir."
    exit 0
fi

if [ "$1" == "--uninstall" ]; then
        echo -e "${RED}[!] Memulai proses uninstalasi...${RESET}"
        if [ -f "installed_apps.json" ]; then
            echo -e "${CYAN}[*] Menghapus paket sistem yang diinstal skrip...${RESET}"
            JSON_ITEMS=$(grep -E '"pkg"|"pm"' installed_apps.json | tr '\n' ' ' | sed 's/}, {/\n/g' | grep -o '"pkg": *"[^"]*".*"pm": *"[^"]*"')
            while read -u 3 -r line; do
                pkg=$(echo "$line" | sed -n 's/.*"pkg": *"\([^"]*\)".*/\1/p')
                pm=$(echo "$line" | sed -n 's/.*"pm": *"\([^"]*\)".*/\1/p')
                if [ -n "$pkg" ] && [ -n "$pm" ]; then
                    read -p "Apakah Anda ingin menghapus paket '$pkg' (diinstal via $pm)? [y/N]: " confirm
                    if [[ "$confirm" =~ ^[Yy]$ ]]; then
                        echo -e "${YELLOW}[*] Menghapus $pkg menggunakan $pm...${RESET}"
                        case "$pm" in
                            brew) brew uninstall "$pkg" ;;
                            pkg) pkg uninstall "$pkg" -y ;;
                            pkg_add) sudo pkg_delete "$pkg" ;;
                            pkgin) sudo pkgin -y remove "$pkg" ;;
                            yay) yay -Rns --noconfirm "$pkg" ;;
                            pacman) sudo pacman -Rns --noconfirm "$pkg" ;;
                            nix-env) nix-env -e "nixpkgs.$pkg" ;;
                            apt) sudo apt remove -y "$pkg" ;;
                            dnf) sudo dnf remove -y "$pkg" ;;
                            zypper) sudo zypper remove -y "$pkg" ;;
                            apk) apk del "$pkg" ;;
                        esac
                    else
                        echo -e "${GREEN}[+] Melewati penghapusan '$pkg'.${RESET}"
                    fi
                fi
            done 3<<< "$JSON_ITEMS"
            
            read -p "Hapus file rekam jejak instalasi (installed_apps.json)? [y/N]: " confirm_log
            if [[ "$confirm_log" =~ ^[Yy]$ ]]; then
                rm -f installed_apps.json
            fi
        fi
        
        echo -e "${CYAN}[*] Membersihkan binary tunneling & artefak build...${RESET}"
        read -p "Hapus file binary portabel (ngrok/cloudflared) dan hasil build Rust? [y/N]: " confirm_env
        if [[ "$confirm_env" =~ ^[Yy]$ ]]; then
            rm -f ./ngrok ./cloudflared
            if [ -d "$(pwd)/rust-server/target" ]; then
                rm -rf "$(pwd)/rust-server/target"
            fi
            echo -e "${GREEN}[+] File dan artefak build dihapus.${RESET}"
        else
            echo -e "${GREEN}[+] Melewati penghapusan binary portabel.${RESET}"
        fi
        
        if [ -f ".nomedia" ]; then
            echo -e "${GREEN}[+] File .nomedia ditemukan. Folder proyek otomatis dipertahankan.${RESET}"
        else
            read -p "Apakah Anda ingin menghapus SEGERA seluruh folder proyek ini beserta isinya? [y/N]: " confirm_folder
            if [[ "$confirm_folder" =~ ^[Yy]$ ]]; then
                echo -e "${RED}[!] Menghapus folder proyek...${RESET}"
                PROJECT_DIR=$(pwd)
                cd ..
                rm -rf "$PROJECT_DIR"
                echo -e "${GREEN}[+] Penghapusan proyek selesai!${RESET}"
            else
                echo -e "${GREEN}[+] Folder proyek tetap dipertahankan.${RESET}"
            fi
        fi
        exit 0
fi

# Semua jalur selain --uninstall memakai binary Rust, jadi pastikan toolchain
# dan hasil build tersedia sebelum preloader atau layanan dijalankan.
ensure_database_ready
ensure_rust_ready

if [ -n "$1" ]; then
    IS_GENRE=false
    if [ "$1" == "--downloadgenre" ] || [ "$1" == "--all" ]; then
        PRELOADER_COMMAND="\"$PRELOAD_BIN\" --all $FORCE_REVERSE $FORCE_LIMIT"
        PRELOAD_TITLE="SELURUH genre komik"
        PRELOAD_MODE_NAME="MODE PRA-UNDUH CACHE GENRE MANGA"
    elif [ "$1" == "--genre" ] && [ -n "$2" ]; then
        IS_GENRE=true
        PRELOADER_COMMAND="\"$PRELOAD_BIN\" --genre \"$2\" $FORCE_REVERSE $FORCE_LIMIT"
        PRELOAD_TITLE="genre $2"
        PRELOAD_MODE_NAME="MODE PRA-UNDUH CACHE GENRE MANGA"
    elif [ "$1" == "--manga" ] && [ -n "$2" ]; then
        PRELOADER_COMMAND="\"$PRELOAD_BIN\" --manga \"$2\""
        PRELOAD_TITLE="seluruh chapter manga $2"
        PRELOAD_MODE_NAME="MODE PRA-UNDUH CHAPTER MANGA"
    elif [ "$1" == "--chapter" ]; then
        PRELOADER_COMMAND="\"$PRELOAD_BIN\" --chapter"
        PRELOAD_TITLE="pencarian interaktif"
        PRELOAD_MODE_NAME="PENCARIAN MANGA INTERAKTIF"
    elif [[ "$1" == --* ]]; then
        GENRE_NAME="${1#--}"
        GENRE_PRINT=$(echo "$GENRE_NAME" | sed 's/-/ /g' | awk '{for(i=1;i<=NF;i++)sub(/./,toupper(substr($i,1,1)),$i)}1')
        
        # Check if the argument is one of the 35 genres
        IS_GENRE=false
        GENRE_LOWER=$(echo "$GENRE_NAME" | tr '[:upper:]' '[:lower:]')
        GENRES=("action" "adventure" "comedy" "drama" "fantasy" "historical" "horror" "martial-arts" "mystery" "psychological" "romance" "school-life" "sci-fi" "slice-of-life" "supernatural" "tragedy" "academy" "adult" "gender-bender" "harem" "josei" "mecha" "ecchi" "smut" "doujinshi" "yuri" "yaoi" "shounen" "shoujo" "seinen" "isekai" "magic" "super-power" "thriller" "sports")
        
        for g in "${GENRES[@]}"; do
            if [ "$g" == "$GENRE_LOWER" ]; then
                IS_GENRE=true
                break
            fi
        done
        
        if [ "$IS_GENRE" == "true" ]; then
            PRELOADER_COMMAND="\"$PRELOAD_BIN\" --genre $GENRE_NAME $FORCE_REVERSE $FORCE_LIMIT"
            PRELOAD_TITLE="genre $GENRE_PRINT"
            PRELOAD_MODE_NAME="MODE PRA-UNDUH CACHE GENRE MANGA"
        else
            PRELOADER_COMMAND="\"$PRELOAD_BIN\" --manga $GENRE_NAME"
            PRELOAD_TITLE="seluruh chapter manga $GENRE_PRINT"
            PRELOAD_MODE_NAME="MODE PRA-UNDUH CHAPTER MANGA"
        fi
    fi
    
    if [ -n "$FORCE_REVERSE" ] && { [ "$IS_GENRE" == "true" ] || [ "$1" == "--downloadgenre" ] || [ "$1" == "--all" ]; }; then
        PRELOAD_TITLE="$PRELOAD_TITLE (Mulai Mundur dari Halaman Terakhir)"
    fi
    
    if [ -n "$PRELOADER_COMMAND" ]; then
        clear
        echo -e "${BLUE}${BOLD}=======================================================${RESET}"
        echo -e "${BLUE}${BOLD}        $PRELOAD_MODE_NAME               ${RESET}"
        echo -e "${BLUE}${BOLD}=======================================================${RESET}"
        echo -e "Target Caching: ${YELLOW}${BOLD}$PRELOAD_TITLE${RESET}"
        echo -e ""
        echo -e "${CYAN}${BOLD}Pilih mode eksekusi:${RESET}"
        echo -e "  ${GREEN}1)${RESET} Download Langsung (Hanya Download Data, Tanpa Menjalankan Web)"
        echo -e "  ${GREEN}2)${RESET} Jalankan Web dan Download Langsung (Bisa Sambil Baca)"
        echo -e "${CYAN}-------------------------------------------------------${RESET}"
        read -p "Masukkan pilihan Anda [1 atau 2, default: 2]: " PILIHAN_MODE
        
        if [ -z "$PILIHAN_MODE" ]; then
            PILIHAN_MODE="2"
        fi
        
        if [ "$PILIHAN_MODE" == "1" ]; then
            echo -e "\n${CYAN}[*] Memulai pra-unduh langsung...${RESET}"
            eval $PRELOADER_COMMAND
            exit 0
        elif [ "$PILIHAN_MODE" == "2" ]; then
            echo -e "\n${GREEN}[*] Mengaktifkan Web Server + Pra-Unduh simultan...${RESET}"
            RUN_PRELOADER_ON_START=true
        else
            echo -e "\n${GREEN}[*] Mengaktifkan Web Server + Pra-Unduh simultan (Default)...${RESET}"
            RUN_PRELOADER_ON_START=true
        fi
    fi
fi

echo -e "${BLUE}${BOLD}=======================================================${RESET}"
echo -e "${BLUE}${BOLD}      MANGA WEB SERVER LAUNCHER         ${RESET}"
echo -e "${BLUE}${BOLD}=======================================================${RESET}"

# Check if running in Termux
IS_TERMUX=false
if [[ "$(pwd)" == /data/data/com.termux/* ]] || [ -n "$TERMUX_VERSION" ]; then
    IS_TERMUX=true
fi

activate_wake_lock() {
    if [ "$IS_TERMUX" = true ] && command -v termux-wake-lock &>/dev/null; then
        termux-wake-lock
        echo -e "${GREEN}[*] Termux Wake-Lock diaktifkan (mencegah CPU sleep)${RESET}"
    fi
}

release_wake_lock() {
    if [ "$IS_TERMUX" = true ] && command -v termux-wake-unlock &>/dev/null; then
        termux-wake-unlock
        echo -e "${YELLOW}[*] Termux Wake-Lock dilepas${RESET}"
    fi
}

# Termux DNS Repair (Fixes Go DNS lookup issue for Ngrok and Cloudflare Tunnels)
if [ "$IS_TERMUX" = true ] && [ -n "$PREFIX" ]; then
    mkdir -p "$PREFIX/etc"
    if [ ! -f "$PREFIX/etc/resolv.conf" ] || ! grep -q "8.8.8.8" "$PREFIX/etc/resolv.conf"; then
        echo -e "nameserver 8.8.8.8\nnameserver 8.8.4.4" > "$PREFIX/etc/resolv.conf"
        echo -e "${GREEN}[*] Konfigurasi DNS Termux diperbaiki untuk Ngrok/Cloudflare${RESET}"
    fi
fi

# Setup termux-chroot prefix for Go DNS fix
CHROOT_PREFIX=""
if [ "$IS_TERMUX" = true ]; then
    if ! command -v termux-chroot &>/dev/null; then
        echo -e "${YELLOW}[*] Mendeteksi Termux: Menginstal paket proot dan resolv-conf untuk perbaikan DNS...${RESET}"
        pkg install proot resolv-conf -y &>/dev/null
    fi
    if command -v termux-chroot &>/dev/null; then
        CHROOT_PREFIX="termux-chroot"
    fi
fi




# Backend native Rust sudah dipastikan oleh ensure_rust_ready().
RUST_WEB_READY=true

# 3. Tunnel Configuration (Ngrok / Cloudflare)
TUNNEL_TYPE="none"
PUBLIC_URL=""
CF_PID=""
NG_PID=""

# Check if running in Linux/Unix environment
echo -e "\n${BLUE}${BOLD}=======================================================${RESET}"
echo -e "${GREEN}${BOLD}   AKSES BEDA JARINGAN (ONLINE / TUNNELING) CONFIG   ${RESET}"
echo -e "${BLUE}${BOLD}=======================================================${RESET}"
echo -e "Apakah Anda ingin membuat web ini online agar bisa diakses dari"
echo -e "luar rumah / beda jaringan?"
echo -e "1) Tidak (Hanya lokal wifi/HP)"
echo -e "2) Gunakan Cloudflare Tunnel (Gratis, Tanpa Daftar, Paling Mudah!)"
echo -e "3) Gunakan Ngrok (Butuh Authtoken dari ngrok.com)"
echo -e ""

# Determine the default option
DEF_TUNNEL=${DEFAULT_TUNNEL:-1}
if [ "$DEF_TUNNEL" == "1" ]; then
    PROMPT_TUNNEL="1 (Tidak)"
elif [ "$DEF_TUNNEL" == "2" ]; then
    PROMPT_TUNNEL="2 (Cloudflare)"
elif [ "$DEF_TUNNEL" == "3" ]; then
    PROMPT_TUNNEL="3 (Ngrok)"
fi

read -p "Masukkan pilihan Anda (1, 2, atau 3, atau Enter untuk $PROMPT_TUNNEL): " tunnel_pilihan

# Apply default if empty
if [ -z "$tunnel_pilihan" ]; then
    tunnel_pilihan="$DEF_TUNNEL"
fi

# Save choice to .env if it has changed
if [ "$tunnel_pilihan" != "$DEFAULT_TUNNEL" ]; then
    if [ -f ".env" ]; then
        grep -v "DEFAULT_TUNNEL" .env > .env.tmp && mv .env.tmp .env
    fi
    echo "DEFAULT_TUNNEL=$tunnel_pilihan" >> .env
fi

if [ "$tunnel_pilihan" == "2" ]; then
    TUNNEL_TYPE="cloudflare"
elif [ "$tunnel_pilihan" == "3" ]; then
    TUNNEL_TYPE="ngrok"
fi

# Automatic termux-chroot mapping status
if [ "$IS_TERMUX" = true ] && [ "$TUNNEL_TYPE" != "none" ] && [ -n "$CHROOT_PREFIX" ]; then
    echo -e "${GREEN}[*] Mengaktifkan mode otomatis termux-chroot untuk koneksi terowongan${RESET}"
fi

# Setup Cloudflare Tunnel
if [ "$TUNNEL_TYPE" == "cloudflare" ]; then
    echo -e "${CYAN}[*] Mempersiapkan Cloudflare Tunnel...${RESET}"
    if ! command -v cloudflared &>/dev/null; then
        # Verify if existing file is a valid binary and runs on this architecture
        if [ -f "./cloudflared" ] && [ $(wc -c < "./cloudflared") -gt 100000 ] && ./cloudflared --version &>/dev/null; then
            CF_COMMAND="./cloudflared"
        else
            if [ -f "/etc/NIXOS" ] || grep -qi "nixos" /etc/os-release 2>/dev/null; then
                echo -e "${YELLOW}[*] NixOS terdeteksi. Menginstal cloudflared via nix-env...${RESET}"
                nix-env -iA nixpkgs.cloudflared
                CF_COMMAND="cloudflared"
            else
                # Delete corrupted or empty file
                rm -f "./cloudflared"
                echo -e "${YELLOW}[*] cloudflared belum terinstal atau rusak. Mengunduh versi mandiri gratis...${RESET}"
                OS_NAME=$(uname -s)
                ARCH=$(uname -m)
            CF_URL=""
            
            if [ "$OS_NAME" == "Darwin" ]; then
                if [[ "$ARCH" == "arm64" ]] || [[ "$ARCH" == "aarch64" ]]; then
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-darwin-arm64.tgz"
                else
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-darwin-amd64.tgz"
                fi
            elif [[ "$OS_NAME" == *"BSD" ]]; then
                if [[ "$ARCH" == "x86_64" ]] || [[ "$ARCH" == "amd64" ]]; then
                    # Official freebsd binary has no .tgz
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-freebsd-amd64"
                fi
            else
                if [[ "$ARCH" == "aarch64" ]] || [[ "$ARCH" == "arm64" ]]; then
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm64"
                elif [[ "$ARCH" == "arm"* ]]; then
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm"
                elif [[ "$ARCH" == "x86_64" ]] || [[ "$ARCH" == "amd64" ]]; then
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64"
                elif [[ "$ARCH" == "i686" ]] || [[ "$ARCH" == "i386" ]]; then
                    CF_URL="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-386"
                fi
            fi
            
            if [ -n "$CF_URL" ]; then
                if [[ "$CF_URL" == *".tgz" ]]; then
                    curl -L -o cloudflared.tgz "$CF_URL"
                    tar -xzf cloudflared.tgz
                    rm cloudflared.tgz
                else
                    curl -L -o cloudflared "$CF_URL"
                fi
                chmod +x cloudflared
                CF_COMMAND="./cloudflared"
            else
                echo -e "${RED}[-] Arsitektur tidak didukung untuk auto-download Cloudflare Tunnel.${RESET}"
                TUNNEL_TYPE="none"
            fi
            fi
        fi
    else
        CF_COMMAND="cloudflared"
    fi
fi

# Jalankan tunnel Cloudflare. Jika token tunnel bernama tersedia, pakai itu
# supaya domain tetap (mis. toonamora.my.id). Jika tidak, pakai quick tunnel.
start_cloudflare_tunnel() {
    local log_file="logs/cf_tunnel.log"
    local token_file="${CF_TOKEN_FILE:-$HOME/.cloudflared/toonamora.token}"
    local named_domain="${CF_TUNNEL_DOMAIN:-toonamora.my.id}"
    local use_named=0
    [ -f "$token_file" ] && [ -n "$named_domain" ] && use_named=1

    rm -f "$log_file"
    if [ "$use_named" == "1" ]; then
        echo -e "${GREEN}[*] Memakai tunnel Cloudflare bernama: ${named_domain}${RESET}"
        TUNNEL_TOKEN="$(cat "$token_file")" nohup $CF_COMMAND tunnel --no-autoupdate --url http://localhost:8080 run > "$log_file" 2>&1 &
    else
        nohup $CF_COMMAND tunnel --no-autoupdate --url http://localhost:8080 > "$log_file" 2>&1 &
    fi
    CF_PID=$!

    local i url
    for i in $(seq 1 15); do
        if [ "$use_named" == "1" ]; then
            if grep -q 'Registered tunnel connection' "$log_file" 2>/dev/null; then
                PUBLIC_URL="https://${named_domain}"
                return 0
            fi
        else
            url=$(grep -o 'https://[a-zA-Z0-9-]*\.trycloudflare\.com' "$log_file" 2>/dev/null | head -n 1)
            if [ -n "$url" ]; then
                PUBLIC_URL="$url"
                return 0
            fi
        fi
        sleep 1
    done

    echo -e "${YELLOW}[!] Tunnel Cloudflare belum terhubung. Cek ${log_file}.${RESET}"
    return 1
}

# Setup Ngrok
if [ "$TUNNEL_TYPE" == "ngrok" ]; then
    echo -e "${CYAN}[*] Mempersiapkan Ngrok...${RESET}"
    if ! command -v ngrok &>/dev/null; then
        # Verify if existing file is a valid binary and runs on this architecture
        if [ -f "./ngrok" ] && [ $(wc -c < "./ngrok") -gt 100000 ] && ./ngrok --version &>/dev/null; then
            NG_COMMAND="./ngrok"
        else
            if [ -f "/etc/NIXOS" ] || grep -qi "nixos" /etc/os-release 2>/dev/null; then
                echo -e "${YELLOW}[*] NixOS terdeteksi. Menginstal ngrok via nix-env...${RESET}"
                nix-env -iA nixpkgs.ngrok
                NG_COMMAND="ngrok"
            else
                # Delete corrupted or empty file
                rm -f "./ngrok"
                echo -e "${YELLOW}[*] ngrok belum terinstal atau rusak. Mengunduh versi mandiri...${RESET}"
                OS_NAME=$(uname -s)
                ARCH=$(uname -m)
            NG_URL=""
            
            if [ "$OS_NAME" == "Darwin" ]; then
                if [[ "$ARCH" == "arm64" ]] || [[ "$ARCH" == "aarch64" ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-darwin-arm64.zip"
                else
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-darwin-amd64.zip"
                fi
            elif [[ "$OS_NAME" == *"BSD" ]]; then
                if [[ "$ARCH" == "x86_64" ]] || [[ "$ARCH" == "amd64" ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-freebsd-amd64.tgz"
                fi
            else
                if [[ "$ARCH" == "aarch64" ]] || [[ "$ARCH" == "arm64" ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-arm64.tgz"
                elif [[ "$ARCH" == "arm"* ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-arm.tgz"
                elif [[ "$ARCH" == "x86_64" ]] || [[ "$ARCH" == "amd64" ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-amd64.tgz"
                elif [[ "$ARCH" == "i686" ]] || [[ "$ARCH" == "i386" ]]; then
                    NG_URL="https://bin.equinox.io/c/bNyj1mQVY4c/ngrok-v3-stable-linux-386.tgz"
                fi
            fi

            if [ -n "$NG_URL" ]; then
                if [[ "$NG_URL" == *".zip" ]]; then
                    curl -L -o ngrok.zip "$NG_URL"
                    unzip -o ngrok.zip
                    rm ngrok.zip
                else
                    curl -L -o ngrok.tgz "$NG_URL"
                    tar -xzf ngrok.tgz
                    rm ngrok.tgz
                fi
                chmod +x ngrok
                NG_COMMAND="./ngrok"
            else
                echo -e "${RED}[-] Arsitektur tidak didukung untuk auto-download Ngrok.${RESET}"
                TUNNEL_TYPE="none"
            fi
            fi
        fi
    else
        NG_COMMAND="ngrok"
    fi
    
    if [ "$TUNNEL_TYPE" == "ngrok" ]; then
        # Check if NGROK_AUTHTOKEN is set in the environment
        if [ -z "$NGROK_AUTHTOKEN" ]; then
            echo -e "\n${YELLOW}[!] NGROK_AUTHTOKEN belum dikonfigurasi di file .env.${RESET}"
            echo -e "Daftar gratis di ${CYAN}https://dashboard.ngrok.com/get-started/your-authtoken${RESET} lalu copy tokennya."
            read -p "Masukkan Ngrok Authtoken Anda: " ngrok_token
            if [ -n "$ngrok_token" ]; then
                # Clean up existing NGROK_AUTHTOKEN lines if present to prevent duplicates
                if [ -f ".env" ]; then
                    grep -v "NGROK_AUTHTOKEN" .env > .env.tmp && mv .env.tmp .env
                fi
                echo "NGROK_AUTHTOKEN=$ngrok_token" >> .env
                export NGROK_AUTHTOKEN="$ngrok_token"
                echo -e "${GREEN}[+] Authtoken disimpan ke .env dan dikonfigurasi!${RESET}"
            else
                echo -e "${RED}[-] Token kosong. Pembatalan tunnel.${RESET}"
                TUNNEL_TYPE="none"
            fi
        fi
    fi
fi

# Add termux-chroot prefix if available to resolve Go DNS resolution issues on Android
if [ -n "$CHROOT_PREFIX" ]; then
    [ "$TUNNEL_TYPE" == "cloudflare" ] && [ -n "$CF_COMMAND" ] && CF_COMMAND="$CHROOT_PREFIX $CF_COMMAND"
    [ "$TUNNEL_TYPE" == "ngrok" ] && [ -n "$NG_COMMAND" ] && NG_COMMAND="$CHROOT_PREFIX $NG_COMMAND"
fi

# 4. Running the Services
echo -e "\n${YELLOW}[*] Memeriksa dan mematikan skrip yang sedang berjalan...${RESET}"
pkill -9 -f toonamora-server &>/dev/null
pkill -9 -f toonamora-preload &>/dev/null
pkill -9 -f cloudflared &>/dev/null
pkill -9 -f ngrok &>/dev/null
pkill -9 -f vite &>/dev/null
pkill -9 -f "npm run dev" &>/dev/null
sleep 1 # Wait for processes to fully terminate

if [ "$RUN_PRELOADER_ON_START" == "true" ]; then
    pilihan="1"
else
    echo -e "Pilih mode untuk menjalankan sistem:"
    echo -e "1) Foreground (Berjalan langsung di terminal, matikan dengan Ctrl+C)"
    echo -e "2) Background (Berjalan di latar belakang, server tetap aktif jika Termux ditutup)"
    echo -e ""
    
    # Determine the default option
    DEF_MODE=${DEFAULT_MODE:-1}
    if [ "$DEF_MODE" == "1" ]; then
        PROMPT_MODE="1 (Foreground)"
    else
        PROMPT_MODE="2 (Background)"
    fi
    
    read -p "Masukkan pilihan Anda (1 atau 2, atau Enter untuk $PROMPT_MODE): " pilihan
    
    # Apply default if empty
    if [ -z "$pilihan" ]; then
        pilihan="$DEF_MODE"
    fi
    
    # Save choice to .env if it has changed
    if [ "$pilihan" != "$DEFAULT_MODE" ]; then
        if [ -f ".env" ]; then
            grep -v "DEFAULT_MODE" .env > .env.tmp && mv .env.tmp .env
        fi
        echo "DEFAULT_MODE=$pilihan" >> .env
    fi
fi

if [ "$pilihan" == "2" ]; then
    echo -e "${CYAN}[*] Menjalankan layanan terpilih di latar belakang...${RESET}"
    activate_wake_lock
    
    if [ "$SERVICES_TYPE" == "web" ] || [ "$SERVICES_TYPE" == "both" ]; then
        nohup "$RUST_WEB_BIN" > logs/web.log 2>&1 &
        echo -e "${GREEN}[+] Web Reader dijalankan di latar belakang (log: web.log)${RESET}"
        
        # Start Tunnels in Background
        if [ "$TUNNEL_TYPE" == "cloudflare" ]; then
            echo -e "${CYAN}[*] Menunggu URL publik dari Cloudflare...${RESET}"
            start_cloudflare_tunnel
        elif [ "$TUNNEL_TYPE" == "ngrok" ]; then
            NG_ARGS="http 8080 --log=stdout"
            if [ -n "$NGROK_DOMAIN" ]; then
                NG_ARGS="http 8080 --domain=$NGROK_DOMAIN --log=stdout"
            fi
            nohup $NG_COMMAND $NG_ARGS > logs/ngrok.log 2>&1 &
            echo -e "${CYAN}[*] Menunggu URL publik dari Ngrok...${RESET}"
            sleep 6
            PUBLIC_URL=$(grep -oE 'url="?https://[a-zA-Z0-9.-]*' logs/ngrok.log | head -n 1 | sed 's/url="*//')
            if [ -z "$PUBLIC_URL" ]; then
                if grep -qi "session" logs/ngrok.log || grep -qi "limit" logs/ngrok.log || grep -qi "active" logs/ngrok.log; then
                    echo -e "${YELLOW}[!] Konflik Ngrok Terdeteksi: Akun Ngrok Anda sedang aktif di perangkat lain (Laptop/PC).${RESET}"
                    echo -e "${YELLOW}[*] Menjalankan tanpa Ngrok (akses lokal tetap aktif).${RESET}"
                    TUNNEL_TYPE="none"
                else
                    echo -e "${RED}[!] Gagal mendapatkan URL dari Ngrok. Log error:${RESET}"
                    [ -f "logs/ngrok.log" ] && cat logs/ngrok.log
                fi
            fi
        fi
    fi
    
    LOCAL_IP=$(detect_local_ip)
    
    echo -e "\n${GREEN}[+] Layanan berhasil dijalankan!${RESET}"
    echo -e "${CYAN}-------------------------------------------------------${RESET}"
    if [ "$SERVICES_TYPE" == "web" ] || [ "$SERVICES_TYPE" == "both" ]; then
        echo -e "${BOLD}   AKSES WEB MANGA & API SEKARANG GABUNG DI SINI:${RESET}"
        echo -e "   Lokal Komputer : http://localhost:8080"
        if [ "$WEB_HOST" == "0.0.0.0" ] || [ "$WEB_HOST" == "::" ]; then
            echo -e "   Lokal Jaringan : http://$LOCAL_IP:8080"
        else
            echo -e "   Hanya perangkat ini (bind 127.0.0.1; set TOONAMORA_HOST=0.0.0.0 untuk LAN)"
        fi
        if [ -n "$PUBLIC_URL" ]; then
            echo -e "   ONLINE TUNNEL : ${GREEN}${BOLD}$PUBLIC_URL${RESET}"
        fi
        echo -e "${CYAN}-------------------------------------------------------${RESET}"
    fi
    echo -e "${YELLOW}[*] Untuk mematikan, ketik: pkill -f toonamora-server && pkill -f toonamora-preload && pkill -f cloudflared && pkill -f ngrok${RESET}"
else
    echo -e "${CYAN}[*] Menjalankan layanan terpilih...${RESET}"
    activate_wake_lock
    
    if [ "$SERVICES_TYPE" == "web" ] || [ "$SERVICES_TYPE" == "both" ]; then
        # Start Tunnels
        if [ "$TUNNEL_TYPE" == "cloudflare" ]; then
            echo -e "${CYAN}[*] Menunggu URL publik dari Cloudflare...${RESET}"
            start_cloudflare_tunnel
        elif [ "$TUNNEL_TYPE" == "ngrok" ]; then
            rm -f logs/ngrok.log
            NG_ARGS="http 8080 --log=stdout"
            if [ -n "$NGROK_DOMAIN" ]; then
                NG_ARGS="http 8080 --domain=$NGROK_DOMAIN --log=stdout"
            fi
            $NG_COMMAND $NG_ARGS > logs/ngrok.log 2>&1 &
            NG_PID=$!
            echo -e "${CYAN}[*] Menunggu URL publik dari Ngrok...${RESET}"
            sleep 6
            PUBLIC_URL=$(grep -oE 'url="?https://[a-zA-Z0-9.-]*' logs/ngrok.log | head -n 1 | sed 's/url="*//')
            if [ -z "$PUBLIC_URL" ]; then
                if grep -qi "session" logs/ngrok.log || grep -qi "limit" logs/ngrok.log || grep -qi "active" logs/ngrok.log; then
                    echo -e "${YELLOW}[!] Konflik Ngrok Terdeteksi: Akun Ngrok Anda sedang aktif di perangkat lain (Laptop/PC).${RESET}"
                    echo -e "${YELLOW}[*] Menjalankan tanpa Ngrok (akses lokal tetap aktif).${RESET}"
                    TUNNEL_TYPE="none"
                else
                    echo -e "${RED}[!] Gagal mendapatkan URL dari Ngrok. Log error:${RESET}"
                    [ -f "logs/ngrok.log" ] && cat logs/ngrok.log
                fi
            fi
        fi
        
        LOCAL_IP=$(detect_local_ip)
        
        echo -e "${CYAN}-------------------------------------------------------${RESET}"
        echo -e "${BOLD}   AKSES WEB MANGA & API SEKARANG GABUNG DI SINI:${RESET}"
        echo -e "   Lokal Komputer : http://localhost:8080"
        if [ "$WEB_HOST" == "0.0.0.0" ] || [ "$WEB_HOST" == "::" ]; then
            echo -e "   Lokal Jaringan : http://$LOCAL_IP:8080"
        else
            echo -e "   Hanya perangkat ini (bind 127.0.0.1; set TOONAMORA_HOST=0.0.0.0 untuk LAN)"
        fi
        if [ -n "$PUBLIC_URL" ]; then
            echo -e "   ONLINE TUNNEL : ${GREEN}${BOLD}$PUBLIC_URL${RESET}"
        fi
        echo -e "${CYAN}-------------------------------------------------------${RESET}"
    fi

    while true; do
        IS_RESTARTING=false
        
        WEB_PID=""
        
        if [ "$RUN_PRELOADER_ON_START" == "true" ]; then
            mkdir -p logs
        fi

        if [ "$SERVICES_TYPE" == "web" ] || [ "$SERVICES_TYPE" == "both" ]; then
            if [ "$RUN_PRELOADER_ON_START" == "true" ]; then
                "$RUST_WEB_BIN" > logs/web.log 2>&1 &
            else
                "$RUST_WEB_BIN" &
            fi
            WEB_PID=$!
        fi
        
        if [ "$RUN_PRELOADER_ON_START" == "true" ]; then
            echo -e "\n${GREEN}[*] Memulai preloader di latar depan...${RESET}"
            echo -e "${YELLOW}[*] Output Web Reader dialihkan ke logs/web.log agar layar bersih.${RESET}\n"
            eval $PRELOADER_COMMAND
            RUN_PRELOADER_ON_START=false
        fi
        
        # Cleanup trap
        trap "kill $WEB_PID $CF_PID $NG_PID &>/dev/null; release_wake_lock; exit 0" SIGINT SIGTERM
        
        echo -e "\n${YELLOW}[*] Bantuan: [r] Restart | [c] Cek Status | [q] Keluar${RESET}\n"
        
        # Monitor
        while [ -n "$WEB_PID" ] && kill -0 $WEB_PID &>/dev/null; do
            read -t 1 -n 1 -r key
            if [ "$key" == "r" ] || [ "$key" == "R" ]; then
                echo -e "\n\n${CYAN}[*] Memeriksa pembaruan dari GitHub (git pull)...${RESET}"
                git pull origin main
                echo -e "\n${CYAN}[*] Merestart layanan secara instan...${RESET}\n"
                IS_RESTARTING=true
                kill $WEB_PID &>/dev/null
                [ -n "$WEB_PID" ] && wait $WEB_PID 2>/dev/null
                sleep 1
                break
            elif [ "$key" == "c" ] || [ "$key" == "C" ]; then
                echo -e "\n\n${YELLOW}[*] Memeriksa status proses aktif saat ini...${RESET}"
                if [ -n "$WEB_PID" ] && kill -0 $WEB_PID &>/dev/null; then
                    echo -e "   🌐 Web Server  : ${GREEN}AKTIF${RESET} (PID: $WEB_PID)"
                else
                    echo -e "   🌐 Web Server  : ${RED}MATI${RESET}"
                fi
                echo ""
            elif [ "$key" == "q" ] || [ "$key" == "Q" ]; then
                echo -e "\n\n${RED}[!] Menghentikan seluruh layanan dan keluar...${RESET}"
                kill $WEB_PID $CF_PID $NG_PID &>/dev/null
                [ -n "$WEB_PID" ] && wait $WEB_PID 2>/dev/null
                release_wake_lock
                echo -e "${GREEN}[*] Seluruh proses berhasil dihentikan. Sampai jumpa!${RESET}"
                exit 0
            fi
        done
        
        if [ "$IS_RESTARTING" = false ]; then
            kill $WEB_PID &>/dev/null
            echo -e "\n${RED}[-] Layanan berhenti.${RESET}"
            read -p "Tekan [r] untuk merestart atau [q] untuk keluar: " key_pilihan
            if [ "$key_pilihan" == "q" ] || [ "$key_pilihan" == "Q" ]; then
                # Clean up tunnels on exit
                kill $CF_PID $NG_PID &>/dev/null
                release_wake_lock
                exit 0
            fi
            echo -e "\n${CYAN}[*] Memeriksa pembaruan dari GitHub (git pull)...${RESET}"
            git pull origin main
            echo -e "\n${CYAN}[*] Memulai ulang layanan...${RESET}\n"
        fi
    done
fi
