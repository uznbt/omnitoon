use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde_json::Value;
use url::Url;

/// Reads a built frontend file from an embedding shell.
///
/// Desktop and Android bundles keep `dist` inside the app binary/resources,
/// where `tokio::fs` cannot reach it. The Tauri shell installs a resolver
/// backed by [`tauri::AssetResolver`]; the standalone server leaves it unset
/// and keeps serving from disk.
pub type AssetProvider = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

static ASSET_PROVIDER: OnceLock<AssetProvider> = OnceLock::new();

pub fn set_asset_provider(provider: AssetProvider) -> Result<(), String> {
    ASSET_PROVIDER
        .set(provider)
        .map_err(|_| "asset provider sudah diatur".to_string())
}

pub fn embedded_asset(path: &str) -> Option<Vec<u8>> {
    ASSET_PROVIDER
        .get()
        .and_then(|provider| provider(path.trim_start_matches('/')))
}

pub const ALLOWED_IMAGE_HOST_SUFFIXES: &[&str] = &[
    "komiku.org",
    "komiku.co.id",
    "komiku.id",
    "komiku.to",
    "mangaku.top",
    "cgb.my.id",
    "wurmz.net",
    "voratoon.com",
];
pub const ALLOWED_CHAPTER_HOST_SUFFIXES: &[&str] = &[
    "komiku.org",
    "komiku.co.id",
    "komiku.id",
    "komiku.to",
    "wurmz.net",
    "cgbum.com",
];

pub const SENSITIVE_GENRE_SLUGS: &[&str] = &[
    "harem",
    "ecchi",
    "adult",
    "smut",
    "doujinshi",
    "gore",
    "yaoi",
    "yuri",
    "hentai",
    "mature",
    "shounen-ai",
    "shoujo-ai",
    "violence",
];

/// Tags that are legal to list but should not sit in the general genre list.
/// CGBUM mixes these facet tags with real story genres, so they are kept
/// discoverable (and opt-in) through the sensitive section instead.
pub const EXPLICIT_GENRE_SLUGS: &[&str] = &[
    "18",
    "adult-mature",
    "ahegao",
    "anal",
    "aunt",
    "bdsm",
    "big-ass",
    "big-breast",
    "big-breasts",
    "big-penis",
    "bikini",
    "blindfold",
    "bloody",
    "blowjob",
    "bondage",
    "boys",
    "collar",
    "condom",
    "cunnilingus",
    "defloration",
    "dilf",
    "double-penetration",
    "exhibitionism",
    "femdom",
    "fetish",
    "ffm-threesome",
    "fingering",
    "foot",
    "footjob",
    "futanari",
    "garter-belt",
    "group",
    "hairy",
    "handjob",
    "huge-breast",
    "incest",
    "inflation",
    "inverted-nipples",
    "lactation",
    "lingerie",
    "lolicon",
    "masturbation",
    "milf",
    "mind-break",
    "mind-control",
    "mmf-threesome",
    "mother",
    "nakadashi",
    "ntr",
    "omegaverse",
    "oyakodon",
    "paizuri",
    "pantyhose",
    "pregnant",
    "rape",
    "sex-toys",
    "shotacon",
    "sleeping",
    "small-breast",
    "sole-female",
    "sole-male",
    "stocking",
    "sumata",
    "sweating",
    "swimsuit",
    "tanlines",
    "tentacles",
    "uncensored",
    "unusual-pupils",
    "virginity",
    "x-ray",
];

pub const IGNORED_GENRE_SLUGS: &[&str] = &[
    "manga",
    "manhwa",
    "manhua",
    "webtoon",
    "webtoons",
    "web-comic",
    "webcomic",
    "comic",
    "mangatoon",
    "long-strip",
    "oneshot",
    "one-shot",
    "mtl",
    "project",
    "full-color",
    "story-arc",
    "multi-work-series",
    "swormanship",
    "tess",
];

pub fn is_sensitive_genre(slug: &str) -> bool {
    let key = normalize_genre_key(slug);
    SENSITIVE_GENRE_SLUGS.contains(&key.as_str())
        || EXPLICIT_GENRE_SLUGS.contains(&key.as_str())
}

static BASE_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();
static DB_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();
static DIST_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

fn absolute_path(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path);
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|err| format!("gagal menentukan folder kerja: {err}"))
}

fn set_override(
    cell: &'static OnceLock<PathBuf>,
    path: PathBuf,
    label: &str,
) -> Result<(), String> {
    let path = absolute_path(path)?;
    if cell.set(path.clone()).is_err() {
        if cell.get() == Some(&path) {
            return Ok(());
        }
        let current = cell
            .get()
            .map(|value| value.display().to_string())
            .unwrap_or_default();
        return Err(format!(
            "{label} sudah diatur ke {current}, tidak bisa diganti ke {}",
            path.display()
        ));
    }
    Ok(())
}

/// Override the application data directory. Relative paths are resolved from
/// the current working directory.
pub fn set_base_dir(path: PathBuf) -> Result<(), String> {
    set_override(&BASE_OVERRIDE, path, "base dir")
}

/// Override the SQLite database file. Relative paths are resolved from the
/// configured base directory.
pub fn set_db_path(path: PathBuf) -> Result<(), String> {
    let path = if path.is_absolute() {
        path
    } else {
        base_dir().join(path)
    };
    set_override(&DB_OVERRIDE, path, "database")
}

/// Override the directory containing the built frontend (`index.html`,
/// `assets/`). Relative paths are resolved from the configured base directory.
pub fn set_dist_dir(path: PathBuf) -> Result<(), String> {
    let path = if path.is_absolute() {
        path
    } else {
        base_dir().join(path)
    };
    set_override(&DIST_OVERRIDE, path, "dist dir")
}

pub fn base_dir() -> PathBuf {
    if let Some(path) = BASE_OVERRIDE.get() {
        return path.clone();
    }
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        if let Ok(value) =
            std::env::var("MANGATERMUX_BASE_DIR").or_else(|_| std::env::var("TOONAMORA_BASE_DIR"))
        {
            return PathBuf::from(value);
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if cwd.join("play.db").exists() || cwd.join("komiku-reader").exists() {
            return cwd;
        }
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest.parent().map(PathBuf::from).unwrap_or(manifest)
    })
    .clone()
}

/// APK served by `/api/apk` to mobile-web visitors.
///
/// Android writes the installed APK's path to `apk.path`; desktop installs can
/// drop `toonamora.apk` into the data dir or point `TOONAMORA_APK` at a file.
pub fn apk_path() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("TOONAMORA_APK").or_else(|_| std::env::var("MANGATERMUX_APK"))
    {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let bundled = base_dir().join("toonamora.apk");
    if bundled.is_file() {
        return Some(bundled);
    }
    let pointer = std::fs::read_to_string(base_dir().join("apk.path")).ok()?;
    let path = PathBuf::from(pointer.trim());
    path.is_file().then_some(path)
}

pub fn db_path() -> PathBuf {
    if let Some(path) = DB_OVERRIDE.get() {
        return path.clone();
    }
    std::env::var("MANGATERMUX_DB")
        .or_else(|_| std::env::var("TOONAMORA_DB"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| base_dir().join("play.db"))
}

pub fn dist_dir() -> PathBuf {
    if let Some(path) = DIST_OVERRIDE.get() {
        return path.clone();
    }
    std::env::var("MANGATERMUX_DIST")
        .or_else(|_| std::env::var("TOONAMORA_DIST"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| base_dir().join("komiku-reader").join("dist"))
}

pub fn host_matches(host: &str, suffixes: &[&str]) -> bool {
    let host = host.trim().to_ascii_lowercase();
    suffixes
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

pub fn is_allowed_image_host(host: &str) -> bool {
    host_matches(host, ALLOWED_IMAGE_HOST_SUFFIXES)
}

pub fn is_allowed_chapter_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    url.host_str()
        .map(|host| host_matches(host, ALLOWED_CHAPTER_HOST_SUFFIXES))
        .unwrap_or(false)
}

pub fn image_referer_for_host(host: &str) -> &'static str {
    let host = host.to_ascii_lowercase();
    if host.ends_with("voratoon.com") {
        "https://cdn.voratoon.com/"
    } else if host.ends_with("wurmz.net") {
        "https://wurmz.net/"
    } else if host.ends_with("cgb.my.id") {
        "https://cgbum.com/"
    } else {
        "https://komiku.org/"
    }
}

/// Komiku moved chapter images to `img.mangaku.top` and thumbnails to
/// `thumbnail.komiku.to`. Chapter rows cached by older builds still point at
/// the retired hosts, whose DNS no longer resolves, while the paths are
/// unchanged on the new CDN. Rewrite the host before the request (and before
/// caching) instead of leaving every legacy page as a permanent broken image.
const RETIRED_IMAGE_HOSTS: &[(&str, &str)] = &[
    ("img.komiku.org", "img.mangaku.top"),
    ("img.komiku.co.id", "img.mangaku.top"),
    ("img.komiku.id", "img.mangaku.top"),
    ("img.komiku.to", "img.mangaku.top"),
    ("thumbnail.komiku.org", "thumbnail.komiku.to"),
];

pub fn normalize_legacy_image_url(raw: &str) -> String {
    let Ok(mut url) = Url::parse(raw) else {
        return raw.to_string();
    };
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return raw.to_string();
    };
    let Some((_, current)) = RETIRED_IMAGE_HOSTS
        .iter()
        .find(|(retired, _)| *retired == host)
    else {
        return raw.to_string();
    };
    if url.set_host(Some(current)).is_ok() {
        url.to_string()
    } else {
        raw.to_string()
    }
}

pub fn to_proxy_image_url(raw: &str) -> String {
    if raw.is_empty() || raw.starts_with("/api/") {
        return raw.to_string();
    }
    let raw = normalize_legacy_image_url(raw);
    let Ok(url) = Url::parse(&raw) else {
        return raw;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return raw;
    }
    match url.host_str() {
        Some(host) if is_allowed_image_host(host) => {
            format!("/api/proxy_image?url={}", urlencoding::encode(&raw))
        }
        _ => raw,
    }
}

/// Walk arbitrary JSON and proxy every `cover` URL from a known image host.
pub fn translate_covers(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "cover" {
                    if let Some(raw) = child.as_str() {
                        *child = Value::String(to_proxy_image_url(raw));
                        continue;
                    }
                }
                translate_covers(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                translate_covers(item);
            }
        }
        _ => {}
    }
}

pub fn genre_slug(name: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[^a-z0-9]+").unwrap());
    re.replace_all(&name.to_ascii_lowercase(), "-")
        .trim_matches('-')
        .to_string()
}

pub fn normalize_genre_key(slug: &str) -> String {
    let key = genre_slug(slug.split('/').next_back().unwrap_or(""));
    match key.as_str() {
        "advanture" => "adventure",
        "fantasi" => "fantasy",
        "horor" => "horror",
        "komedi" => "comedy",
        "misteri" => "mystery",
        "olahraga" | "sport" => "sports",
        "petualangan" => "adventure",
        "psikologis" => "psychological",
        "romantis" => "romance",
        "sejarah" => "historical",
        "parodi" => "parody",
        "demon" => "demons",
        "monster" => "monsters",
        "beast" => "beasts",
        "ghost" => "ghosts",
        "vampire" => "vampires",
        "alien" => "aliens",
        "animal" => "animals",
        "dungeon" => "dungeons",
        "game" | "games" | "video-games" => "game",
        "yakuza" | "yakuzas" => "yakuza",
        "martial-art" => "martial-arts",
        "genderswap" => "gender-bender",
        "supranatural" => "supernatural",
        "shoujog" | "shoujo-g" => "shoujo",
        "shounenb" | "shounen-b" => "shounen",
        "seinenm" | "seinen-m" => "seinen",
        "joseiw" | "josei-w" => "josei",
        "mc-rebirth" => "reincarnation",
        "crossdress" => "crossdressing",
        "nonhuman" => "non-human",
        "office" => "office-workers",
        "emperor-s-daughter" | "emperor-s-daughte" | "emperors-daughter" => "emperors-daughter",
        "obssesive" | "obsessive-love" => "obsession",
        "delinguents" => "delinquents",
        "cheating-infidelity" | "infidelity" => "cheating",
        "criminal" => "crime",
        "fight" | "fighting" => "fight",
        "netorare" => "ntr",
        "yaoi-bl" => "yaoi",
        "yuri-gl" | "girls-love" => "yuri",
        "xray" => "x-ray",
        "adultmature" => "adult-mature",
        "omegavers-smut" | "omegaverse-smut" => "omegaverse",
        "webcomic" | "web-comic" | "webtoon" | "webtoons" => "webtoons",
        "one-shot" => "one-shot",
        _ => key.as_str(),
    }
    .to_string()
}

pub fn is_indexable_genre(slug: &str) -> bool {
    let key = normalize_genre_key(slug);
    !key.is_empty() && !IGNORED_GENRE_SLUGS.contains(&key.as_str())
}

pub fn genre_display_name(slug: &str) -> String {
    let special = match slug {
        "4-koma" => "4-Koma",
        "bdsm" => "BDSM",
        "dilf" => "DILF",
        "ffm-threesome" => "FFM Threesome",
        "milf" => "MILF",
        "mmf-threesome" => "MMF Threesome",
        "ntr" => "NTR",
        "sci-fi" => "Sci-Fi",
        "school-life" => "School Life",
        "slice-of-life" => "Slice of Life",
        "martial-arts" => "Martial Arts",
        "gender-bender" => "Gender Bender",
        "one-shot" => "One Shot",
        "super-power" => "Super Power",
        "shoujo-ai" => "Shoujo Ai",
        "shounen-ai" => "Shounen Ai",
        "x-ray" => "X-Ray",
        _ => "",
    };
    if !special.is_empty() {
        return special.to_string();
    }
    slug.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn genre_name_override(slug: &str) -> Option<&'static str> {
    Some(match slug {
        "18" => "18+",
        "fantasy" => "Fantasi",
        "romance" => "Romantis",
        "comedy" => "Komedi",
        "horror" => "Horor",
        "mystery" => "Misteri",
        "adventure" => "Petualangan",
        "historical" => "Sejarah",
        "psychological" => "Psikologis",
        "sports" | "sport" => "Olahraga",
        "school-life" => "School Life",
        "slice-of-life" => "Slice of Life",
        "sci-fi" => "Sci-Fi",
        "martial-arts" => "Martial Arts",
        "super-power" => "Super Power",
        "gender-bender" => "Gender Bender",
        "one-shot" => "One Shot",
        "shoujo-ai" => "Shoujo Ai",
        "shounen-ai" => "Shounen Ai",
        "emperors-daughter" => "Emperor's Daughter",
        _ => return None,
    })
}

#[derive(Clone, Debug, Default)]
pub struct UserFilters {
    pub age: i32,
    pub blocked: Vec<String>,
}

pub fn user_filters(
    headers: &axum::http::HeaderMap,
    query: Option<&std::collections::HashMap<String, String>>,
) -> UserFilters {
    let mut age_raw = query
        .and_then(|q| q.get("user_age"))
        .cloned()
        .unwrap_or_default();
    let mut blocked_raw = query
        .and_then(|q| q.get("blocked_genres"))
        .cloned()
        .unwrap_or_default();

    if age_raw.is_empty() {
        age_raw = headers
            .get("x-user-age")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("99")
            .to_string();
    }
    if blocked_raw.is_empty() {
        blocked_raw = headers
            .get("x-blocked-genres")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("[]")
            .to_string();
    }

    let age = age_raw.parse::<i32>().unwrap_or(99);
    let mut blocked: Vec<String> = serde_json::from_str::<Vec<String>>(&blocked_raw)
        .unwrap_or_else(|_| {
            blocked_raw
                .split(',')
                .map(|part| part.trim().trim_matches('"').to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect()
        })
        .into_iter()
        .map(|part| part.trim().to_ascii_lowercase())
        .filter(|part| !part.is_empty())
        .collect();
    blocked.sort();
    blocked.dedup();

    UserFilters { age, blocked }
}

pub fn rating_required_age(rating: &str) -> Option<i32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(\d+)\+").unwrap());
    re.captures(rating)
        .and_then(|cap| cap.get(1))
        .and_then(|m| m.as_str().parse::<i32>().ok())
}

pub fn is_manga_blocked(
    genres: &[String],
    metadata: &std::collections::BTreeMap<String, String>,
    filters: &UserFilters,
) -> Option<String> {
    for genre in genres {
        let key = normalize_genre_key(genre);
        if filters
            .blocked
            .iter()
            .any(|blocked| normalize_genre_key(blocked) == key)
        {
            return Some(format!("Genre diblokir: {genre}"));
        }
    }
    let rating = metadata
        .get("Rating:")
        .or_else(|| metadata.get("Rating"))
        .cloned()
        .unwrap_or_default();
    if let Some(required) = rating_required_age(&rating) {
        if filters.age < required {
            return Some(format!(
                "Rating usia diblokir: {rating} (Usia Anda: {})",
                filters.age
            ));
        }
    }
    None
}

pub fn strip_title_prefix(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("Baca Komik ")
        .trim_start_matches("Baca Manga ")
        .trim_start_matches("Baca Manhwa ")
        .trim_start_matches("Baca Manhua ")
        .trim()
        .to_string()
}

/// Percent-decodes a URL slug so fallback titles never show escapes such as
/// `%e5%8d%8d` when the upstream heading can't be read.
pub fn decode_slug(raw: &str) -> String {
    urlencoding::decode(raw)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genre_aliases_collapse_to_one_key() {
        assert_eq!(normalize_genre_key("Fantasi"), "fantasy");
        assert_eq!(normalize_genre_key("genre/fantasy"), "fantasy");
        assert_eq!(normalize_genre_key("Horor"), "horror");
        assert_eq!(normalize_genre_key("Romantis"), "romance");
        assert_eq!(normalize_genre_key("olahraga"), "sports");
        assert_eq!(normalize_genre_key("Petualangan"), "adventure");
        assert_eq!(normalize_genre_key("Beast"), "beasts");
        assert_eq!(normalize_genre_key("Emperor's Daughter"), "emperors-daughter");
        assert_eq!(normalize_genre_key("Sci Fi"), "sci-fi");
        assert_eq!(normalize_genre_key("Web Comic"), "webtoons");
        assert_eq!(normalize_genre_key("Office Workers"), "office-workers");
        assert_eq!(normalize_genre_key("game"), normalize_genre_key("Video Games"));
    }

    #[test]
    fn format_tags_are_not_genres() {
        assert!(IGNORED_GENRE_SLUGS.contains(&normalize_genre_key("Manhwa").as_str()));
        assert!(IGNORED_GENRE_SLUGS.contains(&normalize_genre_key("One Shot").as_str()));
        assert!(IGNORED_GENRE_SLUGS.contains(&normalize_genre_key("Full Color").as_str()));
        assert!(IGNORED_GENRE_SLUGS.contains(&normalize_genre_key("MTL").as_str()));
    }

    #[test]
    fn explicit_tags_are_sensitive() {
        assert!(is_sensitive_genre("Ahegao"));
        assert!(is_sensitive_genre("Yaoi BL"));
        assert!(is_sensitive_genre("Omegaverse Smut"));
        assert!(!is_sensitive_genre("Action"));
        assert!(!is_sensitive_genre("Cooking"));
    }

    #[test]
    fn normalization_is_idempotent() {
        for genre in ["Fantasi", "Emperor's Daughter", "Video Games", "Sci Fi"] {
            let once = normalize_genre_key(genre);
            assert_eq!(normalize_genre_key(&once), once);
        }
    }

    #[test]
    fn retired_thumbnail_host_moves_to_current_mirror() {
        assert_eq!(
            normalize_legacy_image_url(
                "https://thumbnail.komiku.org/uploads/manga/study-group/manga_thumbnail.jpg?w=500"
            ),
            "https://thumbnail.komiku.to/uploads/manga/study-group/manga_thumbnail.jpg?w=500"
        );
        assert_eq!(
            normalize_legacy_image_url("https://thumbnail.komiku.to/a.webp?w=500"),
            "https://thumbnail.komiku.to/a.webp?w=500"
        );
    }

    #[test]
    fn retired_chapter_hosts_move_to_current_mirror() {
        for host in [
            "img.komiku.org",
            "img.komiku.co.id",
            "img.komiku.id",
            "img.komiku.to",
        ] {
            assert_eq!(
                normalize_legacy_image_url(&format!(
                    "https://{host}/upload5/manga/1/2026-12-05/1.webp"
                )),
                "https://img.mangaku.top/upload5/manga/1/2026-12-05/1.webp"
            );
        }
        assert_eq!(
            normalize_legacy_image_url("https://img.mangaku.top/upload5/manga/1/1.webp"),
            "https://img.mangaku.top/upload5/manga/1/1.webp"
        );
        assert_eq!(
            normalize_legacy_image_url("https://cdn.example.com/a.webp"),
            "https://cdn.example.com/a.webp"
        );
    }

    #[test]
    fn legacy_covers_are_proxied_through_the_mirror() {
        let proxied = to_proxy_image_url(
            "https://thumbnail.komiku.org/new/img/images/2026/05/13/cover.jpg?w=500",
        );
        assert!(proxied.starts_with("/api/proxy_image?url="));
        assert!(proxied.contains("thumbnail.komiku.to"));
        assert!(!proxied.contains("thumbnail.komiku.org"));
    }
}
