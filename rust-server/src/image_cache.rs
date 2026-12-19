use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const CACHE_DIR: &str = "cache/images";
/// Fresh window before an online request revalidates the image. Older copies
/// stay on disk and remain available as the offline fallback.
const DEFAULT_TTL_DAYS: u64 = 30;
const DEFAULT_MAX_MB: u64 = 512;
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
            env_number("TOONAMORA_IMAGE_CACHE_DAYS", DEFAULT_TTL_DAYS) * 24 * 60 * 60,
        )
    })
}

pub fn ttl_secs() -> u64 {
    ttl().as_secs()
}

fn max_bytes() -> u64 {
    static MAX: OnceLock<u64> = OnceLock::new();
    *MAX.get_or_init(|| env_number("TOONAMORA_IMAGE_CACHE_MB", DEFAULT_MAX_MB) * 1024 * 1024)
}

fn cache_root() -> PathBuf {
    crate::util::base_dir().join(CACHE_DIR)
}

fn cache_path_in(root: &Path, url: &str) -> PathBuf {
    let digest = hex::encode(Sha256::digest(url.as_bytes()));
    root.join(&digest[..2]).join(format!("{digest}.img"))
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

fn is_fresh(modified: SystemTime, fresh_for: Duration) -> bool {
    SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
        <= fresh_for
}

/// Mark a cache entry as recently used so size eviction is LRU instead of
/// "least recently downloaded". Without this, a chapter the user keeps
/// rereading would still be the first one dropped.
fn touch(path: &Path) {
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

async fn read_from(root: &Path, url: &str, fresh_for: Duration) -> Option<CachedImage> {
    let path = cache_path_in(root, url);
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    let modified = metadata.modified().ok()?;
    if !is_fresh(modified, fresh_for) {
        return None;
    }
    let raw = tokio::fs::read(&path).await.ok()?;
    let cached = decode(raw)?;
    touch(&path);
    Some(cached)
}

/// Fresh cache hit. Expired entries are ignored so the caller revalidates.
pub async fn read(url: &str) -> Option<CachedImage> {
    read_from(&cache_root(), url, ttl()).await
}

async fn read_stale_from(root: &Path, url: &str) -> Option<CachedImage> {
    let path = cache_path_in(root, url);
    let raw = tokio::fs::read(&path).await.ok()?;
    let cached = decode(raw)?;
    touch(&path);
    Some(cached)
}

/// Expired-but-readable copy, used as a fallback when upstream is offline.
/// There is no age limit here: entries only leave the cache when the size
/// budget forces an eviction, so an image that was loaded once stays readable
/// offline long after the fresh window has passed.
pub async fn read_stale(url: &str) -> Option<CachedImage> {
    read_stale_from(&cache_root(), url).await
}

/// Whether the upstream payload is a real image. Rejects HTML challenge pages
/// so the browser never caches them under a chapter page URL.
pub fn looks_like_image(content_type: &str, bytes: &[u8]) -> bool {
    cacheable_mime(content_type, bytes).is_some()
}

pub async fn write(url: &str, bytes: &[u8], content_type: &str) -> Option<()> {
    write_to(&cache_root(), url, bytes, content_type).await
}

async fn write_to(root: &Path, url: &str, bytes: &[u8], content_type: &str) -> Option<()> {
    let mime = cacheable_mime(content_type, bytes)?;
    let path = cache_path_in(root, url);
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

/// Keep the cache inside its size budget.
///
/// Age is deliberately not an eviction reason: stale entries are exactly what
/// makes chapter pages readable offline. Every cache hit refreshes the file's
/// mtime, so when the budget is tight the least recently read images go first.
pub async fn cleanup() {
    cleanup_in(&cache_root(), max_bytes()).await;
}

async fn cleanup_in(root: &Path, max_bytes: u64) {
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    let mut stack = vec![root.to_path_buf()];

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
            files.push((entry.path(), modified, metadata.len()));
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

#[derive(Default)]
pub struct CacheStats {
    pub bytes: u64,
    /// Cached images only; leftover temp files still count toward `bytes`.
    pub files: u64,
}

async fn scan_in(root: &Path) -> CacheStats {
    let mut stats = CacheStats::default();
    let mut stack = vec![root.to_path_buf()];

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
            stats.bytes = stats.bytes.saturating_add(metadata.len());
            if entry.path().extension().and_then(|ext| ext.to_str()) == Some("img") {
                stats.files += 1;
            }
        }
    }
    stats
}

/// Current disk usage of the streamed-image cache.
pub async fn stats() -> CacheStats {
    scan_in(&cache_root()).await
}

pub struct CacheClear {
    /// Bytes and images removed by this call.
    pub freed_bytes: u64,
    pub freed_files: u64,
    /// Whatever is left, so the UI can resync instead of assuming empty.
    pub stats: CacheStats,
}

async fn clear_in(root: &Path) -> Result<CacheClear, String> {
    let before = scan_in(root).await;
    let mut stack = vec![root.to_path_buf()];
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
            // Deleting file by file keeps a concurrent image write from making
            // the whole operation fail on Windows sharing violations.
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
    // Drop the now-empty hash directories; leftovers simply stay behind.
    let _ = tokio::fs::remove_dir_all(root).await;
    let stats = scan_in(root).await;
    let freed_bytes = before.bytes.saturating_sub(stats.bytes);
    let freed_files = before.files.saturating_sub(stats.files);
    if before.files > 0 && stats.files == before.files && stats.bytes == before.bytes {
        return Err("Cache gambar tidak bisa dihapus. Coba lagi nanti.".to_string());
    }
    Ok(CacheClear {
        freed_bytes,
        freed_files,
        stats,
    })
}

/// Delete the streamed-image cache. Offline downloads live in a different
/// directory and are never touched.
pub async fn clear() -> Result<CacheClear, String> {
    clear_in(&cache_root()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "toonamora-image-cache-test-{}-{tag}-{next}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn age_entry(root: &Path, url: &str, age: Duration) {
        let path = cache_path_in(root, url);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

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

    #[tokio::test]
    async fn stale_entry_stays_readable_offline() {
        let root = temp_dir("stale");
        let url = "https://img.example/chapter/page.jpg";
        write_to(&root, url, b"jpeg-bytes", "image/jpeg")
            .await
            .unwrap();
        age_entry(&root, url, Duration::from_secs(90 * 24 * 60 * 60));

        assert!(read_from(&root, url, Duration::from_secs(60)).await.is_none());
        let stale = read_stale_from(&root, url).await.unwrap();
        assert_eq!(stale.content_type, "image/jpeg");
        assert_eq!(stale.bytes, b"jpeg-bytes");

        // Stale copies are the offline fallback, not garbage. Cleanup must
        // keep them while the cache is inside its size budget.
        cleanup_in(&root, 1024 * 1024).await;
        assert!(read_stale_from(&root, url).await.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn cleanup_evicts_least_recently_used() {
        let root = temp_dir("lru");
        let old = "https://img.example/old.jpg";
        let recent = "https://img.example/recent.jpg";
        write_to(&root, old, b"0123456789", "image/jpeg")
            .await
            .unwrap();
        write_to(&root, recent, b"0123456789", "image/jpeg")
            .await
            .unwrap();
        age_entry(&root, old, Duration::from_secs(2 * 24 * 60 * 60));
        age_entry(&root, recent, Duration::from_secs(3 * 24 * 60 * 60));

        // A cache hit promotes the entry so size eviction drops the other one.
        assert!(read_stale_from(&root, old).await.is_some());

        let budget = tokio::fs::metadata(cache_path_in(&root, old))
            .await
            .unwrap()
            .len()
            + 1;
        cleanup_in(&root, budget).await;

        assert!(read_stale_from(&root, old).await.is_some());
        assert!(read_stale_from(&root, recent).await.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stats_and_clear_cover_cache_contents() {
        let root = temp_dir("stats");
        let first = "https://img.example/first.jpg";
        let second = "https://img.example/second.png";
        write_to(&root, first, b"12345", "image/jpeg")
            .await
            .unwrap();
        write_to(&root, second, b"1234567890", "image/png")
            .await
            .unwrap();
        let leftover = root.join("leftover.tmp");
        tokio::fs::write(&leftover, b"junk").await.unwrap();

        let expected = tokio::fs::metadata(cache_path_in(&root, first))
            .await
            .unwrap()
            .len()
            + tokio::fs::metadata(cache_path_in(&root, second))
            .await
            .unwrap()
            .len()
            + 4;
        let stats = scan_in(&root).await;
        assert_eq!(stats.files, 2);
        assert_eq!(stats.bytes, expected);

        let cleared = clear_in(&root).await.unwrap();
        assert_eq!(cleared.freed_files, 2);
        assert_eq!(cleared.freed_bytes, expected);
        assert_eq!(cleared.stats.files, 0);
        assert_eq!(cleared.stats.bytes, 0);
        let empty = clear_in(&root).await.unwrap();
        assert_eq!(empty.freed_files, 0);
        assert_eq!(empty.freed_bytes, 0);
        assert!(!root.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
