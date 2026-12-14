use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use once_cell::sync::Lazy;
use serde_json::Value;
use tokio::sync::{Semaphore, watch};

use crate::models::MangaDetail;

/// One in-flight detail fetch per slug. Concurrent requests wait on `done`
/// and read the shared result instead of hitting Komiku again.
pub struct InflightDetail {
    pub done: watch::Sender<bool>,
    pub result: Mutex<Option<MangaDetail>>,
}

impl InflightDetail {
    pub fn new() -> Self {
        let (done, _) = watch::channel(false);
        Self {
            done,
            result: Mutex::new(None),
        }
    }
}

pub struct DownloadProgress {
    pub started_at: Instant,
    pub phase: &'static str,
    pub pages_total: usize,
    pub pages_done: usize,
}

pub struct AppState {
    pub client: reqwest::Client,
    pub cgbum_client: reqwest::Client,
    pub download_progress: Mutex<HashMap<String, DownloadProgress>>,
    pub home_refreshing: AtomicBool,
    pub external_home_sections: Mutex<Vec<Value>>,
    pub external_home_ts: Mutex<Option<Instant>>,
    pub external_home_refreshing: AtomicBool,
    pub genre_counts: Mutex<Option<(HashMap<String, i64>, Instant)>>,
    pub genre_counts_refreshing: AtomicBool,
    pub db_genres: Mutex<Option<(Instant, Vec<String>)>>,
    pub external_genres: Mutex<HashMap<String, (Instant, Vec<Value>)>>,
    pub external_genre_refreshing: Mutex<HashSet<String>>,
    pub request_windows: Mutex<HashMap<String, Vec<Instant>>>,
    pub inflight_details: Mutex<HashMap<String, Arc<InflightDetail>>>,
    pub detail_refreshing: Mutex<HashSet<String>>,
    /// Slug yang baru gagal diambil dan tidak boleh dicoba lagi sebentar.
    pub detail_retry_after: Mutex<HashMap<String, Instant>>,
    pub wurmz_details: Mutex<HashMap<String, (Instant, Value)>>,
    pub wurmz_chapters: Mutex<HashMap<String, (Instant, Value)>>,
    pub cgbum_details: Mutex<HashMap<String, (Instant, Value)>>,
    pub cgbum_chapters: Mutex<HashMap<String, (Instant, Value)>>,
    pub cgbum_items: Mutex<HashMap<String, Value>>,
    pub update_cache: Mutex<Option<(Instant, Value)>>,
    pub pdf_slots: Semaphore,
    /// Upstream image fetches are bursty: one reader chapter can request dozens
    /// of pages at once, and Cloudflare resets connections when they all hit
    /// the origin together. Keep a small queue so the proxy stays under the
    /// reset threshold.
    pub image_slots: Semaphore,
}

fn build_client(user_agent: &str, cookies: bool) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(std::time::Duration::from_secs(30))
        .dns_resolver(Arc::new(crate::dns::DohFallbackResolver))
        .redirect(reqwest::redirect::Policy::limited(10));
    if cookies {
        builder = builder.cookie_store(true);
    }
    builder.build().expect("http client")
}

pub fn state() -> &'static AppState {
    static STATE: Lazy<AppState> = Lazy::new(|| AppState {
        client: build_client(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36",
            false,
        ),
        cgbum_client: build_client(
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Mobile Safari/537.36",
            true,
        ),
        download_progress: Mutex::new(HashMap::new()),
        home_refreshing: AtomicBool::new(false),
        external_home_sections: Mutex::new(Vec::new()),
        external_home_ts: Mutex::new(None),
        external_home_refreshing: AtomicBool::new(false),
        genre_counts: Mutex::new(None),
        genre_counts_refreshing: AtomicBool::new(false),
        db_genres: Mutex::new(None),
        external_genres: Mutex::new(HashMap::new()),
        external_genre_refreshing: Mutex::new(HashSet::new()),
        request_windows: Mutex::new(HashMap::new()),
        inflight_details: Mutex::new(HashMap::new()),
        detail_refreshing: Mutex::new(HashSet::new()),
        detail_retry_after: Mutex::new(HashMap::new()),
        wurmz_details: Mutex::new(HashMap::new()),
        wurmz_chapters: Mutex::new(HashMap::new()),
        cgbum_details: Mutex::new(HashMap::new()),
        cgbum_chapters: Mutex::new(HashMap::new()),
        cgbum_items: Mutex::new(HashMap::new()),
        update_cache: Mutex::new(None),
        pdf_slots: Semaphore::new(2),
        image_slots: Semaphore::new(6),
    });
    &STATE
}

pub fn count_request(slug: &str) -> usize {
    let now = Instant::now();
    let mut windows = state().request_windows.lock().unwrap();
    let window = windows.entry(slug.to_string()).or_default();
    window.retain(|stamp| now.duration_since(*stamp).as_secs_f64() < 60.0);
    window.push(now);
    let len = window.len();
    if windows.len() > 2000 {
        let cutoff = now - std::time::Duration::from_secs(300);
        windows.retain(|_, stamps| stamps.last().map(|s| *s >= cutoff).unwrap_or(false));
    }
    len
}

const DETAIL_RETRY_BACKOFF: std::time::Duration = std::time::Duration::from_secs(300);

/// Setelah gagal mengambil detail, jangan ulangi tiap klik. Saat offline,
/// klik berikutnya langsung memakai baris DB sampai backoff habis.
pub fn detail_refresh_blocked(slug: &str) -> bool {
    let now = Instant::now();
    let mut retries = state().detail_retry_after.lock().unwrap();
    match retries.get(slug) {
        Some(until) if *until > now => true,
        Some(_) => {
            retries.remove(slug);
            false
        }
        None => false,
    }
}

pub fn mark_detail_refresh_failed(slug: &str) {
    let now = Instant::now();
    let mut retries = state().detail_retry_after.lock().unwrap();
    retries.insert(slug.to_string(), now + DETAIL_RETRY_BACKOFF);
    if retries.len() > 2000 {
        retries.retain(|_, until| *until > now);
    }
}

pub fn clear_detail_refresh_failure(slug: &str) {
    state().detail_retry_after.lock().unwrap().remove(slug);
}

pub fn cache_get(
    cache: &Mutex<HashMap<String, (Instant, Value)>>,
    key: &str,
    ttl: std::time::Duration,
) -> Option<Value> {
    let guard = cache.lock().unwrap();
    guard
        .get(key)
        .filter(|(stamp, _)| stamp.elapsed() < ttl)
        .map(|(_, value)| value.clone())
}

pub fn cache_put(cache: &Mutex<HashMap<String, (Instant, Value)>>, key: String, value: Value) {
    let mut guard = cache.lock().unwrap();
    guard.insert(key, (Instant::now(), value));
    if guard.len() > 500 {
        guard.retain(|_, (stamp, _)| stamp.elapsed().as_secs() < 3600);
    }
}
