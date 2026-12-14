use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::db;
use crate::state::state;
use crate::util::{self, UserFilters};

pub const SENSITIVE_GENRE_SLUGS: &[&str] = util::SENSITIVE_GENRE_SLUGS;
pub const GENRE_SECTION_SKIP_KEYWORDS: &[&str] = &[
    "terbaru",
    "hot",
    "rekomendasi",
    "populer",
    "pilihan",
    "update",
    "peringkat",
    "pustaka",
];
const SENSITIVE_KEYWORDS: &[&str] = &[
    "hentai",
    "doujinshi",
    "doujin",
    "ecchi",
    "smut",
    "adult",
    "gore",
    "yaoi",
    "yuri",
    "mature",
];
const GENRE_COUNT_TTL_SECONDS: u64 = 6 * 60 * 60;
const DB_GENRES_TTL_SECONDS: u64 = 60 * 60;

pub struct GenreSources {
    pub counts: HashMap<String, i64>,
    pub db_genres: Vec<String>,
}

pub fn external_only_genre(name: &str) -> Option<&'static str> {
    match util::normalize_genre_key(name).as_str() {
        "hentai" => Some("Hentai"),
        _ => None,
    }
}

pub fn display_name(slug: &str) -> String {
    util::genre_name_override(slug)
        .map(str::to_string)
        .unwrap_or_else(|| util::genre_display_name(slug))
}

/// Fetch the genre taxonomy from upstream. This is the only part that needs
/// the network; callers use it through [`refresh_genre_counts`] so a cold start
/// never blocks on it.
async fn fetch_genre_counts() -> HashMap<String, i64> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for page in 1..=10 {
        let url = format!("https://api.komiku.org/wp-json/wp/v2/genre?per_page=100&page={page}");
        let response = match state()
            .client
            .get(&url)
            .header("User-Agent", "Mozilla/5.0")
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => response,
            _ => break,
        };
        let data: Value = match response.json().await {
            Ok(data) => data,
            Err(_) => break,
        };
        let Some(items) = data.as_array() else {
            break;
        };
        if items.is_empty() {
            break;
        }
        for item in items {
            let slug = item
                .get("slug")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let count = item.get("count").and_then(Value::as_i64);
            if !slug.is_empty() {
                if let Some(count) = count {
                    counts.insert(slug, count);
                }
            }
        }
        if items.len() < 100 {
            break;
        }
    }
    counts
}

/// Refresh in the background. Single-flight so a burst of `/api/home`
/// requests cannot spawn several upstream scrapes.
fn refresh_genre_counts() {
    if state().genre_counts_refreshing.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async {
        let counts = fetch_genre_counts().await;
        if !counts.is_empty() {
            *state().genre_counts.lock().unwrap() = Some((counts.clone(), Instant::now()));
            let _ = db::write_genre_counts(&counts);
        }
        state()
            .genre_counts_refreshing
            .store(false, Ordering::SeqCst);
    });
}

/// Return the last known counts immediately. A stale snapshot is served while
/// a refresh runs in the background, and the persisted copy keeps the first
/// request after an app restart off the network entirely.
pub async fn genre_counts() -> HashMap<String, i64> {
    let cached = {
        let guard = state().genre_counts.lock().unwrap();
        guard.as_ref().map(|(counts, stamp)| {
            (
                counts.clone(),
                stamp.elapsed().as_secs() < GENRE_COUNT_TTL_SECONDS,
            )
        })
    };
    if let Some((counts, fresh)) = cached {
        if !fresh {
            refresh_genre_counts();
        }
        return counts;
    }

    if let Some((counts, age_minutes)) = db::read_genre_counts() {
        let age = Duration::from_secs_f64(age_minutes.max(0.0) * 60.0);
        let stamp = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        *state().genre_counts.lock().unwrap() = Some((counts.clone(), stamp));
        if age_minutes * 60.0 >= GENRE_COUNT_TTL_SECONDS as f64 {
            refresh_genre_counts();
        }
        return counts;
    }

    refresh_genre_counts();
    HashMap::new()
}

fn db_genres_cached() -> Vec<String> {
    {
        let guard = state().db_genres.lock().unwrap();
        if let Some((stamp, list)) = guard.as_ref() {
            if stamp.elapsed().as_secs() < DB_GENRES_TTL_SECONDS {
                return list.clone();
            }
        }
    }
    let list = db::all_db_genres();
    *state().db_genres.lock().unwrap() = Some((Instant::now(), list.clone()));
    list
}

/// Warm the catalog genre index before the first request arrives.
pub fn warm_db_genres() {
    let _ = db_genres_cached();
}

pub async fn genre_sources() -> GenreSources {
    GenreSources {
        counts: genre_counts().await,
        db_genres: db_genres_cached(),
    }
}

fn retain_allowed(list: &mut Vec<Value>, filters: &UserFilters) {
    list.retain(|manga| manga_allowed(manga, filters));
}

pub fn filter_manga_list(mangas: Vec<Value>, filters: &UserFilters) -> Vec<Value> {
    let mut list = mangas;
    db::enrich_manga_list(&mut list);
    retain_allowed(&mut list, filters);
    list
}

fn manga_allowed(manga: &Value, filters: &UserFilters) -> bool {
    if manga
        .get("is_adult")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && (filters.age < 18 || filters.blocked.iter().any(|g| g == "adult"))
    {
        return false;
    }

    let slug = manga
        .get("slug")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let title = manga
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    for keyword in SENSITIVE_KEYWORDS {
        if filters.blocked.iter().any(|g| g == keyword)
            && (slug.contains(keyword) || title.contains(keyword))
        {
            return false;
        }
    }

    if let Some(genres) = manga.get("db_genres").and_then(Value::as_array) {
        for genre in genres {
            let name = genre.as_str().unwrap_or("").trim().to_ascii_lowercase();
            if filters.blocked.iter().any(|g| *g == name) {
                return false;
            }
        }
    }

    if let Some(rating) = manga.get("rating").and_then(Value::as_str) {
        if let Some(required) = util::rating_required_age(rating) {
            if filters.age < required {
                return false;
            }
        }
    }

    true
}

pub fn shadow_desc(
    genres: &[String],
    metadata: &std::collections::BTreeMap<String, String>,
) -> String {
    let genre_main = genres
        .first()
        .map(|genre| genre.as_str())
        .unwrap_or("Manga");
    let pembaca = metadata
        .get("Pembaca:")
        .or_else(|| metadata.get("Pembaca"))
        .cloned()
        .unwrap_or_default();
    let mut views_str = String::new();
    if !pembaca.is_empty() {
        for line in pembaca.replace('\n', "|").split('|') {
            if !line.to_ascii_lowercase().contains("total") {
                continue;
            }
            let raw = line
                .to_ascii_lowercase()
                .replace("total:", "")
                .replace("x dibaca", "")
                .replace("views", "")
                .replace("view", "")
                .replace('.', "")
                .trim()
                .to_string();
            if let Ok(num) = raw.parse::<u64>() {
                if num >= 1_000_000 {
                    views_str = format!("{:.1}jt", num as f64 / 1_000_000.0).replace(".0jt", "jt");
                } else if num >= 1_000 {
                    views_str = format!("{}rb", num / 1_000);
                } else {
                    views_str = num.to_string();
                }
                break;
            }
        }
    }
    if !views_str.is_empty() {
        return format!("{genre_main} · {views_str} view");
    }
    let rating = metadata
        .get("Rating:")
        .or_else(|| metadata.get("Rating"))
        .cloned()
        .unwrap_or_else(|| "7".to_string());
    let value = rating
        .parse::<f64>()
        .map(|rating| (rating * 3.0) as i64)
        .unwrap_or(15);
    format!("{genre_main} · {value}rb view")
}

pub fn fill_genre_section_from_db(
    genre_name: &str,
    current_mangas: Vec<Value>,
    filters: &UserFilters,
    target_count: usize,
    exclude_slugs: &HashSet<String>,
) -> Vec<Value> {
    if current_mangas.len() >= target_count {
        return current_mangas;
    }

    let mut existing_slugs: HashSet<String> = current_mangas
        .iter()
        .filter_map(|manga| manga.get("slug").and_then(Value::as_str))
        .map(str::to_ascii_lowercase)
        .collect();
    for slug in exclude_slugs {
        existing_slugs.insert(slug.to_ascii_lowercase());
    }

    let genre_lower = genre_name.trim().to_ascii_lowercase();
    let spaced = genre_lower.replace('-', " ");
    let dashed = genre_lower.replace(' ', "-");
    let mut candidates: Vec<(String, Value)> = Vec::new();

    // New containers have a genre index, so only the newest matches are read
    // instead of parsing every catalog row for each rail. The limit only needs
    // to cover the blocked/adult rows that filtering may drop.
    let rows = match db::details_by_genre(genre_name, 24) {
        Some(rows) => rows,
        None => db::all_details()
            .into_iter()
            .map(|row| db::GenreRow {
                slug: row.slug,
                title: row.title,
                cover: row.cover,
                genres: row.genres,
                metadata: row.metadata,
            })
            .collect(),
    };

    for row in rows {
        let slug_lower = row.slug.to_ascii_lowercase();
        if existing_slugs.contains(&slug_lower) {
            continue;
        }
        let genres_lower: Vec<String> = row
            .genres
            .iter()
            .map(|genre| genre.to_ascii_lowercase().trim().to_string())
            .collect();
        if !genres_lower
            .iter()
            .any(|genre| *genre == genre_lower || *genre == spaced || *genre == dashed)
        {
            continue;
        }
        if util::is_manga_blocked(&row.genres, &row.metadata, filters).is_some() {
            continue;
        }

        let latest_chapter = row
            .metadata
            .get("_latest_chapter")
            .cloned()
            .unwrap_or_default();
        let date_str = row
            .metadata
            .get("_latest_chapter_date")
            .cloned()
            .unwrap_or_default();
        let formatted_date = if date_str.is_empty() {
            "0000-00-00".to_string()
        } else {
            let parts: Vec<&str> = date_str.split('/').collect();
            if parts.len() == 3 {
                format!("{}-{}-{}", parts[2], parts[1], parts[0])
            } else {
                "0000-00-00".to_string()
            }
        };
        let manga_type = row
            .metadata
            .get("Tipe:")
            .or_else(|| row.metadata.get("Tipe"))
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "manga".to_string());
        let value = json!({
            "url": format!("https://komiku.org/manga/{}/", row.slug),
            "title": row.title,
            "cover": row.cover,
            "slug": row.slug,
            "type": manga_type,
            "desc": shadow_desc(&row.genres, &row.metadata),
            "chapter": latest_chapter,
            "formatted_date": formatted_date,
        });
        candidates.push((formatted_date, value));
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let mut result = current_mangas;
    let needed = target_count.saturating_sub(result.len());
    result.extend(candidates.into_iter().take(needed).map(|(_, value)| value));
    result
}

fn db_genre_items(db_genres: &[String]) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for raw in db_genres {
        let key = util::normalize_genre_key(raw);
        if key.is_empty()
            || util::IGNORED_GENRE_SLUGS.contains(&key.as_str())
            || !seen.insert(key.clone())
        {
            continue;
        }
        let name = display_name(&key);
        result.push(json!({
            "slug": format!("genre/{key}"),
            "name": name,
            "cover": "",
        }));
    }
    result.sort_by(|a, b| {
        a.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(b.get("name").and_then(Value::as_str).unwrap_or(""))
    });
    result
}

pub fn genre_index_items(existing_items: &[Value], sources: &GenreSources) -> Vec<Value> {
    build_genre_index(existing_items, sources, true)
}

/// Same index, but without warming external genre caches. Used by pages that
/// must stay entirely on the local catalog.
pub fn genre_index_items_local(existing_items: &[Value], sources: &GenreSources) -> Vec<Value> {
    build_genre_index(existing_items, sources, false)
}

fn build_genre_index(
    existing_items: &[Value],
    sources: &GenreSources,
    warm_external: bool,
) -> Vec<Value> {
    let mut existing_by_key: HashMap<String, Value> = HashMap::new();
    for item in existing_items {
        let slug = item
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if slug.is_empty() || !util::is_indexable_genre(slug) {
            continue;
        }
        let key = util::normalize_genre_key(slug);
        if !key.is_empty() {
            existing_by_key.entry(key).or_insert_with(|| item.clone());
        }
    }

    let mut taxonomy: Vec<Value> = Vec::new();
    let mut taxonomy_keys: HashSet<String> = HashSet::new();
    let mut counts: Vec<(&String, &i64)> = sources.counts.iter().collect();
    counts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for (slug, count) in counts {
        if *count <= 0 || !util::is_indexable_genre(slug) {
            continue;
        }
        let canonical = util::normalize_genre_key(slug);
        if canonical.is_empty() || !taxonomy_keys.insert(canonical.clone()) {
            continue;
        }
        let base = existing_by_key
            .get(&canonical)
            .or_else(|| existing_by_key.get(slug));
        let base_slug = base
            .and_then(|item| item.get("slug"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let base_name = base
            .and_then(|item| item.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let cover = base
            .and_then(|item| item.get("cover"))
            .and_then(Value::as_str)
            .unwrap_or("");
        taxonomy.push(json!({
            "slug": if base_slug.is_empty() { format!("genre/{canonical}") } else { base_slug.to_string() },
            "name": if base_name.is_empty() { display_name(&canonical) } else { base_name.to_string() },
            "cover": cover,
            "count": count,
        }));
    }

    let manual = vec![
        json!({"slug": "other/berwarna", "name": "Berwarna", "cover": "https://komiku.org/asset/img/full-color.jpg"}),
        json!({"slug": "statusmanga/end", "name": "Tamat", "cover": "https://komiku.org/asset/img/Tamat.png"}),
    ];
    let leftovers: Vec<Value> = existing_by_key
        .iter()
        .filter(|(key, _)| !taxonomy_keys.contains(*key))
        .map(|(_, item)| item.clone())
        .collect();

    let mut ordered: Vec<Value> = Vec::new();
    ordered.extend(taxonomy.iter().take(10).cloned());
    ordered.extend(manual);
    ordered.extend(taxonomy.iter().skip(10).cloned());
    ordered.extend(leftovers);
    ordered.extend(db_genre_items(&sources.db_genres));

    let external_only = vec![json!({
        "slug": "genre/hentai",
        "name": "Hentai",
        "cover": "",
        "count": 0,
        "externalOnly": true,
    })];
    let external_names: Vec<String> = external_only
        .iter()
        .filter(|item| {
            let slug = item.get("slug").and_then(Value::as_str).unwrap_or("");
            !taxonomy_keys.contains(&util::normalize_genre_key(slug))
        })
        .map(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    ordered.extend(external_only);

    // Sensitive genres must stay discoverable for readers who explicitly
    // enabled them, even when the upstream taxonomy is unavailable.
    for sensitive in SENSITIVE_GENRE_SLUGS {
        ordered.push(json!({
            "slug": format!("genre/{sensitive}"),
            "name": display_name(sensitive),
            "cover": "",
        }));
    }

    let result = dedupe_genre_items(&ordered);
    if warm_external && !external_names.is_empty() {
        crate::external::warm_external_genre_cache(external_names, 24);
    }
    result
}

fn dedupe_genre_items(items: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in items {
        let slug = item
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if slug.is_empty() || name.is_empty() {
            continue;
        }
        let key = util::normalize_genre_key(slug);
        if key.is_empty() || util::IGNORED_GENRE_SLUGS.contains(&key.as_str()) || !seen.insert(key)
        {
            continue;
        }
        result.push(item.clone());
    }
    result
}

pub fn filter_genre_index_items(items: Vec<Value>, blocked: &[String]) -> Vec<Value> {
    if blocked.is_empty() {
        return items;
    }
    let mut blocked_keys: HashSet<String> = HashSet::new();
    for genre in blocked {
        let key = util::normalize_genre_key(genre);
        if !key.is_empty() {
            blocked_keys.insert(key);
        }
        let slug_key = util::genre_slug(genre);
        if !slug_key.is_empty() {
            blocked_keys.insert(slug_key);
        }
    }
    items
        .into_iter()
        .filter(|item| {
            let key =
                util::normalize_genre_key(item.get("slug").and_then(Value::as_str).unwrap_or(""));
            key.is_empty() || !blocked_keys.contains(&key)
        })
        .collect()
}

pub fn filter_home_sections(
    mut sections: Vec<Value>,
    filters: &UserFilters,
    sources: &GenreSources,
    enrich: bool,
) -> Vec<Value> {
    if enrich {
        db::enrich_sections(&mut sections);
    }
    let mut filtered_sections = Vec::new();
    let mut seen_in_genres: HashSet<String> = HashSet::new();

    for section in sections {
        let mut section = section;
        let Some(object) = section.as_object_mut() else {
            continue;
        };
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if object
            .get("isGenre")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let existing = object
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut items = genre_index_items(&existing, sources);
            for item in items.iter_mut() {
                let key = item
                    .get("slug")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .split('/')
                    .next_back()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if let Some(count) = sources.counts.get(&key) {
                    if *count > 0 {
                        if let Some(obj) = item.as_object_mut() {
                            obj.insert("count".to_string(), json!(count));
                        }
                    }
                }
            }
            object.insert(
                "items".to_string(),
                Value::Array(filter_genre_index_items(items, &filters.blocked)),
            );
        }

        let has_mangas = object.contains_key("mangas");
        if has_mangas {
            let mut mangas = object
                .get("mangas")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            retain_allowed(&mut mangas, filters);

            if title.starts_with("Komik ") {
                let genre_name = title[6..].trim().to_ascii_lowercase();
                let is_non_genre = GENRE_SECTION_SKIP_KEYWORDS
                    .iter()
                    .any(|keyword| genre_name.contains(keyword));
                if !is_non_genre {
                    let deduped: Vec<Value> = mangas
                        .into_iter()
                        .filter(|manga| {
                            manga
                                .get("slug")
                                .and_then(Value::as_str)
                                .map(|slug| !seen_in_genres.contains(slug))
                                .unwrap_or(true)
                        })
                        .collect();
                    mangas = fill_genre_section_from_db(
                        &genre_name,
                        deduped,
                        filters,
                        10,
                        &seen_in_genres,
                    );
                    for manga in &mangas {
                        if let Some(slug) = manga.get("slug").and_then(Value::as_str) {
                            seen_in_genres.insert(slug.to_string());
                        }
                    }
                    let genre_slug = genre_name.replace(' ', "-");
                    let live = sources
                        .counts
                        .get(&genre_slug)
                        .copied()
                        .filter(|count| *count > 0)
                        .unwrap_or_else(|| db::count_genre_in_db(&genre_name));
                    object.insert("total_db".to_string(), json!(live));
                }
            }
            object.insert("mangas".to_string(), Value::Array(mangas));
        }

        if object
            .get("isRanking")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            for key in ["mingguan", "harian", "total"] {
                if let Some(mut items) = object.get(key).and_then(Value::as_array).cloned() {
                    retain_allowed(&mut items, filters);
                    object.insert(key.to_string(), Value::Array(items));
                }
            }
        }

        filtered_sections.push(section);
    }

    filtered_sections
}

pub async fn augment_genre_sections_with_external(
    sections: Vec<Value>,
    filters: &UserFilters,
) -> Vec<Value> {
    let mut seen_external: HashSet<String> = HashSet::new();
    let mut result = Vec::new();

    for section in sections {
        let mut section = section;
        let Some(object) = section.as_object_mut() else {
            continue;
        };
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !title.to_ascii_lowercase().starts_with("komik ") {
            result.push(section);
            continue;
        }
        let genre_name = title[6..].trim().to_string();
        if GENRE_SECTION_SKIP_KEYWORDS
            .iter()
            .any(|keyword| genre_name.to_ascii_lowercase().contains(keyword))
        {
            result.push(section);
            continue;
        }
        let external = crate::external::get_external_genre_items(&genre_name, 8).await;
        if external.is_empty() {
            result.push(section);
            continue;
        }
        let external = filter_manga_list(external, filters);
        let current = object
            .get("mangas")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let current_slugs: HashSet<String> = current
            .iter()
            .filter_map(|manga| manga.get("slug").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        let external: Vec<Value> = external
            .into_iter()
            .filter(|manga| {
                manga
                    .get("slug")
                    .and_then(Value::as_str)
                    .map(|slug| !current_slugs.contains(slug) && !seen_external.contains(slug))
                    .unwrap_or(false)
            })
            .collect();
        let wurmz: Vec<Value> = external
            .iter()
            .filter(|manga| manga.get("source").and_then(Value::as_str) == Some("wurmz"))
            .take(2)
            .cloned()
            .collect();
        let cgbum: Vec<Value> = external
            .iter()
            .filter(|manga| manga.get("source").and_then(Value::as_str) == Some("cgbum"))
            .take(2)
            .cloned()
            .collect();
        let mut extras = Vec::new();
        for index in 0..wurmz.len().max(cgbum.len()) {
            if let Some(item) = wurmz.get(index) {
                extras.push(item.clone());
            }
            if let Some(item) = cgbum.get(index) {
                extras.push(item.clone());
            }
        }
        if extras.is_empty() {
            result.push(section);
            continue;
        }
        let mut mixed = Vec::new();
        let mut extra_index = 0;
        for (index, manga) in current.iter().enumerate() {
            mixed.push(manga.clone());
            if [1usize, 3, 5, 7].contains(&index) && extra_index < extras.len() {
                mixed.push(extras[extra_index].clone());
                extra_index += 1;
            }
        }
        mixed.extend(extras[extra_index..].iter().cloned());
        mixed.truncate(12);
        object.insert("mangas".to_string(), Value::Array(mixed));
        object.insert("multiSource".to_string(), json!(true));
        for manga in &extras {
            if let Some(slug) = manga.get("slug").and_then(Value::as_str) {
                seen_external.insert(slug.to_string());
            }
        }
        result.push(section);
    }

    result
}

pub fn merge_external_home_sections(primary: Vec<Value>, external: Vec<Value>) -> Vec<Value> {
    if external.is_empty() {
        return primary;
    }
    let mut insert_at = 0;
    for (index, section) in primary.iter().take(4).enumerate() {
        let title = section
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if title.contains("terbaru") || title.contains("ditambahkan") {
            insert_at = index + 1;
        }
    }
    let mut result = Vec::new();
    result.extend(primary.iter().take(insert_at).cloned());
    result.extend(external);
    result.extend(primary.iter().skip(insert_at).cloned());
    result
}

pub fn get_extra_genre_names(
    existing_titles: &[String],
    counts: &HashMap<String, i64>,
    limit: usize,
) -> Vec<String> {
    let existing: HashSet<String> = existing_titles
        .iter()
        .filter(|title| title.to_ascii_lowercase().starts_with("komik "))
        .map(|title| title[6..].trim().to_ascii_lowercase())
        .collect();
    let mut entries: Vec<(&String, &i64)> = counts.iter().collect();
    entries.sort_by(|a, b| b.1.cmp(a.1));
    let mut names = Vec::new();
    for (slug, count) in entries {
        if *count <= 0 || util::is_sensitive_genre(slug) {
            continue;
        }
        let name = display_name(slug);
        if existing.contains(&name.to_ascii_lowercase()) {
            continue;
        }
        names.push(name);
        if names.len() >= limit {
            break;
        }
    }
    if names.is_empty() {
        let fallback = [
            "Shounen",
            "Seinen",
            "Supernatural",
            "Martial Arts",
            "Shoujo",
            "Mystery",
        ];
        names = fallback
            .iter()
            .filter(|name| !existing.contains(&name.to_ascii_lowercase()))
            .take(limit)
            .map(|name| name.to_string())
            .collect();
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_merges_aliases_and_drops_format_tags() {
        let items = vec![
            json!({"slug": "genre/fantasy", "name": "Fantasi"}),
            json!({"slug": "genre/fantasi", "name": "Fantasi"}),
            json!({"slug": "genre/horror", "name": "Horor"}),
            json!({"slug": "genre/horor", "name": "Horor"}),
            json!({"slug": "genre/game", "name": "Game"}),
            json!({"slug": "genre/video-games", "name": "Video Games"}),
            json!({"slug": "genre/webtoons", "name": "Webtoons"}),
            json!({"slug": "genre/emperor-s-daughte", "name": "Emperor S Daughte"}),
            json!({"slug": "genre/emperors-daughter", "name": "Emperor's Daughter"}),
        ];
        let result = dedupe_genre_items(&items);
        let slugs: Vec<&str> = result
            .iter()
            .filter_map(|item| item.get("slug").and_then(Value::as_str))
            .collect();
        assert_eq!(result.len(), 4);
        assert_eq!(
            slugs
                .iter()
                .filter(|slug| util::normalize_genre_key(slug) == "fantasy")
                .count(),
            1
        );
        assert!(slugs
            .iter()
            .any(|slug| util::normalize_genre_key(slug) == "horror"));
        assert!(slugs
            .iter()
            .any(|slug| util::normalize_genre_key(slug) == "game"));
        assert!(slugs
            .iter()
            .any(|slug| util::normalize_genre_key(slug) == "emperors-daughter"));
        assert!(!slugs.contains(&"genre/webtoons"));
        assert!(!slugs.contains(&"genre/video-games"));
    }
}
