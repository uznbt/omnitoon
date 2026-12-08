// Desktop node data is not shipped inside the app. After the user types
// `kunci <passphrase>`, the encrypted vault is fetched from the public
// `node-data` release, decrypted in memory, and the Cloudflare connector is
// downloaded on first use. Nothing about the tunnel exists in the package
// before that point.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::Manager;

const NODE_ORIGIN: &str = "https://github.com/uznbt/omnitoon/releases/download/node-data";
const CORE_ORIGIN: &str = "http://127.0.0.1:8080";

#[derive(Default)]
pub struct TunnelState {
    token: Mutex<Option<Vec<u8>>>,
    child: Mutex<Option<Child>>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    file: String,
    sha256: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    vault: Asset,
    #[serde(default)]
    platforms: HashMap<String, Asset>,
}

#[derive(Deserialize)]
struct Vault {
    version: u32,
    kdf: String,
    iterations: u32,
    salt: String,
    nonce: String,
    chunks: Vec<String>,
}

#[derive(Serialize)]
pub struct TunnelStatus {
    supported: bool,
    unlocked: bool,
    running: bool,
}

#[derive(Serialize)]
pub struct TunnelResult {
    ok: bool,
    error: Option<String>,
}

impl TunnelResult {
    fn ok() -> Self {
        Self {
            ok: true,
            error: None,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
        }
    }
}

fn node_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("node"))
        .map_err(|err| format!("gagal menentukan folder data: {err}"))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("Omnitoon/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|err| format!("gagal menyiapkan unduhan: {err}"))
}

async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("gagal mengunduh node: {err}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "server node membalas {}",
            response.status().as_u16()
        ));
    }
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|err| format!("unduhan node terputus: {err}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn verify_asset(bytes: &[u8], asset: &Asset) -> Result<(), String> {
    if asset.size > 0 && bytes.len() as u64 != asset.size {
        return Err("ukuran berkas node tidak cocok".to_string());
    }
    if !asset.sha256.is_empty() && !sha256_hex(bytes).eq_ignore_ascii_case(&asset.sha256) {
        return Err("checksum berkas node tidak cocok".to_string());
    }
    Ok(())
}

fn platform_key() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux-amd64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("windows", "x86_64") => Some("windows-amd64"),
        ("macos", "x86_64") => Some("darwin-amd64"),
        ("macos", "aarch64") => Some("darwin-arm64"),
        _ => None,
    }
}

fn manifest_cache(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    node_dir(app).map(|dir| dir.join("manifest.json"))
}

fn parse_manifest(raw: &[u8]) -> Result<Manifest, String> {
    let manifest: Manifest =
        serde_json::from_slice(raw).map_err(|err| format!("manifest node rusak: {err}"))?;
    if manifest.version < 1 {
        return Err("format manifest node tidak didukung".to_string());
    }
    Ok(manifest)
}

async fn fetch_manifest(app: &tauri::AppHandle) -> Result<Manifest, String> {
    let cache = manifest_cache(app)?;
    let read_cache = || {
        std::fs::read(&cache)
            .map_err(|_| "tidak ada salinan manifest node".to_string())
            .and_then(|raw| parse_manifest(&raw))
    };

    match fetch_bytes(&client()?, &format!("{NODE_ORIGIN}/node-manifest.json")).await {
        Ok(bytes) => match parse_manifest(&bytes) {
            Ok(manifest) => {
                if let Some(dir) = cache.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(err) = std::fs::write(&cache, &bytes) {
                    eprintln!("[OMNITOON] gagal menyimpan manifest node: {err}");
                }
                Ok(manifest)
            }
            Err(err) => read_cache().map_err(|cached| format!("{err}; {cached}")),
        },
        Err(network_error) => read_cache().map_err(|cached| format!("{network_error}; {cached}")),
    }
}

async fn fetch_vault(app: &tauri::AppHandle, manifest: &Manifest) -> Result<Vec<u8>, String> {
    let cache = node_dir(app)?.join(&manifest.vault.file);
    let cached = std::fs::read(&cache)
        .ok()
        .filter(|bytes| bytes.len() <= 1_000_000);
    if let Some(bytes) = cached.as_ref() {
        if verify_asset(bytes, &manifest.vault).is_ok() {
            return Ok(bytes.clone());
        }
    }

    let url = format!("{NODE_ORIGIN}/{}", manifest.vault.file);
    match fetch_bytes(&client()?, &url).await {
        Ok(bytes) => {
            if bytes.len() > 1_000_000 {
                return Err("ukuran vault tidak wajar".to_string());
            }
            verify_asset(&bytes, &manifest.vault)?;
            if let Some(dir) = cache.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(err) = std::fs::write(&cache, &bytes) {
                eprintln!("[OMNITOON] gagal menyimpan vault: {err}");
            }
            Ok(bytes)
        }
        Err(err) => cached
            .filter(|bytes| verify_asset(bytes, &manifest.vault).is_ok())
            .ok_or_else(|| format!("{err}; vault belum pernah diunduh")),
    }
}

fn decrypt(vault_bytes: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    let vault: Vault =
        serde_json::from_slice(vault_bytes).map_err(|err| format!("vault rusak: {err}"))?;
    if vault.version < 2 || vault.kdf != "pbkdf2-sha256" {
        return Err("format vault tidak didukung".to_string());
    }

    let salt = base64::engine::general_purpose::STANDARD
        .decode(vault.salt.as_bytes())
        .map_err(|_| "salt vault rusak".to_string())?;
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(vault.nonce.as_bytes())
        .map_err(|_| "nonce vault rusak".to_string())?;
    if nonce.len() != 12
        || salt.len() < 8
        || !(100_000..=5_000_000).contains(&vault.iterations)
        || vault.chunks.len() > 64
    {
        return Err("vault rusak".to_string());
    }

    let mut sealed = Vec::new();
    for chunk in &vault.chunks {
        let part = base64::engine::general_purpose::STANDARD
            .decode(chunk.as_bytes())
            .map_err(|_| "bagian vault rusak".to_string())?;
        sealed.extend_from_slice(&part);
    }

    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), &salt, vault.iterations, &mut key);
    let cipher =
        Aes256Gcm::new_from_slice(&key).map_err(|_| "kunci AES tidak valid".to_string())?;
    let result = cipher
        .decrypt(Nonce::from_slice(&nonce), sealed.as_ref())
        .map_err(|_| "kunci salah".to_string());
    key.fill(0);
    result
}

fn cached_cloudflared(app: &tauri::AppHandle) -> Result<Option<PathBuf>, String> {
    let dir = node_dir(app)?;
    let name = if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    };
    let path = dir.join(name);
    if path.is_file()
        && std::fs::metadata(&path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        Ok(Some(path))
    } else {
        Ok(None)
    }
}

async fn ensure_cloudflared(
    app: &tauri::AppHandle,
    manifest: &Manifest,
) -> Result<PathBuf, String> {
    if let Some(path) = cached_cloudflared(app)? {
        return Ok(path);
    }
    let dir = node_dir(app)?;
    let name = if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    };
    let path = dir.join(name);

    let key = platform_key().ok_or_else(|| {
        format!(
            "platform {} {} belum didukung untuk node",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let asset = manifest
        .platforms
        .get(key)
        .ok_or_else(|| format!("cloudflared untuk {key} tidak ada di manifest"))?;

    let bytes = fetch_bytes(&client()?, &format!("{NODE_ORIGIN}/{}", asset.file)).await?;
    verify_asset(&bytes, asset)?;

    std::fs::create_dir_all(&dir).map_err(|err| format!("gagal membuat folder node: {err}"))?;
    let temp = dir.join("cloudflared.download");
    let _ = std::fs::remove_file(&temp);
    std::fs::write(&temp, &bytes).map_err(|err| format!("gagal menyimpan cloudflared: {err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&temp, &path).map_err(|err| format!("gagal memasang cloudflared: {err}"))?;
    Ok(path)
}

fn stop_child(state: &TunnelState) {
    let child = state.child.lock().ok().and_then(|mut slot| slot.take());
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn running(state: &TunnelState) -> bool {
    let Ok(mut slot) = state.child.lock() else {
        return false;
    };
    let Some(child) = slot.as_mut() else {
        return false;
    };
    match child.try_wait() {
        Ok(Some(_)) => {
            *slot = None;
            false
        }
        Ok(None) => true,
        Err(_) => false,
    }
}

async fn start(app: &tauri::AppHandle, state: &TunnelState) -> Result<(), String> {
    if running(state) {
        return Ok(());
    }

    let binary = match cached_cloudflared(app)? {
        Some(path) => path,
        None => ensure_cloudflared(app, &fetch_manifest(app).await?).await?,
    };
    let token = state
        .token
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .ok_or("tunnel terkunci")?;
    let token = String::from_utf8(token).map_err(|_| "token tunnel rusak".to_string())?;

    let mut command = Command::new(&binary);
    command
        .args([
            "tunnel",
            "--no-autoupdate",
            "--no-prechecks",
            "--loglevel",
            "info",
            "--metrics",
            "127.0.0.1:0",
            "run",
            "--url",
            CORE_ORIGIN,
        ])
        .env("TUNNEL_TOKEN", &token)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: the connector is a background process.
        command.creation_flags(0x0800_0000);
    }

    let child = command
        .spawn()
        .map_err(|err| format!("gagal menjalankan cloudflared: {err}"))?;
    if let Ok(mut slot) = state.child.lock() {
        *slot = Some(child);
    }
    Ok(())
}

#[tauri::command]
pub fn tunnel_status(state: tauri::State<'_, TunnelState>) -> TunnelStatus {
    TunnelStatus {
        supported: platform_key().is_some(),
        unlocked: state
            .token
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false),
        running: running(&state),
    }
}

#[tauri::command]
pub async fn unlock_tunnel(app: tauri::AppHandle, passphrase: String) -> TunnelResult {
    if passphrase.is_empty() {
        return TunnelResult::error("kunci kosong");
    }

    let manifest = match fetch_manifest(&app).await {
        Ok(manifest) => manifest,
        Err(error) => return TunnelResult::error(error),
    };
    let vault = match fetch_vault(&app, &manifest).await {
        Ok(vault) => vault,
        Err(error) => return TunnelResult::error(error),
    };
    match decrypt(&vault, &passphrase) {
        Ok(token) => {
            let state = app.state::<TunnelState>();
            if let Ok(mut slot) = state.token.lock() {
                if let Some(old) = slot.as_mut() {
                    old.fill(0);
                }
                *slot = Some(token);
            }
            TunnelResult::ok()
        }
        Err(error) => TunnelResult::error(error),
    }
}

#[tauri::command(async)]
pub fn lock_tunnel(state: tauri::State<'_, TunnelState>) -> TunnelResult {
    shutdown(&state);
    TunnelResult::ok()
}

/// Stops the connector and wipes the in-memory token. Called by `lock_tunnel`
/// and by the app exit hook so closing Omnitoon never leaves an orphaned
/// cloudflared process behind.
pub fn shutdown(state: &TunnelState) {
    stop_child(state);
    if let Ok(mut slot) = state.token.lock() {
        if let Some(token) = slot.as_mut() {
            token.fill(0);
        }
        *slot = None;
    }
}

impl Drop for TunnelState {
    fn drop(&mut self) {
        if let Ok(slot) = self.child.get_mut() {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(slot) = self.token.get_mut() {
            if let Some(token) = slot.as_mut() {
                token.fill(0);
            }
        }
    }
}

#[tauri::command]
pub async fn set_tunnel_enabled(app: tauri::AppHandle, enabled: bool) -> TunnelResult {
    let state = app.state::<TunnelState>();
    if enabled {
        match start(&app, &state).await {
            Ok(()) => TunnelResult::ok(),
            Err(error) => TunnelResult::error(error),
        }
    } else {
        stop_child(&state);
        TunnelResult::ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_checksum_mismatch() {
        let asset = Asset {
            file: "x".into(),
            sha256: "00".repeat(32),
            size: 3,
        };
        assert!(verify_asset(b"abc", &asset).is_err());
    }

    #[test]
    fn accepts_matching_asset() {
        let asset = Asset {
            file: "x".into(),
            sha256: sha256_hex(b"abc"),
            size: 3,
        };
        assert!(verify_asset(b"abc", &asset).is_ok());
    }

    #[test]
    fn parses_single_file_vault() {
        let vault = br#"{"version":2,"kdf":"pbkdf2-sha256","iterations":1,"salt":"","nonce":"","chunks":["AA=="]}"#;
        let parsed: Vault = serde_json::from_slice(vault).unwrap();
        assert_eq!(parsed.chunks.len(), 1);
        assert!(decrypt(vault, "x").is_err());
    }
}
