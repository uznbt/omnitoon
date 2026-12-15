use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html};
use serde_json::Value;

use crate::external::{
    ADULT_GENRES, CGBUM_BASE, RE_AUTHOR, RE_CGBUM_BACA, RE_CGBUM_DESC_TAIL, RE_WURMZ_TITLE_CLEAN,
    WURMZ_BASE, abs, attr, capitalize, dedupe, selector, text_of, to_num,
};
use crate::models::Chapter;

static RE_WURMZ_URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^https://wurmz\.net/detail/([^/]+)/([^/?#]+)/?$").expect("regex Wurmz")
});
static RE_CGBUM_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^https://cgbum\.com/komik/([^/?#]+)/?$").expect("regex CGBUM"));
static RE_KOMIKU_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^https://komiku\.org/manga/([^/?#]+)/?$").expect("regex Komiku"));

/// Satu baris katalog Wurmz/CGBUM siap disimpan ke `web_manga_detail`.
#[derive(Clone, Debug, Default)]
pub struct SyncRow {
    pub source: String,
    pub slug: String,
    pub title: String,
    pub cover: String,
    pub desc: String,
    pub genres: Vec<String>,
    pub chapters: Vec<Chapter>,
    pub metadata: BTreeMap<String, String>,
    pub external_url: String,
    pub is_adult: bool,
}

fn epoch_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn sort_chapters(chapters: &mut [Chapter]) {
    chapters.sort_by(|left, right| right.num.partial_cmp(&left.num).unwrap_or(Ordering::Equal));
}

fn absolute(base: &str, href: &str) -> String {
    if href.is_empty() {
        String::new()
    } else {
        abs(base, href)
    }
}

fn wurmz_chapter_label(link: ElementRef<'_>, fallback: String) -> String {
    let mut label = link
        .select(&selector(".ch-num"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    if label.is_empty() {
        label = text_of(link);
    }
    if label.is_empty() { fallback } else { label }
}

fn cgbum_chapter_label(link: ElementRef<'_>, fallback: String) -> String {
    let label = text_of(link);
    if label.is_empty() { fallback } else { label }
}

fn series_node<'a>(series: &'a Value, key: &str) -> Option<&'a Value> {
    series.as_object()?.get(key)
}

fn series_text(series: &Value, key: &str) -> String {
    series_node(series, key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn cgbum_series_json(document: &Html) -> Value {
    for script in document.select(&selector("script[type=\"application/ld+json\"]")) {
        let raw: String = script.text().collect();
        let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let candidates: Vec<&Value> = match &payload {
            Value::Array(items) => items.iter().collect(),
            other => vec![other],
        };
        for candidate in candidates {
            let Some(object) = candidate.as_object() else {
                continue;
            };
            let is_series = match object.get("@type") {
                Some(Value::String(node_type)) => node_type == "ComicSeries",
                Some(Value::Array(types)) => types
                    .iter()
                    .any(|node_type| node_type.as_str() == Some("ComicSeries")),
                _ => false,
            };
            if is_series {
                return candidate.clone();
            }
        }
    }
    Value::Object(serde_json::Map::new())
}

fn episode_count(series: &Value) -> i64 {
    match series_node(series, "numberOfEpisodes") {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn is_adult_genre(genre: &str) -> bool {
    let genre = genre.to_lowercase();
    ADULT_GENRES.contains(&genre.as_str())
}

/// Parse halaman detail Wurmz. Hasilnya mengikuti baris yang ditulis skrip
/// sync lama: slug `wurmz~<tipe>/<slug>`, metadata `_external_url`, dan
/// `_latest_chapter_date`.
pub fn parse_wurmz(url: &str, html: &str) -> Result<SyncRow, String> {
    let captures = RE_WURMZ_URL
        .captures(url)
        .ok_or_else(|| format!("URL Wurmz tidak dikenal: {url}"))?;
    let type_slug = captures.get(1).map(|value| value.as_str()).unwrap_or("");
    let source_slug = captures.get(2).map(|value| value.as_str()).unwrap_or("");
    let full_source_slug = format!("{type_slug}/{source_slug}");
    let slug = format!("wurmz~{full_source_slug}");
    let external_url = format!("{WURMZ_BASE}/detail/{full_source_slug}");

    let document = Html::parse_document(html);
    let article = document
        .select(&selector("article"))
        .next()
        .or_else(|| document.select(&selector("body")).next())
        .unwrap_or_else(|| document.root_element());

    let title = document
        .select(&selector("h1"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| source_slug.replace('-', " "));
    let title = RE_WURMZ_TITLE_CLEAN.replace(&title, "").trim().to_string();

    let cover = article
        .select(&selector("img"))
        .next()
        .map(|image| absolute(&format!("{WURMZ_BASE}/"), &attr(image, "src")))
        .unwrap_or_default();

    let item_type = document
        .select(&selector(".type-badge"))
        .next()
        .map(text_of)
        .filter(|value| !value.is_empty())
        .map(|value| capitalize(&value))
        .unwrap_or_else(|| capitalize(type_slug));
    let status = document
        .select(&selector(".status-badge"))
        .next()
        .map(text_of)
        .unwrap_or_default();

    let genres = dedupe(
        article
            .select(&selector("a[href^='/genre/']"))
            .map(text_of)
            .filter(|value| !value.is_empty())
            .collect(),
    );

    let mut desc = String::new();
    if let Some(heading) = document
        .select(&selector("h2, h3"))
        .find(|node| text_of(*node).to_lowercase().contains("sinopsis"))
    {
        let mut sibling = heading.next_sibling();
        while let Some(node) = sibling {
            let next = node.next_sibling();
            if let Some(element) = ElementRef::wrap(node) {
                if element.value().name() == "p" {
                    desc = text_of(element);
                    break;
                }
            }
            sibling = next;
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
    for paragraph in article.select(&selector("p")) {
        let text = text_of(paragraph);
        if let Some(captures) = RE_AUTHOR.captures(&text) {
            author = captures
                .get(1)
                .map(|value| value.as_str().trim().to_string())
                .unwrap_or_default();
            if author == "-" || author == "-?" {
                author.clear();
            }
            break;
        }
    }

    let chapter_pattern = Regex::new(&format!(
        r"^/detail/{}/chapter/([^/?#]+)/?$",
        regex::escape(&full_source_slug)
    ))
    .map_err(|err| err.to_string())?;
    let mut chapters = Vec::new();
    let mut seen = HashSet::new();
    for link in document.select(&selector("a[href]")) {
        let href = attr(link, "href");
        let Some(captures) = chapter_pattern.captures(&href) else {
            continue;
        };
        let chapter_id = captures.get(1).map(|value| value.as_str()).unwrap_or("");
        if chapter_id.is_empty() || !seen.insert(chapter_id.to_string()) {
            continue;
        }
        let label = wurmz_chapter_label(link, format!("Chapter {chapter_id}"));
        let date = link
            .select(&selector(".ch-time"))
            .next()
            .map(text_of)
            .unwrap_or_default();
        chapters.push(Chapter {
            num: to_num(chapter_id),
            url: absolute(&format!("{WURMZ_BASE}/"), &href),
            label,
            date,
        });
    }
    sort_chapters(&mut chapters);

    let mut metadata = BTreeMap::new();
    metadata.insert("Tipe:".to_string(), item_type);
    metadata.insert("Status:".to_string(), status);
    metadata.insert("Author:".to_string(), author);
    metadata.insert("Genre:".to_string(), genres.join(", "));
    metadata.insert("_source".to_string(), "wurmz".to_string());
    metadata.insert("_chapter_count".to_string(), chapters.len().to_string());
    metadata.insert(
        "_latest_chapter".to_string(),
        chapters
            .first()
            .map(|chapter| chapter.label.clone())
            .unwrap_or_default(),
    );
    metadata.insert(
        "_latest_chapter_date".to_string(),
        chapters
            .first()
            .map(|chapter| chapter.date.clone())
            .unwrap_or_default(),
    );
    metadata.insert("_external_url".to_string(), external_url.clone());
    metadata.insert("_last_updated".to_string(), epoch_seconds().to_string());

    Ok(SyncRow {
        source: "wurmz".to_string(),
        slug,
        title,
        cover,
        desc,
        genres,
        chapters,
        metadata,
        external_url,
        is_adult: false,
    })
}

/// Parse halaman detail CGBUM, termasuk JSON-LD `ComicSeries` dan grid chapter.
pub fn parse_cgbum(url: &str, html: &str) -> Result<SyncRow, String> {
    let captures = RE_CGBUM_URL
        .captures(url)
        .ok_or_else(|| format!("URL CGBUM tidak dikenal: {url}"))?;
    let source_slug = captures.get(1).map(|value| value.as_str()).unwrap_or("");
    let slug = format!("cgbum~{source_slug}");
    let external_url = format!("{CGBUM_BASE}/komik/{source_slug}");

    let document = Html::parse_document(html);
    let series = cgbum_series_json(&document);

    let title = document
        .select(&selector("h1"))
        .next()
        .map(text_of)
        .filter(|title| !title.is_empty())
        .or_else(|| {
            let name = series_text(&series, "name");
            if name.is_empty() { None } else { Some(name) }
        })
        .unwrap_or_else(|| source_slug.to_string());
    let title = RE_WURMZ_TITLE_CLEAN.replace(&title, "").trim().to_string();

    let mut cover = document
        .select(&selector("img[alt^=\"Cover \"]"))
        .next()
        .map(|image| absolute(&format!("{CGBUM_BASE}/"), &attr(image, "src")))
        .unwrap_or_default();
    if cover.is_empty() {
        cover = series_text(&series, "image");
    }

    let item_type = document
        .select(&selector(".badge-type-text"))
        .next()
        .map(text_of)
        .filter(|value| !value.is_empty())
        .map(|value| capitalize(&value))
        .unwrap_or_else(|| "Manga".to_string());
    let status = document
        .select(&selector(".badge-status"))
        .next()
        .map(text_of)
        .unwrap_or_default();

    let mut genres = dedupe(
        document
            .select(&selector(".genre-pill"))
            .map(text_of)
            .filter(|value| !value.is_empty())
            .collect(),
    );
    if genres.is_empty() {
        if let Some(Value::Array(values)) = series_node(&series, "genre") {
            genres = dedupe(
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .collect(),
            );
        }
    }
    let body = document.select(&selector("body")).next();
    let (body_genres, body_adult) = body
        .map(|body| {
            (
                attr(body, "data-comic-genres"),
                attr(body, "data-comic-adult") == "1",
            )
        })
        .unwrap_or_default();
    if genres.is_empty() {
        genres = dedupe(
            body_genres
                .split('|')
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .collect(),
        );
    }

    let mut desc = document
        .select(&selector(".synopsis-content"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    desc = RE_CGBUM_DESC_TAIL.replace(&desc, "").trim().to_string();
    if desc.is_empty() {
        desc = RE_CGBUM_BACA
            .replace(&series_text(&series, "description"), "")
            .trim()
            .to_string();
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
        if let Some(Value::Object(object)) = series_node(&series, "author") {
            author = object
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }

    let badges = document
        .select(&selector(".comic-cover-badges"))
        .next()
        .map(text_of)
        .unwrap_or_default()
        .to_lowercase();
    let is_adult =
        body_adult || badges.contains("18+") || genres.iter().any(|genre| is_adult_genre(genre));
    if is_adult && !genres.iter().any(|genre| genre.to_lowercase() == "adult") {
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
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
        }
        if chapter_id.is_empty() || !seen.insert(chapter_id.clone()) {
            continue;
        }
        let mut sort_value = attr(link, "data-chapter-sort");
        if sort_value.is_empty() {
            sort_value = chapter_id.clone();
        }
        let label = cgbum_chapter_label(link, format!("Ch. {chapter_id}"));
        chapters.push(Chapter {
            num: to_num(&sort_value),
            url: absolute(&format!("{CGBUM_BASE}/"), &href),
            label,
            date: String::new(),
        });
    }
    sort_chapters(&mut chapters);

    let series_episodes = episode_count(&series);
    let mut metadata = BTreeMap::new();
    metadata.insert("Tipe:".to_string(), item_type);
    metadata.insert("Status:".to_string(), status);
    metadata.insert("Author:".to_string(), author);
    metadata.insert("Genre:".to_string(), genres.join(", "));
    metadata.insert(
        "Rating:".to_string(),
        if is_adult { "18+" } else { "" }.to_string(),
    );
    metadata.insert("_source".to_string(), "cgbum".to_string());
    metadata.insert(
        "_chapter_count".to_string(),
        if series_episodes > 0 {
            series_episodes
        } else {
            chapters.len() as i64
        }
        .to_string(),
    );
    metadata.insert(
        "_latest_chapter".to_string(),
        chapters
            .first()
            .map(|chapter| chapter.label.clone())
            .unwrap_or_default(),
    );
    metadata.insert("_external_url".to_string(), external_url.clone());
    metadata.insert("_last_updated".to_string(), epoch_seconds().to_string());

    Ok(SyncRow {
        source: "cgbum".to_string(),
        slug,
        title,
        cover,
        desc,
        genres,
        chapters,
        metadata,
        external_url,
        is_adult,
    })
}

/// Parse halaman detail Komiku memakai parser yang sama dengan jalur API,
/// lalu bungkus sebagai baris sync supaya skrip bisa memperbarui katalog
/// secara massal tanpa membuka server.
pub fn parse_komiku(url: &str, html: &str) -> Result<SyncRow, String> {
    let captures = RE_KOMIKU_URL
        .captures(url)
        .ok_or_else(|| format!("URL Komiku tidak dikenal: {url}"))?;
    let slug = captures
        .get(1)
        .map(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    if slug.is_empty() {
        return Err(format!("slug Komiku kosong: {url}"));
    }

    let mut detail = crate::komiku::parse_detail(html, &slug);
    crate::freshness::stamp_fetched(&mut detail, crate::freshness::now());
    detail
        .metadata
        .insert("_source".to_string(), "komiku".to_string());

    Ok(SyncRow {
        source: "komiku".to_string(),
        slug,
        title: detail.title,
        cover: detail.cover,
        desc: detail.desc,
        genres: detail.genres,
        chapters: detail.chapters,
        metadata: detail.metadata,
        external_url: String::new(),
        is_adult: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_komiku_detail() {
        let html = r#"
        <html><body>
          <h1><span>Komik <span>Judul Komiku</span></span></h1>
          <ul class="genre"><li>Action</li><li>Fantasy</li></ul>
          <table class="inftable">
            <tr><td>Judul:</td><td>Judul Komiku</td></tr>
            <tr><td>Status:</td><td>Ongoing</td></tr>
          </table>
          <table id="Daftar_Chapter">
            <tr><th class="judulseries">Chapter</th><th class="tanggalseries">Tanggal</th></tr>
            <tr>
              <td class="judulseries"><a href="/judul-komiku-chapter-2/">Chapter 2</a></td>
              <td class="tanggalseries">15/12/2026</td>
            </tr>
            <tr>
              <td class="judulseries"><a href="/judul-komiku-chapter-1/">Chapter 1</a></td>
              <td class="tanggalseries">14/12/2026</td>
            </tr>
          </table>
        </body></html>
        "#;
        let row =
            parse_komiku("https://komiku.org/manga/judul-komiku/", html).expect("komiku");
        assert_eq!(row.source, "komiku");
        assert_eq!(row.slug, "judul-komiku");
        assert_eq!(row.title, "Judul Komiku");
        assert_eq!(row.genres, vec!["Action", "Fantasy"]);
        assert_eq!(row.chapters.len(), 2);
        assert_eq!(row.chapters[0].num, 2.0);
        assert_eq!(row.chapters[0].date, "15/12/2026");
        assert_eq!(
            row.metadata.get("_chapter_count").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            row.metadata.get("_latest_chapter_date").map(String::as_str),
            Some("15/12/2026")
        );
    }

    #[test]
    fn parses_wurmz_detail() {
        let html = r#"
        <html><body><article>
          <h1>Solo Leveling Bahasa Indonesia</h1>
          <img src="/covers/solo.jpg">
          <span class="type-badge">manhwa</span>
          <span class="status-badge">Ongoing</span>
          <a href="/genre/action/">Action</a>
          <h2>Sinopsis</h2><p>Ringkasan cerita.</p>
          <p>Oleh Penulis Hebat ·</p>
          <a href="/detail/manhwa/solo-leveling/chapter/9/">
            <span class="ch-num">Chapter 9</span>
          </a>
          <a href="/detail/manhwa/solo-leveling/chapter/10/">
            <span class="ch-num">Chapter 10</span>
            <span class="ch-time">01/02/2024</span>
          </a>
        </article></body></html>
        "#;
        let row =
            parse_wurmz("https://wurmz.net/detail/manhwa/solo-leveling", html).expect("wurmz");
        assert_eq!(row.slug, "wurmz~manhwa/solo-leveling");
        assert_eq!(row.title, "Solo Leveling");
        assert_eq!(row.cover, "https://wurmz.net/covers/solo.jpg");
        assert_eq!(row.genres, vec!["Action"]);
        assert_eq!(row.chapters.len(), 2);
        assert_eq!(row.chapters[0].num, 10.0);
        assert_eq!(row.chapters[0].date, "01/02/2024");
        assert_eq!(
            row.metadata.get("_external_url").map(String::as_str),
            Some("https://wurmz.net/detail/manhwa/solo-leveling")
        );
        assert_eq!(
            row.metadata.get("_chapter_count").map(String::as_str),
            Some("2")
        );
    }

    #[test]
    fn parses_cgbum_detail() {
        let html = r#"
        <html><body data-comic-adult="1" data-comic-genres="Action|Adult">
          <script type="application/ld+json">
            {"@type":"ComicSeries","name":"Judul CGBUM","numberOfEpisodes":2,
             "author":{"name":"Penulis"},"genre":["Action","Adult"]}
          </script>
          <h1>Judul CGBUM</h1>
          <img alt="Cover utama" src="/cover.jpg">
          <span class="badge-type-text">manhwa</span>
          <span class="badge-status">Ongoing</span>
          <div class="synopsis-content">Sinopsis CGBUM ~ CGBUM</div>
          <a class="ch-grid-item" href="/baca/judul/chapter/1/" data-chapter="1"
             data-chapter-sort="1">Ch. 1</a>
          <a class="ch-grid-item" href="/baca/judul/chapter/2/" data-chapter="2"
             data-chapter-sort="2">Ch. 2</a>
        </body></html>
        "#;
        let row = parse_cgbum("https://cgbum.com/komik/judul", html).expect("cgbum");
        assert_eq!(row.slug, "cgbum~judul");
        assert_eq!(row.title, "Judul CGBUM");
        assert_eq!(row.cover, "https://cgbum.com/cover.jpg");
        assert_eq!(row.desc, "Sinopsis CGBUM");
        assert!(row.is_adult);
        assert!(
            row.genres
                .iter()
                .any(|genre| genre.eq_ignore_ascii_case("adult"))
        );
        assert_eq!(row.chapters.len(), 2);
        assert_eq!(row.chapters[0].num, 2.0);
        assert_eq!(
            row.metadata.get("_chapter_count").map(String::as_str),
            Some("2")
        );
    }
}
