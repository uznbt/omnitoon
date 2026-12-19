use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::stream::{self, StreamExt};
use toonamora::catalog_sync::{self, SyncRow};
use toonamora::db;
use toonamora::external::{self, CGBUM_BASE, WURMZ_BASE, WURMZ_UA};
use toonamora::state;
use toonamora::util;
use once_cell::sync::Lazy;
use regex::Regex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;

static RE_WURMZ_SITEMAP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^https://wurmz\.net/detail/([^/]+)/([^/?#]+)/?$").expect("regex sitemap Wurmz")
});
static RE_CGBUM_SITEMAP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^https://cgbum\.com/komik/([^/?#]+)/?$").expect("regex sitemap CGBUM")
});
static RE_KOMIKU_SITEMAP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^https://komiku\.org/manga/([^/?#]+)/?$").expect("regex sitemap Komiku")
});
static RE_LOC: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)<loc>\s*(.*?)\s*</loc>").expect("regex loc"));
static RE_URL_ENTRY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)<url>(.*?)</url>").expect("regex url"));
static RE_LASTMOD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)<lastmod>\s*(.*?)\s*</lastmod>").expect("regex lastmod"));

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SourceEntry {
    url: String,
    #[serde(default)]
    lastmod: String,
}

struct Options {
    sources: Vec<String>,
    db: PathBuf,
    workers: usize,
    delay: f64,
    limit: Option<usize>,
    refresh_urls: bool,
    retry_failed: bool,
    changed_only: bool,
    refresh_all: bool,
}

#[derive(Clone, Copy, Default, Serialize)]
struct Stats {
    ok: usize,
    gone: usize,
    failed: usize,
    skipped: usize,
}

enum Outcome {
    Done(Stats),
    Interrupted,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FetchStatus {
    Ok,
    Gone,
    Failed,
}

struct WorkResult {
    source: String,
    url: String,
    status: FetchStatus,
    row: Option<SyncRow>,
    slug: String,
    error: String,
}

fn epoch_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(util::base_dir)
}

fn usage() {
    println!(
        "ToonAmora sync katalog Komiku/Wurmz/CGBUM

Pemakaian:
  toonamora-sync --source komiku [--source wurmz] [--source cgbum] [opsi]

Opsi:
  --source <komiku|wurmz|cgbum>  sumber yang disinkronkan (boleh diulang)
  --db <path>             database tujuan (default: play.db)
  --workers <N>           jumlah request paralel (default: 4)
  --delay <detik>         jeda dasar antar request (default: 0.25)
  --limit <N>             batasi jumlah URL per sumber untuk uji coba
  --changed               hanya ambil URL baru atau yang lastmod sitemap
                          lebih baru dari cached_at di database
  --refresh               ambil ulang semua URL, abaikan status selesai
  --refresh-urls          ambil ulang sitemap, abaikan cache daftar URL
  --retry-failed          coba lagi URL yang sebelumnya gagal
  -h, --help              tampilkan bantuan ini"
    );
}

fn parse_args() -> Result<Option<Options>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = Options {
        sources: Vec::new(),
        db: repo_root().join("play.db"),
        workers: 4,
        delay: 0.25,
        limit: None,
        refresh_urls: false,
        retry_failed: false,
        changed_only: false,
        refresh_all: false,
    };
    let mut index = 0;
    while index < args.len() {
        let (name, inline) = match args[index].split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (args[index].as_str(), None),
        };
        let mut value = |label: &str| -> Result<String, String> {
            if let Some(value) = inline.clone() {
                return Ok(value);
            }
            index += 1;
            args.get(index)
                .cloned()
                .ok_or_else(|| format!("{label} butuh nilai"))
        };
        match name {
            "--source" => {
                let source = value("--source")?;
                if source != "komiku" && source != "wurmz" && source != "cgbum" {
                    return Err(format!("sumber tidak dikenal: {source}"));
                }
                if !options.sources.iter().any(|item| item == &source) {
                    options.sources.push(source);
                }
            }
            "--db" => options.db = PathBuf::from(value("--db")?),
            "--workers" => {
                options.workers = value("--workers")?
                    .parse::<usize>()
                    .map_err(|err| format!("--workers tidak valid: {err}"))?;
            }
            "--delay" => {
                options.delay = value("--delay")?
                    .parse::<f64>()
                    .map_err(|err| format!("--delay tidak valid: {err}"))?;
            }
            "--limit" => {
                options.limit = Some(
                    value("--limit")?
                        .parse::<usize>()
                        .map_err(|err| format!("--limit tidak valid: {err}"))?,
                );
            }
            "--changed" => options.changed_only = true,
            "--refresh" => options.refresh_all = true,
            "--refresh-urls" => options.refresh_urls = true,
            "--retry-failed" => options.retry_failed = true,
            "-h" | "--help" => {
                usage();
                return Ok(None);
            }
            other => return Err(format!("argumen tidak dikenal: {other}")),
        }
        index += 1;
    }
    if options.workers < 1 {
        return Err("--workers minimal 1".to_string());
    }
    if !options.delay.is_finite() || options.delay < 0.0 {
        return Err("--delay tidak boleh negatif".to_string());
    }
    if options.changed_only && options.refresh_all {
        return Err("--changed dan --refresh tidak bisa dipakai bersamaan".to_string());
    }
    Ok(Some(options))
}

fn client_for(source: &str) -> reqwest::Client {
    if source == "cgbum" {
        state::state().cgbum_client.clone()
    } else {
        state::state().client.clone()
    }
}

fn random_between(low: f64, high: f64) -> f64 {
    if high <= low {
        low.max(0.0)
    } else {
        low + rand::random::<f64>() * (high - low)
    }
}

async fn fetch_sitemap(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let mut last_error = String::new();
    for attempt in 0..4 {
        let response = client
            .get(url)
            .header("User-Agent", WURMZ_UA)
            .header("Accept", "application/xml,text/xml,*/*")
            .timeout(Duration::from_secs(45))
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => {
                return response.text().await.map_err(|err| err.to_string());
            }
            Ok(response) => last_error = format!("HTTP {}", response.status()),
            Err(err) => last_error = err.to_string(),
        }
        tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
    }
    Err(format!("gagal mengunduh sitemap {url}: {last_error}"))
}

fn decode_xml(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn parse_locs(xml: &str) -> Vec<String> {
    RE_LOC
        .captures_iter(xml)
        .filter_map(|captures| captures.get(1))
        .map(|value| decode_xml(value.as_str().trim()))
        .filter(|value| !value.is_empty())
        .collect()
}

fn parse_entries(xml: &str) -> Vec<SourceEntry> {
    RE_URL_ENTRY
        .captures_iter(xml)
        .filter_map(|captures| {
            let block = captures.get(1)?.as_str();
            let loc = RE_LOC.captures(block)?.get(1)?.as_str().trim().to_string();
            if loc.is_empty() {
                return None;
            }
            let lastmod = RE_LASTMOD
                .captures(block)
                .and_then(|captures| captures.get(1))
                .map(|value| value.as_str().trim().to_string())
                .unwrap_or_default();
            Some(SourceEntry {
                url: decode_xml(&loc),
                lastmod,
            })
        })
        .collect()
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Ubah `lastmod` sitemap menjadi detik epoch UTC. Tanggal tanpa jam dianggap
/// akhir hari supaya update pada hari yang sama tidak terlewat.
fn lastmod_epoch(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.len() < 10 {
        return None;
    }
    let year: i64 = raw.get(0..4)?.parse().ok()?;
    let month: i64 = raw.get(5..7)?.parse().ok()?;
    let day: i64 = raw.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut epoch = days_from_civil(year, month, day) * 86_400;
    if raw.len() == 10 {
        return Some(epoch + 86_399);
    }
    if raw.get(10..11)? != "T" {
        return Some(epoch + 86_399);
    }
    let hour: i64 = raw.get(11..13)?.parse().ok()?;
    let minute: i64 = raw.get(14..16)?.parse().ok()?;
    let second: i64 = raw.get(17..19)?.parse().ok()?;
    epoch += hour * 3_600 + minute * 60 + second;

    let zone = raw.get(19..).unwrap_or("");
    if zone.contains('Z') {
        return Some(epoch);
    }
    if let Some(index) = zone.find(|character| character == '+' || character == '-') {
        let sign = if zone.as_bytes().get(index) == Some(&b'-') {
            -1
        } else {
            1
        };
        let rest = &zone[index + 1..];
        let offset_hour: i64 = rest.get(0..2)?.parse().ok()?;
        let offset_minute: i64 = rest.get(3..5).unwrap_or("00").parse().ok()?;
        epoch -= sign * (offset_hour * 3_600 + offset_minute * 60);
    }
    Some(epoch)
}

fn max_lastmod(left: &str, right: &str) -> String {
    match (lastmod_epoch(left), lastmod_epoch(right)) {
        (Some(left_ts), Some(right_ts)) if right_ts > left_ts => right.to_string(),
        (None, Some(_)) => right.to_string(),
        _ => left.to_string(),
    }
}

fn dedupe_entries(entries: Vec<SourceEntry>) -> Vec<SourceEntry> {
    let mut by_url: BTreeMap<String, String> = BTreeMap::new();
    for entry in entries {
        by_url
            .entry(entry.url)
            .and_modify(|lastmod| *lastmod = max_lastmod(lastmod, &entry.lastmod))
            .or_insert(entry.lastmod);
    }
    by_url
        .into_iter()
        .map(|(url, lastmod)| SourceEntry { url, lastmod })
        .collect()
}

async fn enumerate_komiku(client: &reqwest::Client) -> Result<Vec<SourceEntry>, String> {
    let xml = fetch_sitemap(client, "https://komiku.org/sitemapL5yutt5/series/").await?;
    let entries = parse_entries(&xml)
        .into_iter()
        .filter(|entry| RE_KOMIKU_SITEMAP.is_match(&entry.url))
        .collect();
    Ok(dedupe_entries(entries))
}

async fn enumerate_wurmz(client: &reqwest::Client) -> Result<Vec<SourceEntry>, String> {
    let xml = fetch_sitemap(client, &format!("{WURMZ_BASE}/sitemap.xml")).await?;
    let entries = parse_entries(&xml)
        .into_iter()
        .filter(|entry| RE_WURMZ_SITEMAP.is_match(&entry.url))
        .collect();
    Ok(dedupe_entries(entries))
}

async fn enumerate_cgbum(client: &reqwest::Client) -> Result<Vec<SourceEntry>, String> {
    let index = fetch_sitemap(client, &format!("{CGBUM_BASE}/sitemap.xml")).await?;
    let mut parts: Vec<String> = parse_locs(&index)
        .into_iter()
        .filter(|url| url.contains("/sitemap.php?part="))
        .collect();
    if parts.is_empty() {
        parts = (1..=3)
            .map(|part| format!("{CGBUM_BASE}/sitemap.php?part={part}"))
            .collect();
    }
    let mut entries = Vec::new();
    for part in parts {
        let xml = fetch_sitemap(client, &part).await?;
        entries.extend(
            parse_entries(&xml)
                .into_iter()
                .filter(|entry| RE_CGBUM_SITEMAP.is_match(&entry.url))
                .map(|mut entry| {
                    entry.url = entry.url.trim_end_matches('/').to_string();
                    entry
                }),
        );
    }
    Ok(dedupe_entries(entries))
}

async fn load_urls(
    source: &str,
    cache_dir: &Path,
    refresh: bool,
) -> Result<Vec<SourceEntry>, String> {
    let cache_file = cache_dir.join(format!("{source}_urls.json"));
    if cache_file.exists() && !refresh {
        if let Ok(raw) = std::fs::read_to_string(&cache_file) {
            if let Ok(payload) = serde_json::from_str::<serde_json::Value>(&raw) {
                let entries: Vec<SourceEntry> = payload
                    .get("entries")
                    .and_then(|value| serde_json::from_value(value.clone()).ok())
                    .or_else(|| {
                        payload
                            .get("urls")
                            .and_then(serde_json::Value::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(serde_json::Value::as_str)
                                    .map(|url| SourceEntry {
                                        url: url.to_string(),
                                        lastmod: String::new(),
                                    })
                                    .collect()
                            })
                    })
                    .unwrap_or_default();
                if !entries.is_empty() {
                    println!(
                        "[urls] {source}: {} dari cache {}",
                        entries.len(),
                        cache_file.display()
                    );
                    return Ok(entries);
                }
            }
        }
    }

    println!("[urls] {source}: mengambil sitemap...");
    let client = state::state().client.clone();
    let entries = match source {
        "komiku" => enumerate_komiku(&client).await?,
        "wurmz" => enumerate_wurmz(&client).await?,
        _ => enumerate_cgbum(&client).await?,
    };
    if let Some(parent) = cache_file.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("gagal membuat folder cache {}: {err}", parent.display()))?;
    }
    let payload = json!({
        "fetched_at": epoch_seconds(),
        "entries": entries,
    });
    std::fs::write(
        &cache_file,
        serde_json::to_string_pretty(&payload).map_err(|err| err.to_string())?,
    )
    .map_err(|err| format!("gagal menulis {}: {err}", cache_file.display()))?;
    println!(
        "[urls] {source}: {} URL disimpan ke {}",
        entries.len(),
        cache_file.display()
    );
    Ok(entries)
}

fn parse_url(source: &str, url: &str) -> Result<(String, String), String> {
    if source == "komiku" {
        let captures = RE_KOMIKU_SITEMAP
            .captures(url)
            .ok_or_else(|| "URL Komiku tidak valid".to_string())?;
        let slug = captures
            .get(1)
            .map(|value| value.as_str())
            .unwrap_or("")
            .to_string();
        return Ok((slug, url.to_string()));
    }
    if source == "wurmz" {
        let captures = RE_WURMZ_SITEMAP
            .captures(url)
            .ok_or_else(|| "URL Wurmz tidak valid".to_string())?;
        let slug = format!(
            "wurmz~{}/{}",
            captures.get(1).map(|value| value.as_str()).unwrap_or(""),
            captures.get(2).map(|value| value.as_str()).unwrap_or("")
        );
        return Ok((slug, url.to_string()));
    }
    if source == "cgbum" {
        let captures = RE_CGBUM_SITEMAP
            .captures(url)
            .ok_or_else(|| "URL CGBUM tidak valid".to_string())?;
        let slug = format!(
            "cgbum~{}",
            captures.get(1).map(|value| value.as_str()).unwrap_or("")
        );
        return Ok((slug, url.to_string()));
    }
    Err(format!("sumber tidak didukung: {source}"))
}

async fn fetch_html(
    client: &reqwest::Client,
    url: &str,
    delay: f64,
) -> (FetchStatus, Option<String>, String) {
    let mut last_error = String::new();
    for attempt in 0..3 {
        tokio::time::sleep(Duration::from_secs_f64(random_between(
            delay * 0.6,
            delay * 1.4,
        )))
        .await;
        let response = client
            .get(url)
            .timeout(Duration::from_secs(25))
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(err) => {
                last_error = err.to_string();
                tokio::time::sleep(Duration::from_secs_f64(
                    (2_f64.powi(attempt)).min(8.0) + rand::random::<f64>(),
                ))
                .await;
                continue;
            }
        };
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return (FetchStatus::Gone, None, String::new());
        }
        if matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504) {
            last_error = format!("HTTP {status}");
            tokio::time::sleep(Duration::from_secs_f64(
                (2_f64.powi(attempt)).min(10.0) + rand::random::<f64>() * 2.0,
            ))
            .await;
            continue;
        }
        if status.as_u16() >= 400 {
            return (FetchStatus::Failed, None, format!("HTTP {status}"));
        }
        let html = match response.text().await {
            Ok(html) => html,
            Err(err) => {
                last_error = err.to_string();
                tokio::time::sleep(Duration::from_secs_f64(
                    (2_f64.powi(attempt)).min(8.0) + rand::random::<f64>(),
                ))
                .await;
                continue;
            }
        };
        if external::is_challenge(&html) {
            last_error = "Cloudflare challenge".to_string();
            tokio::time::sleep(Duration::from_secs_f64(
                (2_f64.powi(attempt)).min(10.0) + rand::random::<f64>() * 2.0,
            ))
            .await;
            continue;
        }
        return (FetchStatus::Ok, Some(html), String::new());
    }
    (
        FetchStatus::Failed,
        None,
        if last_error.is_empty() {
            "request failed".to_string()
        } else {
            last_error
        },
    )
}

async fn work(client: reqwest::Client, source: String, url: String, delay: f64) -> WorkResult {
    let (slug, normalized_url) = match parse_url(&source, &url) {
        Ok(value) => value,
        Err(error) => {
            return WorkResult {
                source,
                url,
                status: FetchStatus::Failed,
                row: None,
                slug: String::new(),
                error,
            };
        }
    };
    let (status, html, error) = fetch_html(&client, &normalized_url, delay).await;
    if status != FetchStatus::Ok || html.is_none() {
        return WorkResult {
            source,
            url: normalized_url,
            status,
            row: None,
            slug,
            error,
        };
    }
    let html = html.unwrap_or_default();
    let row = if source == "komiku" {
        catalog_sync::parse_komiku(&normalized_url, &html)
    } else if source == "wurmz" {
        catalog_sync::parse_wurmz(&normalized_url, &html)
    } else {
        catalog_sync::parse_cgbum(&normalized_url, &html)
    };
    match row {
        Ok(row) if !row.title.is_empty() && !row.slug.is_empty() => WorkResult {
            source,
            url: normalized_url,
            status: FetchStatus::Ok,
            row: Some(row),
            slug,
            error: String::new(),
        },
        Ok(_) => WorkResult {
            source,
            url: normalized_url,
            status: FetchStatus::Failed,
            row: None,
            slug,
            error: "judul/slug kosong".to_string(),
        },
        Err(err) => WorkResult {
            source,
            url: normalized_url,
            status: FetchStatus::Failed,
            row: None,
            slug,
            error: format!("parse: {err}"),
        },
    }
}

fn format_duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    let hours = minutes / 60;
    let minutes = minutes % 60;
    if hours > 0 {
        format!("{hours}j {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds}s")
    } else {
        format!("{seconds}s")
    }
}

fn cached_at_map(
    conn: &Connection,
    source: &str,
) -> Result<BTreeMap<String, i64>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT slug, CAST(strftime('%s', cached_at) AS INTEGER)
             FROM web_manga_detail WHERE source=?",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([source], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
        })
        .map_err(|err| err.to_string())?;
    let mut cached = BTreeMap::new();
    for row in rows {
        let (slug, timestamp) = row.map_err(|err| err.to_string())?;
        if let Some(timestamp) = timestamp {
            cached.insert(slug, timestamp);
        }
    }
    Ok(cached)
}

async fn run_source(
    conn: &mut Connection,
    source: &str,
    urls: &[SourceEntry],
    options: &Options,
) -> Result<Outcome, String> {
    let done = db::sync_done(conn, source, options.retry_failed)
        .map_err(|err| format!("gagal membaca status sync: {err}"))?;
    let cached = if options.changed_only {
        Some(cached_at_map(conn, source)?)
    } else {
        None
    };
    let mut pending: Vec<SourceEntry> = urls
        .iter()
        .filter(|entry| {
            if options.refresh_all {
                return true;
            }
            let slug = match parse_url(source, &entry.url) {
                Ok((slug, _)) => slug,
                Err(_) => return true,
            };
            if let Some(cached) = &cached {
                let Some(cached_at) = cached.get(&slug) else {
                    return true;
                };
                return lastmod_epoch(&entry.lastmod)
                    .map(|lastmod| lastmod > *cached_at)
                    .unwrap_or(true);
            }
            !done.contains(&slug)
        })
        .cloned()
        .collect();
    if let Some(limit) = options.limit {
        pending.truncate(limit);
    }

    let total = pending.len();
    if total == 0 {
        println!("[{source}] semua {} URL sudah selesai.", urls.len());
        return Ok(Outcome::Done(Stats {
            skipped: urls.len(),
            ..Stats::default()
        }));
    }

    println!(
        "[{source}] memproses {total} URL (dari {}, skip {}, worker {})...",
        urls.len(),
        urls.len() - total,
        options.workers
    );
    let mut stats = Stats {
        skipped: urls.len() - total,
        ..Stats::default()
    };
    let started = Instant::now();
    let mut processed = 0usize;

    let client = client_for(source);
    if source == "cgbum" {
        let _ = client
            .get(format!("{CGBUM_BASE}/"))
            .timeout(Duration::from_secs(20))
            .send()
            .await;
    }

    let tasks = stream::iter(pending.into_iter().map(|entry| {
        let client = client.clone();
        let source = source.to_string();
        async move { work(client, source, entry.url, options.delay).await }
    }))
    .buffer_unordered(options.workers);
    tokio::pin!(tasks);

    let mut tx = conn
        .transaction()
        .map_err(|err| format!("gagal membuka transaksi: {err}"))?;

    loop {
        tokio::select! {
            signal = tokio::signal::ctrl_c() => {
                if signal.is_ok() {
                    println!("\n[{source}] dihentikan; menyimpan progres...");
                }
                tx.commit().map_err(|err| format!("gagal menyimpan progres: {err}"))?;
                return Ok(Outcome::Interrupted);
            }
            item = tasks.next() => {
                let Some(result) = item else { break };
                processed += 1;
                match result.status {
                    FetchStatus::Ok => {
                        let Some(row) = result.row.as_ref() else {
                            return Err(format!("{}: hasil kosong", result.url));
                        };
                        db::upsert_sync_detail(&tx, row)
                            .map_err(|err| format!("gagal menulis {}: {err}", result.slug))?;
                        db::upsert_sync_state(&tx, &result.source, &result.slug, &result.url, "ok", None)
                            .map_err(|err| format!("gagal menulis status {}: {err}", result.slug))?;
                        stats.ok += 1;
                    }
                    FetchStatus::Gone => {
                        db::upsert_sync_state(&tx, &result.source, &result.slug, &result.url, "gone", None)
                            .map_err(|err| format!("gagal menulis status {}: {err}", result.slug))?;
                        stats.gone += 1;
                    }
                    FetchStatus::Failed => {
                        let slug = if result.slug.is_empty() { &result.url } else { &result.slug };
                        db::upsert_sync_state(&tx, &result.source, slug, &result.url, "failed", Some(&result.error))
                            .map_err(|err| format!("gagal menulis status {}: {err}", result.slug))?;
                        stats.failed += 1;
                    }
                }

                if processed % 10 == 0 {
                    tx.commit().map_err(|err| format!("gagal menyimpan progres: {err}"))?;
                    tx = conn
                        .transaction()
                        .map_err(|err| format!("gagal membuka transaksi: {err}"))?;
                }
                if processed % 25 == 0 || processed == total {
                    let elapsed = started.elapsed().as_secs_f64();
                    let rate = if elapsed > 0.0 { processed as f64 / elapsed } else { 0.0 };
                    let remaining = if rate > 0.0 {
                        (total - processed) as f64 / rate
                    } else {
                        0.0
                    };
                    println!(
                        "[{source}] {processed}/{total} | ok {} gone {} gagal {} | {rate:.1}/s | sisa {}",
                        stats.ok,
                        stats.gone,
                        stats.failed,
                        format_duration(remaining)
                    );
                }
            }
        }
    }

    tx.commit()
        .map_err(|err| format!("gagal menyimpan hasil akhir: {err}"))?;
    let elapsed = started.elapsed().as_secs_f64();
    println!(
        "[{source}] selesai dalam {}: ok {}, gone {}, gagal {}, skip {}",
        format_duration(elapsed),
        stats.ok,
        stats.gone,
        stats.failed,
        stats.skipped
    );
    Ok(Outcome::Done(stats))
}

fn print_summary(conn: &Connection) -> Result<(), String> {
    println!("\nRingkasan database:");
    let mut stmt = conn
        .prepare(
            r#"
            SELECT source, COUNT(*),
                   SUM(CASE WHEN json_type(chapters) = 'array'
                            THEN json_array_length(chapters)
                            ELSE json_array_length(chapters, '$.c') END)
            FROM web_manga_detail
            WHERE source IN ('komiku', 'wurmz', 'cgbum')
            GROUP BY source
            ORDER BY source
            "#,
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })
        .map_err(|err| err.to_string())?;
    for row in rows {
        let (source, count, chapters) = row.map_err(|err| err.to_string())?;
        println!(
            "  {source:6}: {count:6} judul, {:8} chapter",
            chapters.unwrap_or(0)
        );
    }
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM web_manga_detail WHERE source IN ('komiku', 'wurmz', 'cgbum')",
            [],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    println!("  total : {total:6} judul");

    let mut stmt = conn
        .prepare(
            "SELECT source, COUNT(*) FROM catalog_sync_state \
             WHERE status='failed' GROUP BY source",
        )
        .map_err(|err| err.to_string())?;
    let failed = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    if !failed.is_empty() {
        let text = failed
            .into_iter()
            .map(|(source, count)| format!("{source}={count}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!("  gagal : {text}");
    }
    Ok(())
}

async fn run() -> Result<i32, String> {
    let Some(options) = parse_args()? else {
        return Ok(0);
    };
    if options.sources.is_empty() {
        usage();
        return Ok(2);
    }

    let db_path = options.db.clone();
    if db::uses_compressed(&db_path) {
        return Err(format!(
            "{} adalah container; tunjuk play.db mentah atau ekstrak dulu dengan toonamora-dbpack",
            db_path.display()
        ));
    }
    if let Ok(mut file) = std::fs::File::open(&db_path) {
        use std::io::Read as _;
        let mut head = [0u8; 13];
        if file.read_exact(&mut head).is_ok() && &head == b"version https" {
            return Err(format!(
                "{} masih berupa pointer Git LFS; jalankan `git lfs pull` atau ekstrak play.db.xz",
                db_path.display()
            ));
        }
    }
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| {
                format!("gagal membuat folder database {}: {err}", parent.display())
            })?;
        }
    }

    println!("Database: {}", db_path.display());
    let mut conn = db::init_at(&db_path).map_err(|err| format!("gagal membuka database: {err}"))?;
    let cache_dir = repo_root().join("cache").join("catalog");
    let mut all_stats: BTreeMap<String, Stats> = BTreeMap::new();

    for source in &options.sources {
        let urls = load_urls(
            source,
            &cache_dir,
            options.refresh_urls || options.changed_only,
        )
        .await?;
        match run_source(&mut conn, source, &urls, &options).await? {
            Outcome::Interrupted => return Ok(130),
            Outcome::Done(stats) => {
                all_stats.insert(source.clone(), stats);
            }
        }
    }

    print_summary(&conn)?;
    std::fs::create_dir_all(&cache_dir)
        .map_err(|err| format!("gagal membuat folder cache {}: {err}", cache_dir.display()))?;
    let payload = json!({
        "finished_at": epoch_seconds(),
        "database": db_path.display().to_string(),
        "stats": all_stats,
    });
    std::fs::write(
        cache_dir.join("last_run.json"),
        serde_json::to_string_pretty(&payload).map_err(|err| err.to_string())?,
    )
    .map_err(|err| format!("gagal menulis ringkasan: {err}"))?;
    Ok(0)
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            eprintln!("[toonamora-sync] {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sitemap_lastmod_with_offset() {
        assert_eq!(
            lastmod_epoch("2026-12-14T20:35:01+07:00"),
            lastmod_epoch("2026-12-14T13:35:01Z")
        );
        assert_eq!(
            lastmod_epoch("2026-12-15T02:27:11.844Z"),
            lastmod_epoch("2026-12-15T02:27:11Z")
        );
    }

    #[test]
    fn date_only_lastmod_covers_the_whole_day() {
        assert_eq!(
            lastmod_epoch("2026-04-26"),
            lastmod_epoch("2026-04-26T23:59:59Z")
        );
        assert!(lastmod_epoch("2026-04-26T23:00:00Z") < lastmod_epoch("2026-04-27"));
    }
}
