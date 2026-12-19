#!/usr/bin/env bash
# Portable Android toolchain for ToonAmora (no Android Studio, no root install).
#
# Installs:
#   - Temurin JDK 17
#   - Android command-line tools
#   - platform-tools, platform, build-tools, NDK, CMake
#   - Rust Android targets
#
# Everything lives under $TOONAMORA_ANDROID_HOME (default: ~/Android/ToonAmora).
# Source the generated env.sh before running Tauri Android commands.
set -euo pipefail

ROOT="${TOONAMORA_ANDROID_HOME:-$HOME/Android/ToonAmora}"
JDK_DIR="$ROOT/jdk-17"
SDK_DIR="$ROOT/sdk"
TMP="$ROOT/tmp"
API="${TOONAMORA_ANDROID_API:-35}"
BUILD_TOOLS="${TOONAMORA_BUILD_TOOLS:-35.0.0}"
NDK_VERSION="${TOONAMORA_NDK_VERSION:-27.2.12479018}"
CMAKE_VERSION="${TOONAMORA_CMAKE_VERSION:-3.22.1}"

mkdir -p "$ROOT" "$TMP" "$SDK_DIR"

if ! command -v curl >/dev/null 2>&1; then
    echo "curl belum terpasang." >&2
    exit 1
fi
if ! command -v unzip >/dev/null 2>&1; then
    echo "unzip belum terpasang." >&2
    exit 1
fi

# ── JDK 17 ─────────────────────────────────────────────────────────
if [ ! -x "$JDK_DIR/bin/java" ]; then
    echo "[1/4] Mengunduh Temurin JDK 17..."
    JDK_URL="https://github.com/adoptium/temurin17-binaries/releases/download/jdk-17.0.13%2B11/OpenJDK17U-jdk_x64_linux_hotspot_17.0.13_11.tar.gz"
    rm -f "$TMP/jdk17.tar.gz"
    if ! curl -fL --retry 5 --retry-delay 2 --retry-all-errors \
        "$JDK_URL" -o "$TMP/jdk17.tar.gz"; then
        echo "GitHub gagal, mencoba API Adoptium..."
        curl -fL --retry 3 --retry-all-errors \
            "https://api.adoptium.net/v3/binary/latest/17/ga/linux/x64/jdk/hotspot/normal/eclipse" \
            -o "$TMP/jdk17.tar.gz"
    fi
    mkdir -p "$JDK_DIR"
    tar -xzf "$TMP/jdk17.tar.gz" -C "$JDK_DIR" --strip-components=1
    rm -f "$TMP/jdk17.tar.gz"
else
    echo "[1/4] JDK 17 sudah ada."
fi

export JAVA_HOME="$JDK_DIR"
export PATH="$JAVA_HOME/bin:$PATH"

# ── Android command-line tools ─────────────────────────────────────
SDKMANAGER="$SDK_DIR/cmdline-tools/latest/bin/sdkmanager"
if [ ! -x "$SDKMANAGER" ]; then
    echo "[2/4] Mengunduh Android command-line tools..."
    TOOLS_FILE="$(
        curl -fsSL "https://dl.google.com/android/repository/repository2-1.xml" \
            | grep -oE 'commandlinetools-linux-[0-9]+_latest\.zip' \
            | head -n 1 || true
    )"
    if [ -n "$TOOLS_FILE" ]; then
        TOOLS_URL="https://dl.google.com/android/repository/$TOOLS_FILE"
    else
        TOOLS_URL="https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip"
    fi

    if ! curl -fL --retry 3 "$TOOLS_URL" -o "$TMP/cmdline-tools.zip"; then
        echo "Gagal mengunduh command-line tools, mencoba URL cadangan..."
        curl -fL --retry 3 \
            "https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip" \
            -o "$TMP/cmdline-tools.zip"
    fi

    rm -rf "$TMP/cmdline-tools"
    unzip -q "$TMP/cmdline-tools.zip" -d "$TMP"
    mkdir -p "$SDK_DIR/cmdline-tools"
    rm -rf "$SDK_DIR/cmdline-tools/latest"
    mv "$TMP/cmdline-tools" "$SDK_DIR/cmdline-tools/latest"
    rm -f "$TMP/cmdline-tools.zip"
else
    echo "[2/4] Command-line tools sudah ada."
fi

# ── SDK packages + Rust targets ────────────────────────────────────
echo "[3/4] Memasang platform-tools, platform, build-tools, NDK, CMake..."
mkdir -p "$SDK_DIR/licenses"
cat > "$SDK_DIR/licenses/android-sdk-license" <<'EOF'
8933bad161af4178b1185d1a37fbf41ea5269c55
d56f5187479451eabf01fb78af6dfcb131a6481e
24333f8a63b6825ea9c5514f83c2829b004d1fee
EOF
cat > "$SDK_DIR/licenses/android-sdk-preview-license" <<'EOF'
84831b9409646a918e30573bab4c9c91346d8abd
EOF
cat > "$SDK_DIR/licenses/android-googletv-license" <<'EOF'
601085b94cd77f0b54ff86406957099ebe79c4d6
EOF
cat > "$SDK_DIR/licenses/google-gdk-license" <<'EOF'
33b6a2b64607f11b759f320ef9dff4ae5c47d97a
EOF
# Some networks block IPv4 to dl.google.com while IPv6 works. `curl` falls
# back to IPv6 on its own, but the JVM prefers IPv4 and then hangs on fetch.
if ! curl -4 -fsS --max-time 8 -o /dev/null \
        "https://dl.google.com/android/repository/repository2-1.xml" 2>/dev/null &&
    curl -6 -fsS --max-time 8 -o /dev/null \
        "https://dl.google.com/android/repository/repository2-1.xml" 2>/dev/null; then
    echo "IPv4 ke dl.google.com gagal; memaksa JVM memakai IPv6."
    export _JAVA_OPTIONS="-Djava.net.preferIPv6Addresses=true"
fi

"$SDKMANAGER" --sdk_root="$SDK_DIR" \
    "platform-tools" \
    "platforms;android-$API" \
    "build-tools;$BUILD_TOOLS" \
    "ndk;$NDK_VERSION" \
    "cmake;$CMAKE_VERSION"

echo "[4/4] Menambahkan target Rust Android..."
if command -v rustup >/dev/null 2>&1; then
    rustup target add \
        aarch64-linux-android \
        armv7-linux-androideabi \
        i686-linux-android \
        x86_64-linux-android
else
    echo "rustup tidak ditemukan; instal Rust dulu." >&2
    exit 1
fi

cat > "$ROOT/env.sh" <<EOF
# Source this file before Tauri Android commands.
export JAVA_HOME="$JDK_DIR"
export ANDROID_HOME="$SDK_DIR"
export ANDROID_SDK_ROOT="$SDK_DIR"
export NDK_HOME="$SDK_DIR/ndk/$NDK_VERSION"
export PATH="\$JAVA_HOME/bin:\$ANDROID_HOME/platform-tools:\$ANDROID_HOME/cmdline-tools/latest/bin:\$PATH"
EOF

echo
echo "Selesai. Toolchain portable ada di: $ROOT"
echo "Aktifkan dengan: source \"$ROOT/env.sh\""
"$JDK_DIR/bin/java" -version
"$SDKMANAGER" --sdk_root="$SDK_DIR" --list_installed | sed -n '1,20p'
