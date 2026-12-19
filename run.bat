@echo off
chcp 65001 >nul 2>&1
setlocal enabledelayedexpansion
cd /d "%~dp0"
cls

:: =====================================================
::   TOONAMORA LAUNCHER (WINDOWS, RUST ONLY)
:: =====================================================
echo ========================================================
echo            TOONAMORA LAUNCHER (RUST)
echo ========================================================
echo.

if /i "%~1"=="--uninstall" goto do_uninstall
if /i "%~1"=="--help" goto usage
if /i "%~1"=="-h" goto usage

:: =====================================================
:: 0. AUTO-DOWNLOAD JIKA FILE PROYEK BELUM ADA
:: =====================================================
if not exist "rust-server\Cargo.toml" (
    echo [!] File proyek tidak ditemukan. Mengunduh otomatis...
    echo.

    powershell -Command "exit 0" >nul 2>&1
    if errorlevel 1 (
        echo [ERROR] PowerShell tidak tersedia. Tidak bisa mengunduh otomatis.
        pause
        exit /b 1
    )

    set "DL_ZIP=%TEMP%\toonamora_dl_%RANDOM%.zip"
    set "DL_DIR=%TEMP%\toonamora_ex_%RANDOM%"

    echo [*] Mengunduh dari GitHub...
    powershell -NoProfile -NonInteractive -Command ^
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; $ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri 'https://github.com/uznbt/toonamora/archive/refs/heads/main.zip' -OutFile '!DL_ZIP!'"

    if not exist "!DL_ZIP!" (
        echo [ERROR] Gagal mengunduh. Periksa koneksi internet.
        pause
        exit /b 1
    )

    echo [*] Mengekstrak file...
    mkdir "!DL_DIR!" >nul 2>&1
    powershell -NoProfile -NonInteractive -Command ^
        "Expand-Archive -Path '!DL_ZIP!' -DestinationPath '!DL_DIR!' -Force"
    del /f /q "!DL_ZIP!" >nul 2>&1

    for /d %%F in ("!DL_DIR!\*") do set "DL_EXTRACTED=%%F"
    xcopy /s /e /y /q "!DL_EXTRACTED!\*" "." >nul
    rmdir /s /q "!DL_DIR!" >nul 2>&1

    if not exist "logs\" mkdir logs
    echo [+] Unduhan selesai. Melanjutkan...
    echo.
)


:: =====================================================
:: 1. CEK & INSTALL TOOLCHAIN RUST
:: =====================================================
echo [*] Memeriksa toolchain Rust...

set USE_WINGET=0
winget --version >nul 2>&1
if not errorlevel 1 set USE_WINGET=1

:: ---- CEK RUST ----
where cargo >nul 2>&1
if errorlevel 1 (
    echo [!] Rust tidak ditemukan. Menginstal otomatis...
    if !USE_WINGET!==1 (
        echo [*] Menginstal Rust via winget...
        winget install -e --id Rustlang.Rustup --accept-source-agreements --accept-package-agreements
    ) else (
        echo [*] winget tidak tersedia. Mengunduh rustup...
        powershell -NoProfile -Command "Invoke-WebRequest -Uri 'https://win.rustup.rs/x86_64' -OutFile 'rustup-init.exe'"
        if exist "rustup-init.exe" (
            start /wait rustup-init.exe -y --profile minimal
            del rustup-init.exe 2>nul
        )
    )
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
    where cargo >nul 2>&1
    if errorlevel 1 (
        echo [-] Instalasi Rust gagal atau PATH belum diperbarui.
        echo [-] Restart CMD lalu jalankan run.bat lagi.
        pause
        exit /b 1
    )
    echo [+] Rust berhasil diinstal!
) else (
    for /f "tokens=*" %%V in ('cargo --version 2^>^&1') do echo [+] %%V ditemukan.
)

:: ---- CEK GIT ----
where git >nul 2>&1
if errorlevel 1 (
    echo [!] Git tidak ditemukan. Menginstal otomatis...
    if !USE_WINGET!==1 (
        winget install -e --id Git.Git --accept-source-agreements --accept-package-agreements
    ) else (
        echo [*] Mengunduh Git installer...
        powershell -NoProfile -Command "Invoke-WebRequest -Uri 'https://github.com/git-for-windows/git/releases/download/v2.45.2.windows.1/Git-2.45.2-64-bit.exe' -OutFile 'git_installer.exe'"
        if exist "git_installer.exe" (
            start /wait git_installer.exe /VERYSILENT /NORESTART
            del git_installer.exe 2>nul
        )
    )
    where git >nul 2>&1
    if errorlevel 1 (
        echo [-] Instalasi Git gagal. Restart CMD lalu jalankan lagi.
        pause
        exit /b 1
    )
    echo [+] Git berhasil diinstal!
) else (
    for /f "tokens=*" %%V in ('git --version 2^>^&1') do echo [+] %%V ditemukan.
)

:: ---- CEK VISUAL STUDIO BUILD TOOLS (LINKER MSVC) ----
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "!VSWHERE!" (
    echo [!] Visual Studio Build Tools belum terdeteksi.
    if !USE_WINGET!==1 (
        echo [*] Menginstal komponen C++ Build Tools ^(ukuran besar, sekali saja^)...
        winget install -e --id Microsoft.VisualStudio.2022.BuildTools --accept-source-agreements --accept-package-agreements --override "--wait --quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
    ) else (
        echo [!] Jika build gagal, instal Visual Studio Build Tools:
        echo     https://visualstudio.microsoft.com/vc-build-tools/
    )
)

:: ---- BUILD BINARI RUST ----
set "RUST_WEB_BIN=rust-server\target\release\toonamora-server.exe"
set "PRELOAD_BIN=rust-server\target\release\toonamora-preload.exe"
set NEEDS_BUILD=0
if not exist "!RUST_WEB_BIN!" set NEEDS_BUILD=1
if not exist "!PRELOAD_BIN!" set NEEDS_BUILD=1
if "!NEEDS_BUILD!"=="0" (
    powershell -NoProfile -Command "$bin=Get-Item '!RUST_WEB_BIN!'; $newer=Get-ChildItem 'rust-server\src','rust-server\Cargo.toml' -Recurse -File | Where-Object {$_.LastWriteTime -gt $bin.LastWriteTime} | Select-Object -First 1; if($newer){exit 0}; exit 1"
    if not errorlevel 1 set NEEDS_BUILD=1
)
if "!NEEDS_BUILD!"=="1" (
    echo [*] Membangun backend ^& preloader Rust ^(release^)...
    pushd rust-server
    cargo build --release --bins
    if errorlevel 1 (
        popd
        echo [-] Build Rust gagal. Periksa pesan di atas.
        pause
        exit /b 1
    )
    popd
)
if not exist "!RUST_WEB_BIN!" (
    echo [-] Binary Rust tidak ditemukan: !RUST_WEB_BIN!
    pause
    exit /b 1
)
if not exist "!PRELOAD_BIN!" (
    echo [-] Binary Rust tidak ditemukan: !PRELOAD_BIN!
    pause
    exit /b 1
)
echo [+] Backend Rust siap.

if not exist "logs\" mkdir logs

if not exist "komiku-reader\dist\index.html" (
    echo [!] Frontend belum dibangun. Jalankan:
    echo     cd komiku-reader ^&^& npm install ^&^& npm run build
    echo     atau unduh folder dist dari repositori.
)

:: =====================================================
:: 2. LOAD KONFIGURASI
:: =====================================================
if exist ".env" (
    for /f "usebackq eol=# tokens=1,* delims==" %%A in (".env") do (
        set "%%A=%%B"
    )
) else (
    type nul > .env
)

set "WEB_HOST=127.0.0.1"
if defined MANGATERMUX_HOST set "WEB_HOST=!MANGATERMUX_HOST!"
if defined TOONAMORA_HOST set "WEB_HOST=!TOONAMORA_HOST!"

:: =====================================================
:: 3. PARSE ARGUMEN PRELOADER
:: =====================================================
set "FORCE_REVERSE="
set "PRELOAD_KIND="
set "PRELOAD_TARGET="
set "PRELOAD_FLAGS="
set "PRELOAD_WITH_WEB="

:parse_args
if "%~1"=="" goto args_done
if /i "%~1"=="-f" (
    set "FORCE_REVERSE=1"
    shift
    goto parse_args
)
if /i "%~1"=="--force" (
    set "FORCE_REVERSE=1"
    shift
    goto parse_args
)
if /i "%~1"=="--limit" (
    if "%~2"=="" (
        echo [-] --limit membutuhkan angka.
        exit /b 1
    )
    for /f "delims=0123456789" %%L in ("%~2") do (
        echo [-] --limit membutuhkan angka.
        exit /b 1
    )
    set "PRELOAD_FLAGS=!PRELOAD_FLAGS! --limit %~2"
    shift
    shift
    goto parse_args
)
if /i "%~1"=="--all" (
    set "PRELOAD_KIND=all"
    shift
    goto parse_args
)
if /i "%~1"=="--downloadgenre" (
    set "PRELOAD_KIND=all"
    shift
    goto parse_args
)
if /i "%~1"=="--chapter" (
    set "PRELOAD_KIND=chapter"
    shift
    goto parse_args
)
if /i "%~1"=="--genre" (
    if "%~2"=="" (
        echo [-] --genre membutuhkan nama genre.
        exit /b 1
    )
    set "PRELOAD_KIND=genre"
    set "PRELOAD_TARGET=%~2"
    shift
    shift
    goto parse_args
)
if /i "%~1"=="--manga" (
    if "%~2"=="" (
        echo [-] --manga membutuhkan slug manga.
        exit /b 1
    )
    set "PRELOAD_KIND=manga"
    set "PRELOAD_TARGET=%~2"
    shift
    shift
    goto parse_args
)
if /i "%~1"=="--uninstall" goto do_uninstall
if /i "%~1"=="--help" goto usage
if /i "%~1"=="-h" goto usage
if /i "%~1"=="--" (
    shift
    goto parse_args
)

set "ARG=%~1"
if "!ARG:~0,2!"=="--" (
    set "PRELOAD_KIND=smart"
    set "PRELOAD_TARGET=!ARG!"
    set "ARG="
    shift
    goto parse_args
)
set "ARG="

echo [-] Argumen tidak dikenal: %~1
goto usage

:args_done
if defined FORCE_REVERSE set "PRELOAD_FLAGS=!PRELOAD_FLAGS! -f"
call :ensure_database

if defined PRELOAD_KIND goto run_preloader
goto tunnel_config

:: =====================================================
:: 3b. PERSIAPAN DATABASE
:: =====================================================
:ensure_database
if exist "play.db" (
    findstr /b /c:"version https://git-lfs" "play.db" >nul 2>&1
    if errorlevel 1 goto :eof
)
if exist "play.db.omz" (
    echo [+] Memakai database terkompresi baca-tulis: play.db.omz
    goto :eof
)
if exist "play.db" echo [!] play.db masih berupa pointer Git LFS; mengekstrak ulang dari play.db.xz...
if not exist "play.db.xz" (
    echo [!] play.db dan play.db.xz tidak ditemukan. Server akan mengunduh katalog saat pertama jalan.
    goto :eof
)
if not exist "play.db" echo [*] Mengekstrak database dari play.db.xz ^(sekali saja^)...
if exist "play.db" del /f /q "play.db" >nul 2>&1

where tar >nul 2>&1
if not errorlevel 1 (
    tar -xf "play.db.xz" >nul 2>&1
    if not errorlevel 1 if exist "play.db" (
        for %%A in ("play.db") do if %%~zA GTR 1024 goto db_ready
    )
)

where python >nul 2>&1
if not errorlevel 1 (
    python -c "import lzma,shutil; s=lzma.open('play.db.xz','rb'); d=open('play.db.tmp','wb'); shutil.copyfileobj(s,d,1048576); s.close(); d.close()" >nul 2>&1
    if not errorlevel 1 if exist "play.db.tmp" move /y "play.db.tmp" "play.db" >nul 2>&1
    if exist "play.db" (
        for %%A in ("play.db") do if %%~zA GTR 1024 goto db_ready
    )
)

where py >nul 2>&1
if not errorlevel 1 (
    py -3 -c "import lzma,shutil; s=lzma.open('play.db.xz','rb'); d=open('play.db.tmp','wb'); shutil.copyfileobj(s,d,1048576); s.close(); d.close()" >nul 2>&1
    if not errorlevel 1 if exist "play.db.tmp" move /y "play.db.tmp" "play.db" >nul 2>&1
    if exist "play.db" (
        for %%A in ("play.db") do if %%~zA GTR 1024 goto db_ready
    )
)

del /f /q "play.db.tmp" >nul 2>&1
echo [-] Gagal mengekstrak play.db.xz.
echo     Ekstrak manual dengan: tar -xf play.db.xz
echo     atau instal Python lalu jalankan ulang run.bat.
pause
exit /b 1

:db_ready
for %%A in ("play.db") do echo [+] Database siap: play.db ^(%%~zA bytes^).
goto :eof

:: =====================================================
:: 4. PRELOADER
:: =====================================================
:run_preloader
echo.
echo ========================================================
echo                TOONAMORA PRELOADER (RUST)
echo ========================================================
if "!PRELOAD_KIND!"=="all" echo Target: semua genre
if "!PRELOAD_KIND!"=="chapter" echo Target: pencarian manga interaktif
if "!PRELOAD_KIND!"=="genre" echo Target: genre !PRELOAD_TARGET!
if "!PRELOAD_KIND!"=="manga" echo Target: manga !PRELOAD_TARGET!
if "!PRELOAD_KIND!"=="smart" echo Target: !PRELOAD_TARGET!
echo.
echo 1^) Download data saja ^(tanpa menjalankan web^)
echo 2^) Jalankan web dan download data ^(bisa sambil baca^)
choice /c 12 /n /t 15 /d 2 /m "Pilihan [1/2, default 2]: "
if errorlevel 2 (
    start "ToonAmoraWeb" /b "!RUST_WEB_BIN!" > "logs\web.log" 2>&1
    set "PRELOAD_WITH_WEB=1"
    echo [+] Web Reader dijalankan di latar belakang.
)
call :run_preload
if errorlevel 1 (
    echo [-] Preloader gagal.
    if "!PRELOAD_WITH_WEB!"=="1" goto show_access
    pause
    exit /b 1
)
if "!PRELOAD_WITH_WEB!"=="1" (
    echo [+] Preloader selesai. Web Reader tetap berjalan.
    goto show_access
)
echo [+] Preloader selesai.
exit /b 0

:run_preload
if "!PRELOAD_KIND!"=="all" (
    "!PRELOAD_BIN!" --all !PRELOAD_FLAGS!
    goto :eof
)
if "!PRELOAD_KIND!"=="genre" (
    "!PRELOAD_BIN!" --genre "!PRELOAD_TARGET!" !PRELOAD_FLAGS!
    goto :eof
)
if "!PRELOAD_KIND!"=="manga" (
    "!PRELOAD_BIN!" --manga "!PRELOAD_TARGET!"
    goto :eof
)
if "!PRELOAD_KIND!"=="chapter" (
    "!PRELOAD_BIN!" --chapter
    goto :eof
)
if "!PRELOAD_KIND!"=="smart" (
    "!PRELOAD_BIN!" "!PRELOAD_TARGET!" !PRELOAD_FLAGS!
    goto :eof
)
echo [-] Mode preloader tidak dikenal.
exit /b 1

:: =====================================================
:: 5. KONFIGURASI TUNNEL
:: =====================================================
:tunnel_config
set TUNNEL_TYPE=none
set PUBLIC_URL=
set CF_PID=
set NG_PID=
echo.
echo ========================================================
echo    AKSES BEDA JARINGAN (ONLINE / TUNNELING) CONFIG
echo ========================================================
echo Apakah Anda ingin membuat web ini online?
echo 1) Tidak (Hanya lokal wifi/LAN)
echo 2) Gunakan Cloudflare Tunnel (Gratis, Tanpa Daftar!)
echo 3) Gunakan Ngrok (Butuh Authtoken dari ngrok.com)
echo.

set "DEF_TUNNEL=1"
if defined DEFAULT_TUNNEL set "DEF_TUNNEL=!DEFAULT_TUNNEL!"

set /p tunnel_pilihan="Masukkan pilihan Anda (1, 2, atau 3, Enter untuk !DEF_TUNNEL!): "
if "!tunnel_pilihan!"=="" set "tunnel_pilihan=!DEF_TUNNEL!"

findstr /v "DEFAULT_TUNNEL" .env > .env.tmp 2>nul
move /y .env.tmp .env >nul 2>&1
echo DEFAULT_TUNNEL=!tunnel_pilihan!>> .env

if "!tunnel_pilihan!"=="2" goto setup_cloudflare
if "!tunnel_pilihan!"=="3" goto setup_ngrok
goto tunnel_done

:setup_cloudflare
set TUNNEL_TYPE=cloudflare
echo [*] Mempersiapkan Cloudflare Tunnel...

where cloudflared >nul 2>&1
if errorlevel 1 (
    if exist "cloudflared.exe" (
        set "CF_COMMAND=cloudflared.exe"
    ) else (
        echo [*] Mengunduh Cloudflare Tunnel untuk Windows...
        powershell -NoProfile -Command "Invoke-WebRequest -Uri 'https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe' -OutFile 'cloudflared.exe'"
        set "CF_COMMAND=cloudflared.exe"
    )
) else (
    set "CF_COMMAND=cloudflared"
)

echo [*] Memulai Cloudflare Tunnel...
start /b "" !CF_COMMAND! tunnel --url http://localhost:8080 > "logs\cf_tunnel.log" 2>&1

echo [*] Menunggu URL publik dari Cloudflare...
set CF_ATTEMPTS=0
:wait_cf
timeout /t 2 /nobreak >nul
set /a CF_ATTEMPTS+=1
set "PUBLIC_URL="
powershell -NoProfile -Command "try { (Select-String -Path 'logs\cf_tunnel.log' -Pattern 'https://[a-z0-9-]+\.trycloudflare\.com' -AllMatches -ErrorAction Stop).Matches[0].Value } catch { }" > cf_url.tmp 2>nul
if exist cf_url.tmp set /p PUBLIC_URL=<cf_url.tmp
del cf_url.tmp >nul 2>&1
if not defined PUBLIC_URL if !CF_ATTEMPTS! lss 15 goto wait_cf
goto tunnel_done

:setup_ngrok
set TUNNEL_TYPE=ngrok
echo [*] Mempersiapkan Ngrok...

where ngrok >nul 2>&1
if errorlevel 1 (
    if not exist "ngrok.exe" (
        echo [-] ngrok.exe tidak ditemukan!
        echo [-] Download dari https://ngrok.com/download dan taruh ngrok.exe di folder ini.
        pause
        exit /b 1
    )
    set "NG_COMMAND=ngrok.exe"
) else (
    set "NG_COMMAND=ngrok"
)

if not defined NGROK_AUTHTOKEN (
    set /p ngrok_token="Masukkan Ngrok Authtoken Anda: "
    !NG_COMMAND! config add-authtoken !ngrok_token! >nul 2>&1
    echo NGROK_AUTHTOKEN=!ngrok_token!>> .env
) else (
    !NG_COMMAND! config add-authtoken !NGROK_AUTHTOKEN! >nul 2>&1
)

echo [*] Memulai Ngrok...
start /b "" !NG_COMMAND! http 8080 --log=stdout > "logs\ngrok.log" 2>&1

echo [*] Menunggu URL publik dari Ngrok...
set NG_ATTEMPTS=0
:wait_ngrok
timeout /t 2 /nobreak >nul
set /a NG_ATTEMPTS+=1
set "PUBLIC_URL="
powershell -NoProfile -Command "try { (Invoke-RestMethod 'http://127.0.0.1:4040/api/tunnels').tunnels[0].public_url } catch { }" > ngrok_url.tmp 2>nul
if exist ngrok_url.tmp set /p PUBLIC_URL=<ngrok_url.tmp
del ngrok_url.tmp >nul 2>&1
if not defined PUBLIC_URL if !NG_ATTEMPTS! lss 15 goto wait_ngrok

:tunnel_done

:: =====================================================
:: 6. JALANKAN LAYANAN
:: =====================================================
echo.
echo [*] Memeriksa dan mematikan proses lama...
taskkill /f /im toonamora-server.exe >nul 2>&1
taskkill /f /im toonamora-preload.exe >nul 2>&1

:start_services
echo [*] Menjalankan Web Server...
start "ToonAmoraWeb" /b "!RUST_WEB_BIN!" > "logs\web.log" 2>&1
echo [*] Web Server dijalankan di background ^(log: logs\web.log^)

timeout /t 2 /nobreak >nul

:: =====================================================
:: 7. TAMPILKAN INFO AKSES
:: =====================================================
:show_access
for /f "tokens=2 delims=:" %%I in ('ipconfig ^| findstr /i "IPv4" ^| findstr /v "127.0.0.1"') do (
    set LOCAL_IP_RAW=%%I
)
for /f "tokens=* delims= " %%T in ("!LOCAL_IP_RAW!") do set LOCAL_IP=%%T
if not defined LOCAL_IP set LOCAL_IP=Tidak terdeteksi

echo.
echo -------------------------------------------------------
echo    AKSES WEB MANGA ^& API SEKARANG GABUNG DI SINI:
echo    Lokal Komputer : http://localhost:8080
if "!WEB_HOST!"=="0.0.0.0" (
    echo    Lokal Jaringan : http://!LOCAL_IP!:8080
) else (
    echo    Hanya perangkat ini ^(bind 127.0.0.1; set TOONAMORA_HOST=0.0.0.0 untuk LAN^)
)
if defined PUBLIC_URL (
    echo    ONLINE TUNNEL  : !PUBLIC_URL!
)
echo -------------------------------------------------------
echo.
echo [*] Bantuan: [r] Restart + git pull  [c] Cek Status  [q] Keluar
echo.

:: =====================================================
:: 8. MONITORING LOOP
:: =====================================================
:monitor_loop
choice /c rcq /n /t 5 /d c /m "" >nul 2>&1
if errorlevel 3 goto stop_all
if errorlevel 2 goto show_status
if errorlevel 1 goto restart_services
goto check_alive

:restart_services
echo.
echo [*] Memeriksa pembaruan dari GitHub ^(git pull^)...
git pull origin main
echo.
echo [*] Merestart layanan...
taskkill /f /im toonamora-server.exe >nul 2>&1
timeout /t 1 /nobreak >nul
goto start_services

:show_status
echo.
echo [*] Status proses saat ini:
set "WEB_RUNNING=0"
tasklist /fi "imagename eq toonamora-server.exe" 2>nul | findstr /i "toonamora-server.exe" >nul
if not errorlevel 1 set "WEB_RUNNING=1"

if "!WEB_RUNNING!"=="1" (
    echo    Web Server : AKTIF
) else (
    echo    Web Server : TIDAK BERJALAN
)
echo.
goto check_alive

:check_alive
set "SERVICE_DOWN=0"
tasklist /fi "imagename eq toonamora-server.exe" 2>nul | findstr /i "toonamora-server.exe" >nul
if errorlevel 1 set "SERVICE_DOWN=1"
if "!SERVICE_DOWN!"=="1" goto service_died
goto monitor_loop

:service_died
echo.
echo [-] Layanan Rust berhenti tidak terduga!
choice /c rq /n /m "Tekan [r] untuk restart atau [q] untuk keluar: "
if errorlevel 2 goto stop_all
echo [*] Memeriksa pembaruan dari GitHub ^(git pull^)...
git pull origin main
echo [*] Memulai ulang layanan...
taskkill /f /im toonamora-server.exe >nul 2>&1
timeout /t 1 /nobreak >nul
goto start_services

:stop_all
echo.
echo [!] Menghentikan seluruh layanan dan keluar...
taskkill /f /im toonamora-server.exe >nul 2>&1
taskkill /f /im toonamora-preload.exe >nul 2>&1
if "!TUNNEL_TYPE!"=="ngrok" taskkill /f /im ngrok.exe >nul 2>&1
if "!TUNNEL_TYPE!"=="cloudflare" taskkill /f /im cloudflared.exe >nul 2>&1
echo [*] Seluruh proses berhasil dihentikan. Sampai jumpa!
pause
exit /b 0


:: =====================================================
:: SUBROUTINES
:: =====================================================
:do_uninstall
echo.
echo [!] Memulai proses uninstalasi ToonAmora...
echo.
taskkill /f /im toonamora-server.exe >nul 2>&1
taskkill /f /im toonamora-preload.exe >nul 2>&1
taskkill /f /im ngrok.exe >nul 2>&1
taskkill /f /im cloudflared.exe >nul 2>&1

set /p UNINSTALL_BUILD="Hapus hasil build Rust (rust-server\target)? [y/N]: "
if /i "!UNINSTALL_BUILD!"=="y" (
    if exist "rust-server\target" rmdir /s /q "rust-server\target"
    echo [+] Hasil build Rust dihapus.
)

set /p UNINSTALL_LOGS="Hapus folder logs? [y/N]: "
if /i "!UNINSTALL_LOGS!"=="y" (
    if exist "logs" rmdir /s /q "logs"
    echo [+] Log dihapus.
)

set /p UNINSTALL_DIR="Hapus SELURUH folder proyek ini? [y/N]: "
if /i "!UNINSTALL_DIR!"=="y" (
    for %%I in ("%~dp0.") do set "PROJECT_DIR=%%~fI"
    cd ..
    rmdir /s /q "!PROJECT_DIR!"
    echo [+] Folder proyek dihapus.
)

echo.
echo [*] Toolchain Rust, Git, dan Visual Studio Build Tools tidak dihapus otomatis.
echo [*] Hapus manual lewat "Apps ^& Features" bila tidak diperlukan.
pause
exit /b 0

:usage
echo.
echo Pemakaian:
echo   run.bat                              Menu interaktif
echo   run.bat --downloadgenre [-f]         Preload semua genre
echo   run.bat --chapter                    Cari manga interaktif
echo   run.bat --genre ^<nama^> [-f]         Preload satu genre
echo   run.bat --manga ^<slug^>               Preload satu manga
echo   run.bat --all [-f]                   Preload semua genre
echo   run.bat --^<genre/manga^>              Deteksi otomatis genre atau manga
echo   run.bat --limit ^<n^>                  Batasi jumlah judul per halaman
echo   run.bat --uninstall                  Uninstall build dan data opsional
echo.
echo Flag:
echo   -f, --force      Mulai dari halaman genre terakhir
echo.
echo Contoh:
echo   run.bat --action
echo   run.bat --the-18-year-old-demon-king
echo   run.bat --genre action -f
exit /b 0
