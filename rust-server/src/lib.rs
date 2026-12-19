pub mod catalog;
pub mod catalog_sync;
pub mod db;
pub mod db_vfs;
pub mod dns;
pub mod external;
pub mod filters;
pub mod freshness;
pub mod image_cache;
pub mod install_channel;
pub mod komiku;
pub mod models;
pub mod pdf;
pub mod root_guard;
pub mod state;
pub mod update;
pub mod util;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::time::Duration;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use axum::body::Body;
use axum::extract::{ConnectInfo, Query, Request};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use url::Url;

use crate::models::MangaDetail;
use crate::state::{DownloadProgress, state};

fn ok(value: Value) -> Response {
    (StatusCode::OK, Json(value)).into_response()
}

/// Chapter responses carry page URLs that can change when the source CDN
/// moves. Keep them out of the Android WebView HTTP cache so an app update
/// does not keep replaying yesterday's URLs.
fn ok_no_store(value: Value) -> Response {
    let mut response = ok(value);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn error_value(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn param(params: &HashMap<String, String>, key: &str) -> String {
    params.get(key).cloned().unwrap_or_default()
}

fn parse_page(params: &HashMap<String, String>) -> i64 {
    param(params, "page").parse::<i64>().unwrap_or(1).max(1)
}

fn translate_all(value: &mut Value) {
    util::translate_covers(value);
}

/// Build the public home payload from whatever is stored in the cache.
async fn home_sections_from_cache(
    cache: Value,
    filters: &util::UserFilters,
    sources: &filters::GenreSources,
) -> Vec<Value> {
    let sections = match cache {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    // The scrape already enriched every item before writing the cache, so the
    // cached path only filters. External sections are enriched here.
    let filtered = filters::filter_home_sections(sections, filters, sources, false);
    let filtered = filters::augment_genre_sections_with_external(filtered, filters).await;
    let external = external::get_external_home_sections().await;
    let external = filters::filter_home_sections(external, filters, sources, true);
    let mut merged = filters::merge_external_home_sections(filtered, external);
    for section in merged.iter_mut() {
        translate_all(section);
    }
    merged
}

async fn api_home(headers: HeaderMap, Query(params): Query<HashMap<String, String>>) -> Response {
    let filters = util::user_filters(&headers, Some(&params));

    // The cached feed is served before touching the network. genre_sources()
    // can call the upstream genre API on a cold start, so it must not sit in
    // front of the cache check.
    if let Some((cache, age_minutes)) = db::read_home() {
        if age_minutes >= 30.0 {
            komiku::schedule_home_scrape();
        }
        let sources = filters::genre_sources().await;
        let merged = home_sections_from_cache(cache, &filters, &sources).await;
        return ok(json!({ "sections": merged }));
    }

    // Fresh install: the local catalog is already seeded, so answer from it
    // immediately. The live scrape keeps running in the background and
    // replaces this fallback on the next request.
    komiku::schedule_home_scrape();
    let sources = filters::genre_sources().await;
    let genre_items = filters::genre_index_items(&[], &sources);
    let fallback = db::fallback_home(genre_items);
    let sections = match fallback {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    let filtered = filters::filter_home_sections(sections, &filters, &sources, true);
    let mut value = Value::Array(filtered);
    translate_all(&mut value);
    ok(json!({ "sections": value, "is_fallback": true }))
}

struct GenreCoversCache {
    at: std::time::Instant,
    covers: HashMap<String, String>,
}

static GENRE_COVERS_CACHE: std::sync::LazyLock<
    std::sync::Mutex<Option<GenreCoversCache>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

fn genre_covers_cached(slugs: &[String]) -> HashMap<String, String> {
    let mut guard = match GENRE_COVERS_CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(cache) = guard.as_ref() {
        if cache.at.elapsed() < Duration::from_secs(600) {
            return cache.covers.clone();
        }
    }
    let covers = db::genre_covers(slugs);
    *guard = Some(GenreCoversCache {
        at: std::time::Instant::now(),
        covers: covers.clone(),
    });
    covers
}

async fn api_genres() -> Response {
    // The genre list is part of the catalog browser. Read it from the local
    // index instead of refreshing the upstream taxonomy in the background.
    let mut counts = db::catalog_genre_counts();
    if counts.is_empty() {
        if let Some((saved, _)) = db::read_genre_counts() {
            counts = saved;
        }
    }
    let sources = filters::GenreSources {
        counts,
        db_genres: db::all_db_genres(),
    };
    let items = filters::genre_index_items_local(&[], &sources);
    let genre_slugs: Vec<String> = items
        .iter()
        .map(|item| {
            util::normalize_genre_key(
                item.get("slug").and_then(Value::as_str).unwrap_or(""),
            )
        })
        .filter(|slug| !slug.is_empty())
        .collect();
    let covers = genre_covers_cached(&genre_slugs);
    let mut genres_data = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_names = HashSet::new();
    for item in items {
        let slug = util::normalize_genre_key(
            item.get("slug").and_then(Value::as_str).unwrap_or(""),
        );
        let item_name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let name = if slug == "end" {
            item_name
        } else {
            filters::display_name(&slug)
        };
        if slug.is_empty()
            || name.is_empty()
            || util::IGNORED_GENRE_SLUGS.contains(&slug.as_str())
            || !seen.insert(slug.clone())
            || !seen_names.insert(name.to_ascii_lowercase())
        {
            continue;
        }
        let cover = covers
            .get(&slug)
            .cloned()
            .or_else(|| {
                item.get("cover")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            })
            .map(|value| util::to_proxy_image_url(&value))
            .unwrap_or_default();
        genres_data.push(json!({
            "name": name,
            "slug": slug,
            "sensitive": util::is_sensitive_genre(&slug),
            "cover": cover,
        }));
    }
    for sensitive in util::SENSITIVE_GENRE_SLUGS {
        if seen.insert((*sensitive).to_string()) {
            genres_data.push(json!({
                "name": filters::display_name(sensitive),
                "slug": sensitive,
                "sensitive": true,
                "cover": "",
            }));
        }
    }
    genres_data.sort_by(|a, b| {
        a.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(b.get("name").and_then(Value::as_str).unwrap_or(""))
    });
    ok(json!({ "genres": genres_data }))
}

fn pustaka_value(row: db::PustakaRow, tipe: &str) -> Value {
    let manga_type = row
        .metadata
        .get("Tipe:")
        .or_else(|| row.metadata.get("Tipe"))
        .map(|value| value.to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            if tipe.is_empty() {
                "manga".to_string()
            } else {
                tipe.to_ascii_lowercase()
            }
        });
    let desc = row
        .metadata
        .get("Pembaca:")
        .or_else(|| row.metadata.get("Pembaca"))
        .cloned()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| row.desc.clone());
    let chapter = row
        .metadata
        .get("_latest_chapter")
        .cloned()
        .filter(|value| !value.is_empty())
        .or_else(|| row.chapters.first().map(|chapter| chapter.label.clone()))
        .unwrap_or_default();
    json!({
        "url": format!("https://komiku.org/manga/{}/", row.slug),
        "title": row.title.replace("Baca Komik ", "").trim(),
        "cover": row.cover,
        "slug": row.slug,
        "type": manga_type,
        "desc": desc,
        "chapter": chapter,
        "db_genres": row.genres,
        "rating": row.metadata.get("Rating:").cloned().unwrap_or_default(),
    })
}

async fn api_pustaka(
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let tipe = param(&params, "tipe");
    let genre = param(&params, "genre");
    let page = parse_page(&params);

    let has_genre = genre
        .split(',')
        .any(|part| !part.trim().trim_matches('/').is_empty());
    if tipe.is_empty() && !has_genre {
        return error(
            StatusCode::BAD_REQUEST,
            "Missing query param: tipe or genre",
        );
    }

    let filters = util::user_filters(&headers, Some(&params));
    let limit = 24i64;
    let offset = (page - 1) * limit;

    let rows = match db::query_pustaka(&tipe, &genre, limit, offset) {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let mut results: Vec<Value> = rows
        .into_iter()
        .map(|row| pustaka_value(row, &tipe))
        .collect();
    results = filters::filter_manga_list(results, &filters);
    let mut value = Value::Array(results);
    translate_all(&mut value);
    ok(json!({ "results": value }))
}

async fn api_search(headers: HeaderMap, Query(params): Query<HashMap<String, String>>) -> Response {
    let query = param(&params, "q");
    if query.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: q");
    }
    let page = parse_page(&params);
    let filters = util::user_filters(&headers, Some(&params));
    let limit = 30i64;
    let offset = (page - 1) * limit;
    let rows = match db::search(&query, limit, offset) {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let mut results: Vec<Value> = rows
        .into_iter()
        .map(|row| pustaka_value(row, ""))
        .collect();
    results = filters::filter_manga_list(results, &filters);
    let mut value = Value::Array(results);
    translate_all(&mut value);
    ok(json!({ "results": value }))
}

/// Serve a manga detail from the catalog when the upstream source cannot be
/// reached. External sources (Wurmz/CGBUM) have no per-request disk cache
/// outside `web_manga_detail`, so without this fallback an offline reader
/// loses the whole chapter list even though the rows are already stored.
fn detail_response(
    detail: &MangaDetail,
    filters: &util::UserFilters,
    require_chapters: bool,
) -> Option<Response> {
    if require_chapters && detail.chapters.is_empty() {
        return None;
    }
    if let Some(reason) = util::is_manga_blocked(&detail.genres, &detail.metadata, filters) {
        return Some(error(
            StatusCode::FORBIDDEN,
            format!("Content blocked: {reason}"),
        ));
    }
    let mut value = detail.to_value();
    translate_all(&mut value);
    Some(ok(value))
}

fn cached_manga_response(
    slug: &str,
    filters: &util::UserFilters,
    require_chapters: bool,
) -> Option<Response> {
    let detail = db::read_detail(slug)?;
    detail_response(&detail, filters, require_chapters)
}

/// Setelah detail Wurmz/CGBUM berhasil diambil, simpan ke katalog lokal.
/// Tanpa ini `_last_updated` tetap waktu sync terakhir dan aturan jeda dinamis
/// tidak pernah tahu kapan judul itu terakhir dicek.
fn persist_external_detail(slug: &str, value: &Value) {
    let Some(detail) = external_detail_from_value(slug, value) else {
        return;
    };
    if let Err(err) = db::write_external_detail(slug, &detail) {
        eprintln!("[API MANGA] Gagal menyimpan detail {slug}: {err}");
    }
}

fn external_detail_from_value(slug: &str, value: &Value) -> Option<MangaDetail> {
    if !has_chapters(value) {
        return None;
    }
    // Jangan timpa baris katalog yang lengkap dengan detail minimal dari
    // halaman challenge CGBUM.
    let complete = value
        .get("metadata")
        .and_then(Value::as_object)
        .is_some_and(|metadata| metadata.contains_key("_chapter_count"));
    if !complete {
        return None;
    }
    let mut value = value.clone();
    // Parser external menulis `_chapter_count` sebagai angka, sedangkan
    // metadata MangaDetail semuanya teks. Samakan dulu sebelum deserialize.
    if let Some(metadata) = value.get_mut("metadata").and_then(Value::as_object_mut) {
        for item in metadata.values_mut() {
            if item.is_string() {
                continue;
            }
            let text = match &*item {
                Value::Null => String::new(),
                other => other.to_string(),
            };
            *item = Value::String(text);
        }
    }
    let mut detail = serde_json::from_value::<MangaDetail>(value).ok()?;
    if detail.source.is_empty() {
        detail.source = if slug.starts_with("wurmz~") {
            "wurmz".to_string()
        } else if slug.starts_with("cgbum~") {
            "cgbum".to_string()
        } else {
            String::new()
        };
    }
    if detail.source_label.is_empty() {
        detail.source_label = match detail.source.as_str() {
            "wurmz" => "Wurmz".to_string(),
            "cgbum" => "CGBUM".to_string(),
            _ => String::new(),
        };
    }
    if detail.external_url.is_empty() {
        if let Some(url) = detail.metadata.get("_external_url") {
            detail.external_url = url.clone();
        }
    }
    freshness::stamp_fetched(&mut detail, freshness::now());
    Some(detail)
}

fn has_chapters(value: &Value) -> bool {
    value
        .get("chapters")
        .and_then(Value::as_array)
        .is_some_and(|chapters| !chapters.is_empty())
}

/// Saat baris DB sudah ada, jangan tunggu sumber lebih dari ini. Fallback DB
/// lebih berguna daripada menahan halaman 15-20 detik ketika offline.
const DETAIL_FALLBACK_TIMEOUT: Duration = Duration::from_secs(5);

/// Jalankan pengambilan detail Wurmz/CGBUM di task sendiri. Kalau request
/// menyerah setelah 5 detik, task tetap hidup dan menyimpan hasilnya ke DB
/// supaya klik berikutnya tidak perlu menunggu sumber lagi.
fn spawn_external_fetch(slug: String) -> tokio::task::JoinHandle<Result<Value, String>> {
    tokio::spawn(async move {
        let result = if slug.starts_with("cgbum~") {
            external::cgbum_detail(&slug).await
        } else {
            external::wurmz_detail(&slug).await
        };
        if let Ok(value) = &result {
            persist_external_detail(&slug, value);
        }
        result
    })
}

async fn api_manga(headers: HeaderMap, Query(params): Query<HashMap<String, String>>) -> Response {
    let slug = param(&params, "slug");
    if slug.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: slug");
    }
    let filters = util::user_filters(&headers, Some(&params));
    let db_row = db::read_detail(&slug);
    let now = freshness::now();

    if let Some(detail) = &db_row {
        // A completed series has a final chapter list. Keep serving that list
        // from the local catalog instead of asking the source again, so offline
        // readers do not wait for a network timeout on every detail page.
        if komiku::is_manga_completed(&detail.metadata) {
            if let Some(response) = detail_response(detail, &filters, true) {
                return response;
            }
        } else if !freshness::refresh_due(detail, now) {
            // Judul ini belum masuk ritme chapter berikutnya. DB sudah cukup.
            if let Some(response) = detail_response(detail, &filters, true) {
                return response;
            }
        }
        // Baru gagal beberapa menit lalu: jangan ulangi timeout yang sama.
        if state::detail_refresh_blocked(&slug) {
            if let Some(response) = detail_response(detail, &filters, false) {
                return response;
            }
        }
    }
    let has_db_row = db_row.is_some();

    if slug.starts_with("wurmz~") {
        let fetched = if has_db_row {
            match tokio::time::timeout(DETAIL_FALLBACK_TIMEOUT, spawn_external_fetch(slug.clone()))
                .await
            {
                Ok(Ok(result)) => result,
                Ok(Err(err)) => Err(format!("task detail: {err}")),
                Err(_) => {
                    state::mark_detail_refresh_failed(&slug);
                    eprintln!("[API MANGA] Wurmz timeout untuk {slug}");
                    return cached_manga_response(&slug, &filters, false).unwrap_or_else(|| {
                        error(
                            StatusCode::GATEWAY_TIMEOUT,
                            "Waktu habis mengambil detail dari Wurmz",
                        )
                    });
                }
            }
        } else {
            let result = external::wurmz_detail(&slug).await;
            if let Ok(value) = &result {
                persist_external_detail(&slug, value);
            }
            result
        };
        return match fetched {
            Ok(mut value) => {
                state::clear_detail_refresh_failure(&slug);
                if !has_chapters(&value) {
                    if let Some(response) = cached_manga_response(&slug, &filters, true) {
                        return response;
                    }
                }
                translate_all(&mut value);
                ok(value)
            }
            Err(err) => {
                state::mark_detail_refresh_failed(&slug);
                eprintln!("[API MANGA] Wurmz gagal: {err}");
                cached_manga_response(&slug, &filters, false).unwrap_or_else(|| {
                    error(StatusCode::BAD_GATEWAY, "Gagal mengambil detail dari Wurmz")
                })
            }
        };
    }
    if slug.starts_with("cgbum~") {
        let fetched = if has_db_row {
            match tokio::time::timeout(DETAIL_FALLBACK_TIMEOUT, spawn_external_fetch(slug.clone()))
                .await
            {
                Ok(Ok(result)) => result,
                Ok(Err(err)) => Err(format!("task detail: {err}")),
                Err(_) => {
                    state::mark_detail_refresh_failed(&slug);
                    eprintln!("[API MANGA] CGBUM timeout untuk {slug}");
                    return cached_manga_response(&slug, &filters, false).unwrap_or_else(|| {
                        error(
                            StatusCode::GATEWAY_TIMEOUT,
                            "Waktu habis mengambil detail dari CGBUM",
                        )
                    });
                }
            }
        } else {
            let result = external::cgbum_detail(&slug).await;
            if let Ok(value) = &result {
                persist_external_detail(&slug, value);
            }
            result
        };
        return match fetched {
            Ok(mut value) => {
                state::clear_detail_refresh_failure(&slug);
                if !has_chapters(&value) {
                    if let Some(response) = cached_manga_response(&slug, &filters, true) {
                        return response;
                    }
                }
                let genres: Vec<String> = value
                    .get("genres")
                    .and_then(Value::as_array)
                    .map(|genres| {
                        genres
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let metadata: std::collections::BTreeMap<String, String> = value
                    .get("metadata")
                    .and_then(|metadata| serde_json::from_value(metadata.clone()).ok())
                    .unwrap_or_default();
                let blocked = util::is_manga_blocked(&genres, &metadata, &filters);
                let adult_blocked = value
                    .get("is_adult")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    && (filters.age < 18 || filters.blocked.iter().any(|genre| genre == "adult"));
                if adult_blocked {
                    return error(
                        StatusCode::FORBIDDEN,
                        "Content blocked: Konten 18+ diblokir",
                    );
                }
                if let Some(reason) = blocked {
                    return error(StatusCode::FORBIDDEN, format!("Content blocked: {reason}"));
                }
                translate_all(&mut value);
                ok(value)
            }
            Err(err) => {
                state::mark_detail_refresh_failed(&slug);
                eprintln!("[API MANGA] CGBUM gagal: {err}");
                cached_manga_response(&slug, &filters, false).unwrap_or_else(|| {
                    error(StatusCode::BAD_GATEWAY, "Gagal mengambil detail dari CGBUM")
                })
            }
        };
    }

    let result = if has_db_row {
        let handle = tokio::spawn({
            let slug = slug.clone();
            let filters = filters.clone();
            async move { komiku::detail(&slug, &filters).await }
        });
        match tokio::time::timeout(DETAIL_FALLBACK_TIMEOUT, handle).await {
            Ok(Ok(result)) => result,
            Ok(Err(err)) => Err((
                500,
                json!({"error": format!("Task detail Komiku gagal: {err}")}),
            )),
            Err(_) => {
                state::mark_detail_refresh_failed(&slug);
                eprintln!("[API MANGA] Komiku timeout untuk {slug}");
                return cached_manga_response(&slug, &filters, false).unwrap_or_else(|| {
                    error(
                        StatusCode::GATEWAY_TIMEOUT,
                        "Waktu habis mengambil detail dari Komiku",
                    )
                });
            }
        }
    } else {
        komiku::detail(&slug, &filters).await
    };

    match result {
        Ok(value) => {
            state::clear_detail_refresh_failure(&slug);
            ok(value)
        }
        Err((status, value)) => {
            if has_db_row && status == 503 {
                state::mark_detail_refresh_failed(&slug);
            }
            error_value(
                StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                value,
            )
        }
    }
}

fn proxify_pages(pages: &[String]) -> Vec<String> {
    pages
        .iter()
        .map(|page| util::to_proxy_image_url(page))
        .collect()
}

async fn api_chapter(
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let mut url = param(&params, "url");
    if url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }
    // Query extractor already percent-decodes; decode once more only when the
    // value still looks fully encoded.
    if url.contains("%3A%2F%2F") || url.contains("%3a%2f%2f") {
        if let Ok(decoded) = urlencoding::decode(&url) {
            url = decoded.to_string();
        }
    }
    if !util::is_allowed_chapter_url(&url) {
        return error(StatusCode::FORBIDDEN, "URL chapter tidak diizinkan");
    }
    let Ok(parsed) = Url::parse(&url) else {
        return error(StatusCode::BAD_REQUEST, "Invalid URL");
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();

    if let Some(saved) = find_offline_download(&url) {
        let data = offline_page_data(&saved).await;
        if !data.urls.is_empty() {
            let mut payload = json!({
                "title": saved.chapter_title,
                "pages": data.urls,
                "source": "offline",
            });
            if !data.meta.is_empty() {
                if let Some(object) = payload.as_object_mut() {
                    object.insert("page_meta".to_string(), Value::Array(data.meta));
                }
            }
            return ok_no_store(payload);
        }
    }

    if matches!(host.as_str(), "wurmz.net" | "www.wurmz.net") {
        return match external::wurmz_chapter(&url).await {
            Ok(mut value) => {
                if let Some(pages) = value.get("pages").and_then(Value::as_array) {
                    let pages: Vec<String> = pages
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                    if let Some(object) = value.as_object_mut() {
                        object.insert("pages".to_string(), json!(proxify_pages(&pages)));
                    }
                }
                ok_no_store(value)
            }
            Err(err) => {
                eprintln!("[API CHAPTER] Wurmz gagal: {err}");
                error(
                    StatusCode::BAD_GATEWAY,
                    "Gagal mengambil chapter dari Wurmz",
                )
            }
        };
    }
    if matches!(host.as_str(), "cgbum.com" | "www.cgbum.com") {
        return match external::cgbum_chapter(&url).await {
            Ok(mut value) => {
                if let Some(pages) = value.get("pages").and_then(Value::as_array) {
                    let pages: Vec<String> = pages
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                    if let Some(object) = value.as_object_mut() {
                        object.insert("pages".to_string(), json!(proxify_pages(&pages)));
                    }
                }
                ok_no_store(value)
            }
            Err(err) => {
                eprintln!("[API CHAPTER] CGBUM gagal: {err}");
                error_value(
                    StatusCode::BAD_GATEWAY,
                    json!({
                        "error": "Gagal mengambil chapter dari CGBUM",
                        "readerExternal": true,
                        "externalUrl": url,
                    }),
                )
            }
        };
    }

    let filters = util::user_filters(&headers, Some(&params));
    let manga_slug = komiku::extract_manga_slug(&url);
    if !manga_slug.is_empty() {
        if let Some(detail) = db::read_detail(&manga_slug) {
            if let Some(reason) = util::is_manga_blocked(&detail.genres, &detail.metadata, &filters)
            {
                return error(StatusCode::FORBIDDEN, format!("Content blocked: {reason}"));
            }
        }
    }

    match komiku::chapter_pages(&url).await {
        Ok((title, pages)) => ok_no_store(json!({
            "title": title,
            "pages": proxify_pages(&pages),
        })),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn download_image(url: &str) -> Option<Vec<u8>> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if !util::is_allowed_image_host(&host) {
        return None;
    }
    let response = state()
        .client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header("Referer", util::image_referer_for_host(&host))
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.bytes().await.ok().map(|bytes| bytes.to_vec())
}

fn safe_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_' | '~' | '.') {
            out.push(character);
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(['.', '-']);
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed.to_string()
    }
}

fn chapter_dir_name(url: &str) -> String {
    let parsed = Url::parse(url).ok();
    let raw = parsed
        .as_ref()
        .and_then(|value| value.path_segments())
        .and_then(|segments| segments.filter(|segment| !segment.is_empty()).next_back())
        .unwrap_or("chapter");
    let stem = raw.split('.').next().unwrap_or("chapter");
    let base = safe_component(stem);
    let digest = hex::encode(Sha256::digest(url.as_bytes()));
    format!("{base}-{}", &digest[..8])
}

fn image_kind(bytes: &[u8]) -> (&'static str, &'static str) {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("jpg", "image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if bytes.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ("webp", "image/webp")
    } else {
        ("jpg", "image/jpeg")
    }
}

fn is_image_filename(name: &str) -> bool {
    matches!(
        name.rsplit('.')
            .next()
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("jpg" | "jpeg" | "png" | "gif" | "webp" | "avif")
    )
}

/// The middle page is a better preview for a downloaded chapter than the
/// manga cover, which is identical across every chapter of the same series.
fn offline_thumbnail_url(item: &db::OfflineDownload) -> Option<String> {
    let mut files: Vec<String> = std::fs::read_dir(&item.dir)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| is_image_filename(name))
        .collect();
    files.sort();
    let file = files.get(files.len().saturating_sub(1) / 2)?;
    let chapter_slug = item.dir.file_name()?.to_str()?;
    let manga_slug = item.dir.parent()?.file_name()?.to_str()?;
    Some(format!(
        "/api/offline_image?manga_slug={}&chapter_slug={}&filename={}",
        urlencoding::encode(manga_slug),
        urlencoding::encode(chapter_slug),
        urlencoding::encode(file)
    ))
}

fn offline_json(item: &db::OfflineDownload) -> Value {
    json!({
        "chapter_url": item.chapter_url,
        "manga_slug": item.manga_slug,
        "manga_title": item.manga_title,
        "chapter_title": item.chapter_title,
        "cover": item.cover,
        "thumbnail": offline_thumbnail_url(item).unwrap_or_default(),
        "page_count": item.page_count,
        "created_at": item.created_at,
    })
}

const OFFLINE_TILE_VERSION: u32 = 1;
const OFFLINE_TILE_HEIGHT: u32 = 2048;
const OFFLINE_TILE_DIR: &str = ".tiles";
static OFFLINE_TILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct OfflineTile {
    file: String,
    height: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct OfflineTilePage {
    file: String,
    width: u32,
    height: u32,
    #[serde(default)]
    tiles: Vec<OfflineTile>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct OfflineTileManifest {
    version: u32,
    files: Vec<String>,
    pages: Vec<OfflineTilePage>,
}

struct OfflinePageData {
    urls: Vec<String>,
    meta: Vec<Value>,
}

/// Very long webtoon strips overwhelm the Android WebView painter: only the
/// first screenful is rasterized and the rest stays black until the reader
/// scrolls. Keep the original files, but also write short vertical tiles that
/// the reader can paint like ordinary images.
fn offline_tile_extension(filename: &str) -> &'static str {
    if filename
        .rsplit('.')
        .next()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        "png"
    } else {
        "jpg"
    }
}

/// Animated GIF pages would lose their animation when cropped, and this build
/// has no AVIF decoder, so both are left whole.
fn can_tile_offline_image(filename: &str) -> bool {
    matches!(
        filename
            .rsplit('.')
            .next()
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("jpg" | "jpeg" | "png" | "webp")
    )
}

fn read_offline_tile_manifest(
    dir: &FsPath,
    files: &[String],
) -> Option<OfflineTileManifest> {
    let raw = std::fs::read(dir.join(OFFLINE_TILE_DIR).join("manifest.json")).ok()?;
    let manifest: OfflineTileManifest = serde_json::from_slice(&raw).ok()?;
    if manifest.version != OFFLINE_TILE_VERSION || manifest.files.as_slice() != files {
        return None;
    }
    Some(manifest)
}

fn build_offline_page_tiles(
    path: &FsPath,
    tiles_dir: &FsPath,
    file: &str,
    width: u32,
    height: u32,
) -> Result<Vec<OfflineTile>, String> {
    let image =
        image::open(path).map_err(|err| format!("gagal membuka {file}: {err}"))?;
    let extension = offline_tile_extension(file);
    let stem = FsPath::new(file)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(file);
    let page_dir = tiles_dir.join(stem);
    std::fs::create_dir_all(&page_dir)
        .map_err(|err| format!("gagal membuat folder potongan {file}: {err}"))?;

    let mut tiles = Vec::new();
    let mut offset = 0u32;
    let mut index = 0usize;
    while offset < height {
        let tile_height = OFFLINE_TILE_HEIGHT.min(height - offset);
        let cropped = image.crop_imm(0, offset, width, tile_height);
        let tile_name = format!("{index:04}.{extension}");
        let mut encoded = Vec::new();
        if extension == "png" {
            let mut cursor = std::io::Cursor::new(&mut encoded);
            cropped
                .to_rgb8()
                .write_to(&mut cursor, image::ImageFormat::Png)
                .map_err(|err| format!("gagal menyandikan potongan {file}: {err}"))?;
        } else {
            let rgb = cropped.to_rgb8();
            let mut cursor = std::io::Cursor::new(&mut encoded);
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 92);
            encoder
                .encode(
                    rgb.as_raw(),
                    width,
                    tile_height,
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|err| format!("gagal menyandikan potongan {file}: {err}"))?;
        }
        std::fs::write(page_dir.join(&tile_name), encoded)
            .map_err(|err| format!("gagal menulis potongan {file}: {err}"))?;
        tiles.push(OfflineTile {
            file: tile_name,
            height: tile_height,
        });
        offset += tile_height;
        index += 1;
    }
    Ok(tiles)
}

/// Build the tile cache for one downloaded chapter. The function returns the
/// manifest it wrote; callers fall back to the original page URLs when it
/// fails, so an unsupported image can never make a saved chapter unreadable.
fn build_offline_tile_manifest(
    dir: &FsPath,
    files: &[String],
) -> Result<OfflineTileManifest, String> {
    let tiles_dir = dir.join(OFFLINE_TILE_DIR);
    if tiles_dir.exists() {
        std::fs::remove_dir_all(&tiles_dir)
            .map_err(|err| format!("gagal membersihkan potongan lama: {err}"))?;
    }
    std::fs::create_dir_all(&tiles_dir)
        .map_err(|err| format!("gagal membuat folder potongan: {err}"))?;

    let mut pages = Vec::with_capacity(files.len());
    for file in files {
        let path = dir.join(file);
        let Ok((width, height)) = image::image_dimensions(&path) else {
            eprintln!("[OFFLINE TILES] lewati {file}: ukuran tidak terbaca");
            pages.push(OfflineTilePage {
                file: file.clone(),
                width: 0,
                height: 0,
                tiles: Vec::new(),
            });
            continue;
        };
        let mut tiles = Vec::new();

        if height > OFFLINE_TILE_HEIGHT && can_tile_offline_image(file) {
            match build_offline_page_tiles(&path, &tiles_dir, file, width, height) {
                Ok(written) => tiles = written,
                Err(err) => eprintln!("[OFFLINE TILES] {err}"),
            }
        }

        pages.push(OfflineTilePage {
            file: file.clone(),
            width,
            height,
            tiles,
        });
    }

    let manifest = OfflineTileManifest {
        version: OFFLINE_TILE_VERSION,
        files: files.to_vec(),
        pages,
    };
    let encoded = serde_json::to_vec(&manifest)
        .map_err(|err| format!("gagal menyusun manifest potongan: {err}"))?;
    let tmp = tiles_dir.join("manifest.json.tmp");
    std::fs::write(&tmp, encoded)
        .map_err(|err| format!("gagal menulis manifest potongan: {err}"))?;
    std::fs::rename(&tmp, tiles_dir.join("manifest.json"))
        .map_err(|err| format!("gagal memasang manifest potongan: {err}"))?;
    Ok(manifest)
}

fn ensure_offline_tile_manifest_sync(
    dir: &FsPath,
    files: &[String],
) -> Result<OfflineTileManifest, String> {
    let _guard = OFFLINE_TILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(manifest) = read_offline_tile_manifest(dir, files) {
        return Ok(manifest);
    }
    build_offline_tile_manifest(dir, files)
}

async fn ensure_offline_tile_manifest(
    dir: PathBuf,
    files: Vec<String>,
) -> Option<OfflineTileManifest> {
    if let Some(manifest) = read_offline_tile_manifest(&dir, &files) {
        return Some(manifest);
    }
    let task_dir = dir.clone();
    let task_files = files.clone();
    match tokio::task::spawn_blocking(move || {
        ensure_offline_tile_manifest_sync(&task_dir, &task_files)
    })
    .await
    {
        Ok(Ok(manifest)) => Some(manifest),
        Ok(Err(err)) => {
            eprintln!("[OFFLINE TILES] {err}");
            None
        }
        Err(err) => {
            eprintln!("[OFFLINE TILES] tugas potongan gagal: {err}");
            None
        }
    }
}

fn normalized_chapter_url(raw: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw.trim()) else {
        return raw.trim().trim_end_matches('/').to_string();
    };
    parsed.set_query(None);
    parsed.set_fragment(None);
    let path = parsed.path().trim_end_matches('/').to_string();
    parsed.set_path(if path.is_empty() { "/" } else { &path });
    parsed.to_string().trim_end_matches('/').to_string()
}

/// Older downloads stored the chapter URL before a source changed its
/// trailing slash or host casing. Exact lookup stays the fast path; only a
/// miss scans the small local download list for an equivalent URL.
fn find_offline_download(url: &str) -> Option<db::OfflineDownload> {
    if let Some(found) = db::offline_get(url) {
        return Some(found);
    }
    let target = normalized_chapter_url(url);
    db::offline_list()
        .into_iter()
        .find(|item| normalized_chapter_url(&item.chapter_url) == target)
}

async fn offline_page_data(item: &db::OfflineDownload) -> OfflinePageData {
    let chapter_slug = item
        .dir
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_string();
    let manga_slug = item
        .dir
        .parent()
        .and_then(|value| value.file_name())
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_string();
    let Ok(mut entries) = tokio::fs::read_dir(&item.dir).await else {
        return OfflinePageData {
            urls: Vec::new(),
            meta: Vec::new(),
        };
    };
    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        if is_image_filename(&name) {
            files.push(name);
        }
    }
    files.sort();

    let manifest = ensure_offline_tile_manifest(item.dir.clone(), files.clone()).await;
    let urls: Vec<String> = files
        .iter()
        .map(|file| {
            format!(
                "/api/offline_image?manga_slug={}&chapter_slug={}&filename={}",
                urlencoding::encode(&manga_slug),
                urlencoding::encode(&chapter_slug),
                urlencoding::encode(file)
            )
        })
        .collect();

    let meta = match manifest {
        Some(manifest) => urls
            .iter()
            .enumerate()
            .map(|(index, url)| {
                let page = manifest.pages.get(index);
                let Some(page) = page else {
                    return Value::Null;
                };
                if page.tiles.is_empty() {
                    return json!({
                        "width": page.width,
                        "height": page.height,
                    });
                }
                let tiles: Vec<Value> = page
                    .tiles
                    .iter()
                    .enumerate()
                    .map(|(tile_index, tile)| {
                        json!({
                            "url": format!("{url}&tile={tile_index}"),
                            "width": page.width,
                            "height": tile.height,
                        })
                    })
                    .collect();
                json!({
                    "width": page.width,
                    "height": page.height,
                    "tiles": tiles,
                })
            })
            .collect(),
        None => Vec::new(),
    };

    OfflinePageData { urls, meta }
}

fn chapter_value_parts(value: &Value) -> Result<(String, Vec<String>), String> {
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Chapter")
        .to_string();
    let pages: Vec<String> = value
        .get("pages")
        .and_then(Value::as_array)
        .map(|pages| {
            pages
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if pages.is_empty() {
        return Err("Chapter tidak punya halaman.".to_string());
    }
    Ok((title, pages))
}

async fn resolve_chapter_for_download(
    url: &str,
    host: &str,
) -> Result<(String, Vec<String>), String> {
    if matches!(host, "wurmz.net" | "www.wurmz.net") {
        let value = external::wurmz_chapter(url).await?;
        return chapter_value_parts(&value);
    }
    if matches!(host, "cgbum.com" | "www.cgbum.com") {
        let value = external::cgbum_chapter(url).await?;
        return chapter_value_parts(&value);
    }
    if let Some((title, pages)) = db::read_chapter_pages(url) {
        if !pages.is_empty() {
            return Ok((title, pages));
        }
    }
    komiku::chapter_pages(url).await
}

fn update_download_progress(url: &str, phase: &'static str, done: usize, total: usize) {
    let Ok(mut map) = state().download_progress.lock() else {
        return;
    };
    let entry = map
        .entry(url.to_string())
        .or_insert_with(|| DownloadProgress {
            started_at: std::time::Instant::now(),
            phase,
            pages_total: total,
            pages_done: done,
        });
    entry.phase = phase;
    entry.pages_done = done;
    if total > 0 {
        entry.pages_total = total;
    }
}

struct DownloadProgressGuard {
    url: String,
}

impl DownloadProgressGuard {
    fn begin(url: &str) -> Self {
        update_download_progress(url, "preparing", 0, 0);
        Self {
            url: url.to_string(),
        }
    }
}

impl Drop for DownloadProgressGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = state().download_progress.lock() {
            map.remove(&self.url);
        }
    }
}

async fn fetch_all_pages(pages: &[String], progress_url: &str) -> Result<Vec<Vec<u8>>, String> {
    let mut results: Vec<(usize, Option<Vec<u8>>)> = Vec::with_capacity(pages.len());
    let mut downloaded = 0usize;
    let mut pending = stream::iter(
        pages
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, page)| async move { (index, download_image(&page).await) }),
    )
    .buffer_unordered(8);
    while let Some(item) = pending.next().await {
        if item
            .1
            .as_ref()
            .map(|bytes| !bytes.is_empty())
            .unwrap_or(false)
        {
            downloaded += 1;
        }
        update_download_progress(progress_url, "downloading", downloaded, pages.len());
        results.push(item);
    }
    results.sort_by_key(|(index, _)| *index);

    for (index, slot) in results.iter_mut() {
        let failed = slot
            .as_ref()
            .map(|bytes| bytes.is_empty())
            .unwrap_or(true);
        if failed {
            *slot = download_image(&pages[*index]).await;
            if slot
                .as_ref()
                .map(|bytes| !bytes.is_empty())
                .unwrap_or(false)
            {
                downloaded += 1;
                update_download_progress(progress_url, "downloading", downloaded, pages.len());
            }
        }
    }

    let mut images = Vec::with_capacity(results.len());
    for (index, image) in results {
        match image {
            Some(bytes) if !bytes.is_empty() => images.push(bytes),
            _ => return Err(format!("Halaman {} gagal diunduh.", index + 1)),
        }
    }
    Ok(images)
}

async fn api_storage() -> Response {
    let dir = util::base_dir();
    if let Err(err) = tokio::fs::create_dir_all(&dir).await {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gagal menyiapkan folder data: {err}"),
        );
    }
    match (fs2::available_space(&dir), fs2::total_space(&dir)) {
        (Ok(available), Ok(total)) => ok(json!({ "available": available, "total": total })),
        _ => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal membaca ruang penyimpanan.",
        ),
    }
}

async fn api_image_cache() -> Response {
    let stats = image_cache::stats().await;
    ok(json!({ "bytes": stats.bytes, "files": stats.files }))
}

async fn api_image_cache_clear() -> Response {
    match image_cache::clear().await {
        Ok(cleared) => ok(json!({
            "deleted": cleared.freed_files,
            "freed_bytes": cleared.freed_bytes,
            "files": cleared.stats.files,
            "bytes": cleared.stats.bytes,
        })),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn api_downloads_progress(Query(params): Query<HashMap<String, String>>) -> Response {
    let mut url = param(&params, "url");
    if url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }
    if url.contains("%3A%2F%2F") || url.contains("%3a%2f%2f") {
        if let Ok(decoded) = urlencoding::decode(&url) {
            url = decoded.to_string();
        }
    }
    let Ok(map) = state().download_progress.lock() else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Status unduhan tidak bisa dibaca.",
        );
    };
    let Some(progress) = map.get(&url) else {
        return ok(json!({ "active": false }));
    };
    let percent = if progress.pages_total == 0 {
        0
    } else {
        ((progress.pages_done * 100) / progress.pages_total).min(100)
    };
    ok(json!({
        "active": true,
        "phase": progress.phase,
        "pages_done": progress.pages_done,
        "pages_total": progress.pages_total,
        "percent": percent,
        "elapsed_ms": progress.started_at.elapsed().as_millis() as u64,
    }))
}

async fn api_downloads_list(headers: HeaderMap) -> Response {
    let retention_days = headers
        .get("x-download-retention-days")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);

    let mut pruned = 0;
    if retention_days > 0 {
        for item in db::offline_expired(retention_days) {
            if item.dir.exists() {
                let _ = tokio::fs::remove_dir_all(&item.dir).await;
            }
            if db::offline_delete(&item.chapter_url).is_ok() {
                pruned += 1;
            }
        }
    }

    let downloads: Vec<Value> = db::offline_list().iter().map(offline_json).collect();
    ok(json!({ "downloads": downloads, "pruned": pruned }))
}

async fn api_downloads_save(Query(params): Query<HashMap<String, String>>) -> Response {
    let mut url = param(&params, "url");
    if url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }
    if url.contains("%3A%2F%2F") || url.contains("%3a%2f%2f") {
        if let Ok(decoded) = urlencoding::decode(&url) {
            url = decoded.to_string();
        }
    }
    if !util::is_allowed_chapter_url(&url) {
        return error(StatusCode::FORBIDDEN, "URL chapter tidak diizinkan");
    }

    if let Some(existing) = db::offline_get(&url) {
        if existing.dir.exists() {
            return ok(json!({ "download": offline_json(&existing), "already": true }));
        }
        let _ = db::offline_delete(&url);
    }

    let _progress = DownloadProgressGuard::begin(&url);
    let Ok(parsed) = Url::parse(&url) else {
        return error(StatusCode::BAD_REQUEST, "Invalid URL");
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let (fetched_title, pages) = match resolve_chapter_for_download(&url, &host).await {
        Ok(chapter) => chapter,
        Err(err) => {
            eprintln!("[DOWNLOAD SAVE] {err}");
            return error(StatusCode::BAD_GATEWAY, err);
        }
    };
    let pages: Vec<String> = pages.into_iter().take(300).collect();
    if pages.is_empty() {
        return error(StatusCode::NOT_FOUND, "Chapter tidak punya halaman.");
    }

    let raw_slug = param(&params, "manga_slug");
    let manga_slug = if raw_slug.is_empty() {
        komiku::extract_manga_slug(&url)
    } else {
        raw_slug
    };
    let manga_slug = if manga_slug.is_empty() {
        "komik".to_string()
    } else {
        safe_component(&manga_slug)
    };

    let dir = util::base_dir()
        .join("downloads")
        .join(&manga_slug)
        .join(chapter_dir_name(&url));
    if dir.exists() {
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
    if let Err(err) = tokio::fs::create_dir_all(&dir).await {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gagal menyiapkan folder unduhan: {err}"),
        );
    }

    update_download_progress(&url, "downloading", 0, pages.len());
    let images = match fetch_all_pages(&pages, &url).await {
        Ok(images) => images,
        Err(err) => {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return error(StatusCode::BAD_GATEWAY, err);
        }
    };
    update_download_progress(&url, "saving", images.len(), images.len());

    let mut saved_files = Vec::with_capacity(images.len());
    for (index, bytes) in images.iter().enumerate() {
        let (extension, _) = image_kind(bytes);
        let filename = format!("{:03}.{extension}", index + 1);
        if let Err(err) = tokio::fs::write(dir.join(&filename), bytes).await {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gagal menulis halaman {}: {err}", index + 1),
            );
        }
        saved_files.push(filename);
    }

    let tile_dir = dir.clone();
    let tile_files = saved_files.clone();
    match tokio::task::spawn_blocking(move || {
        ensure_offline_tile_manifest_sync(&tile_dir, &tile_files)
    })
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => eprintln!("[OFFLINE TILES] {err}"),
        Err(err) => eprintln!("[OFFLINE TILES] tugas potongan gagal: {err}"),
    }

    let chapter_title = {
        let raw = param(&params, "chapter_title");
        if raw.is_empty() { fetched_title } else { raw }
    };
    let manga_title = {
        let raw = param(&params, "manga_title");
        if raw.is_empty() {
            "Komiku".to_string()
        } else {
            raw
        }
    };

    let item = db::OfflineDownload {
        chapter_url: url.clone(),
        manga_slug,
        manga_title,
        chapter_title,
        cover: param(&params, "cover"),
        page_count: images.len() as i64,
        dir,
        created_at: String::new(),
    };
    if let Err(err) = db::offline_upsert(&item) {
        let _ = tokio::fs::remove_dir_all(&item.dir).await;
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gagal menyimpan catatan unduhan: {err}"),
        );
    }

    match db::offline_get(&url) {
        Some(saved) => ok(json!({ "download": offline_json(&saved), "already": false })),
        None => ok(json!({ "download": offline_json(&item), "already": false })),
    }
}

async fn api_downloads_delete(Query(params): Query<HashMap<String, String>>) -> Response {
    let mut url = param(&params, "url");
    if url.contains("%3A%2F%2F") || url.contains("%3a%2f%2f") {
        if let Ok(decoded) = urlencoding::decode(&url) {
            url = decoded.to_string();
        }
    }
    if url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }

    match db::offline_delete(&url) {
        Ok(Some(dir)) => {
            if dir.exists() {
                let _ = tokio::fs::remove_dir_all(&dir).await;
            }
            ok(json!({ "deleted": true }))
        }
        Ok(None) => ok(json!({ "deleted": false })),
        Err(err) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gagal menghapus unduhan: {err}"),
        ),
    }
}

async fn api_offline_image(Query(params): Query<HashMap<String, String>>) -> Response {
    let raw_manga = param(&params, "manga_slug");
    let raw_chapter = param(&params, "chapter_slug");
    let raw_file = param(&params, "filename");
    if raw_manga.is_empty()
        || raw_chapter.is_empty()
        || raw_file.is_empty()
        || !is_image_filename(&raw_file)
    {
        return error(StatusCode::BAD_REQUEST, "Parameter gambar tidak lengkap");
    }

    let tile_index = match params.get("tile") {
        Some(raw) => match raw.parse::<usize>() {
            Ok(index) if index <= 9999 => Some(index),
            _ => return error(StatusCode::BAD_REQUEST, "Indeks potongan tidak valid"),
        },
        None => None,
    };

    let manga_slug = safe_component(&raw_manga);
    let chapter_slug = safe_component(&raw_chapter);
    if manga_slug != raw_manga
        || chapter_slug != raw_chapter
        || safe_component(&raw_file) != raw_file
    {
        return error(StatusCode::BAD_REQUEST, "Nama berkas tidak valid");
    }

    let base = util::base_dir()
        .join("downloads")
        .join(&manga_slug)
        .join(&chapter_slug);
    let path = match tile_index {
        Some(index) => {
            let extension = offline_tile_extension(&raw_file);
            let stem = FsPath::new(&raw_file)
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or(&raw_file);
            base.join(OFFLINE_TILE_DIR)
                .join(stem)
                .join(format!("{index:04}.{extension}"))
        }
        None => base.join(&raw_file),
    };
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return error(StatusCode::NOT_FOUND, "Halaman offline tidak ditemukan");
    };
    let (_, content_type) = image_kind(&bytes);

    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response
}

async fn api_download_chapter(Query(params): Query<HashMap<String, String>>) -> Response {
    let Ok(_permit) = state().pdf_slots.try_acquire() else {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Server sedang membuat PDF lain. Coba lagi sebentar.",
        );
    };
    let mut url = param(&params, "url");
    if url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }
    if url.contains("%3A%2F%2F") || url.contains("%3a%2f%2f") {
        if let Ok(decoded) = urlencoding::decode(&url) {
            url = decoded.to_string();
        }
    }
    if !util::is_allowed_chapter_url(&url) {
        return error(StatusCode::FORBIDDEN, "URL chapter tidak diizinkan");
    }
    let Ok(parsed) = Url::parse(&url) else {
        return error(StatusCode::BAD_REQUEST, "Invalid URL");
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();

    let is_wurmz = matches!(host.as_str(), "wurmz.net" | "www.wurmz.net");
    let is_cgbum = matches!(host.as_str(), "cgbum.com" | "www.cgbum.com");

    let chapter = if is_wurmz {
        external::wurmz_chapter(&url).await
    } else if is_cgbum {
        external::cgbum_chapter(&url).await
    } else {
        match db::read_chapter_pages(&url) {
            Some((title, pages)) => Ok(json!({ "title": title, "pages": pages })),
            None => {
                return error(
                    StatusCode::NOT_FOUND,
                    "Chapter not found in cache. Please open it in the reader first.",
                );
            }
        }
    };

    let chapter = match chapter {
        Ok(chapter) => chapter,
        Err(err) => {
            eprintln!("[DOWNLOAD] {err}");
            return if is_wurmz {
                error(
                    StatusCode::BAD_GATEWAY,
                    "Gagal mengambil chapter dari Wurmz",
                )
            } else if is_cgbum {
                error(
                    StatusCode::BAD_GATEWAY,
                    "Gagal mengambil chapter dari CGBUM",
                )
            } else {
                error(StatusCode::NOT_FOUND, err)
            };
        }
    };
    let title = chapter
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("chapter")
        .to_string();
    let pages: Vec<String> = chapter
        .get("pages")
        .and_then(Value::as_array)
        .map(|pages| {
            pages
                .iter()
                .filter_map(Value::as_str)
                .take(300)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if pages.is_empty() {
        return error(StatusCode::NOT_FOUND, "No pages to download");
    }

    let mut images: Vec<(usize, Vec<u8>)> = stream::iter(pages.into_iter().enumerate())
        .map(|(index, page)| async move { (index, download_image(&page).await) })
        .buffer_unordered(10)
        .filter_map(|(index, image)| async move { image.map(|image| (index, image)) })
        .collect::<Vec<_>>()
        .await;
    images.sort_by_key(|(index, _)| *index);
    let images: Vec<Vec<u8>> = images.into_iter().map(|(_, image)| image).collect();
    if images.is_empty() {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "No valid images could be downloaded",
        );
    }

    let pdf_bytes =
        match tokio::task::spawn_blocking(move || pdf::build_pdf_from_images(images)).await {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(err)) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
            Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        };

    let safe_title: String = title
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric()
                || *character == '_'
                || *character == '-'
                || *character == ' '
        })
        .collect();
    let safe_title = safe_title.trim().replace(' ', "_");
    let filename = if safe_title.is_empty() {
        "chapter".to_string()
    } else {
        safe_title
    };

    let mut response = Response::new(Body::from(pdf_bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}.pdf\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    response
}

fn image_response(bytes: Vec<u8>, content_type: &str) -> Response {
    let length = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(&format!("public, max-age={}", image_cache::ttl_secs()))
            .unwrap_or_else(|_| HeaderValue::from_static("public, max-age=604800")),
    );
    if let Ok(value) = HeaderValue::from_str(&length.to_string()) {
        headers.insert(header::CONTENT_LENGTH, value);
    }
    response
}

async fn api_proxy_image(Query(params): Query<HashMap<String, String>>) -> Response {
    let img_url = util::normalize_legacy_image_url(&param(&params, "url"));
    if img_url.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Missing query param: url");
    }
    let Ok(parsed) = Url::parse(&img_url) else {
        return error(StatusCode::BAD_REQUEST, "Invalid URL");
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return error(StatusCode::BAD_REQUEST, "Invalid URL scheme");
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host.is_empty() || !util::is_allowed_image_host(&host) {
        return error(
            StatusCode::FORBIDDEN,
            "Domain not allowed (SSRF Protection)",
        );
    }

    // Serve from the local TTL cache first so relaunching the app never has to
    // download the same covers or chapter pages again.
    if let Some(cached) = image_cache::read(&img_url).await {
        return image_response(cached.bytes, &cached.content_type);
    }

    match fetch_remote_image(&img_url, &host).await {
        Ok((bytes, content_type)) => {
            if !image_cache::looks_like_image(&content_type, &bytes) {
                // Captive portals and anti-bot pages answer with HTML and a
                // success status; treat that like a failed fetch so a cached
                // chapter page can still be shown.
                if let Some(stale) = image_cache::read_stale(&img_url).await {
                    return image_response(stale.bytes, &stale.content_type);
                }
                return error(
                    StatusCode::BAD_GATEWAY,
                    "Upstream bukan gambar yang valid",
                );
            }
            let _ = image_cache::write(&img_url, &bytes, &content_type).await;
            image_response(bytes, &content_type)
        }
        Err(err) => {
            if let Some(stale) = image_cache::read_stale(&img_url).await {
                return image_response(stale.bytes, &stale.content_type);
            }
            error(StatusCode::BAD_GATEWAY, err)
        }
    }
}

/// Fetch an image from the upstream CDN.
///
/// Chapter pages arrive in bursts (a reader can open 40+ images at once), and
/// the CDN resets connections when they all land together. Requests are queued
/// through `state().image_slots`, timeouts are wide enough for a slow mobile
/// link, and transient resets/5xx responses are retried with a short jittered
/// backoff before the reader has to show its manual retry button.
async fn fetch_remote_image(url: &str, host: &str) -> Result<(Vec<u8>, String), String> {
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
    const ATTEMPTS: usize = 3;

    let _permit = state()
        .image_slots
        .acquire()
        .await
        .map_err(|err| format!("antrean gambar ditutup: {err}"))?;

    let mut last_error = String::from("Upstream tidak merespons");
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            let base = if attempt == 1 { 300 } else { 900 };
            let jitter = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.subsec_millis())
                .unwrap_or(0) as u64)
                % 250;
            tokio::time::sleep(std::time::Duration::from_millis(base + jitter)).await;
        }

        let response = match state()
            .client
            .get(url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .header("Referer", util::image_referer_for_host(host))
            .timeout(TIMEOUT)
            .send()
            .await
        {
            Ok(response) => response,
            Err(err) => {
                last_error = err.to_string();
                // A slow link will just time out again; only reset/connect
                // failures are worth an immediate retry.
                if err.is_timeout() || attempt + 1 == ATTEMPTS {
                    break;
                }
                continue;
            }
        };

        let status = response.status();
        if !status.is_success() {
            last_error = format!("Upstream returned {status}");
            let retryable = status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status.is_server_error();
            if retryable && attempt + 1 < ATTEMPTS {
                continue;
            }
            break;
        }

        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        match response.bytes().await {
            Ok(bytes) if !bytes.is_empty() => return Ok((bytes.to_vec(), content_type)),
            Ok(_) => last_error = "Upstream returned an empty image".to_string(),
            Err(err) => {
                last_error = err.to_string();
                if err.is_timeout() {
                    break;
                }
            }
        }
    }
    Err(last_error)
}

const SHARE_IMAGE_WIDTH: u32 = 1200;
const SHARE_IMAGE_HEIGHT: u32 = 630;

fn read_dist_asset(path: &str) -> Option<Vec<u8>> {
    let file = util::dist_dir().join(path.trim_start_matches('/'));
    std::fs::read(file)
        .ok()
        .or_else(|| util::embedded_asset(path))
}

fn blend_pixel(pixel: &mut image::Rgba<u8>, color: [u8; 3], alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    for index in 0..3 {
        pixel[index] = (pixel[index] as f32 * (1.0 - alpha) + color[index] as f32 * alpha) as u8;
    }
}

fn rounded_corner_alpha(px: f32, py: f32, width: f32, height: f32, radius: f32) -> u8 {
    let corner = (px < radius || px > width - radius) && (py < radius || py > height - radius);
    if !corner {
        return 255;
    }
    let cx = if px < radius { radius } else { width - radius };
    let cy = if py < radius { radius } else { height - radius };
    let distance = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
    ((radius + 0.5 - distance).clamp(0.0, 1.0) * 255.0) as u8
}

fn rounded_rgba(width: u32, height: u32, radius: u32) -> image::RgbaImage {
    let mut image = image::RgbaImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let alpha = rounded_corner_alpha(
            x as f32 + 0.5,
            y as f32 + 0.5,
            width as f32,
            height as f32,
            radius as f32,
        );
        *pixel = image::Rgba([0, 0, 0, alpha]);
    }
    image
}

fn alpha_over(canvas: &mut image::RgbaImage, layer: &image::RgbaImage, left: i64, top: i64) {
    let (width, height) = canvas.dimensions();
    for (x, y, source) in layer.enumerate_pixels() {
        let target_x = left + x as i64;
        let target_y = top + y as i64;
        if target_x < 0 || target_y < 0 || target_x >= width as i64 || target_y >= height as i64 {
            continue;
        }
        let alpha = source[3] as f32 / 255.0;
        if alpha <= 0.0 {
            continue;
        }
        let target = canvas.get_pixel_mut(target_x as u32, target_y as u32);
        for index in 0..3 {
            target[index] =
                (source[index] as f32 * alpha + target[index] as f32 * (1.0 - alpha)) as u8;
        }
        target[3] = 255;
    }
}

const SHARE_FONT: &[u8] = include_bytes!("../assets/bricolage-grotesque-latin.ttf");

fn share_font() -> Option<FontRef<'static>> {
    FontRef::try_from_slice(SHARE_FONT).ok()
}

fn text_width(font: &FontRef<'static>, text: &str, size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    text.chars()
        .map(|ch| {
            let id = font.glyph_id(ch);
            if id.0 == 0 { 0.0 } else { scaled.h_advance(id) }
        })
        .sum()
}

fn wrap_lines(font: &FontRef<'static>, text: &str, size: f32, max_width: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if current.is_empty() && text_width(font, word, size) > max_width {
            let mut chunk = String::new();
            for ch in word.chars() {
                let mut test = chunk.clone();
                test.push(ch);
                if !chunk.is_empty() && text_width(font, &test, size) > max_width {
                    lines.push(std::mem::take(&mut chunk));
                }
                chunk.push(ch);
            }
            current = chunk;
        } else if text_width(font, &candidate, size) <= max_width {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn fit_title(font: &FontRef<'static>, text: &str, max_width: f32) -> (f32, Vec<String>) {
    for size in [62.0_f32, 58.0, 54.0, 50.0, 46.0] {
        let lines = wrap_lines(font, text, size, max_width);
        if lines.len() <= 2 {
            return (size, lines);
        }
    }
    for size in [54.0_f32, 50.0, 46.0] {
        let lines = wrap_lines(font, text, size, max_width);
        if lines.len() <= 3 {
            return (size, lines);
        }
    }
    let size = 46.0_f32;
    let mut lines = wrap_lines(font, text, size, max_width);
    lines.truncate(3);
    if let Some(last) = lines.last_mut() {
        while !last.is_empty() && text_width(font, &format!("{last}…"), size) > max_width {
            last.pop();
        }
        last.push('…');
    }
    (size, lines)
}

fn fit_subtitle(font: &FontRef<'static>, text: &str, max_width: f32) -> (f32, String) {
    for size in [34.0_f32, 31.0, 28.0, 25.0] {
        if text_width(font, text, size) <= max_width {
            return (size, text.to_string());
        }
    }
    let size = 25.0_f32;
    let mut text = text.to_string();
    while !text.is_empty() && text_width(font, &format!("{text}…"), size) > max_width {
        text.pop();
    }
    text.push('…');
    (size, text)
}

fn glyphs(text: &str, font: &FontRef<'static>) -> Vec<char> {
    text.chars()
        .filter(|ch| ch.is_whitespace() || font.glyph_id(*ch).0 != 0)
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    canvas: &mut image::RgbaImage,
    font: &FontRef<'static>,
    text: &str,
    size: f32,
    left: f32,
    baseline: f32,
    color: [u8; 4],
    tracking: f32,
) -> f32 {
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let mut caret = left;
    for ch in glyphs(text, font) {
        let id = font.glyph_id(ch);
        if id.0 != 0 {
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(caret, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|x, y, coverage| {
                    let px = bounds.min.x as i64 + x as i64;
                    let py = bounds.min.y as i64 + y as i64;
                    if px < 0 || py < 0 {
                        return;
                    }
                    let (px, py) = (px as u32, py as u32);
                    if px >= canvas.width() || py >= canvas.height() {
                        return;
                    }
                    let pixel = canvas.get_pixel_mut(px, py);
                    let alpha = coverage * (color[3] as f32 / 255.0);
                    for index in 0..3 {
                        pixel[index] = (color[index] as f32 * alpha
                            + pixel[index] as f32 * (1.0 - alpha))
                            .round() as u8;
                    }
                    pixel[3] = 255;
                });
            }
            caret += scaled.h_advance(id);
        }
        caret += tracking;
    }
    caret - left
}

fn logo_layer(bytes: &[u8], target_width: u32) -> Option<image::RgbaImage> {
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let target_height =
        (image.height() as f32 * target_width as f32 / image.width() as f32).round() as u32;
    Some(image::imageops::resize(
        &image,
        target_width,
        target_height,
        image::imageops::FilterType::Lanczos3,
    ))
}

fn render_share_card(
    cover_bytes: &[u8],
    logo: Option<&[u8]>,
    title: &str,
    subtitle: Option<&str>,
    is_chapter: bool,
) -> Option<Vec<u8>> {
    let cover = image::load_from_memory(cover_bytes).ok()?;
    let background = cover
        .resize_to_fill(
            SHARE_IMAGE_WIDTH,
            SHARE_IMAGE_HEIGHT,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgba8();
    let mut canvas = image::imageops::fast_blur(&background, 26.0);
    for pixel in canvas.pixels_mut() {
        for index in 0..3 {
            pixel[index] = (pixel[index] as f32 * 0.30) as u8;
        }
        pixel[3] = 255;
    }

    let width = SHARE_IMAGE_WIDTH as f32;
    for (x, _, pixel) in canvas.enumerate_pixels_mut() {
        let darkness = (0.94 - 0.55 * (x as f32 / width)).clamp(0.35, 0.94);
        blend_pixel(pixel, [13, 13, 15], darkness);
    }

    let glow_x = SHARE_IMAGE_WIDTH as f32 / 2.0;
    let glow_y = SHARE_IMAGE_HEIGHT as f32 / 2.0;
    let glow_radius = 560.0;
    for (x, y, pixel) in canvas.enumerate_pixels_mut() {
        let distance = ((x as f32 - glow_x).powi(2) + (y as f32 - glow_y).powi(2)).sqrt();
        if distance < glow_radius {
            let strength = 1.0 - distance / glow_radius;
            blend_pixel(pixel, [241, 90, 59], 0.16 * strength * strength);
        }
    }

    let scale = (420.0 / cover.width() as f32).min(500.0 / cover.height() as f32);
    let cover_width = (cover.width() as f32 * scale).round().max(1.0) as u32;
    let cover_height = (cover.height() as f32 * scale).round().max(1.0) as u32;
    let foreground = cover
        .resize(
            cover_width,
            cover_height,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgba8();
    let cover_left = SHARE_IMAGE_WIDTH as i64 - 64 - cover_width as i64;
    let cover_top = ((SHARE_IMAGE_HEIGHT - cover_height) / 2) as i64;

    let mut shadow = image::RgbaImage::new(SHARE_IMAGE_WIDTH, SHARE_IMAGE_HEIGHT);
    for (x, y, pixel) in shadow.enumerate_pixels_mut() {
        let inside = x >= cover_left as u32 + 8
            && y >= cover_top as u32 + 14
            && x < cover_left as u32 + 8 + cover_width
            && y < cover_top as u32 + 14 + cover_height;
        if inside {
            let alpha = rounded_corner_alpha(
                (x - cover_left as u32 - 8) as f32 + 0.5,
                (y - cover_top as u32 - 14) as f32 + 0.5,
                cover_width as f32,
                cover_height as f32,
                20.0,
            );
            *pixel = image::Rgba([0, 0, 0, (alpha as f32 * 0.70) as u8]);
        }
    }
    let shadow = image::imageops::fast_blur(&shadow, 24.0);
    alpha_over(&mut canvas, &shadow, 0, 0);

    let mask = rounded_rgba(cover_width, cover_height, 20);
    let mut foreground = foreground;
    for (x, y, pixel) in foreground.enumerate_pixels_mut() {
        pixel[3] = ((pixel[3] as u32 * mask.get_pixel(x, y)[3] as u32) / 255) as u8;
    }
    alpha_over(&mut canvas, &foreground, cover_left, cover_top);

    if let Some(layer) = logo.and_then(|bytes| logo_layer(bytes, 350)) {
        alpha_over(&mut canvas, &layer, 70, 82);
    }

    if let Some(font) = share_font() {
        let orange = [241, 90, 59, 255];
        let white = [246, 246, 248, 255];
        let muted = [170, 170, 178, 255];
        let kicker = if is_chapter {
            "BACA CHAPTER"
        } else {
            "BACA MANGA"
        };
        draw_text(&mut canvas, &font, kicker, 20.0, 74.0, 206.0, orange, 3.2);

        let max_width = ((cover_left - 72 - 28) as f32).min(660.0);
        let (title_size, lines) = fit_title(&font, title, max_width);
        let line_height = title_size * 1.06;
        let first_baseline = if subtitle.is_some() {
            match lines.len() {
                1 => 310.0,
                2 => 268.0,
                _ => 260.0,
            }
        } else {
            match lines.len() {
                1 => 340.0,
                2 => 300.0,
                _ => 280.0,
            }
        };
        for (index, line) in lines.iter().enumerate() {
            draw_text(
                &mut canvas,
                &font,
                line,
                title_size,
                72.0,
                first_baseline + index as f32 * line_height,
                white,
                0.0,
            );
        }

        if let Some(subtitle) = subtitle {
            let baseline = first_baseline + (lines.len() as f32 - 1.0) * line_height + 92.0;
            let (subtitle_size, subtitle_text) = fit_subtitle(&font, subtitle, max_width);
            draw_text(
                &mut canvas,
                &font,
                &subtitle_text,
                subtitle_size,
                74.0,
                baseline,
                orange,
                0.0,
            );
        }

        let dot_x = 82.0;
        let dot_y = SHARE_IMAGE_HEIGHT as f32 - 64.0;
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            let distance = ((x as f32 - dot_x).powi(2) + (y as f32 - dot_y).powi(2)).sqrt();
            if distance <= 6.0 {
                let alpha = (6.5 - distance).clamp(0.0, 1.0);
                blend_pixel(pixel, [241, 90, 59], alpha);
            }
        }
        draw_text(
            &mut canvas,
            &font,
            "toonamora.my.id",
            22.0,
            100.0,
            SHARE_IMAGE_HEIGHT as f32 - 56.0,
            muted,
            0.0,
        );
    }

    let mut output = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 88);
    encoder
        .encode_image(&image::DynamicImage::ImageRgba8(canvas))
        .ok()?;
    Some(output)
}

async fn fallback_share_image() -> Response {
    match read_dist_asset("toonamora-share-v5.jpg") {
        Some(bytes) => image_response(bytes, "image/jpeg"),
        None => error(StatusCode::NOT_FOUND, "Share image not found"),
    }
}

async fn api_share_image(Query(params): Query<HashMap<String, String>>) -> Response {
    let slug = param(&params, "slug");
    if slug.is_empty() {
        return fallback_share_image().await;
    }
    let chapter = truncate_text(&decode_text(&param(&params, "chapter")), 48);
    let is_chapter = !chapter.trim().is_empty();
    let cache_key = format!("share-card:v9:{slug}:{chapter}");
    if let Some(cached) = image_cache::read(&cache_key).await {
        return image_response(cached.bytes, &cached.content_type);
    }

    let detail = db::read_detail(&slug);
    let title = detail
        .as_ref()
        .map(|detail| decode_text(&detail.title))
        .unwrap_or_default();
    let cover_url = detail
        .as_ref()
        .map(|detail| detail.cover.trim().to_string())
        .filter(|cover| cover.starts_with("https://") || cover.starts_with("http://"));
    let cover = match cover_url {
        Some(url) => match image_cache::read(&url).await {
            Some(cached) => Some(cached.bytes),
            None => tokio::time::timeout(std::time::Duration::from_secs(6), download_image(&url))
                .await
                .ok()
                .flatten(),
        },
        None => None,
    };
    let Some(cover) = cover else {
        return fallback_share_image().await;
    };

    let genres = detail
        .as_ref()
        .map(|detail| {
            detail
                .genres
                .iter()
                .map(|genre| decode_text(genre))
                .filter(|genre| !genre.is_empty())
                .take(2)
                .collect::<Vec<_>>()
                .join(" • ")
        })
        .unwrap_or_default();
    let subtitle = if is_chapter {
        Some(if genres.is_empty() {
            chapter.clone()
        } else {
            format!("{chapter} • {genres}")
        })
    } else if !genres.is_empty() {
        Some(genres)
    } else {
        detail
            .as_ref()
            .and_then(|detail| detail.metadata.get("_chapter_count"))
            .map(|count| format!("{count} Chapter"))
    };
    let rendered = tokio::task::spawn_blocking(move || {
        let logo = read_dist_asset("toonamora-wordmark-nav.webp");
        render_share_card(
            &cover,
            logo.as_deref(),
            &title,
            subtitle.as_deref(),
            is_chapter,
        )
    })
    .await
    .ok()
    .flatten();

    match rendered {
        Some(bytes) => {
            let _ = image_cache::write(&cache_key, &bytes, "image/jpeg").await;
            image_response(bytes, "image/jpeg")
        }
        None => fallback_share_image().await,
    }
}

const DEFAULT_SITE_URL: &str = "https://toonamora.my.id";

fn site_url() -> String {
    std::env::var("TOONAMORA_PUBLIC_URL")
        .or_else(|_| std::env::var("MANGATERMUX_PUBLIC_URL"))
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_SITE_URL.to_string())
}

fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

struct ShareMeta {
    title: String,
    description: String,
    url: String,
    image: String,
    image_alt: String,
}

fn clean_text(raw: &str) -> String {
    let without_tags = TAG_RE.replace_all(raw, " ");
    let decoded = without_tags
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&hellip;", "…")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&laquo;", "«")
        .replace("&raquo;", "»")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_text(raw: &str) -> String {
    let cleaned = clean_text(raw);
    urlencoding::decode(&cleaned)
        .map(|value| value.into_owned())
        .unwrap_or(cleaned)
}

fn truncate_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(limit.saturating_sub(1)).collect();
    if let Some(space) = truncated.rfind(' ') {
        if space > limit / 2 {
            truncated.truncate(space);
        }
    }
    truncated.push('…');
    truncated
}

fn normalize_chapter_label(label: &str) -> String {
    let trimmed = label.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("ch. ") {
        let start = trimmed.len() - rest.len();
        format!("Chapter {}", trimmed[start..].trim())
    } else if !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        format!("Chapter {trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn chapter_matches(url: &str, segment: &str) -> bool {
    let trimmed = url.trim_end_matches('/');
    if trimmed == segment || trimmed.ends_with(&format!("/{segment}")) {
        return true;
    }
    let decoded = urlencoding::decode(trimmed)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| trimmed.to_string());
    decoded == segment || decoded.ends_with(&format!("/{segment}"))
}

fn guessed_chapter_label(segment: &str) -> Option<String> {
    let number = NUMBER_SUFFIX_RE.find(segment)?.as_str().trim();
    if number.is_empty() {
        None
    } else {
        Some(format!("Chapter {number}"))
    }
}

static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<[^>]+>").unwrap());
static NUMBER_SUFFIX_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+(?:\.\d+)?)\s*$").unwrap());
static TITLE_TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<title>.*?</title>").unwrap());
static SOCIAL_META_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?is)<meta\s+[^>]*(?:property|name)\s*=\s*["'](?:og:|twitter:)[^"']*["'][^>]*>\s*"#,
    )
    .unwrap()
});
static DESCRIPTION_META_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<meta\s+[^>]*name\s*=\s*["']description["'][^>]*>\s*"#).unwrap()
});

fn share_meta_for_path(raw_path: &str) -> Option<ShareMeta> {
    let segments: Vec<String> = raw_path
        .trim_matches('/')
        .split('/')
        .map(|segment| {
            urlencoding::decode(segment)
                .map(|value| value.into_owned())
                .unwrap_or_else(|_| segment.to_string())
        })
        .collect();
    if segments.len() < 2 {
        return None;
    }
    let section = segments[0].as_str();
    if section != "manga" && section != "read" {
        return None;
    }
    let slug = &segments[1];
    let detail = db::read_detail(slug)?;
    let manga_title = decode_text(&detail.title);
    if manga_title.is_empty() {
        return None;
    }

    let site = site_url();
    let image_base = format!("{site}/api/share_image?slug={}", urlencoding::encode(slug));
    let url = format!("{site}{}", raw_path.trim_end_matches('/'));
    let image_alt = format!("Sampul {manga_title}");
    let synopsis = truncate_text(&decode_text(&detail.desc), 165);

    if section == "manga" {
        let description = if synopsis.is_empty() {
            format!("Baca {manga_title} bahasa Indonesia gratis di ToonAmora.")
        } else {
            synopsis
        };
        return Some(ShareMeta {
            title: format!("{manga_title} — Baca Manga di ToonAmora"),
            description,
            url,
            image: image_base,
            image_alt,
        });
    }

    if segments.len() < 3 {
        return None;
    }
    let chapter_segment = &segments[2];
    let label = detail
        .chapters
        .iter()
        .find(|chapter| chapter_matches(&chapter.url, chapter_segment))
        .map(|chapter| normalize_chapter_label(&decode_text(&chapter.label)))
        .filter(|label| !label.is_empty())
        .or_else(|| guessed_chapter_label(chapter_segment));
    let (title, description, image) = match label {
        Some(label) => (
            format!("{manga_title} {label} — ToonAmora"),
            format!("Baca {manga_title} {label} bahasa Indonesia gratis di ToonAmora."),
            format!("{image_base}&chapter={}", urlencoding::encode(&label)),
        ),
        None => (
            format!("{manga_title} — Baca Chapter di ToonAmora"),
            format!("Baca chapter {manga_title} bahasa Indonesia gratis di ToonAmora."),
            image_base,
        ),
    };
    Some(ShareMeta {
        title,
        description,
        url,
        image,
        image_alt,
    })
}

fn inject_share_meta(html: &str, meta: &ShareMeta) -> String {
    let title = xml_escape(&meta.title);
    let description = xml_escape(&meta.description);
    let url = xml_escape(&meta.url);
    let image = xml_escape(&meta.image);
    let image_alt = xml_escape(&meta.image_alt);

    let mut output = TITLE_TAG_RE
        .replace(html, |_: &regex::Captures| {
            format!("<title>{title}</title>")
        })
        .into_owned();
    output = SOCIAL_META_RE.replace_all(&output, "").into_owned();
    output = DESCRIPTION_META_RE.replace_all(&output, "").into_owned();

    let block = format!(
        "\n    <meta name=\"description\" content=\"{description}\" />\n\
         \x20   <meta property=\"og:site_name\" content=\"ToonAmora\" />\n\
         \x20   <meta property=\"og:type\" content=\"website\" />\n\
         \x20   <meta property=\"og:locale\" content=\"id_ID\" />\n\
         \x20   <meta property=\"og:title\" content=\"{title}\" />\n\
         \x20   <meta property=\"og:description\" content=\"{description}\" />\n\
         \x20   <meta property=\"og:url\" content=\"{url}\" />\n\
         \x20   <meta property=\"og:image\" content=\"{image}\" />\n\
         \x20   <meta property=\"og:image:type\" content=\"image/jpeg\" />\n\
         \x20   <meta property=\"og:image:width\" content=\"{SHARE_IMAGE_WIDTH}\" />\n\
         \x20   <meta property=\"og:image:height\" content=\"{SHARE_IMAGE_HEIGHT}\" />\n\
         \x20   <meta property=\"og:image:alt\" content=\"{image_alt}\" />\n\
         \x20   <meta name=\"twitter:card\" content=\"summary_large_image\" />\n\
         \x20   <meta name=\"twitter:title\" content=\"{title}\" />\n\
         \x20   <meta name=\"twitter:description\" content=\"{description}\" />\n\
         \x20   <meta name=\"twitter:image\" content=\"{image}\" />\n    "
    );
    if let Some(position) = output.find("</head>") {
        output.insert_str(position, &block);
    }
    output
}

fn text_response(body: impl Into<Body>, content_type: &'static str) -> Response {
    let mut response = Response::new(body.into());
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    response
}

/// Android App Links verification for the domain the app serves itself.
///
/// The file lives in the frontend's `public` folder so the domain owner can
/// inspect it, but this handler embeds it into the core binary too. That keeps
/// verification working on Android, where the resource path is virtual.
const ASSETLINKS_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../komiku-reader/public/.well-known/assetlinks.json"
));

async fn assetlinks_json() -> Response {
    text_response(ASSETLINKS_JSON, "application/json")
}

async fn robots_txt() -> Response {
    let body = format!(
        "User-agent: *\nAllow: /\nDisallow: /api/\n\nSitemap: {}/sitemap.xml\n",
        site_url()
    );
    text_response(body, "text/plain; charset=utf-8")
}

struct SitemapCache {
    built: std::time::Instant,
    body: axum::body::Bytes,
}

static SITEMAP_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<SitemapCache>>> =
    std::sync::OnceLock::new();

async fn sitemap_xml() -> Response {
    let cache = SITEMAP_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    {
        let guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = guard.as_ref() {
            if entry.built.elapsed() < std::time::Duration::from_secs(3600) {
                let body = entry.body.clone();
                return text_response(body, "application/xml; charset=utf-8");
            }
        }
    }
    match tokio::task::spawn_blocking(build_sitemap).await {
        Ok(Ok(body)) => {
            let body = axum::body::Bytes::from(body);
            let mut guard = cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(SitemapCache {
                built: std::time::Instant::now(),
                body: body.clone(),
            });
            text_response(body, "application/xml; charset=utf-8")
        }
        Ok(Err(err)) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
        Err(err) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("gagal membangun sitemap: {err}"),
        ),
    }
}

fn build_sitemap() -> Result<String, String> {
    let site = xml_escape(&site_url());
    let conn = db::open().map_err(|err| format!("buka database sitemap: {err}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT slug, substr(cached_at, 1, 10)
             FROM web_manga_detail
             WHERE slug IS NOT NULL AND slug <> ''
             ORDER BY slug",
        )
        .map_err(|err| format!("siapkan query sitemap: {err}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|err| format!("query sitemap: {err}"))?;

    let mut out = String::with_capacity(4 * 1024 * 1024);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for (path, changefreq, priority) in [
        ("", Some("daily"), "1.0"),
        ("/pustaka", Some("daily"), "0.8"),
        ("/cari", None, "0.5"),
    ] {
        out.push_str(&format!(
            "  <url><loc>{site}/{}</loc>",
            path.trim_start_matches('/')
        ));
        if let Some(changefreq) = changefreq {
            out.push_str(&format!("<changefreq>{changefreq}</changefreq>"));
        }
        out.push_str(&format!("<priority>{priority}</priority></url>\n"));
    }
    for row in rows {
        let (slug, lastmod) = row.map_err(|err| format!("baca baris sitemap: {err}"))?;
        // Slugs may contain '/' and already-encoded UTF-8, so encode them the
        // same way the app's deep links do. React Router decodes the value
        // exactly once when it reads the route parameter.
        let encoded = urlencoding::encode(&slug);
        out.push_str(&format!("  <url><loc>{site}/manga/{encoded}</loc>"));
        if let Some(date) = lastmod.filter(|value| {
            value.len() == 10
                && value.as_bytes().get(4) == Some(&b'-')
                && value.as_bytes().get(7) == Some(&b'-')
        }) {
            out.push_str(&format!("<lastmod>{date}</lastmod>"));
        }
        out.push_str("</url>\n");
    }
    out.push_str("</urlset>\n");
    Ok(out)
}

const APP_SESSION_COOKIE: &str = "toonamora_session";
const APP_TOKEN_HEADER: &str = "x-toonamora-token";
const PROXY_MARKERS: [&str; 3] = ["cf-ray", "cf-connecting-ip", "x-forwarded-for"];

/// Per-launch capability token when the core runs in app-only mode. The shell
/// passes it to its WebView once; browsers on the same device never see it.
static APP_TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Token for the current app-only session, if app-only mode was enabled during
/// [`init`]. Shells use this to open the WebView at `/?token=...`.
pub fn app_token() -> Option<String> {
    APP_TOKEN.get().cloned()
}

fn host_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
}

fn hostname_without_port(host: &str) -> &str {
    match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    }
}

fn host_is_loopback(host: &str) -> bool {
    let hostname = hostname_without_port(host);
    ["127.0.0.1", "localhost", "::1"]
        .iter()
        .any(|candidate| hostname.eq_ignore_ascii_case(candidate))
}

/// Only the device running the server may download the APK. The APK carries the
/// tunnel token, so serving it through the public tunnel would hand that token
/// to anyone who asks.
fn is_loopback_request(headers: &HeaderMap) -> bool {
    // Cloudflare sets these at the edge and overwrites client values, so a
    // proxied request can never strip them. A local request has none.
    if PROXY_MARKERS
        .iter()
        .any(|name| headers.contains_key(*name))
    {
        return false;
    }

    host_header(headers).is_some_and(host_is_loopback)
}

/// Requests relayed by the opt-in public mirror (Cloudflare Tunnel/ngrok).
/// Direct loopback browser traffic carries a loopback Host and none of the
/// proxy headers, so the app-only gate can keep blocking it while sharing
/// stays usable once the user unlocks the mirror.
fn is_tunnel_proxy_request(headers: &HeaderMap) -> bool {
    let proxied = PROXY_MARKERS
        .iter()
        .any(|name| headers.contains_key(*name));
    if !proxied {
        return false;
    }
    let Some(host) = host_header(headers) else {
        return false;
    };
    !host.is_empty() && !host_is_loopback(host)
}

fn token_matches(candidate: &str, expected: &str) -> bool {
    let candidate = candidate.as_bytes();
    let expected = expected.as_bytes();
    if candidate.len() != expected.len() {
        return false;
    }
    candidate
        .iter()
        .zip(expected)
        .fold(0u8, |diff, (left, right)| diff | (left ^ right))
        == 0
}

fn query_token(query: Option<&str>) -> Option<String> {
    for pair in query?.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let Ok(key) = urlencoding::decode(key) else {
            continue;
        };
        if key != "token" {
            continue;
        }
        if let Ok(value) = urlencoding::decode(value) {
            return Some(value.into_owned());
        }
    }
    None
}

fn request_has_app_token(headers: &HeaderMap, expected: &str) -> bool {
    if let Some(value) = headers
        .get(APP_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        if token_matches(value.trim(), expected) {
            return true;
        }
    }
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        let value = value.trim();
        if let Some(token) = value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
        {
            if token_matches(token.trim(), expected) {
                return true;
            }
        }
    }
    for raw in headers.get_all(header::COOKIE) {
        let Ok(raw) = raw.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let Some((name, value)) = part.trim().split_once('=') else {
                continue;
            };
            if name == APP_SESSION_COOKIE && token_matches(value.trim(), expected) {
                return true;
            }
        }
    }
    false
}

fn app_bootstrap_response(token: &str) -> Response {
    let cookie = format!("{APP_SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/");
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::SEE_OTHER;
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, HeaderValue::from_static("/"));
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        headers.insert(header::SET_COOKIE, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn api_catalog_status() -> Response {
    ok(catalog::status_json())
}

async fn api_catalog_download() -> Response {
    if !catalog::is_ready() {
        catalog::ensure_download_started();
    }
    ok(catalog::status_json())
}

/// Hold every API route except the catalog status/download endpoints until the
/// one-time catalog download has been installed and the database is open.
async fn catalog_gate(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let allowed = path == "/api/catalog/status" || path == "/api/catalog/download";
    if !allowed
        && request.method() != Method::OPTIONS
        && path.starts_with("/api/")
        && !catalog::is_ready()
    {
        return error_value(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({
                "error": "Katalog belum siap diunduh.",
                "code": "catalog_required",
            }),
        );
    }
    next.run(request).await
}

/// In app-only mode every route requires the per-launch token. The shell opens
/// `/?token=...`; the server swaps it for an HttpOnly cookie and redirects to
/// `/`, so the WebView keeps working while other browsers on the same machine
/// get 403.
async fn app_only_gate(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let Some(expected) = app_token() else {
        return next.run(request).await;
    };
    if !peer.ip().is_loopback() {
        return error(
            StatusCode::FORBIDDEN,
            "Hanya bisa diakses dari aplikasi ToonAmora.",
        );
    }
    if is_tunnel_proxy_request(request.headers()) {
        return next.run(request).await;
    }
    if request_has_app_token(request.headers(), &expected) {
        return next.run(request).await;
    }
    if request.method() == Method::GET && request.uri().path() == "/" {
        if let Some(candidate) = query_token(request.uri().query()) {
            if token_matches(&candidate, &expected) {
                return app_bootstrap_response(&expected);
            }
        }
    }
    error(
        StatusCode::FORBIDDEN,
        "Hanya bisa diakses dari aplikasi ToonAmora.",
    )
}

/// A local request must come from a loopback peer as well as carry a loopback
/// `Host`. Checking only headers lets a device on the same LAN spoof the Host.
fn is_local_request(peer: SocketAddr, headers: &HeaderMap) -> bool {
    peer.ip().is_loopback() && is_loopback_request(headers)
}

/// Reports the newest GitHub release and the APK that matches the caller's
/// Android ABI. Loopback only, like `/api/apk`: the native shell is the only
/// caller that can install the download, and public traffic should not spend
/// the GitHub rate limit.
async fn api_update(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !is_local_request(peer, &headers) {
        return error(
            StatusCode::NOT_FOUND,
            "pembaruan hanya tersedia dari perangkat ini",
        );
    }
    let abi = param(&params, "abi");
    match update::check(&abi).await {
        Ok(value) => ok(value),
        Err((status, message)) => error(status, message),
    }
}

/// Streams the installable APK to the local download page. Reading it into
/// memory would pin ~45 MB per request. Public requests get a plain 404 so the
/// endpoint does not advertise what it holds.
async fn api_apk(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if !is_local_request(peer, &headers) {
        return error(
            StatusCode::NOT_FOUND,
            "APK hanya tersedia dari perangkat ini",
        );
    }
    let Some(path) = util::apk_path() else {
        return error(StatusCode::NOT_FOUND, "APK belum tersedia di server ini");
    };
    serve_apk_file(&headers, &path, "toonamora.apk").await
}

/// Serves the newest APK for the caller's ABI. The server downloads it from
/// GitHub with resume/retry first, so Android's DownloadManager only talks to
/// loopback and never installs a truncated file.
async fn api_update_apk(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !is_local_request(peer, &headers) {
        return error(
            StatusCode::NOT_FOUND,
            "pembaruan hanya tersedia dari perangkat ini",
        );
    }
    let abi = param(&params, "abi");
    let path = match update::prepared_apk(&abi).await {
        Some(path) => path,
        None => match update::ensure_apk(&abi).await {
            Ok(path) => path,
            Err((status, message)) => return error(status, message),
        },
    };
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("toonamora.apk");
    serve_apk_file(&headers, &path, name).await
}

/// Starts the resumable server-side download. The shell calls this before
/// handing DownloadManager a loopback URL, because DownloadManager times out
/// after 20 seconds without a response.
async fn api_update_prepare(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !is_local_request(peer, &headers) {
        return error(
            StatusCode::NOT_FOUND,
            "pembaruan hanya tersedia dari perangkat ini",
        );
    }
    let abi = param(&params, "abi");
    if let Err((status, message)) = update::start_prepare(&abi).await {
        return error(status, message);
    }
    match update::prepare_status(&abi).await {
        Ok(value) => ok(value),
        Err((status, message)) => error(status, message),
    }
}

async fn api_update_status(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !is_local_request(peer, &headers) {
        return error(
            StatusCode::NOT_FOUND,
            "pembaruan hanya tersedia dari perangkat ini",
        );
    }
    match update::prepare_status(&param(&params, "abi")).await {
        Ok(value) => ok(value),
        Err((status, message)) => error(status, message),
    }
}

async fn serve_apk_file(headers: &HeaderMap, path: &FsPath, download_name: &str) -> Response {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(err) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("gagal membuka APK: {err}"),
            );
        }
    };
    let length = match file.metadata().await {
        Ok(meta) => meta.len(),
        Err(err) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("gagal membaca APK: {err}"),
            );
        }
    };
    if length == 0 {
        return error(StatusCode::NOT_FOUND, "berkas APK kosong");
    }

    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(|value| parse_byte_range(value, length));
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, length - 1),
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end),
        Some(None) => {
            let mut response = error(
                StatusCode::RANGE_NOT_SATISFIABLE,
                "rentang unduhan tidak valid",
            );
            if let Ok(value) = HeaderValue::from_str(&format!("bytes */{length}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            return response;
        }
    };
    if start > 0 {
        if let Err(err) = file.seek(SeekFrom::Start(start)).await {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("gagal membaca APK: {err}"),
            );
        }
    }
    let count = end - start + 1;
    let body = Body::from_stream(ReaderStream::new(file.take(count)));
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.android.package-archive"),
    );
    let safe_name: String = download_name
        .chars()
        .map(|ch| {
            if ch == '"' || ch == '\\' || ch == '\r' || ch == '\n' {
                '_'
            } else {
                ch
            }
        })
        .collect();
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{safe_name}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{length}")) {
            headers.insert(header::CONTENT_RANGE, value);
        }
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response
}

fn parse_byte_range(value: &str, length: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        let suffix: u64 = end.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let count = suffix.min(length);
        return Some((length - count, length - 1));
    }
    let start: u64 = start.trim().parse().ok()?;
    if start >= length {
        return None;
    }
    let end = if end.trim().is_empty() {
        length - 1
    } else {
        end.trim().parse::<u64>().ok()?.min(length - 1)
    };
    (end >= start).then_some((start, end))
}

async fn placeholder() -> Response {
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60,
        0x00, 0x01, 0x00, 0x00, 0x0C, 0x00, 0x01, 0x04, 0x71, 0x11, 0x15, 0x00, 0x00, 0x00, 0x00,
        0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let mut response = Response::new(Body::from(PNG));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    response
}

fn index_response(bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, must-revalidate"),
    );
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(header::EXPIRES, HeaderValue::from_static("0"));
    response
}

async fn index_bytes() -> Option<Vec<u8>> {
    let path = util::dist_dir().join("index.html");
    match tokio::fs::read(path).await {
        Ok(bytes) => Some(bytes),
        Err(_) => util::embedded_asset("index.html"),
    }
}

async fn serve_index_with_meta(meta: Option<ShareMeta>) -> Response {
    match index_bytes().await {
        Some(bytes) => match meta {
            Some(meta) => match std::str::from_utf8(&bytes) {
                Ok(html) => index_response(inject_share_meta(html, &meta).into_bytes()),
                Err(_) => index_response(bytes),
            },
            None => index_response(bytes),
        },
        None => error(StatusCode::NOT_FOUND, "Frontend build not found"),
    }
}

async fn serve_index() -> Response {
    serve_index_with_meta(None).await
}

async fn serve_root() -> Response {
    serve_index().await
}

fn static_asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime.as_ref())
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    let is_index = FsPath::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.eq_ignore_ascii_case("index.html"))
        .unwrap_or(false);
    let cache = if is_index {
        "no-cache, no-store, must-revalidate"
    } else {
        "public, max-age=31536000, immutable"
    };
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(cache)
            .unwrap_or_else(|_| HeaderValue::from_static("public, max-age=31536000")),
    );
    response
}

/// Convert a decoded request path into a path relative to `dist`.
///
/// `PathBuf::join` replaces the base when the argument is absolute, so a
/// request such as `/%2Fetc%2Fpasswd` must never reach `dist.join`. Only plain
/// path segments are accepted; absolute paths, `..`, `.`, drive prefixes, and
/// NUL bytes are rejected.
fn safe_dist_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let mut relative = PathBuf::new();
    for component in FsPath::new(raw).components() {
        match component {
            std::path::Component::Normal(part) => relative.push(part),
            _ => return None,
        }
    }
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(relative)
}

async fn serve_catchall(uri: axum::http::Uri) -> Response {
    // The fallback route has no path captures, so read the raw URI and decode
    // it here (axum's `Path` extractor rejects fallback requests).
    let raw_path = uri.path().trim_start_matches('/');
    let path = urlencoding::decode(raw_path)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| raw_path.to_string());
    if path.starts_with("api/") {
        return error_value(
            StatusCode::NOT_FOUND,
            json!({"error": "Not Found", "message": "API endpoint does not exist."}),
        );
    }
    let Some(relative) = safe_dist_path(&path) else {
        return error(StatusCode::NOT_FOUND, "Not found");
    };
    let dist = util::dist_dir();
    let candidate = dist.join(&relative);
    if candidate.is_file() {
        if let Ok(bytes) = tokio::fs::read(&candidate).await {
            return static_asset_response(&path, bytes);
        }
    }
    // Android and bundled desktop builds keep `dist` inside the app binary,
    // so a filesystem miss is expected there.
    if let Some(bytes) = util::embedded_asset(&path) {
        return static_asset_response(&path, bytes);
    }
    if path.starts_with("assets/") {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }
    let extension = FsPath::new(&path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    let app_route = path.starts_with("manga/") || path.starts_with("read/");
    if !app_route && !extension.is_empty() && extension != "html" {
        return error(StatusCode::NOT_FOUND, "Not found");
    }
    serve_index_with_meta(share_meta_for_path(uri.path())).await
}

async fn security_headers(request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let cf_visitor = request
        .headers()
        .get("cf-visitor")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if matches!(
        host.as_str(),
        "toonamora.my.id" | "www.toonamora.my.id"
    ) && cf_visitor.contains("\"scheme\":\"http\"")
    {
        let path = request
            .uri()
            .path_and_query()
            .map(|value| value.as_str())
            .unwrap_or("/");
        let location = format!("https://{host}{path}");
        return (
            StatusCode::MOVED_PERMANENTLY,
            [(header::LOCATION, location)],
        )
            .into_response();
    }

    let forwarded_proto = request
        .headers()
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let is_secure = cf_visitor.contains("https") || forwarded_proto.eq_ignore_ascii_case("https");

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; \
             script-src 'self' 'unsafe-inline' https://static.cloudflareinsights.com; \
             style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob: https:; \
             font-src 'self' data:; \
             connect-src 'self' https://cloudflareinsights.com https://*.supabase.co wss://*.supabase.co; \
             frame-src 'self'; \
             frame-ancestors 'self'; \
             object-src 'none'; \
             base-uri 'self'; \
             form-action 'self'",
        ),
    );
    if is_secure {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    response
}

/// Optional overrides for the paths used by the core.
///
/// A shell (the standalone server, Tauri desktop, or Android) should set these
/// before touching any handler. `None` keeps the legacy detection based on the
/// `TOONAMORA_*` environment variables, the current working directory, and the
/// build-time manifest directory.
#[derive(Clone, Default)]
pub struct CoreConfig {
    pub base_dir: Option<PathBuf>,
    pub db_path: Option<PathBuf>,
    pub dist_dir: Option<PathBuf>,
    /// Frontend files embedded in a shell binary (Tauri desktop/Android).
    pub assets: Option<util::AssetProvider>,
    /// Version of the shell app that embeds the core. The update check compares
    /// releases against this value instead of the core crate's own version.
    pub app_version: Option<String>,
    /// Require a per-launch token on every HTTP request. Shells enable this so
    /// browsers on the same machine (and LAN clients) cannot open the reader.
    pub app_only: bool,
}

impl std::fmt::Debug for CoreConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreConfig")
            .field("base_dir", &self.base_dir)
            .field("db_path", &self.db_path)
            .field("dist_dir", &self.dist_dir)
            .field("assets", &self.assets.as_ref().map(|_| "embedded"))
            .field("app_version", &self.app_version)
            .field("app_only", &self.app_only)
            .finish()
    }
}

impl CoreConfig {
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(base_dir.into()),
            ..Self::default()
        }
    }

    /// Read the path overrides from the environment. This keeps the existing
    /// `run.sh` behaviour while giving desktop/mobile shells a stable API.
    pub fn from_env() -> Self {
        Self {
            base_dir: env_path(&["MANGATERMUX_BASE_DIR", "TOONAMORA_BASE_DIR"]),
            db_path: env_path(&["MANGATERMUX_DB", "TOONAMORA_DB"]),
            dist_dir: env_path(&["MANGATERMUX_DIST", "TOONAMORA_DIST"]),
            assets: None,
            app_version: None,
            app_only: env_flag(&["MANGATERMUX_APP_ONLY", "TOONAMORA_APP_ONLY"]),
        }
    }
}

fn env_path(keys: &[&str]) -> Option<PathBuf> {
    keys.iter().find_map(|key| {
        std::env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
}

fn env_flag(keys: &[&str]) -> bool {
    keys.iter().any(|key| {
        std::env::var(key)
            .map(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false)
    })
}

/// Initialise the core: apply path overrides, create the data directories, and
/// open the SQLite schema when a local catalog is already present. Fresh
/// installs wait for the catalog downloader to seed the database. Safe to call
/// once per process.
pub fn init(config: CoreConfig) -> Result<(), String> {
    root_guard::relaunch_without_root()?;
    let app_only = config.app_only;
    if let Some(base) = config.base_dir {
        util::set_base_dir(base)?;
    }
    if let Some(db_path) = config.db_path {
        util::set_db_path(db_path)?;
    }
    if let Some(dist_dir) = config.dist_dir {
        util::set_dist_dir(dist_dir)?;
    }
    if let Some(assets) = config.assets {
        util::set_asset_provider(assets)?;
    }
    if let Some(version) = config.app_version {
        update::set_app_version(version);
    }

    let base = util::base_dir();
    std::fs::create_dir_all(&base)
        .map_err(|err| format!("gagal membuat folder data {}: {err}", base.display()))?;
    std::fs::create_dir_all(base.join("cache"))
        .map_err(|err| format!("gagal membuat folder cache: {err}"))?;
    std::fs::create_dir_all(base.join("cache").join("images"))
        .map_err(|err| format!("gagal membuat folder cache gambar: {err}"))?;

    let db_path = util::db_path();
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("gagal membuat folder database: {err}"))?;
        }
    }
    if db::catalog_store_available() {
        db::init().map_err(|err| format!("gagal inisialisasi database: {err}"))?;
        catalog::mark_ready();
    } else {
        // Fresh install: do not open SQLite yet, because doing so would create
        // an empty raw play.db. The catalog downloader seeds the data first.
        catalog::mark_waiting();
    }
    if app_only && APP_TOKEN.get().is_none() {
        use rand::RngCore;
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        let _ = APP_TOKEN.set(hex::encode(bytes));
    }
    Ok(())
}

/// Warm the SQLite-backed indexes once the catalog is available.
pub fn warm_catalog_tasks() {
    static WARMED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if WARMED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // A cold start must not wait for the genre taxonomy; warm the SQLite-backed
    // index and refresh the network copy quietly.
    tokio::task::spawn_blocking(filters::warm_db_genres);
    tokio::task::spawn_blocking(db::warm_search_index);
    tokio::task::spawn_blocking(|| {
        let mut seen = HashSet::new();
        let slugs: Vec<String> = db::all_db_genres()
            .into_iter()
            .map(|raw| util::normalize_genre_key(&raw))
            .filter(|key| !key.is_empty() && seen.insert(key.clone()))
            .collect();
        let _ = genre_covers_cached(&slugs);
    });
    tokio::spawn(async {
        let _ = filters::genre_counts().await;
    });
    tokio::spawn(async {
        external::warm_external_home_cache().await;
    });
}

/// Start the long-running background work. If the catalog is not ready yet,
/// launch the one-time download and defer the SQLite warmups until seeding
/// finishes. Call after [`init`].
pub fn start_background_tasks() {
    tokio::spawn(async {
        image_cache::cleanup().await;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(6 * 60 * 60)).await;
            image_cache::cleanup().await;
        }
    });
    if catalog::is_ready() {
        warm_catalog_tasks();
    } else {
        catalog::ensure_download_started();
    }
}

async fn local_only(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if !is_local_request(peer, request.headers()) {
        return error(StatusCode::FORBIDDEN, "Hanya tersedia di perangkat ini.");
    }
    next.run(request).await
}

/// Build the HTTP router. Shells that already own their listener can use this
/// directly; the standalone binary goes through [`run`].
pub fn router() -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(
            [
                "https://toonamora.my.id",
                "https://www.toonamora.my.id",
                "http://localhost:5173",
                "http://127.0.0.1:5173",
                "http://localhost:8080",
                "http://127.0.0.1:8080",
                "http://localhost:1420",
                "http://127.0.0.1:1420",
                "http://tauri.localhost",
                "https://tauri.localhost",
                "tauri://localhost",
            ]
            .into_iter()
            .map(|origin| HeaderValue::from_static(origin))
            .collect::<Vec<_>>(),
        ))
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-user-age"),
            HeaderName::from_static("x-blocked-genres"),
        ]);

    // Data milik perangkat host. Tidak boleh terbuka lewat mirror publik.
    let private = Router::new()
        .route("/api/storage", get(api_storage))
        .route(
            "/api/image_cache",
            get(api_image_cache).delete(api_image_cache_clear),
        )
        .route(
            "/api/downloads",
            get(api_downloads_list)
                .post(api_downloads_save)
                .delete(api_downloads_delete),
        )
        .route("/api/downloads/progress", get(api_downloads_progress))
        .route("/api/offline_image", get(api_offline_image))
        .route_layer(middleware::from_fn(local_only));

    Router::new()
        .merge(private)
        .route("/api/home", get(api_home))
        .route("/api/genres", get(api_genres))
        .route("/api/pustaka", get(api_pustaka))
        .route("/api/search", get(api_search))
        .route("/api/manga", get(api_manga))
        .route("/api/chapter", get(api_chapter))
        .route("/api/download_chapter", get(api_download_chapter))
        .route("/api/proxy_image", get(api_proxy_image))
        .route("/api/share_image", get(api_share_image))
        .route("/api/apk", get(api_apk))
        .route("/api/catalog/status", get(api_catalog_status))
        .route("/api/catalog/download", post(api_catalog_download))
        .route("/api/update", get(api_update))
        .route("/api/update/apk", get(api_update_apk))
        .route("/api/update/prepare", post(api_update_prepare))
        .route("/api/update/status", get(api_update_status))
        .route("/.well-known/assetlinks.json", get(assetlinks_json))
        .route("/robots.txt", get(robots_txt))
        .route("/sitemap.xml", get(sitemap_xml))
        .route("/placeholder.png", get(placeholder))
        .route("/", get(serve_root))
        .fallback(get(serve_catchall))
        .layer(CompressionLayer::new().compress_when(
            // APK sudah terkompresi. Jangan bungkus lagi: client butuh
            // Content-Length asli untuk menampilkan ukuran unduhan.
            DefaultPredicate::new()
                .and(NotForContentType::const_new("application/vnd.android.package-archive")),
        ))
        .layer(cors)
        .layer(middleware::from_fn(catalog_gate))
        .layer(middleware::from_fn(app_only_gate))
        .layer(middleware::from_fn(security_headers))
}

/// Bind `addr` and serve until Ctrl-C/SIGTERM.
pub async fn run(addr: &str) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|err| format!("gagal bind {addr}: {err}"))?;
    let local = listener
        .local_addr()
        .map(|value| value.to_string())
        .unwrap_or_else(|_| addr.to_string());
    println!("[TOONAMORA] Rust server listening on http://{local}");
    if let Some(token) = app_token() {
        println!("[TOONAMORA] Mode app-only aktif; bootstrap: http://{local}/?token={token}");
    }

    let server = axum::serve(
        listener,
        router().into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal());
    server.await.map_err(|err| format!("server error: {err}"))
}

pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    println!("[TOONAMORA] Shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::{
        app_bootstrap_response, build_offline_tile_manifest, db, external_detail_from_value,
        freshness, is_local_request, is_loopback_request, is_tunnel_proxy_request,
        normalized_chapter_url, offline_json, parse_byte_range, query_token,
        read_offline_tile_manifest, request_has_app_token, safe_dist_path, serve_catchall,
        token_matches,
    };
    use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
    use serde_json::json;
    use std::net::SocketAddr;
    use std::path::PathBuf;

    fn headers(host: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        map
    }

    #[test]
    fn loopback_hosts_are_allowed() {
        for host in [
            "127.0.0.1:47821",
            "localhost:8080",
            "[::1]:8080",
            "LOCALHOST",
        ] {
            assert!(is_loopback_request(&headers(host)), "{host}");
        }
    }

    #[test]
    fn public_and_proxied_requests_are_denied() {
        assert!(!is_loopback_request(&headers("toonamora.my.id")));
        assert!(!is_loopback_request(&headers("127.0.0.1.evil.example")));
        assert!(!is_loopback_request(&HeaderMap::new()));

        let mut proxied = headers("127.0.0.1:8080");
        proxied.insert("cf-ray", HeaderValue::from_static("abc-SIN"));
        assert!(!is_loopback_request(&proxied));
    }

    #[test]
    fn app_tokens_are_accepted_from_cookie_and_header() {
        let token = "0123456789abcdef";
        let mut cookie = HeaderMap::new();
        cookie.insert(
            header::COOKIE,
            HeaderValue::from_static("theme=dark; toonamora_session=0123456789abcdef"),
        );
        assert!(request_has_app_token(&cookie, token));
        assert!(!request_has_app_token(&cookie, "wrong-token"));

        let mut header = HeaderMap::new();
        header.insert(
            "x-toonamora-token",
            HeaderValue::from_static("0123456789abcdef"),
        );
        assert!(request_has_app_token(&header, token));

        let mut bearer = HeaderMap::new();
        bearer.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer 0123456789abcdef"),
        );
        assert!(request_has_app_token(&bearer, token));
    }

    #[test]
    fn bootstrap_token_sets_cookie_and_redirects() {
        assert_eq!(
            query_token(Some("foo=1&token=abc123")),
            Some("abc123".to_string())
        );
        assert!(token_matches("abc123", "abc123"));
        assert!(!token_matches("abc123", "abc124"));

        let response = app_bootstrap_response("abc123");
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers().get(header::LOCATION).unwrap(), "/");
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.contains("toonamora_session=abc123"));
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
    }

    #[test]
    fn only_public_proxied_hosts_bypass_the_app_gate() {
        let mut proxied = headers("toonamora.my.id");
        proxied.insert("cf-ray", HeaderValue::from_static("abc-SIN"));
        assert!(is_tunnel_proxy_request(&proxied));

        let mut local = headers("127.0.0.1:47821");
        local.insert("cf-ray", HeaderValue::from_static("abc-SIN"));
        assert!(!is_tunnel_proxy_request(&local));
        assert!(!is_tunnel_proxy_request(&headers("toonamora.my.id")));
    }

    #[test]
    fn local_requests_require_a_loopback_peer() {
        let local: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let lan: SocketAddr = "192.168.1.20:5000".parse().unwrap();
        assert!(is_local_request(local, &headers("127.0.0.1:8080")));
        assert!(!is_local_request(lan, &headers("127.0.0.1:8080")));
        assert!(!is_local_request(local, &headers("toonamora.my.id")));
    }

    #[test]
    fn dist_paths_stay_relative() {
        assert_eq!(
            safe_dist_path("assets/app.js"),
            Some(PathBuf::from("assets/app.js"))
        );
        assert_eq!(
            safe_dist_path("index.html"),
            Some(PathBuf::from("index.html"))
        );
        for raw in [
            "/etc/passwd",
            "../secret",
            "assets/../../etc/passwd",
            "./index.html",
            "",
            "assets/\0app.js",
        ] {
            assert_eq!(safe_dist_path(raw), None, "{raw:?}");
        }
    }

    #[tokio::test]
    async fn catchall_rejects_encoded_absolute_paths() {
        for raw in [
            "/%2Fetc%2Fpasswd",
            "/%2e%2e/%2e%2e/etc/passwd",
            "/.%2Fetc%2Fpasswd",
        ] {
            let uri: axum::http::Uri = raw.parse().unwrap();
            assert_eq!(
                serve_catchall(uri).await.status(),
                StatusCode::NOT_FOUND,
                "{raw}"
            );
        }
    }

    #[test]
    fn parses_single_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=900-2000", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=-2000", 1000), Some((0, 999)));
        assert_eq!(parse_byte_range("bytes=1000-", 1000), None);
        assert_eq!(parse_byte_range("bytes=0-1,3-4", 1000), None);
        assert_eq!(parse_byte_range("items=0-1", 1000), None);
        assert_eq!(parse_byte_range("bytes=-0", 1000), None);
    }

    #[test]
    fn external_detail_value_is_stamped_and_labelled() {
        let value = json!({
            "title": "Uji",
            "cover": "https://wurmz.net/cover.jpg",
            "desc": "Sinopsis",
            "genres": ["Action"],
            "chapters": [
                {
                    "num": 2.0,
                    "url": "https://wurmz.net/detail/manhwa/uji/chapter/2",
                    "label": "Ch. 2",
                    "date": "2 hari lalu"
                },
                {
                    "num": 1.0,
                    "url": "https://wurmz.net/detail/manhwa/uji/chapter/1",
                    "label": "Ch. 1",
                    "date": "9 hari lalu"
                }
            ],
            "metadata": {
                "Tipe:": "Manhwa",
                "_chapter_count": 2,
                "_latest_chapter_date": "2 hari lalu"
            },
            "source": "wurmz",
            "sourceLabel": "Wurmz",
            "externalUrl": "https://wurmz.net/detail/manhwa/uji"
        });

        let detail =
            external_detail_from_value("wurmz~manhwa/uji", &value).expect("detail lengkap");
        assert_eq!(detail.source, "wurmz");
        assert_eq!(detail.source_label, "Wurmz");
        assert_eq!(detail.external_url, "https://wurmz.net/detail/manhwa/uji");
        let checked = detail
            .metadata
            .get("_last_updated")
            .and_then(|raw| raw.parse::<u64>().ok())
            .expect("waktu cek tersimpan");
        assert!(checked > 0);
        assert!(
            detail
                .metadata
                .get("_latest_chapter_at")
                .and_then(|raw| raw.parse::<u64>().ok())
                .is_some_and(|latest| latest < checked)
        );
        assert!(!freshness::refresh_due(&detail, freshness::now()));
    }

    #[test]
    fn cgbum_latest_date_survives_stamping() {
        let value = json!({
            "title": "Uji CGBUM",
            "cover": "",
            "desc": "",
            "genres": [],
            "chapters": [
                {"num": 18.0, "url": "https://cgbum.com/baca/uji/chapter/18", "label": "Ch. 18", "date": ""}
            ],
            "metadata": {
                "Tipe:": "Manhwa",
                "_chapter_count": 18,
                "_source": "cgbum",
                "_latest_chapter_date": "7 bulan lalu"
            },
            "source": "cgbum",
            "sourceLabel": "CGBUM",
            "externalUrl": "https://cgbum.com/komik/uji"
        });

        let detail = external_detail_from_value("cgbum~uji", &value).expect("detail lengkap");
        assert_eq!(
            detail
                .metadata
                .get("_latest_chapter_date")
                .map(String::as_str),
            Some("7 bulan lalu")
        );
        assert!(
            detail
                .metadata
                .get("_latest_chapter_at")
                .and_then(|raw| raw.parse::<u64>().ok())
                .is_some()
        );
        assert!(!freshness::refresh_due(&detail, freshness::now()));
    }

    #[test]
    fn incomplete_external_detail_is_not_persisted() {
        let minimal = json!({
            "chapters": [{"num": 1.0, "url": "", "label": "Ch. 1", "date": ""}],
            "metadata": {"Tipe:": "Manhwa", "_source": "cgbum"}
        });
        assert!(external_detail_from_value("cgbum~uji", &minimal).is_none());

        let empty = json!({"chapters": [], "metadata": {"_chapter_count": "1"}});
        assert!(external_detail_from_value("cgbum~uji", &empty).is_none());
    }

    #[test]
    fn chapter_url_lookup_ignores_trailing_slash_and_host_case() {
        assert_eq!(
            normalized_chapter_url("HTTPS://CGBUM.COM/baca/uji/chapter/40/?utm_source=x"),
            normalized_chapter_url("https://cgbum.com/baca/uji/chapter/40")
        );
        assert_ne!(
            normalized_chapter_url("https://cgbum.com/baca/uji/chapter/40"),
            normalized_chapter_url("https://cgbum.com/baca/uji/chapter/41")
        );
    }

    #[test]
    fn tall_offline_images_are_split_into_paintable_tiles() {
        let dir = std::env::temp_dir().join(format!(
            "toonamora-tile-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let small = image::RgbImage::from_pixel(30, 600, image::Rgb([220, 30, 30]));
        small.save(dir.join("001.jpg")).unwrap();
        let tall = image::RgbImage::from_pixel(30, 5000, image::Rgb([30, 30, 220]));
        tall.save(dir.join("002.jpg")).unwrap();

        let files = vec!["001.jpg".to_string(), "002.jpg".to_string()];
        let manifest = build_offline_tile_manifest(&dir, &files).expect("manifest potongan");
        assert_eq!(manifest.pages[0].tiles.len(), 0);
        assert_eq!(manifest.pages[0].height, 600);

        let tall_page = &manifest.pages[1];
        assert_eq!(tall_page.width, 30);
        assert_eq!(tall_page.height, 5000);
        assert!(tall_page.tiles.len() >= 3);
        assert_eq!(
            tall_page.tiles.iter().map(|tile| tile.height).sum::<u32>(),
            5000
        );

        for tile in &tall_page.tiles {
            let path = dir
                .join(super::OFFLINE_TILE_DIR)
                .join("002")
                .join(&tile.file);
            let (width, height) = image::image_dimensions(path).expect("ukuran potongan");
            assert_eq!(width, 30);
            assert_eq!(height, tile.height);
        }

        let reused = read_offline_tile_manifest(&dir, &files).expect("manifest dipakai ulang");
        assert_eq!(reused.pages[1].tiles.len(), tall_page.tiles.len());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupported_offline_image_stays_whole_without_blocking_other_tiles() {
        let dir = std::env::temp_dir().join(format!(
            "toonamora-tile-skip-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(dir.join("001.avif"), b"bukan gambar yang dikenal").unwrap();
        let tall = image::RgbImage::from_pixel(30, 4500, image::Rgb([20, 150, 40]));
        tall.save(dir.join("002.jpg")).unwrap();

        let files = vec!["001.avif".to_string(), "002.jpg".to_string()];
        let manifest = build_offline_tile_manifest(&dir, &files).expect("manifest potongan");
        assert_eq!(manifest.pages[0].width, 0);
        assert_eq!(manifest.pages[0].tiles.len(), 0);
        assert_eq!(manifest.pages[1].height, 4500);
        assert!(manifest.pages[1].tiles.len() >= 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_thumbnail_uses_middle_page() {
        let root = std::env::temp_dir().join(format!(
            "toonamora-thumb-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let dir = root.join("manga").join("chapter-1-abcd1234");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir).unwrap();
        for index in 1..=5 {
            std::fs::write(dir.join(format!("{index:03}.jpg")), b"x").unwrap();
        }
        std::fs::create_dir(dir.join(".tiles")).unwrap();
        std::fs::write(dir.join(".tiles").join("001.jpg"), b"x").unwrap();

        let item = db::OfflineDownload {
            chapter_url: "https://example.test/manga/chapter-1/".to_string(),
            manga_slug: "manga".to_string(),
            manga_title: "Manga".to_string(),
            chapter_title: "Chapter 1".to_string(),
            cover: "https://example.test/cover.jpg".to_string(),
            page_count: 5,
            dir,
            created_at: String::new(),
        };
        let value = offline_json(&item);
        assert_eq!(
            value["thumbnail"].as_str(),
            Some("/api/offline_image?manga_slug=manga&chapter_slug=chapter-1-abcd1234&filename=003.jpg")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
