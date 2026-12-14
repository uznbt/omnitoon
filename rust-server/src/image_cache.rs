use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const CACHE_DIR: &str = "cache/images";
const DEFAULT_TTL_DAYS: u64 = 7;
const DEFAULT_MAX_MB: u64 = 256;
const HEADER_LIMIT: usize = 64;

pub struct CachedImage {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

fn env_number(key: &str, fallback: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(fallback)
}

pub fn ttl() -> Duration {
    static TTL: OnceLock<Duration> = OnceLock::new();
    *TTL.get_or_init(|| {
        Duration::from_secs(
            env_number("OMNITOON_IMAGE_CACHE_DAYS", DEFAULT_TTL_DAYS) * 24 * 60 * 60,
        )
    })
}

pub fn ttl_secs() -> u64 {
    ttl().as_secs()
}

fn max_bytes() -> u64 {
    static MAX: OnceLock<u64> = OnceLock::new();
    *MAX.get_or_init(|| env_number("OMNITOON_IMAGE_CACHE_MB", DEFAULT_MAX_MB) * 1024 * 1024)
}

fn cache_root() -> PathBuf {
    crate::util::base_dir().join(CACHE_DIR)
}

fn cache_path(url: &str) -> PathBuf {
    let digest = hex::encode(Sha256::digest(url.as_bytes()));
    cache_root()
        .join(&digest[..2])
        .join(format!("{digest}.img"))
}

fn detect_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() > 12 && &bytes[4..8] == b"ftyp" {
        Some("image/avif")
    } else {
        None
    }
}

/// Normalise a response into the MIME type stored in the cache. Non-image
/// responses (for example an HTML challenge page) are rejected so they cannot
/// poison the cache.
fn cacheable_mime(content_type: &str, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.starts_with("image/") {
        return Some(mime);
    }
    detect_mime(bytes).map(str::to_string)
}

fn encode(mime: &str, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mime.len() + 1 + bytes.len());
    out.extend_from_slice(mime.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(bytes);
    out
}

fn decode(mut raw: Vec<u8>) -> Option<CachedImage> {
    let header_end = raw.iter().position(|byte| *byte == b'\n')?;
    if header_end == 0 || header_end > HEADER_LIMIT {
        return None;
    }
    let content_type = std::str::from_utf8(&raw[..header_end])
        .ok()?
        .to_ascii_lowercase();
    if !content_type.starts_with("image/") {
        return None;
    }
    let bytes = raw.split_off(header_end + 1);
    if bytes.is_empty() {
        return None;
    }
    Some(CachedImage {
        bytes,
        content_type,
    })
}

fn is_fresh(modified: SystemTime) -> bool {
    SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
        <= ttl()
}

/// Fresh cache hit. Expired entries are ignored so the caller revalidates.
pub async fn read(url: &str) -> Option<CachedImage> {
    let path = cache_path(url);
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    let modified = metadata.modified().ok()?;
    if !is_fresh(modified) {
        return None;
    }
    let raw = tokio::fs::read(path).await.ok()?;
    decode(raw)
}

/// Expired-but-readable copy, used as a fallback when upstream is offline.
pub async fn read_stale(url: &str) -> Option<CachedImage> {
    decode(tokio::fs::read(cache_path(url)).await.ok()?)
}

/// Whether the upstream payload is a real image. Rejects HTML challenge pages
/// so the browser never caches them under a chapter page URL.
pub fn looks_like_image(content_type: &str, bytes: &[u8]) -> bool {
    cacheable_mime(content_type, bytes).is_some()
}

pub async fn write(url: &str, bytes: &[u8], content_type: &str) -> Option<()> {
    let mime = cacheable_mime(content_type, bytes)?;
    let path = cache_path(url);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.ok()?;
    }
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_extension(format!("tmp-{}-{unique}", std::process::id()));
    tokio::fs::write(&temp, encode(&mime, bytes)).await.ok()?;
    if tokio::fs::rename(&temp, &path).await.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
        return None;
    }
    Some(())
}

/// Remove entries older than the TTL, then evict the oldest files until the
/// cache fits the configured size budget. Runs in the background so startup
/// and request handling never wait for the sweep.
pub async fn cleanup_expired() {
    let root = cache_root();
    let ttl = ttl();
    let max_bytes = max_bytes();
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    let mut stack = vec![root];

    while let Some(dir) = stack.pop() {
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let Ok(file_type) = entry.file_type().await else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
                continue;
            }
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
            let age = SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default();
            if age > ttl {
                let _ = tokio::fs::remove_file(entry.path()).await;
            } else {
                files.push((entry.path(), modified, metadata.len()));
            }
        }
    }

    let mut total: u64 = files.iter().map(|(_, _, len)| *len).sum();
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, modified, _)| *modified);
    for (path, _, len) in files {
        if total <= max_bytes {
            break;
        }
        if tokio::fs::remove_file(&path).await.is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let decoded = decode(encode("image/webp", b"abc")).unwrap();
        assert_eq!(decoded.content_type, "image/webp");
        assert_eq!(decoded.bytes, b"abc");
    }

    #[test]
    fn rejects_non_image_payload() {
        assert!(decode(b"text/html\n<html></html>".to_vec()).is_none());
        assert!(decode(b"image/jpeg\n".to_vec()).is_none());
        assert!(!looks_like_image("text/html", b"<html></html>"));
        assert!(looks_like_image("image/webp", b"RIFF\0\0\0\0WEBPxxxx"));
    }

    #[test]
    fn detects_common_image_headers() {
        assert_eq!(detect_mime(&[0xFF, 0xD8, 0xFF, 0x00]), Some("image/jpeg"));
        assert_eq!(detect_mime(b"\x89PNG\r\n\x1a\nxxxx"), Some("image/png"));
        assert_eq!(detect_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(detect_mime(b"RIFF\0\0\0\0WEBPxxxx"), Some("image/webp"));
    }
}
