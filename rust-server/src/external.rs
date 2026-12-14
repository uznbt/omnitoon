use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::state::{self, state};

pub const WURMZ_BASE: &str = "https://wurmz.net";
pub const CGBUM_BASE: &str = "https://cgbum.com";
pub const WURMZ_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36";
pub(crate) const CGBUM_UA: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Mobile Safari/537.36";
pub(crate) const ADULT_GENRES: &[&str] = &[
    "adult",
    "mature",
    "smut",
    "ecchi",
    "hentai",
    "18+",
    "yaoi",
    "yuri",
    "doujinshi",
];
const EXTERNAL_GENRE_TTL: u64 = 1800;
const EXTERNAL_HOME_TTL: u64 = 1800;

static RE_WURMZ_DETAIL_LINK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/detail/([^/]+)/([^/?#]+)/?$").unwrap());
pub(crate) static RE_WURMZ_TITLE_CLEAN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s+Bahasa Indonesia\s*$").unwrap());
pub(crate) static RE_AUTHOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)Oleh\s*(.*?)\s*·").unwrap());
static RE_WURMZ_UPDATED: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:diperbarui|updated)\s+(.+)$").unwrap());
static RE_IMAGE_FALLBACK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)https://[^"'\s<>]+\.(?:jpg|jpeg|png|webp)(?:\?[^"'\s<>]*)?"#).unwrap()
});
static RE_CGBUM_PATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/baca/([^/]+)/chapter/([^/?#]+)/?$").unwrap());
static RE_READER_CONFIG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)window\.__READER_ACCESS\s*=\s*(\{.*?\});").unwrap());
pub(crate) static RE_CGBUM_DESC_TAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*~\s*CGBUM\s*$").unwrap());
pub(crate) static RE_CGBUM_BACA: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*Baca komik indones.*$").unwrap());

pub(crate) fn selector(query: &str) -> Selector {
    Selector::parse(query).expect("valid selector")
}

pub(crate) fn text_of(element: ElementRef<'_>) -> String {
    element
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn attr(element: ElementRef<'_>, name: &str) -> String {
    element.value().attr(name).unwrap_or("").trim().to_string()
}

fn first_attr(element: ElementRef<'_>, names: &[&str]) -> String {
    for name in names {
        let value = attr(element, name);
        if !value.is_empty() {
            return value;
        }
    }
    String::new()
}

pub(crate) fn abs(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    Url::parse(base)
        .and_then(|url| url.join(href))
        .map(|url| url.to_string())
        .unwrap_or_else(|_| href.to_string())
}

pub(crate) fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}

pub(crate) fn to_num(value: &str) -> f64 {
    static RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+(?:\.\d+)?)").unwrap());
    RE.captures(value)
        .and_then(|captures| captures.get(1))
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .unwrap_or(0.0)
}

pub(crate) fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub fn is_challenge(text: &str) -> bool {
    let sample: String = text
        .chars()
        .take(4000)
        .collect::<String>()
        .to_ascii_lowercase();
    sample.contains("just a moment")
        || sample.contains("cf-chl")
        || sample.contains("challenge-platform")
}

async fn get_text(
    url: &str,
    user_agent: &str,
    referer: Option<&str>,
    timeout_secs: u64,
) -> Result<String, String> {
    let mut request = state()
        .client
        .get(url)
        .header("User-Agent", user_agent)
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "id-ID,id;q=0.9,en;q=0.8")
        .timeout(Duration::from_secs(timeout_secs));
    if let Some(referer) = referer {
        request = request.header("Referer", referer);
    }
    let response = request.send().await.map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Upstream returned {}", response.status()));
    }
    response.text().await.map_err(|err| err.to_string())
}

fn wurmz_slug(source_slug: &str) -> String {
    format!("wurmz~{}", source_slug.replace('/', "~"))
}

fn wurmz_source_slug(slug: &str) -> String {
    slug.trim_start_matches("wurmz~").replace('~', "/")
}

fn cgbum_slug(source_slug: &str) -> String {
    format!("cgbum~{source_slug}")
}

fn cgbum_source_slug(slug: &str) -> String {
    slug.trim_start_matches("cgbum~").to_string()
}

fn wurmz_item(article: ElementRef<'_>) -> Option<Value> {
    let link = article.select(&selector("a[href^=\"/detail/\"]")).next()?;
    let href = attr(link, "href");
    let captures = RE_WURMZ_DETAIL_LINK.captures(&href)?;
    let source_slug = format!(
        "{}/{}",
        captures.get(1)?.as_str(),
        captures.get(2)?.as_str()
    );
    let title = article
        .select(&selector("h2.comic-title"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .or_else(|| {
            article
                .select(&selector("img"))
                .next()
                .map(|image| attr(image, "alt"))
        })
        .unwrap_or_default();
    let chapter = article
        .select(&selector(".ch-num"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let item_type = article
        .select(&selector(".type-badge"))
        .next()
        .map(|node| text_of(node).to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| source_slug.split('/').next().unwrap_or("manga").to_string());
    let detail_url = abs(&format!("{WURMZ_BASE}/"), &href);
    let cover = article
        .select(&selector("img"))
        .next()
        .map(|image| abs(&format!("{WURMZ_BASE}/"), &attr(image, "src")))
        .unwrap_or_default();
    Some(json!({
        "url": detail_url,
        "title": title,
        "cover": cover,
        "slug": wurmz_slug(&source_slug),
        "type": item_type,
        "desc": "",
        "chapter": chapter,
        "time": article.select(&selector(".ch-time")).next().map(text_of).unwrap_or_default(),
        "source": "wurmz",
        "sourceLabel": "Wurmz",
        "external_url": detail_url,
        "is_adult": false,
    }))
}

pub async fn wurmz_search(query: &str, page: i64) -> Vec<Value> {
    if page != 1 || query.trim().is_empty() {
        return Vec::new();
    }
    let url = format!("{WURMZ_BASE}/search?q={}", urlencoding::encode(query));
    let Ok(html) = get_text(&url, WURMZ_UA, None, 12).await else {
        return Vec::new();
    };
    let document = Html::parse_document(&html);
    document
        .select(&selector("article.comic-card"))
        .filter_map(wurmz_item)
        .take(24)
        .collect()
}

pub async fn wurmz_home_sections() -> Vec<Value> {
    let Ok(html) = get_text(&format!("{WURMZ_BASE}/"), WURMZ_UA, None, 15).await else {
        return Vec::new();
    };
    let document = Html::parse_document(&html);
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for article in document.select(&selector("article.comic-card")) {
        let Some(item) = wurmz_item(article) else {
            continue;
        };
        let slug = item
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if seen.insert(slug) {
            items.push(item);
        }
        if items.len() >= 18 {
            break;
        }
    }
    if items.is_empty() {
        return Vec::new();
    }
    vec![json!({
        "title": "Wurmz Terbaru",
        "mangas": items,
        "externalUrl": format!("{WURMZ_BASE}/"),
        "source": "wurmz",
    })]
}

pub async fn wurmz_detail(slug: &str) -> Result<Value, String> {
    if let Some(cached) = state::cache_get(&state().wurmz_details, slug, Duration::from_secs(600)) {
        return Ok(cached);
    }
    let source_slug = wurmz_source_slug(slug);
    if !RE_WURMZ_DETAIL_LINK.is_match(&format!("/detail/{source_slug}")) {
        return Err("Invalid Wurmz slug".to_string());
    }
    let url = format!("{WURMZ_BASE}/detail/{source_slug}");
    let html = get_text(&url, WURMZ_UA, Some(&format!("{WURMZ_BASE}/")), 15).await?;
    let document = Html::parse_document(&html);
    let article = document
        .select(&selector("article"))
        .next()
        .unwrap_or_else(|| {
            document
                .select(&selector("body"))
                .next()
                .expect("body element")
        });
    let title = article
        .select(&selector("h1"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| {
            source_slug
                .split('/')
                .next_back()
                .unwrap_or("")
                .replace('-', " ")
        });
    let title = RE_WURMZ_TITLE_CLEAN.replace(&title, "").trim().to_string();
    let cover = article
        .select(&selector("img"))
        .next()
        .map(|image| abs(&format!("{WURMZ_BASE}/"), &attr(image, "src")))
        .unwrap_or_default();
    let item_type = article
        .select(&selector(".type-badge"))
        .next()
        .map(text_of)
        .filter(|value| !value.is_empty())
        .map(|value| {
            let mut chars = value.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| source_slug.split('/').next().unwrap_or("manga").to_string());
    let status = article
        .select(&selector(".status-badge"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let genres: Vec<String> = dedupe(
        article
            .select(&selector("a[href^='/genre/']"))
            .map(text_of)
            .collect(),
    );

    let mut desc = String::new();
    if let Some(heading) = document
        .select(&selector("h2, h3"))
        .find(|node| text_of(*node).to_ascii_lowercase().contains("sinopsis"))
    {
        let mut sibling = heading.next_sibling();
        while let Some(node) = sibling {
            if let Some(element) = ElementRef::wrap(node) {
                if element.value().name() == "p" {
                    desc = text_of(element);
                    break;
                }
            }
            sibling = node.next_sibling();
        }
    }
    if desc.is_empty() {
        if let Some(paragraph) = document
            .select(&selector("p.text-sm.text-muted.leading-relaxed"))
            .next()
        {
            desc = text_of(paragraph);
        }
    }

    let mut author = String::new();
    let mut updated = String::new();
    // Baris "Oleh … · Diperbarui …" bukan <p> pertama di artikel; di atasnya
    // ada judul alternatif. Cari paragraf yang memang memuat penanda itu.
    if let Some(paragraph) = article.select(&selector("p")).find(|node| {
        let text = text_of(*node).to_ascii_lowercase();
        text.contains("oleh") || text.contains("diperbarui") || text.contains("updated")
    }) {
        let text = text_of(paragraph);
        if let Some(captures) = RE_AUTHOR.captures(&text) {
            author = captures
                .get(1)
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            if author == "-" || author == "-?" {
                author.clear();
            }
        }
        if let Some(captures) = RE_WURMZ_UPDATED.captures(&text) {
            updated = captures
                .get(1)
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
        }
    }

    let chapter_pattern = Regex::new(&format!(
        r"^/detail/{}/chapter/([^/?#]+)/?$",
        regex::escape(&source_slug)
    ))
    .map_err(|err| err.to_string())?;
    let mut chapters = Vec::new();
    let mut seen = HashSet::new();
    for link in document.select(&selector("a[href]")) {
        let href = attr(link, "href");
        let Some(captures) = chapter_pattern.captures(&href) else {
            continue;
        };
        let chapter_id = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        if chapter_id.is_empty() || !seen.insert(chapter_id.to_string()) {
            continue;
        }
        let mut label = link
            .select(&selector(".ch-num"))
            .next()
            .map(text_of)
            .unwrap_or_else(|| text_of(link));
        if label.is_empty() {
            label = format!("Chapter {chapter_id}");
        }
        chapters.push(json!({
            "num": to_num(chapter_id),
            "url": abs(&format!("{WURMZ_BASE}/"), &href),
            "label": label,
            "date": link.select(&selector(".ch-time")).next().map(text_of).unwrap_or_default(),
        }));
    }
    chapters.sort_by(|a, b| {
        b.get("num")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&a.get("num").and_then(Value::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Daftar chapter Wurmz memakai `.chap-cell` tanpa jam. Tanggal update
    // terakhir hanya ada di baris "Diperbarui …" dekat judul, jadi pakai itu
    // ketika chapter tidak membawa tanggal sendiri.
    let latest_chapter_date = chapters
        .first()
        .and_then(|chapter| chapter.get("date"))
        .and_then(Value::as_str)
        .filter(|date| !date.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| updated.clone());
    let metadata = json!({
        "Tipe:": item_type,
        "Status:": status,
        "Author:": author,
        "Genre:": genres.join(", "),
        "_source": "wurmz",
        "_chapter_count": chapters.len().to_string(),
        "_latest_chapter": chapters.first().and_then(|chapter| chapter.get("label")).and_then(Value::as_str).unwrap_or(""),
        "_latest_chapter_date": latest_chapter_date,
        "_series_updated": updated,
    });

    let value = json!({
        "title": title,
        "cover": cover,
        "desc": desc,
        "genres": genres,
        "chapters": chapters,
        "metadata": metadata,
        "source": "wurmz",
        "sourceLabel": "Wurmz",
        "externalUrl": format!("{WURMZ_BASE}/detail/{source_slug}"),
        "readerExternal": false,
        "is_adult": false,
    });
    state::cache_put(&state().wurmz_details, slug.to_string(), value.clone());
    Ok(value)
}

pub async fn wurmz_chapter(url: &str) -> Result<Value, String> {
    let parsed = Url::parse(url).map_err(|err| err.to_string())?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if !matches!(host.as_str(), "wurmz.net" | "www.wurmz.net")
        || !parsed.path().starts_with("/detail/")
    {
        return Err("Invalid Wurmz chapter URL".to_string());
    }
    if let Some(cached) = state::cache_get(&state().wurmz_chapters, url, Duration::from_secs(300)) {
        return Ok(cached);
    }
    let html = get_text(url, WURMZ_UA, Some(&format!("{WURMZ_BASE}/")), 15).await?;
    let document = Html::parse_document(&html);
    let title = document
        .select(&selector("title"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let title = Regex::new(r"(?i)^Baca\s+")
        .ok()
        .map(|re| re.replace(&title, "").to_string())
        .unwrap_or(title);
    let title = Regex::new(r"(?i)\s*\|\s*Wurmz\s*$")
        .ok()
        .map(|re| re.replace(&title, "").to_string())
        .unwrap_or(title);
    let title = RE_WURMZ_TITLE_CLEAN.replace(&title, "").trim().to_string();

    let mut pages: Vec<String> = Vec::new();
    for image in document
        .select(&selector(".reader-page img, img.reader-image"))
        .collect::<Vec<_>>()
    {
        let source = first_attr(
            image,
            &["src", "data-src", "data-lazy-src", "data-original"],
        );
        if source.is_empty() || source.starts_with("data:") {
            continue;
        }
        let source = abs(url, &source);
        if (source.starts_with("http://") || source.starts_with("https://"))
            && !pages.iter().any(|page| page == &source)
        {
            pages.push(source);
        }
    }
    if pages.is_empty() {
        pages = dedupe(
            RE_IMAGE_FALLBACK
                .find_iter(&html)
                .map(|m| m.as_str().to_string())
                .collect(),
        );
    }
    let value = json!({
        "title": if title.is_empty() { "Chapter".to_string() } else { title },
        "pages": pages,
    });
    state::cache_put(&state().wurmz_chapters, url.to_string(), value.clone());
    Ok(value)
}

fn cgbum_item(article: ElementRef<'_>) -> Option<Value> {
    let link = article
        .select(&selector("a.comic-card-cover"))
        .next()
        .or_else(|| article.select(&selector("a[href*=\"/komik/\"]")).next())?;
    let href = attr(link, "href");
    let Some((_, tail)) = href.split_once("/komik/") else {
        return None;
    };
    let source_slug = tail.split(['/', '?', '#']).next().unwrap_or("").to_string();
    if source_slug.is_empty() {
        return None;
    }
    let slug = cgbum_slug(&source_slug);
    let title = article
        .select(&selector(".comic-card-title"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .or_else(|| {
            article
                .select(&selector("img"))
                .next()
                .map(|image| attr(image, "alt"))
        })
        .unwrap_or_default();
    let genres: Vec<String> = dedupe(
        attr(article, "data-genres")
            .split('|')
            .map(|genre| genre.trim().to_string())
            .filter(|genre| !genre.is_empty())
            .collect(),
    );
    let badges = text_of(article).to_ascii_lowercase();
    let is_adult = badges.contains("18+")
        || genres
            .iter()
            .any(|genre| ADULT_GENRES.contains(&genre.to_ascii_lowercase().as_str()));
    let mut db_genres = genres.clone();
    if is_adult
        && !db_genres
            .iter()
            .any(|genre| genre.eq_ignore_ascii_case("adult"))
    {
        db_genres.push("adult".to_string());
    }
    let chapter = article
        .select(&selector(".comic-card-chapter a"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let item_type = article
        .select(&selector(".badge-type-text"))
        .next()
        .map(|node| text_of(node).to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "manga".to_string());
    let external_url = abs(&format!("{CGBUM_BASE}/"), &href);
    let value = json!({
        "url": external_url,
        "title": title,
        "cover": article.select(&selector("img")).next().map(|image| abs(&format!("{CGBUM_BASE}/"), &attr(image, "src"))).unwrap_or_default(),
        "slug": slug,
        "type": item_type,
        "desc": "",
        "chapter": chapter,
        "time": article.select(&selector(".ch-time")).next().map(text_of).unwrap_or_default(),
        "db_genres": db_genres,
        "source": "cgbum",
        "sourceLabel": "CGBUM",
        "external_url": external_url,
        "is_adult": is_adult,
    });
    state()
        .cgbum_items
        .lock()
        .unwrap()
        .insert(slug, value.clone());
    Some(value)
}

pub async fn cgbum_search(query: &str, page: i64) -> Vec<Value> {
    if page != 1 || query.trim().is_empty() {
        return Vec::new();
    }
    let url = format!(
        "{CGBUM_BASE}/search-suggest.php?q={}",
        urlencoding::encode(query)
    );
    let response = match state()
        .cgbum_client
        .get(&url)
        .header("Accept", "application/json")
        .header("Referer", format!("{CGBUM_BASE}/"))
        .timeout(Duration::from_secs(12))
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => response,
        _ => return Vec::new(),
    };
    let rows: Value = match response.json().await {
        Ok(rows) => rows,
        Err(_) => return Vec::new(),
    };
    let Some(rows) = rows.as_array() else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for row in rows {
        let source_slug = row
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if source_slug.is_empty() {
            continue;
        }
        let slug = cgbum_slug(&source_slug);
        let genres: Vec<String> = dedupe(
            row.get("genres")
                .and_then(Value::as_array)
                .map(|genres| {
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|genre| genre.trim().to_string())
                        .filter(|genre| !genre.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
        );
        let is_adult = row
            .get("is_adult")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut db_genres = genres.clone();
        if is_adult
            && !db_genres
                .iter()
                .any(|genre| genre.eq_ignore_ascii_case("adult"))
        {
            db_genres.push("adult".to_string());
        }
        let mut chapter = row
            .get("chapter")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !chapter.is_empty() && !chapter.to_ascii_lowercase().starts_with("ch") {
            chapter = format!("Ch. {chapter}");
        }
        let external_url = row
            .get("url")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{CGBUM_BASE}/komik/{source_slug}"));
        let value = json!({
            "url": external_url,
            "title": row.get("title").and_then(Value::as_str).unwrap_or(&source_slug),
            "cover": row.get("cover").and_then(Value::as_str).unwrap_or(""),
            "slug": slug,
            "type": row.get("type").and_then(Value::as_str).unwrap_or("manga").to_ascii_lowercase(),
            "desc": "",
            "chapter": chapter,
            "db_genres": db_genres,
            "source": "cgbum",
            "sourceLabel": "CGBUM",
            "external_url": external_url,
            "is_adult": is_adult,
        });
        state()
            .cgbum_items
            .lock()
            .unwrap()
            .insert(slug, value.clone());
        results.push(value);
    }
    results
}

pub async fn cgbum_home_sections() -> Vec<Value> {
    let Ok(html) = get_text(
        &format!("{CGBUM_BASE}/"),
        CGBUM_UA,
        Some(&format!("{CGBUM_BASE}/")),
        15,
    )
    .await
    else {
        return Vec::new();
    };
    let document = Html::parse_document(&html);
    let grid = document.select(&selector("div.comic-grid")).next();
    let Some(grid) = grid else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for article in grid.select(&selector("article.comic-card")) {
        let Some(item) = cgbum_item(article) else {
            continue;
        };
        let slug = item
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if seen.insert(slug) {
            items.push(item);
        }
        if items.len() >= 18 {
            break;
        }
    }
    if items.is_empty() {
        return Vec::new();
    }
    vec![json!({
        "title": "CGBUM Terbaru",
        "mangas": items,
        "externalUrl": format!("{CGBUM_BASE}/last-update?type=normal"),
        "source": "cgbum",
    })]
}

fn cgbum_minimal_detail(slug: &str, fallback: Option<Value>) -> Value {
    let source_slug = cgbum_source_slug(slug);
    let fallback = fallback.unwrap_or_else(|| json!({}));
    let mut genres: Vec<String> = fallback
        .get("db_genres")
        .and_then(Value::as_array)
        .map(|genres| {
            genres
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let is_adult = fallback
        .get("is_adult")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if is_adult
        && !genres
            .iter()
            .any(|genre| genre.eq_ignore_ascii_case("adult"))
    {
        genres.push("adult".to_string());
    }
    let chapter_label = fallback
        .get("chapter")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut chapters = Vec::new();
    if let Some(captures) = Regex::new(r"(\d+(?:[.-]\d+)?)")
        .ok()
        .and_then(|re| re.captures(&chapter_label))
    {
        if let Some(chapter_id) = captures.get(1).map(|m| m.as_str()) {
            chapters.push(json!({
                "num": to_num(chapter_id),
                "url": format!("{CGBUM_BASE}/baca/{source_slug}/chapter/{chapter_id}"),
                "label": if chapter_label.is_empty() { format!("Ch. {chapter_id}") } else { chapter_label.clone() },
                "date": "",
            }));
        }
    }
    let title = fallback
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            source_slug
                .replace('-', " ")
                .split_whitespace()
                .map(|word| {
                    let mut chars = word.chars();
                    chars
                        .next()
                        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ")
        });
    json!({
        "title": title,
        "cover": fallback.get("cover").and_then(Value::as_str).unwrap_or(""),
        "desc": fallback.get("desc").and_then(Value::as_str).filter(|desc| !desc.is_empty()).unwrap_or("Detail lengkap dan chapter tersedia di CGBUM."),
        "genres": genres,
        "chapters": chapters,
        "metadata": {
            "Tipe:": capitalize(fallback.get("type").and_then(Value::as_str).unwrap_or("manga")),
            "Genre:": genres.join(", "),
            "Rating:": if is_adult { "18+" } else { "" },
            "_source": "cgbum",
        },
        "source": "cgbum",
        "sourceLabel": "CGBUM",
        "externalUrl": fallback.get("external_url").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("{CGBUM_BASE}/komik/{source_slug}")),
        "readerExternal": false,
        "is_adult": is_adult,
    })
}

pub async fn cgbum_detail(slug: &str) -> Result<Value, String> {
    if let Some(cached) = state::cache_get(&state().cgbum_details, slug, Duration::from_secs(600)) {
        return Ok(cached);
    }
    let source_slug = cgbum_source_slug(slug);
    if source_slug.is_empty()
        || !source_slug.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        return Err("Invalid CGBUM slug".to_string());
    }
    let fallback = state().cgbum_items.lock().unwrap().get(slug).cloned();

    let html = match get_text(
        &format!("{CGBUM_BASE}/komik/{source_slug}"),
        CGBUM_UA,
        Some(&format!("{CGBUM_BASE}/")),
        15,
    )
    .await
    {
        Ok(html) if !is_challenge(&html) => html,
        _ => {
            let value = cgbum_minimal_detail(slug, fallback);
            state::cache_put(&state().cgbum_details, slug.to_string(), value.clone());
            return Ok(value);
        }
    };

    let document = Html::parse_document(&html);
    let mut series = serde_json::Map::new();
    for script in document.select(&selector("script[type=\"application/ld+json\"]")) {
        let raw: String = script.text().collect();
        let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let candidates = match payload {
            Value::Array(items) => items,
            value => vec![value],
        };
        for candidate in candidates {
            if candidate.get("@type").and_then(Value::as_str) == Some("ComicSeries") {
                if let Some(object) = candidate.as_object() {
                    series = object.clone();
                }
                break;
            }
        }
        if !series.is_empty() {
            break;
        }
    }

    let title = document
        .select(&selector("h1"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .or_else(|| {
            series
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| source_slug.clone());
    let title = RE_WURMZ_TITLE_CLEAN.replace(&title, "").trim().to_string();
    let cover = document
        .select(&selector("img[alt^=\"Cover \"]"))
        .next()
        .map(|image| abs(&format!("{CGBUM_BASE}/"), &attr(image, "src")))
        .or_else(|| {
            series
                .get("image")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    let item_type = document
        .select(&selector(".badge-type-text"))
        .next()
        .map(text_of)
        .filter(|value| !value.is_empty())
        .map(|value| {
            let mut chars = value.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .or_else(|| {
            fallback
                .as_ref()
                .and_then(|item| item.get("type"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Manga".to_string());
    let status = document
        .select(&selector(".badge-status"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let mut genres: Vec<String> = dedupe(
        document
            .select(&selector(".genre-pill"))
            .map(text_of)
            .collect(),
    );
    if genres.is_empty() {
        genres = dedupe(
            series
                .get("genre")
                .and_then(Value::as_array)
                .map(|genres| {
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        );
    }
    if genres.is_empty() {
        if let Some(fallback) = &fallback {
            genres = fallback
                .get("db_genres")
                .and_then(Value::as_array)
                .map(|genres| {
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
        }
    }
    let mut desc = document
        .select(&selector(".synopsis-content"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    desc = RE_CGBUM_DESC_TAIL.replace(&desc, "").trim().to_string();
    if desc.is_empty() {
        desc = series
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                fallback
                    .as_ref()
                    .and_then(|item| item.get("desc"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        desc = RE_CGBUM_BACA.replace(&desc, "").trim().to_string();
    }
    let mut author = String::new();
    for row in document.select(&selector(".meta-row")) {
        let label = row
            .select(&selector(".meta-label"))
            .next()
            .map(text_of)
            .unwrap_or_default();
        let value = row
            .select(&selector(".meta-value"))
            .next()
            .map(text_of)
            .unwrap_or_default();
        if label.eq_ignore_ascii_case("author") && !value.is_empty() {
            author = if value == "-" || value == "-?" {
                String::new()
            } else {
                value
            };
            break;
        }
    }
    if author.is_empty() {
        if let Some(Value::Object(author_data)) = series.get("author") {
            author = author_data
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
    }
    let body = document.select(&selector("body")).next();
    let body_adult = body
        .map(|body| attr(body, "data-comic-adult") == "1")
        .unwrap_or(false);
    if genres.is_empty() {
        if let Some(body) = body {
            genres = dedupe(
                attr(body, "data-comic-genres")
                    .split('|')
                    .map(|genre| genre.trim().to_string())
                    .filter(|genre| !genre.is_empty())
                    .collect(),
            );
        }
    }
    let badges = document
        .select(&selector(".comic-cover-badges"))
        .next()
        .map(text_of)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_adult = body_adult
        || badges.contains("18+")
        || genres
            .iter()
            .any(|genre| ADULT_GENRES.contains(&genre.to_ascii_lowercase().as_str()))
        || fallback
            .as_ref()
            .and_then(|item| item.get("is_adult"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    if is_adult
        && !genres
            .iter()
            .any(|genre| genre.eq_ignore_ascii_case("adult"))
    {
        genres.push("adult".to_string());
    }

    let mut chapters = Vec::new();
    let mut seen = HashSet::new();
    for link in document.select(&selector("a.ch-grid-item")) {
        let href = attr(link, "href");
        if !href.contains("/baca/") {
            continue;
        }
        let mut chapter_id = attr(link, "data-chapter");
        if chapter_id.is_empty() {
            chapter_id = href
                .trim_end_matches('/')
                .split('/')
                .next_back()
                .unwrap_or("")
                .to_string();
        }
        if chapter_id.is_empty() || !seen.insert(chapter_id.clone()) {
            continue;
        }
        let label = text_of(link);
        chapters.push(json!({
            "num": to_num(&{
                let sort = attr(link, "data-chapter-sort");
                if sort.is_empty() { chapter_id.clone() } else { sort }
            }),
            "url": abs(&format!("{CGBUM_BASE}/"), &href),
            "label": if label.is_empty() { format!("Ch. {chapter_id}") } else { label },
            "date": "",
        }));
    }
    chapters.sort_by(|a, b| {
        b.get("num")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&a.get("num").and_then(Value::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if chapters.is_empty() {
        if let Some(fallback) = fallback.clone() {
            if let Some(items) = cgbum_minimal_detail(slug, Some(fallback))
                .get("chapters")
                .and_then(Value::as_array)
                .cloned()
            {
                chapters = items;
            }
        }
    }

    let latest_chapter_date = document
        .select(&selector(".chapter-last-info"))
        .next()
        .map(text_of)
        .map(|text| {
            text.rsplit_once('(')
                .and_then(|(_, rest)| {
                    rest.split_once(')')
                        .map(|(inner, _)| inner.trim().to_string())
                })
                .filter(|inner| !inner.is_empty())
                .unwrap_or(text)
        })
        .unwrap_or_default();
    let metadata = json!({
        "Tipe:": item_type,
        "Status:": status,
        "Author:": author,
        "Genre:": genres.join(", "),
        "Rating:": if is_adult { "18+" } else { "" },
        "_source": "cgbum",
        "_chapter_count": series.get("numberOfEpisodes").and_then(Value::as_u64).map(|value| value as usize).unwrap_or(chapters.len()).to_string(),
        "_latest_chapter": chapters.first().and_then(|chapter| chapter.get("label")).and_then(Value::as_str).unwrap_or(""),
        "_latest_chapter_date": latest_chapter_date,
    });
    let value = json!({
        "title": title,
        "cover": cover,
        "desc": desc,
        "genres": genres,
        "chapters": chapters,
        "metadata": metadata,
        "source": "cgbum",
        "sourceLabel": "CGBUM",
        "externalUrl": format!("{CGBUM_BASE}/komik/{source_slug}"),
        "readerExternal": false,
        "is_adult": is_adult,
    });
    state::cache_put(&state().cgbum_details, slug.to_string(), value.clone());
    Ok(value)
}

fn solve_pow(seed: &str, difficulty: i64) -> Option<String> {
    if !(0..=32).contains(&difficulty) {
        return None;
    }
    if difficulty == 0 {
        return Some("0".to_string());
    }
    let shift = (32 - difficulty) as u32;
    for nonce in 0..2_000_000u64 {
        let mut hasher = Sha256::new();
        hasher.update(seed.as_bytes());
        hasher.update(nonce.to_string().as_bytes());
        let digest = hasher.finalize();
        let value = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
        if (value >> shift) == 0 {
            return Some(nonce.to_string());
        }
    }
    None
}

async fn cgbum_access_post(
    referer: &str,
    sid: &str,
    page_token: &str,
    extra: Option<Value>,
) -> Result<Value, String> {
    let mut payload = serde_json::Map::new();
    payload.insert("sid".to_string(), Value::String(sid.to_string()));
    payload.insert("page".to_string(), Value::String(page_token.to_string()));
    payload.insert("token".to_string(), Value::String(String::new()));
    if let Some(Value::Object(extra)) = extra {
        for (key, value) in extra {
            payload.insert(key, value);
        }
    }
    let response = state()
        .cgbum_client
        .post(format!("{CGBUM_BASE}/reader-access.php"))
        .json(&Value::Object(payload))
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", CGBUM_BASE)
        .header("Referer", referer)
        .header("X-Reader-Access", "1")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if response.status().as_u16() == 429 {
        return Err("CGBUM rate limit".to_string());
    }
    if !response.status().is_success() {
        return Err(format!("CGBUM access returned {}", response.status()));
    }
    response.json().await.map_err(|err| err.to_string())
}

/// Decode the encrypted `resources` payload returned by `/reader-access.php`.
///
/// CGBUM serves decoy images in `images`; the real pages live in `resources`
/// as `2.<url-safe base64>`, XOR-encrypted with the 32 bytes encoded by the
/// last 64 hex characters of the page token.
fn cgbum_resource_images(resources: &str, page_token: &str) -> Option<Vec<String>> {
    use base64::Engine as _;

    let signature = page_token.get(page_token.len().checked_sub(64)?..)?;
    if !signature.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let payload = resources.strip_prefix("2.")?;
    let mut encoded = payload.replace('-', "+").replace('_', "/");
    while encoded.len() % 4 != 0 {
        encoded.push('=');
    }
    let encrypted = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .ok()?;
    let key: Vec<u8> = (0..32)
        .map(|index| u8::from_str_radix(&signature[index * 2..index * 2 + 2], 16).ok())
        .collect::<Option<_>>()?;
    let decoded: Vec<u8> = encrypted
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ key[index % 32])
        .collect();
    let packed: Value = serde_json::from_slice(&decoded).ok()?;
    let packed = packed.as_array().filter(|items| items.len() == 3)?;
    if packed[2].as_str()? != signature {
        return None;
    }
    let urls = packed[0].as_array()?;
    let entries = packed[1].as_array().filter(|items| !items.is_empty())?;
    let mut images = Vec::with_capacity(entries.len());
    for entry in entries {
        let entry = entry.as_array().filter(|items| items.len() == 2)?;
        let index = usize::try_from(entry[0].as_u64()?).ok()?;
        let base = urls.get(index)?.as_str()?;
        let suffix = entry[1].as_str()?;
        let image = format!("{base}{suffix}");
        if image.starts_with("http://") || image.starts_with("https://") {
            images.push(image);
        } else {
            return None;
        }
    }
    Some(images)
}

async fn cgbum_page_html(url: &str, source_slug: &str) -> Result<String, String> {
    let response = state()
        .cgbum_client
        .get(url)
        .header("Referer", format!("{CGBUM_BASE}/komik/{source_slug}"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("CGBUM reader returned {}", response.status()));
    }
    let page = response.text().await.map_err(|err| err.to_string())?;
    if is_challenge(&page) {
        return Err("CGBUM challenge".to_string());
    }
    Ok(page)
}

/// Return the real pages from an access response, or `None` when the payload
/// cannot be unlocked. `images` is intentionally ignored; CGBUM fills it with
/// watermark decoys, so treating it as a fallback would serve fake pages.
fn cgbum_unlocked_pages(data: &Value, page_token: &str) -> Option<Vec<String>> {
    data.get("resources")
        .and_then(Value::as_str)
        .and_then(|resources| cgbum_resource_images(resources, page_token))
        .filter(|pages| !pages.is_empty())
}

/// Fetch a chapter page and unlock its real `resources` pages.
///
/// The `images` field is deliberately not used as a fallback: CGBUM fills it
/// with "Baca di CGBUM" decoys whenever the real payload cannot be read. A
/// short retry with a fresh page token recovers most transient failures.
async fn cgbum_resource_pages(
    url: &str,
    source_slug: &str,
) -> Result<(String, Vec<String>), String> {
    let mut last_error = "Gambar CGBUM kosong".to_string();
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(450)).await;
        }
        let page = cgbum_page_html(url, source_slug).await?;
        let config = RE_READER_CONFIG
            .captures(&page)
            .and_then(|captures| captures.get(1))
            .map(|m| m.as_str())
            .ok_or_else(|| "CGBUM reader config tidak ditemukan".to_string())?;
        let config: Value = serde_json::from_str(config)
            .map_err(|_| "CGBUM reader config tidak valid".to_string())?;
        let page_token = config
            .get("page")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| "CGBUM page token tidak ditemukan".to_string())?
            .to_string();
        let sid = {
            use rand::RngCore;
            let mut bytes = [0u8; 24];
            rand::rng().fill_bytes(&mut bytes);
            hex::encode(bytes)
        };

        let mut data = cgbum_access_post(url, &sid, &page_token, None).await?;
        if let Some(challenge) = data.get("challenge").filter(|value| !value.is_null()) {
            let seed = challenge
                .get("seed")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ticket = challenge
                .get("ticket")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if seed.is_empty() || ticket.is_empty() {
                return Err("CGBUM challenge tidak valid".to_string());
            }
            let difficulty = challenge
                .get("difficulty")
                .and_then(Value::as_i64)
                .unwrap_or(12);
            let Some(nonce) = tokio::task::spawn_blocking(move || solve_pow(&seed, difficulty))
                .await
                .map_err(|err| err.to_string())?
            else {
                return Err("CGBUM proof-of-work timeout".to_string());
            };
            data = cgbum_access_post(
                url,
                &sid,
                &page_token,
                Some(json!({"ticket": ticket, "nonce": nonce})),
            )
            .await?;
            if data
                .get("challenge")
                .filter(|value| !value.is_null())
                .is_some()
            {
                return Err("CGBUM challenge gagal".to_string());
            }
        }

        let resources = data.get("resources").and_then(Value::as_str);
        if let Some(pages) = cgbum_unlocked_pages(&data, &page_token) {
            return Ok((page, pages));
        }
        let images = data
            .get("images")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        eprintln!(
            "[CGBUM] resources gagal attempt={} prefix={:?} images={} url={url}",
            attempt + 1,
            resources.map(|value| value.get(..2).unwrap_or("")),
            images
        );
        last_error = format!(
            "CGBUM resources tidak terbaca (prefix={:?}, images={})",
            resources.map(|value| value.get(..2).unwrap_or("")),
            images
        );
    }
    Err(last_error)
}

pub async fn cgbum_chapter(url: &str) -> Result<Value, String> {
    let parsed = Url::parse(url).map_err(|err| err.to_string())?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if !matches!(host.as_str(), "cgbum.com" | "www.cgbum.com") {
        return Err("Invalid CGBUM chapter URL".to_string());
    }
    let Some(captures) = RE_CGBUM_PATH.captures(parsed.path()) else {
        return Err("Invalid CGBUM chapter URL".to_string());
    };
    let source_slug = captures.get(1).map(|m| m.as_str()).unwrap_or("");
    let chapter_id = captures.get(2).map(|m| m.as_str()).unwrap_or("");
    let url = url.trim_end_matches('/').to_string();
    if let Some(cached) = state::cache_get(&state().cgbum_chapters, &url, Duration::from_secs(3600))
    {
        return Ok(cached);
    }

    let (page, pages) = cgbum_resource_pages(&url, source_slug).await?;
    let mut pages = dedupe(pages);
    if pages.is_empty() {
        return Err("Gambar CGBUM kosong".to_string());
    }
    pages.truncate(300);

    let document = Html::parse_document(&page);
    let reader_title = document
        .select(&selector(".reader-title"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    let chapter_label = document
        .select(&selector(".reader-chapter"))
        .next()
        .map(text_of)
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| format!("Chapter {chapter_id}"));
    let title = format!("{reader_title} {chapter_label}")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let value = json!({
        "title": if title.is_empty() { format!("Chapter {chapter_id}") } else { title },
        "pages": pages,
    });
    state::cache_put(&state().cgbum_chapters, url, value.clone());
    Ok(value)
}

fn genre_slug(genre_name: &str) -> String {
    crate::util::genre_slug(genre_name)
}

pub async fn wurmz_genre_items(genre_name: &str, limit: usize) -> Vec<Value> {
    let slug = genre_slug(genre_name);
    if slug.is_empty() {
        return Vec::new();
    }
    let Ok(html) = get_text(&format!("{WURMZ_BASE}/genre/{slug}"), WURMZ_UA, None, 15).await else {
        return Vec::new();
    };
    let document = Html::parse_document(&html);
    document
        .select(&selector("article.comic-card"))
        .filter_map(wurmz_item)
        .take(limit)
        .collect()
}

pub async fn cgbum_genre_items(genre_name: &str, limit: usize) -> Vec<Value> {
    if genre_name.trim().is_empty() {
        return Vec::new();
    }
    let url = format!(
        "{CGBUM_BASE}/daftar-komik?genres[]={}",
        urlencoding::encode(genre_name)
    );
    let Ok(html) = get_text(&url, CGBUM_UA, Some(&format!("{CGBUM_BASE}/")), 15).await else {
        return Vec::new();
    };
    if is_challenge(&html) {
        return Vec::new();
    }
    let document = Html::parse_document(&html);
    document
        .select(&selector("article.comic-card"))
        .filter_map(cgbum_item)
        .take(limit)
        .collect()
}

async fn fetch_external_genre(genre_name: String) -> Vec<Value> {
    let wurmz_name = genre_name.clone();
    let cgbum_name = genre_name.clone();
    let (wurmz, cgbum) = tokio::join!(
        wurmz_genre_items(&wurmz_name, 8),
        cgbum_genre_items(&cgbum_name, 8)
    );
    let mut items = wurmz;
    items.extend(cgbum);
    items
}

fn refresh_external_genre(genre_name: String) {
    let key = genre_slug(&genre_name);
    if key.is_empty() {
        return;
    }
    {
        let mut refreshing = state().external_genre_refreshing.lock().unwrap();
        if !refreshing.insert(key.clone()) {
            return;
        }
    }
    tokio::spawn(async move {
        let items = fetch_external_genre(genre_name).await;
        state()
            .external_genres
            .lock()
            .unwrap()
            .insert(key.clone(), (Instant::now(), items));
        state()
            .external_genre_refreshing
            .lock()
            .unwrap()
            .remove(&key);
    });
}

pub async fn get_external_genre_items(genre_name: &str, _limit: usize) -> Vec<Value> {
    let key = genre_slug(genre_name);
    if key.is_empty() {
        return Vec::new();
    }
    let mut cached: Option<Vec<Value>> = None;
    {
        let cache = state().external_genres.lock().unwrap();
        if let Some((stamp, items)) = cache.get(&key) {
            if stamp.elapsed().as_secs() < EXTERNAL_GENRE_TTL {
                return items.clone();
            }
            cached = Some(items.clone());
        }
    }
    refresh_external_genre(genre_name.to_string());
    cached.unwrap_or_default()
}

pub fn warm_external_genre_cache(genre_names: Vec<String>, _limit: usize) {
    for genre_name in genre_names {
        let key = genre_slug(&genre_name);
        if key.is_empty() {
            continue;
        }
        let fresh = {
            let cache = state().external_genres.lock().unwrap();
            cache
                .get(&key)
                .map(|(stamp, _)| stamp.elapsed().as_secs() < EXTERNAL_GENRE_TTL)
                .unwrap_or(false)
        };
        if fresh {
            continue;
        }
        refresh_external_genre(genre_name);
    }
}

pub async fn fetch_external_home_sections() -> Vec<Value> {
    let (wurmz, cgbum) = tokio::join!(wurmz_home_sections(), cgbum_home_sections());
    let mut sections = wurmz;
    sections.extend(cgbum);
    sections
}

/// Fetch and store external home sections synchronously. Used at startup so
/// the first `/api/home` request does not pay the scraper latency.
pub async fn warm_external_home_cache() {
    let sections = fetch_external_home_sections().await;
    *state().external_home_sections.lock().unwrap() = sections;
    *state().external_home_ts.lock().unwrap() = Some(Instant::now());
}

pub async fn get_external_home_sections() -> Vec<Value> {
    let (sections, fresh) = {
        let cached = state().external_home_sections.lock().unwrap().clone();
        let fresh = state()
            .external_home_ts
            .lock()
            .unwrap()
            .map(|stamp| stamp.elapsed().as_secs() < EXTERNAL_HOME_TTL)
            .unwrap_or(false);
        (cached, fresh)
    };
    if !fresh
        && !state()
            .external_home_refreshing
            .swap(true, Ordering::SeqCst)
    {
        tokio::spawn(async {
            let sections = fetch_external_home_sections().await;
            *state().external_home_sections.lock().unwrap() = sections;
            *state().external_home_ts.lock().unwrap() = Some(Instant::now());
            state()
                .external_home_refreshing
                .store(false, Ordering::SeqCst);
        });
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::{cgbum_resource_images, cgbum_unlocked_pages};
    use base64::Engine as _;
    use serde_json::{Value, json};

    const SIGNATURE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn encode_resources(urls: Value, entries: Value, signature: &str) -> String {
        let packed = json!([urls, entries, signature]);
        let plain = serde_json::to_vec(&packed).unwrap();
        let key: Vec<u8> = (0..32)
            .map(|index| u8::from_str_radix(&signature[index * 2..index * 2 + 2], 16).unwrap())
            .collect();
        let encrypted: Vec<u8> = plain
            .iter()
            .enumerate()
            .map(|(index, byte)| byte ^ key[index % 32])
            .collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        format!(
            "2.{}",
            encoded.replace('+', "-").replace('/', "_").trim_end_matches('=')
        )
    }

    #[test]
    fn decodes_resource_images() {
        let token = format!("header.payload.{SIGNATURE}");
        let resources = encode_resources(
            json!(["https://cdn.example/pages/"]),
            json!([[0, "0001.webp"], [0, "0002.webp"]]),
            SIGNATURE,
        );
        assert_eq!(
            cgbum_resource_images(&resources, &token).unwrap(),
            vec![
                "https://cdn.example/pages/0001.webp".to_string(),
                "https://cdn.example/pages/0002.webp".to_string(),
            ]
        );
    }

    #[test]
    fn rejects_signature_mismatch() {
        let token = format!("header.payload.{SIGNATURE}");
        let resources = encode_resources(
            json!(["https://cdn.example/pages/"]),
            json!([[0, "0001.webp"]]),
            &"f".repeat(64),
        );
        assert!(cgbum_resource_images(&resources, &token).is_none());
    }

    #[test]
    fn rejects_malformed_resources() {
        let token = format!("header.payload.{SIGNATURE}");
        assert!(cgbum_resource_images("1.abc", &token).is_none());
        assert!(cgbum_resource_images("2.", &token).is_none());
        assert!(cgbum_resource_images("2.abc", "short").is_none());
    }

    #[test]
    fn never_falls_back_to_decoy_images() {
        let data = json!({
            "images": [
                "https://cdn.example/pj/komik/0001-decoy.webp",
                "https://cdn.example/pj/komik/0002-decoy.webp"
            ],
            "resources": Value::Null,
        });
        assert!(cgbum_unlocked_pages(&data, "short").is_none());

        let data = json!({
            "images": ["https://cdn.example/pj/komik/0001-decoy.webp"],
            "resources": "2.not-base64",
        });
        assert!(cgbum_unlocked_pages(&data, "short").is_none());
    }
}
