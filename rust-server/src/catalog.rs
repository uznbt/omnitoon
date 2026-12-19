//! Unduhan katalog sekali jalan.
//!
//! Paket aplikasi tidak lagi membawa `play.db.omz` di dalam binary. Saat data
//! aplikasi belum memiliki katalog, modul ini mengunduh manifest dan container
//! dari rilis `catalog-data`, memeriksa ukuran serta SHA-256, lalu menyemainya
//! lewat [`db::seed_compressed_store_from`]. Progres disimpan di memori dan
//! diekspos ke frontend lewat `/api/catalog/status`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::db;
use crate::util;

const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/uznbt/toonamora/releases/download/catalog-data/catalog-manifest.json";
const MANIFEST_URL_ENV: &str = "TOONAMORA_CATALOG_MANIFEST_URL";
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MIN_CATALOG_BYTES: u64 = 1_000_000;
const MAX_CATALOG_BYTES: u64 = 512 * 1024 * 1024;
const MANIFEST_ATTEMPTS: usize = 4;
const DOWNLOAD_ATTEMPTS: usize = 8;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const DOWNLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

fn client() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            .user_agent("ToonAmora-Catalog/1.0")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("catalog HTTP client")
    });
    &CLIENT
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Manifest {
    version: u32,
    file: String,
    size: u64,
    sha256: String,
}

impl Manifest {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut manifest: Self = serde_json::from_slice(bytes)
            .map_err(|err| format!("manifest katalog tidak valid: {err}"))?;
        if manifest.version != 1 {
            return Err(format!(
                "versi manifest katalog {} tidak didukung",
                manifest.version
            ));
        }
        if !valid_catalog_filename(&manifest.file) {
            return Err("nama berkas katalog di manifest tidak valid".to_string());
        }
        if !(MIN_CATALOG_BYTES..=MAX_CATALOG_BYTES).contains(&manifest.size) {
            return Err(format!(
                "ukuran katalog di manifest tidak wajar: {}",
                manifest.size
            ));
        }
        let digest = manifest
            .sha256
            .trim()
            .trim_start_matches("sha256:")
            .to_ascii_lowercase();
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("SHA-256 katalog di manifest tidak valid".to_string());
        }
        manifest.sha256 = digest;
        Ok(manifest)
    }
}

fn valid_catalog_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.ends_with(".omz")
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
}

fn trusted_catalog_url(url: &Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "github.com"
        || host == "api.github.com"
        || host.ends_with(".githubusercontent.com")
}

fn resolve_asset_url(
    manifest_url: &str,
    file: &str,
    trusted_only: bool,
) -> Result<String, String> {
    let base = Url::parse(manifest_url)
        .map_err(|err| format!("URL manifest katalog tidak valid: {err}"))?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err("URL manifest katalog harus HTTP atau HTTPS".to_string());
    }
    if trusted_only && !trusted_catalog_url(&base) {
        return Err("URL manifest katalog harus berasal dari GitHub".to_string());
    }
    let asset = base
        .join(file)
        .map_err(|err| format!("URL berkas katalog tidak valid: {err}"))?;
    if !matches!(asset.scheme(), "http" | "https") {
        return Err("URL berkas katalog harus HTTP atau HTTPS".to_string());
    }
    if trusted_only && !trusted_catalog_url(&asset) {
        return Err("URL berkas katalog harus berasal dari GitHub".to_string());
    }
    Ok(asset.into())
}

struct FetchFailure {
    message: String,
    retryable: bool,
}

async fn fetch_manifest_once(
    manifest_url: &str,
    trusted_only: bool,
) -> Result<(Manifest, String), FetchFailure> {
    let response = client()
        .get(manifest_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|err| FetchFailure {
            message: format!("gagal menghubungi server katalog: {err}"),
            retryable: true,
        })?;
    let status = response.status();
    if !status.is_success() {
        let retryable =
            status.is_server_error() || matches!(status.as_u16(), 403 | 408 | 429);
        return Err(FetchFailure {
            message: format!("server katalog menjawab {status}"),
            retryable,
        });
    }
    if let Some(length) = response.content_length() {
        if length > MAX_MANIFEST_BYTES {
            return Err(FetchFailure {
                message: "manifest katalog terlalu besar".to_string(),
                retryable: false,
            });
        }
    }
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    loop {
        let chunk = match tokio::time::timeout(Duration::from_secs(30), stream.next()).await {
            Ok(Some(Ok(chunk))) => chunk,
            Ok(Some(Err(err))) => {
                return Err(FetchFailure {
                    message: format!("gagal membaca manifest katalog: {err}"),
                    retryable: true,
                });
            }
            Ok(None) => break,
            Err(_) => {
                return Err(FetchFailure {
                    message: "koneksi manifest katalog terlalu lama".to_string(),
                    retryable: true,
                });
            }
        };
        if body.len() as u64 + chunk.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(FetchFailure {
                message: "manifest katalog terlalu besar".to_string(),
                retryable: false,
            });
        }
        body.extend_from_slice(&chunk);
    }
    let manifest = Manifest::parse(&body).map_err(|message| FetchFailure {
        message,
        retryable: false,
    })?;
    let asset_url = resolve_asset_url(manifest_url, &manifest.file, trusted_only).map_err(
        |message| FetchFailure {
            message,
            retryable: false,
        },
    )?;
    Ok((manifest, asset_url))
}

async fn fetch_manifest(
    manifest_url: &str,
    trusted_only: bool,
) -> Result<(Manifest, String), String> {
    let mut last_error = String::from("manifest katalog gagal diunduh");
    for attempt in 1..=MANIFEST_ATTEMPTS {
        match fetch_manifest_once(manifest_url, trusted_only).await {
            Ok(result) => return Ok(result),
            Err(err) => {
                last_error = err.message;
                if !err.retryable || attempt == MANIFEST_ATTEMPTS {
                    break;
                }
                sleep_backoff(attempt).await;
            }
        }
    }
    Err(last_error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Pending,
    FetchingManifest,
    Downloading,
    Verifying,
    Installing,
    Ready,
    Error,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::FetchingManifest => "fetching_manifest",
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Installing => "installing",
            Self::Ready => "ready",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug)]
struct StatusData {
    phase: Phase,
    downloaded: u64,
    total: u64,
    error: Option<String>,
}

impl Default for StatusData {
    fn default() -> Self {
        Self {
            phase: Phase::Pending,
            downloaded: 0,
            total: 0,
            error: None,
        }
    }
}

static STATUS: LazyLock<Mutex<StatusData>> = LazyLock::new(|| Mutex::new(StatusData::default()));
static READY: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn lock_status() -> std::sync::MutexGuard<'static, StatusData> {
    STATUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn update_status(update: impl FnOnce(&mut StatusData)) {
    let mut state = lock_status();
    update(&mut state);
    READY.store(state.phase == Phase::Ready, Ordering::Release);
}

pub fn is_ready() -> bool {
    READY.load(Ordering::Acquire)
}

pub(crate) fn mark_waiting() {
    update_status(|state| *state = StatusData::default());
}

pub fn mark_ready() {
    update_status(|state| {
        *state = StatusData {
            phase: Phase::Ready,
            downloaded: 0,
            total: 0,
            error: None,
        };
    });
}

pub fn status_json() -> Value {
    let state = lock_status();
    let ready = state.phase == Phase::Ready;
    let percent = if ready {
        100
    } else if state.total > 0 {
        ((state.downloaded.min(state.total) as f64 / state.total as f64) * 100.0).round() as u64
    } else {
        0
    };
    json!({
        "ready": ready,
        "phase": state.phase.as_str(),
        "downloaded": state.downloaded,
        "total": state.total,
        "percent": percent,
        "error": state.error,
    })
}

fn set_phase(phase: Phase) {
    update_status(|state| {
        state.phase = phase;
    });
}

fn set_download_progress(downloaded: u64, total: u64) {
    update_status(|state| {
        state.phase = Phase::Downloading;
        state.downloaded = downloaded.min(total);
        state.total = total;
        state.error = None;
    });
}

fn set_error(message: String) {
    update_status(|state| {
        state.phase = Phase::Error;
        state.error = Some(message);
    });
}

fn manifest_source() -> (String, bool) {
    match std::env::var(MANIFEST_URL_ENV) {
        Ok(value) if !value.trim().is_empty() => (value.trim().to_string(), true),
        _ => (DEFAULT_MANIFEST_URL.to_string(), false),
    }
}

fn catalog_cache_dir() -> PathBuf {
    util::base_dir().join("cache").join("catalog")
}

async fn existing_len(path: &Path) -> u64 {
    tokio::fs::metadata(path)
        .await
        .map(|meta| if meta.is_file() { meta.len() } else { 0 })
        .unwrap_or(0)
}

async fn file_sha256(path: &Path) -> Result<String, String> {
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
    .map_err(|err| format!("gagal memeriksa checksum katalog: {err}"))?
    .map_err(|err| format!("gagal membaca katalog: {err}"))
}

async fn download_catalog(url: &str, manifest: &Manifest, path: &Path) -> Result<(), String> {
    let mut last_error = String::from("unduhan katalog gagal");
    for attempt in 1..=DOWNLOAD_ATTEMPTS {
        let mut existing = existing_len(path).await;
        if existing > manifest.size {
            let _ = tokio::fs::remove_file(path).await;
            existing = 0;
        }
        set_download_progress(existing, manifest.size);

        if existing == manifest.size {
            set_phase(Phase::Verifying);
            match file_sha256(path).await {
                Ok(hash) if hash.eq_ignore_ascii_case(&manifest.sha256) => return Ok(()),
                Ok(_) => {
                    let _ = tokio::fs::remove_file(path).await;
                    set_download_progress(0, manifest.size);
                    last_error = "checksum katalog tidak cocok".to_string();
                }
                Err(err) => {
                    last_error = err;
                }
            }
            if attempt == DOWNLOAD_ATTEMPTS {
                break;
            }
            sleep_backoff(attempt).await;
            continue;
        }

        let mut request = client()
            .get(url)
            .timeout(DOWNLOAD_TIMEOUT)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if existing > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(err) => {
                last_error = format!("gagal mengunduh katalog: {err}");
                if attempt < DOWNLOAD_ATTEMPTS {
                    sleep_backoff(attempt).await;
                }
                continue;
            }
        };
        let status = response.status();
        if status.as_u16() == 416 {
            let _ = tokio::fs::remove_file(path).await;
            set_download_progress(0, manifest.size);
            last_error = "server menolak rentang lanjutan unduhan katalog".to_string();
            if attempt < DOWNLOAD_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
            continue;
        }
        if !status.is_success() {
            last_error = format!("server katalog menolak unduhan ({status})");
            if status.is_client_error() && !matches!(status.as_u16(), 408 | 429) {
                return Err(last_error);
            }
            if attempt < DOWNLOAD_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
            continue;
        }

        let append = status.as_u16() == 206 && existing > 0;
        let start_existing = if append { existing } else { 0 };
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
                return Err(format!(
                    "gagal membuka berkas katalog {}: {err}",
                    path.display()
                ));
            }
        };
        let mut downloaded = start_existing;
        let mut reported = start_existing;
        let mut stream = response.bytes_stream();
        let mut stream_error = None;
        let mut oversized = false;
        loop {
            let chunk = match tokio::time::timeout(DOWNLOAD_IDLE_TIMEOUT, stream.next()).await {
                Ok(chunk) => chunk,
                Err(_) => {
                    stream_error =
                        Some("koneksi unduhan katalog berhenti mengirim data".to_string());
                    break;
                }
            };
            let Some(chunk) = chunk else {
                break;
            };
            match chunk {
                Ok(bytes) => {
                    if downloaded + bytes.len() as u64 > manifest.size {
                        oversized = true;
                        stream_error = Some(
                            "server mengirim katalog melebihi ukuran manifest".to_string(),
                        );
                        break;
                    }
                    if let Err(err) = file.write_all(&bytes).await {
                        stream_error = Some(format!("gagal menyimpan katalog: {err}"));
                        break;
                    }
                    downloaded += bytes.len() as u64;
                    if downloaded - reported >= 128 * 1024 || downloaded == manifest.size {
                        set_download_progress(downloaded, manifest.size);
                        reported = downloaded;
                    }
                }
                Err(err) => {
                    stream_error = Some(format!("koneksi unduhan katalog terputus: {err}"));
                    break;
                }
            }
        }
        let _ = file.flush().await;
        drop(file);
        let actual = existing_len(path).await;
        set_download_progress(actual.min(manifest.size), manifest.size);
        if oversized {
            let _ = tokio::fs::remove_file(path).await;
            set_download_progress(0, manifest.size);
        }
        if let Some(err) = stream_error {
            last_error = err;
            if attempt < DOWNLOAD_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
            continue;
        }
        if actual != manifest.size {
            last_error = format!(
                "unduhan katalog belum lengkap ({actual} dari {} byte)",
                manifest.size
            );
            if attempt < DOWNLOAD_ATTEMPTS {
                sleep_backoff(attempt).await;
            }
            continue;
        }
        set_phase(Phase::Verifying);
        match file_sha256(path).await {
            Ok(hash) if hash.eq_ignore_ascii_case(&manifest.sha256) => return Ok(()),
            Ok(_) => {
                let _ = tokio::fs::remove_file(path).await;
                set_download_progress(0, manifest.size);
                last_error = "checksum katalog tidak cocok".to_string();
            }
            Err(err) => {
                last_error = err;
            }
        }
        if attempt < DOWNLOAD_ATTEMPTS {
            sleep_backoff(attempt).await;
        }
    }
    Err(last_error)
}

async fn run_pipeline() -> Result<(), String> {
    let (manifest_url, overridden) = manifest_source();
    if !overridden {
        let parsed = Url::parse(&manifest_url)
            .map_err(|err| format!("URL manifest katalog tidak valid: {err}"))?;
        if !trusted_catalog_url(&parsed) {
            return Err("URL manifest katalog harus berasal dari GitHub".to_string());
        }
    }
    let (manifest, asset_url) = fetch_manifest(&manifest_url, !overridden).await?;
    let path = catalog_cache_dir().join(format!("{}.part", manifest.file));
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| format!("buat folder cache katalog {}: {err}", parent.display()))?;
    }
    let existing = existing_len(&path).await.min(manifest.size);
    set_download_progress(existing, manifest.size);
    download_catalog(&asset_url, &manifest, &path).await?;

    set_phase(Phase::Installing);
    let install_path = path.clone();
    let expected_size = manifest.size;
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let meta = crate::db_vfs::read_meta(&install_path)
            .map_err(|err| format!("container katalog tidak valid: {err}"))?;
        if meta.logical_size == 0 {
            return Err("container katalog kosong".to_string());
        }
        let bytes = std::fs::read(&install_path)
            .map_err(|err| format!("baca katalog {}: {err}", install_path.display()))?;
        if bytes.len() as u64 != expected_size {
            return Err(format!(
                "ukuran katalog berubah saat dibaca ({} dari {expected_size} byte)",
                bytes.len()
            ));
        }
        db::seed_compressed_store_from(&bytes)?;
        db::init().map_err(|err| format!("gagal membuka database katalog: {err}"))?;
        Ok(())
    })
    .await
    .map_err(|err| format!("gagal memasang katalog: {err}"))??;

    let _ = tokio::fs::remove_file(&path).await;
    mark_ready();
    crate::warm_catalog_tasks();
    Ok(())
}

/// Mulai unduhan katalog di latar belakang bila belum siap dan belum berjalan.
pub fn ensure_download_started() -> bool {
    if is_ready() {
        return false;
    }
    if RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        RUNNING.store(false, Ordering::SeqCst);
        return false;
    };
    update_status(|state| {
        state.phase = Phase::FetchingManifest;
        state.downloaded = 0;
        state.total = 0;
        state.error = None;
    });
    handle.spawn(async move {
        match run_pipeline().await {
            Ok(()) => {}
            Err(err) => {
                eprintln!("[toonamora] katalog: {err}");
                set_error(err);
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
    true
}

/// Semai katalog dari berkas lokal tanpa jaringan. Dipakai hook `SEED_ONLY`
/// dan test CI.
pub fn seed_from_file(path: &Path) -> Result<(), String> {
    let meta = crate::db_vfs::read_meta(path)
        .map_err(|err| format!("container katalog tidak valid {}: {err}", path.display()))?;
    if meta.logical_size == 0 {
        return Err("container katalog kosong".to_string());
    }
    let bytes = std::fs::read(path)
        .map_err(|err| format!("baca katalog {}: {err}", path.display()))?;
    db::seed_compressed_store_from(&bytes)?;
    db::init().map_err(|err| format!("gagal membuka database katalog: {err}"))?;
    mark_ready();
    Ok(())
}

async fn sleep_backoff(attempt: usize) {
    let seconds = 1u64 << attempt.min(3);
    tokio::time::sleep(Duration::from_secs(seconds)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(overrides: Value) -> Value {
        let mut value = json!({
            "version": 1,
            "file": "play.db.omz",
            "size": 17_862_656u64,
            "sha256": "a".repeat(64),
        });
        if let (Some(base), Some(extra)) = (value.as_object_mut(), overrides.as_object()) {
            for (key, item) in extra {
                base.insert(key.clone(), item.clone());
            }
        }
        value
    }

    #[test]
    fn parses_manifest_and_normalizes_hash() {
        let mut value = manifest(json!({}));
        value["sha256"] = json!(format!("sha256:{}", "AB".repeat(32)));
        let parsed = Manifest::parse(value.to_string().as_bytes()).unwrap();
        assert_eq!(parsed.file, "play.db.omz");
        assert_eq!(parsed.size, 17_862_656);
        assert_eq!(parsed.sha256, "ab".repeat(32));
    }

    #[test]
    fn rejects_bad_manifests() {
        let bad_cases = [
            manifest(json!({"version": 2})),
            manifest(json!({"file": "../play.db.omz"})),
            manifest(json!({"file": "play.db"})),
            manifest(json!({"size": 10})),
            manifest(json!({"sha256": "bukan-hex"})),
        ];
        for value in bad_cases {
            assert!(
                Manifest::parse(value.to_string().as_bytes()).is_err(),
                "manifest seharusnya ditolak: {value}"
            );
        }
    }

    #[test]
    fn resolves_asset_next_to_the_manifest() {
        let url = resolve_asset_url(DEFAULT_MANIFEST_URL, "play.db.omz", true).unwrap();
        assert_eq!(
            url,
            "https://github.com/uznbt/toonamora/releases/download/catalog-data/play.db.omz"
        );
    }

    #[test]
    fn rejects_untrusted_default_source() {
        let err = resolve_asset_url(
            "http://example.test/catalog-data/catalog-manifest.json",
            "play.db.omz",
            true,
        )
        .unwrap_err();
        assert!(err.contains("GitHub"));
        assert!(
            resolve_asset_url(
                "http://127.0.0.1:8080/catalog-manifest.json",
                "play.db.omz",
                false
            )
            .is_ok()
        );
    }
}
