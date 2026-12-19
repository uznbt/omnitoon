//! Update check backed by the GitHub releases API.
//!
//! The source repo is private, so releases are mirrored to the public
//! `uznbt/toonamora` repo by the release workflow. The frontend never
//! talks to GitHub directly: the request would be blocked by the WebView CSP on
//! Android and would expose every client's IP to GitHub. The local server
//! fetches the latest release once, caches it, and hands the Android shell the
//! APK that matches the device ABI.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use axum::http::StatusCode;
use futures::StreamExt;
use once_cell::sync::Lazy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::install_channel;
use crate::state::state;
use crate::util;

const RELEASE_URL: &str =
    "https://api.github.com/repos/uznbt/toonamora/releases/latest";
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const NOTES_LIMIT: usize = 4000;
const DOWNLOAD_ATTEMPTS: usize = 8;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const DOWNLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// One update download at a time. A second request waits for the first and
/// then finds the finished file in the cache.
static APK_DOWNLOAD_LOCK: Lazy<tokio::sync::Mutex<()>> =
    Lazy::new(|| tokio::sync::Mutex::new(()));

/// GitHub is the update trust root, so it must not share the scraper client
/// that accepts invalid certificates.
fn update_client() -> &'static reqwest::Client {
    static CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
        reqwest::Client::builder()
            .user_agent("ToonAmora-Updater/1.0")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("update client")
    });
    &CLIENT
}

/// Progress of the background APK download. Android's DownloadManager gives up
/// after 20 seconds without a response, so the shell asks the server to prepare
/// the file first and only starts DownloadManager once it is complete.
#[derive(Default)]
struct PrepareState {
    abi: String,
    name: String,
    tag: String,
    total: u64,
    digest: String,
    running: bool,
    verified: bool,
    error: Option<String>,
}

static PREPARE_STATE: Lazy<tokio::sync::Mutex<PrepareState>> =
    Lazy::new(|| tokio::sync::Mutex::new(PrepareState::default()));

/// Version reported by the shell app that embeds the core. The core crate can
/// be bumped independently, so using its `CARGO_PKG_VERSION` makes an updated
/// app keep offering the same release forever.
static APP_VERSION: OnceLock<String> = OnceLock::new();

pub fn set_app_version(version: impl Into<String>) {
    let version = version.into();
    if !version.trim().is_empty() {
        let _ = APP_VERSION.set(version.trim().to_string());
    }
}

fn app_version() -> String {
    APP_VERSION
        .get()
        .cloned()
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// Latest release for the running build. `abi` is the Android ABI reported by
/// the native bridge; desktop and web callers leave it empty and only get the
/// version metadata.
pub async fn check(abi: &str) -> Result<Value, (StatusCode, String)> {
    let release = cached_release().await?;
    let mut value = payload(&release, abi, &app_version());

    if let Some(info) = install_channel::info() {
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut install = install_channel::to_json(info);
        let mut install_asset = None;

        if let Some(suffix) = info.asset_suffix() {
            if let Some(asset) = pick_install_asset(assets, suffix) {
                let name = asset_raw_name(asset);
                if let Some(command) = info.command_for(name) {
                    let existing = install
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if existing.is_empty() {
                        install["command"] = json!(command);
                    } else if existing != command {
                        install["file_command"] = json!(command);
                    }
                }
                install_asset = Some(asset_json(asset));
            }
        }

        if let Some(object) = value.as_object_mut() {
            if let Some(asset) = install_asset {
                object.insert("install_asset".to_string(), asset);
            }
            object.insert("install".to_string(), install);
        }
    }

    Ok(value)
}

async fn cached_release() -> Result<Value, (StatusCode, String)> {
    if let Some(value) = {
        let guard = state().update_cache.lock().unwrap();
        guard
            .as_ref()
            .filter(|(stamp, _)| stamp.elapsed() < CACHE_TTL)
            .map(|(_, value)| value.clone())
    } {
        return Ok(value);
    }

    let response = update_client()
        .get(RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|err| {
            (
                StatusCode::BAD_GATEWAY,
                format!("gagal menghubungi GitHub: {err}"),
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        let message = match status.as_u16() {
            403 | 429 => "batas pemeriksaan GitHub tercapai, coba lagi nanti".to_string(),
            404 => "belum ada rilis di GitHub".to_string(),
            _ => format!("GitHub menolak pemeriksaan pembaruan ({status})"),
        };
        return Err((StatusCode::BAD_GATEWAY, message));
    }

    let release: Value = response.json().await.map_err(|err| {
        (
            StatusCode::BAD_GATEWAY,
            format!("balasan GitHub tidak valid: {err}"),
        )
    })?;

    *state().update_cache.lock().unwrap() = Some((std::time::Instant::now(), release.clone()));
    Ok(release)
}

fn payload(release: &Value, abi: &str, current: &str) -> Value {
    let tag = release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let latest = tag.trim_start_matches(['v', 'V']);
    let assets = release
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let local_url = pick_apk(assets, abi).map(|_| {
        format!(
            "/api/update/apk?abi={}",
            urlencoding::encode(abi.trim())
        )
    });
    let asset = pick_apk(assets, abi).map(|asset| {
        let mut value = asset_json(asset);
        if let (Some(object), Some(local_url)) = (value.as_object_mut(), local_url.as_ref()) {
            object.insert("local_url".to_string(), json!(local_url));
        }
        value
    });

    json!({
        "current": current,
        "latest": latest,
        "update_available": is_newer(latest, current),
        "tag": tag,
        "title": release.get("name").and_then(Value::as_str).unwrap_or(tag),
        "notes": truncate_notes(
            release.get("body").and_then(Value::as_str).unwrap_or_default()
        ),
        "published_at": release
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        "page_url": release
            .get("html_url")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        "asset": asset,
        "local_url": local_url,
    })
}

fn asset_json(asset: &Value) -> Value {
    json!({
        "name": asset.get("name").and_then(Value::as_str).unwrap_or_default(),
        "size": asset.get("size").and_then(Value::as_u64).unwrap_or(0),
        "digest": asset.get("digest").and_then(Value::as_str).unwrap_or_default(),
        "url": asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    })
}

fn asset_raw_name(asset: &Value) -> &str {
    asset.get("name").and_then(Value::as_str).unwrap_or_default()
}

fn asset_name(asset: &Value) -> String {
    asset_raw_name(asset).to_ascii_lowercase()
}

/// Desktop packages are also large. The floor keeps checksums and placeholder
/// uploads from becoming an install link.
const MIN_PACKAGE_BYTES: u64 = 1_000_000;

/// Pick the release asset that matches the detected install channel, e.g.
/// `.deb` for a Debian package or `portable.tar.gz` for an extracted build.
fn pick_install_asset<'a>(assets: &'a [Value], suffix: &str) -> Option<&'a Value> {
    let suffix = suffix.to_ascii_lowercase();
    assets.iter().find(|asset| {
        let name = asset_name(asset);
        name.ends_with(&suffix)
            && !name.contains("sha256")
            && !name.contains("checksum")
            && asset.get("size").and_then(Value::as_u64).unwrap_or(0) >= MIN_PACKAGE_BYTES
    })
}

/// APKs are tens of megabytes. The floor keeps checksum files that happen to
/// end in `.apk` (`SHA256SUMS.apk`) and stray placeholder uploads from ever
/// becoming an install button.
const MIN_APK_BYTES: u64 = 1_000_000;

fn is_installable_apk(asset: &Value) -> bool {
    let name = asset_name(asset);
    name.ends_with(".apk")
        && !name.contains("sha256")
        && !name.contains("checksum")
        && asset.get("size").and_then(Value::as_u64).unwrap_or(0) >= MIN_APK_BYTES
}

/// Exact ABI first, then the universal APK, then any APK so an unexpected
/// naming change still yields a download instead of an empty button.
fn pick_apk<'a>(assets: &'a [Value], abi: &str) -> Option<&'a Value> {
    let apks: Vec<&Value> = assets.iter().filter(|asset| is_installable_apk(asset)).collect();
    let abi = abi.trim().to_ascii_lowercase();

    if !abi.is_empty() {
        if let Some(found) = apks.iter().copied().find(|asset| asset_name(asset).contains(&abi)) {
            return Some(found);
        }
    }
    if let Some(found) = apks
        .iter()
        .copied()
        .find(|asset| asset_name(asset).contains("universal"))
    {
        return Some(found);
    }
    apks.first().copied()
}

struct ApkAsset {
    name: String,
    url: String,
    tag: String,
    size: u64,
    digest: String,
}

async fn resolve_apk(abi: &str) -> Result<ApkAsset, (StatusCode, String)> {
    let release = cached_release().await?;
    let assets = release
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let asset = pick_apk(assets, abi).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            "tidak ada APK pembaruan untuk perangkat ini".to_string(),
        )
    })?;
    let name = asset
        .get("name")
        .and_then(Value::as_str)
        .and_then(safe_filename)
        .ok_or_else(|| {
            (
                StatusCode::BAD_GATEWAY,
                "nama berkas APK pembaruan tidak valid".to_string(),
            )
        })?;
    let url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_trusted_asset_url(url) {
        return Err((
            StatusCode::BAD_GATEWAY,
            "alamat unduhan APK pembaruan tidak valid".to_string(),
        ));
    }
    Ok(ApkAsset {
        name,
        url: url.to_string(),
        tag: release
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
        digest: asset
            .get("digest")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
    })
}

fn apk_cache_path_for(name: &str, tag: &str) -> PathBuf {
    let tag: String = tag
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let tag = if tag.is_empty() { "latest" } else { &tag };
    util::base_dir()
        .join("cache")
        .join("updates")
        .join(tag)
        .join(name)
}

fn apk_cache_path(asset: &ApkAsset) -> PathBuf {
    apk_cache_path_for(&asset.name, &asset.tag)
}

async fn ensure_apk_cached(
    asset: &ApkAsset,
    path: &Path,
) -> Result<(), (StatusCode, String)> {
    if cached_apk_ok(path, asset.size, &asset.digest).await? {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("gagal menyiapkan folder pembaruan: {err}"),
            )
        })?;
    }
    let _guard = APK_DOWNLOAD_LOCK.lock().await;
    if cached_apk_ok(path, asset.size, &asset.digest).await? {
        return Ok(());
    }
    download_apk(&asset.url, path, asset.size, &asset.digest).await?;
    if let Some(dir) = path.parent() {
        prune_update_cache(dir).await;
    }
    Ok(())
}

/// Keeps only the newest release's cache directory so every update doesn't
/// leave another ~50 MB APK on the phone.
async fn prune_update_cache(keep: &Path) {
    let Some(root) = keep.parent() else {
        return;
    };
    let Ok(mut entries) = tokio::fs::read_dir(root).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path == keep {
            continue;
        }
        if entry.file_type().await.map(|kind| kind.is_dir()).unwrap_or(false)
        {
            let _ = tokio::fs::remove_dir_all(&path).await;
        } else {
            let _ = tokio::fs::remove_file(&path).await;
        }
    }
}

/// Downloads the newest APK for `abi` into the local cache and returns its
/// path. The Android shell downloads from this server instead of GitHub, so a
/// reset connection can resume from the bytes already on disk.
pub async fn ensure_apk(abi: &str) -> Result<PathBuf, (StatusCode, String)> {
    let asset = resolve_apk(abi).await?;
    let path = apk_cache_path(&asset);
    ensure_apk_cached(&asset, &path).await?;
    Ok(path)
}

fn prepare_key_matches(state: &PrepareState, abi: &str, tag: &str) -> bool {
    state.abi == abi && state.tag == tag
}

/// Starts the background download for `abi` unless it is already cached or
/// running. The Android shell polls `prepare_status` and only hands the APK to
/// DownloadManager after the server has the complete, verified file.
pub async fn start_prepare(abi: &str) -> Result<(), (StatusCode, String)> {
    let abi = abi.trim().to_ascii_lowercase();
    let already_ready = {
        let state = PREPARE_STATE.lock().await;
        if state.abi == abi && state.verified && state.error.is_none() && state.total > 0 {
            Some((state.name.clone(), state.tag.clone(), state.total))
        } else {
            None
        }
    };
    if let Some((name, tag, total)) = already_ready {
        if file_len(&apk_cache_path_for(&name, &tag)).await == total {
            return Ok(());
        }
    }

    let asset = resolve_apk(&abi).await?;
    let path = apk_cache_path(&asset);

    if cached_apk_ok(&path, asset.size, &asset.digest).await? {
        let mut state = PREPARE_STATE.lock().await;
        *state = PrepareState {
            abi,
            name: asset.name,
            tag: asset.tag,
            total: asset.size,
            digest: asset.digest,
            running: false,
            verified: true,
            error: None,
        };
        return Ok(());
    }

    let mut state = PREPARE_STATE.lock().await;
    if prepare_key_matches(&state, &abi, &asset.tag) && state.running {
        return Ok(());
    }
    *state = PrepareState {
        abi: abi.clone(),
        name: asset.name.clone(),
        tag: asset.tag.clone(),
        total: asset.size,
        digest: asset.digest.clone(),
        running: true,
        verified: false,
        error: None,
    };
    drop(state);

    let task_tag = asset.tag.clone();
    tokio::spawn(async move {
        let result = ensure_apk_cached(&asset, &path).await;
        let mut state = PREPARE_STATE.lock().await;
        if prepare_key_matches(&state, &abi, &task_tag) {
            state.running = false;
            state.verified = result.is_ok();
            state.error = result.err().map(|(_, message)| message);
        }
    });
    Ok(())
}

/// The already verified APK for `abi`, if `start_prepare` finished. Serving
/// this path skips a fresh GitHub metadata lookup and a full SHA-256 pass while
/// DownloadManager is waiting for response headers.
pub async fn prepared_apk(abi: &str) -> Option<PathBuf> {
    let abi = abi.trim().to_ascii_lowercase();
    let state = PREPARE_STATE.lock().await;
    if state.abi != abi
        || state.total == 0
        || state.running
        || !state.verified
        || state.error.is_some()
    {
        return None;
    }
    let path = apk_cache_path_for(&state.name, &state.tag);
    let len = tokio::fs::metadata(&path).await.ok()?.len();
    (len == state.total).then_some(path)
}

/// Progress for the shell's "preparing" phase. Reads the partial file length,
/// so a resumed download doesn't jump back to zero after a reconnect.
pub async fn prepare_status(abi: &str) -> Result<Value, (StatusCode, String)> {
    let abi = abi.trim().to_ascii_lowercase();
    let snapshot = {
        let state = PREPARE_STATE.lock().await;
        if state.abi == abi && state.total > 0 {
            Some((
                state.name.clone(),
                state.tag.clone(),
                state.total,
                state.digest.clone(),
                state.running,
                state.verified,
                state.error.clone(),
            ))
        } else {
            None
        }
    };
    let (name, tag, total, digest, running, verified, error) = match snapshot {
        Some(snapshot) => snapshot,
        None => {
            let asset = resolve_apk(&abi).await?;
            (asset.name, asset.tag, asset.size, asset.digest, false, false, None)
        }
    };
    let path = apk_cache_path_for(&name, &tag);
    let downloaded = file_len(&path).await.min(total);
    let ready = if running || error.is_some() {
        false
    } else if total > 0 && downloaded == total {
        if verified {
            true
        } else {
            cached_apk_ok(&path, total, &digest).await?
        }
    } else {
        false
    };
    Ok(json!({
        "ready": ready,
        "downloaded": if ready { total } else { downloaded },
        "total": total,
        "name": name,
        "tag": tag,
        "digest": digest,
        "error": error,
    }))
}

async fn file_len(path: &Path) -> u64 {
    tokio::fs::metadata(path)
        .await
        .map(|meta| if meta.is_file() { meta.len() } else { 0 })
        .unwrap_or(0)
}

fn safe_filename(name: &str) -> Option<String> {
    let name = Path::new(name).file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    (lower.ends_with(".apk") && !lower.contains("sha256") && !lower.contains("checksum"))
        .then(|| name.to_string())
}

fn is_trusted_asset_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    matches!(
        parsed.host_str(),
        Some(host)
            if host.eq_ignore_ascii_case("github.com")
                || host.eq_ignore_ascii_case("api.github.com")
                || host.ends_with(".githubusercontent.com")
    )
}

async fn cached_apk_ok(
    path: &Path,
    size: u64,
    digest: &str,
) -> Result<bool, (StatusCode, String)> {
    let meta = match tokio::fs::metadata(path).await {
        Ok(meta) => meta,
        Err(_) => return Ok(false),
    };
    if !meta.is_file() || meta.len() == 0 {
        return Ok(false);
    }
    if size > 0 && meta.len() != size {
        return Ok(false);
    }
    let expected = digest.trim().trim_start_matches("sha256:");
    if expected.is_empty() {
        return Ok(false);
    }
    Ok(file_sha256(path).await?.eq_ignore_ascii_case(expected))
}

async fn file_sha256(path: &Path) -> Result<String, (StatusCode, String)> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        use std::io::Read;

        let mut file = std::fs::File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|err| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("gagal memeriksa APK: {err}"),
        )
    })?
    .map_err(|err| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("gagal membaca APK: {err}"),
        )
    })
}

async fn download_apk(
    url: &str,
    path: &Path,
    size: u64,
    digest: &str,
) -> Result<(), (StatusCode, String)> {
    let expected = digest.trim().trim_start_matches("sha256:");
    if expected.is_empty() {
        return Err((
            StatusCode::BAD_GATEWAY,
            "checksum APK tidak tersedia dari GitHub".to_string(),
        ));
    }
    let mut last_error = String::from("unduhan APK gagal");

    for attempt in 1..=DOWNLOAD_ATTEMPTS {
        let mut existing = tokio::fs::metadata(path)
            .await
            .map(|meta| meta.len())
            .unwrap_or(0);
        if size > 0 && existing > size {
            let _ = tokio::fs::remove_file(path).await;
            existing = 0;
        }
        if size > 0 && existing == size {
            if file_sha256(path).await?.eq_ignore_ascii_case(expected) {
                return Ok(());
            }
            let _ = tokio::fs::remove_file(path).await;
            existing = 0;
        }

        let mut request = update_client()
            .get(url)
            .timeout(DOWNLOAD_TIMEOUT)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if existing > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(err) => {
                last_error = format!("gagal mengunduh APK: {err}");
                sleep_backoff(attempt).await;
                continue;
            }
        };
        let status = response.status();
        if status.as_u16() == 416 && size > 0 && existing == size {
            if file_sha256(path).await?.eq_ignore_ascii_case(expected) {
                return Ok(());
            }
            let _ = tokio::fs::remove_file(path).await;
            last_error = "checksum APK tidak cocok".to_string();
            sleep_backoff(attempt).await;
            continue;
        }
        if !status.is_success() {
            last_error = format!("GitHub menolak unduhan APK ({status})");
            if status.is_client_error() && status.as_u16() != 408 && status.as_u16() != 429 {
                return Err((StatusCode::BAD_GATEWAY, last_error));
            }
            sleep_backoff(attempt).await;
            continue;
        }

        let append = status.as_u16() == 206 && existing > 0;
        let mut file = match tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(path)
            .await
        {
            Ok(file) => file,
            Err(err) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("gagal membuka berkas APK: {err}"),
                ));
            }
        };
        let mut stream = response.bytes_stream();
        let mut stream_error = None;
        loop {
            let chunk = match tokio::time::timeout(DOWNLOAD_IDLE_TIMEOUT, stream.next()).await {
                Ok(chunk) => chunk,
                Err(_) => {
                    stream_error = Some("koneksi unduhan berhenti mengirim data".to_string());
                    break;
                }
            };
            let Some(chunk) = chunk else {
                break;
            };
            match chunk {
                Ok(bytes) => {
                    if let Err(err) = file.write_all(&bytes).await {
                        stream_error = Some(format!("gagal menulis APK: {err}"));
                        break;
                    }
                }
                Err(err) => {
                    stream_error = Some(format!("koneksi unduhan terputus: {err}"));
                    break;
                }
            }
        }
        let _ = file.flush().await;
        drop(file);
        if let Some(err) = stream_error {
            last_error = err;
            sleep_backoff(attempt).await;
            continue;
        }

        let actual = tokio::fs::metadata(path)
            .await
            .map(|meta| meta.len())
            .unwrap_or(0);
        if size > 0 && actual != size {
            last_error = format!("unduhan APK belum lengkap ({actual} dari {size} byte)");
            sleep_backoff(attempt).await;
            continue;
        }
        if file_sha256(path).await?.eq_ignore_ascii_case(expected) {
            return Ok(());
        }
        last_error = "checksum APK tidak cocok".to_string();
        let _ = tokio::fs::remove_file(path).await;
        sleep_backoff(attempt).await;
    }

    Err((StatusCode::BAD_GATEWAY, last_error))
}

async fn sleep_backoff(attempt: usize) {
    let seconds = 1u64 << attempt.min(3);
    tokio::time::sleep(Duration::from_secs(seconds)).await;
}

fn truncate_notes(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.chars().count() <= NOTES_LIMIT {
        return trimmed.to_string();
    }
    let mut notes: String = trimmed.chars().take(NOTES_LIMIT).collect();
    notes.push('…');
    notes
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => !latest.is_empty() && latest != current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(assets: &[(&str, &str)]) -> Value {
        json!({
            "tag_name": "v0.1.6",
            "name": "ToonAmora v0.1.6",
            "body": "Catatan rilis",
            "published_at": "2026-11-25T00:00:00Z",
            "html_url": "https://github.com/uznbt/toonamora/releases/tag/v0.1.6",
            "assets": assets
                .iter()
                .map(|(name, url)| json!({
                    "name": name,
                    "size": 50_000_000,
                    "digest": "sha256:abc",
                    "browser_download_url": url,
                }))
                .collect::<Vec<_>>(),
        })
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(!is_newer("0.1.5", "0.1.5"));
        assert!(!is_newer("v0.1.4", "0.1.5"));
        assert!(is_newer("0.2.0-beta.1", "0.1.9"));
    }

    #[test]
    fn picks_the_matching_apk_then_universal() {
        let assets = [
            ("ToonAmora-universal.apk", "https://example.test/u.apk"),
            ("ToonAmora-arm64-v8a.apk", "https://example.test/a64.apk"),
            ("ToonAmora-armeabi-v7a.apk", "https://example.test/a32.apk"),
            ("SHA256SUMS.apk", "https://example.test/sums.apk"),
            ("SHA256SUMS.txt", "https://example.test/sums"),
        ];
        let release = release(&assets);
        let list = release["assets"].as_array().unwrap();

        assert_eq!(
            asset_name(pick_apk(list, "arm64-v8a").unwrap()),
            "toonamora-arm64-v8a.apk"
        );
        assert_eq!(
            asset_name(pick_apk(list, "armeabi-v7a").unwrap()),
            "toonamora-armeabi-v7a.apk"
        );
        assert_eq!(
            asset_name(pick_apk(list, "mips").unwrap()),
            "toonamora-universal.apk"
        );
    }

    #[test]
    fn ignores_checksum_and_placeholder_apks() {
        let release = json!({
            "assets": [
                {"name": "SHA256SUMS.apk", "size": 355, "browser_download_url": "https://example.test/s.apk"},
                {"name": "ToonAmora-arm64-v8a.apk", "size": 31, "browser_download_url": "https://example.test/a.apk"},
            ],
        });
        let list = release["assets"].as_array().unwrap();

        assert!(pick_apk(list, "arm64-v8a").is_none());
    }

    #[test]
    fn picks_linux_asset_for_each_channel() {
        let assets = [
            ("ToonAmora_0.1.6_amd64.deb", "https://example.test/a.deb"),
            ("ToonAmora-0.1.6-1.x86_64.rpm", "https://example.test/a.rpm"),
            (
                "toonamora-bin-0.1.6-1-x86_64.pkg.tar.zst",
                "https://example.test/a.pkg.tar.zst",
            ),
            (
                "ToonAmora_0.1.6_amd64.AppImage",
                "https://example.test/a.AppImage",
            ),
            (
                "ToonAmora-v0.1.6-linux-x86_64-portable.tar.gz",
                "https://example.test/a.tar.gz",
            ),
            ("SHA256SUMS.txt", "https://example.test/sums"),
        ];
        let release = release(&assets);
        let list = release["assets"].as_array().unwrap();

        assert_eq!(
            asset_name(pick_install_asset(list, ".deb").unwrap()),
            "toonamora_0.1.6_amd64.deb"
        );
        assert_eq!(
            asset_name(pick_install_asset(list, ".rpm").unwrap()),
            "toonamora-0.1.6-1.x86_64.rpm"
        );
        assert_eq!(
            asset_name(pick_install_asset(list, ".pkg.tar.zst").unwrap()),
            "toonamora-bin-0.1.6-1-x86_64.pkg.tar.zst"
        );
        assert_eq!(
            asset_name(pick_install_asset(list, ".appimage").unwrap()),
            "toonamora_0.1.6_amd64.appimage"
        );
        assert_eq!(
            asset_name(pick_install_asset(list, "portable.tar.gz").unwrap()),
            "toonamora-v0.1.6-linux-x86_64-portable.tar.gz"
        );
    }

    #[test]
    fn ignores_checksums_and_tiny_desktop_packages() {
        let release = json!({
            "assets": [
                {"name": "SHA256SUMS.deb", "size": 355, "browser_download_url": "https://example.test/s.deb"},
                {"name": "ToonAmora-placeholder.deb", "size": 31, "browser_download_url": "https://example.test/p.deb"},
            ],
        });
        let list = release["assets"].as_array().unwrap();

        assert!(pick_install_asset(list, ".deb").is_none());
    }

    #[test]
    fn payload_marks_newer_release_and_keeps_notes() {
        let release = release(&[("ToonAmora-universal.apk", "https://example.test/u.apk")]);
        let value = payload(&release, "arm64-v8a", "0.1.5");

        assert_eq!(value["current"], "0.1.5");
        assert_eq!(value["latest"], "0.1.6");
        assert_eq!(value["notes"], "Catatan rilis");
        assert_eq!(value["asset"]["name"], "ToonAmora-universal.apk");
        assert_eq!(value["asset"]["digest"], "sha256:abc");
        assert_eq!(value["local_url"], "/api/update/apk?abi=arm64-v8a");
        assert_eq!(value["asset"]["local_url"], "/api/update/apk?abi=arm64-v8a");
        assert!(value["update_available"].as_bool().unwrap());
    }

    #[test]
    fn payload_uses_shell_version_instead_of_crate_version() {
        let release = release(&[("ToonAmora-universal.apk", "https://example.test/u.apk")]);
        let value = payload(&release, "arm64-v8a", "0.1.6");

        assert_eq!(value["current"], "0.1.6");
        assert_eq!(value["update_available"], false);
    }

    #[test]
    fn only_accepts_apk_names_and_github_urls() {
        assert_eq!(
            safe_filename("ToonAmora-arm64-v8a.apk").as_deref(),
            Some("ToonAmora-arm64-v8a.apk")
        );
        assert!(safe_filename("SHA256SUMS.apk").is_none());
        assert!(safe_filename("../evil.apk").is_some());

        assert!(is_trusted_asset_url("https://github.com/u/r/releases/download/v/ToonAmora.apk"));
        assert!(is_trusted_asset_url("https://release-assets.githubusercontent.com/a.apk"));
        assert!(!is_trusted_asset_url("http://github.com/a.apk"));
        assert!(!is_trusted_asset_url("https://example.test/a.apk"));
    }
}
