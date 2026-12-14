use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub num: f64,
    pub url: String,
    pub label: String,
    #[serde(default)]
    pub date: String,
}

/// Ambil angka di akhir teks, misalnya `Ch. 09` -> `09` atau
/// `...-chapter-40` -> `40`. Angka nol di depan dipertahankan karena dipakai
/// untuk membentuk kembali URL dan label.
fn trailing_number_suffix(text: &str) -> Option<&str> {
    let trimmed = text.trim_end();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
        start -= 1;
    }
    let candidate = &trimmed[start..];
    if candidate.is_empty()
        || candidate.ends_with('.')
        || !candidate.bytes().any(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(candidate)
}

fn format_num(num: f64) -> String {
    if !num.is_finite() {
        return "0".to_string();
    }
    if num.fract() == 0.0 && num.abs() < 1e15 {
        format!("{num:.0}")
    } else {
        format!("{num}")
    }
}

fn chapter_num_text(chapter: &Chapter) -> String {
    if let Some(number) = trailing_number_suffix(&chapter.label) {
        return number.to_string();
    }
    let segment = chapter
        .url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if let Some(number) = trailing_number_suffix(segment) {
        return number.to_string();
    }
    format_num(chapter.num)
}

/// Awalan URL yang sama untuk semua chapter. Dipotong sampai pemisah `/` atau
/// `-` terakhir supaya suffix tetap pendek dan bisa dibentuk ulang.
fn common_url_base(chapters: &[Chapter]) -> String {
    let Some(first) = chapters.first() else {
        return String::new();
    };
    if first.url.is_empty() {
        return String::new();
    }
    let mut prefix = first.url.clone();
    for chapter in &chapters[1..] {
        if chapter.url.is_empty() {
            return String::new();
        }
        let mut keep = 0;
        for (left, right) in prefix.chars().zip(chapter.url.chars()) {
            if left != right {
                break;
            }
            keep += left.len_utf8();
        }
        prefix.truncate(keep);
        if prefix.is_empty() {
            break;
        }
    }
    let cut = prefix
        .char_indices()
        .filter(|(_, ch)| *ch == '/' || *ch == '-')
        .map(|(index, ch)| index + ch.len_utf8())
        .last()
        .unwrap_or(0);
    prefix.truncate(cut);
    prefix
}

fn label_prefix(chapters: &[Chapter]) -> String {
    for chapter in chapters {
        let label = chapter.label.trim_end();
        if let Some(number) = trailing_number_suffix(label) {
            return label[..label.len() - number.len()].to_string();
        }
    }
    String::new()
}

/// Simpan daftar chapter dalam bentuk ringkas. Format lama (array objek
/// `Chapter`) tetap bisa dibaca lewat [`decode_chapters`].
pub fn encode_chapters(chapters: &[Chapter]) -> String {
    let base = common_url_base(chapters);
    let prefix = label_prefix(chapters);
    let mut items = Vec::with_capacity(chapters.len());

    for chapter in chapters {
        let num_text = chapter_num_text(chapter);
        let mut suffix = if chapter.url.is_empty() {
            String::new()
        } else if !base.is_empty() && chapter.url.starts_with(&base) {
            if chapter.url == base {
                chapter.url.clone()
            } else {
                chapter.url[base.len()..].to_string()
            }
        } else {
            chapter.url.clone()
        };
        if suffix.starts_with("http://") || suffix.starts_with("https://") {
            suffix = chapter.url.clone();
        }

        let expected_label = format!("{prefix}{num_text}");
        let label_diff = chapter.label != expected_label;
        let num_diff = num_text
            .parse::<f64>()
            .map(|parsed| parsed != chapter.num)
            .unwrap_or(true);

        let mut item = vec![json!(&num_text), json!(&chapter.date), json!(&suffix)];
        if label_diff || num_diff {
            item.push(if label_diff {
                json!(&chapter.label)
            } else {
                Value::Null
            });
        }
        if num_diff {
            item.push(json!(if chapter.num.is_finite() {
                chapter.num
            } else {
                0.0
            }));
        }
        items.push(Value::Array(item));
    }

    let mut object = serde_json::Map::new();
    object.insert("v".to_string(), json!(2));
    if !base.is_empty() {
        object.insert("b".to_string(), json!(&base));
    }
    if !prefix.is_empty() {
        object.insert("p".to_string(), json!(&prefix));
    }
    object.insert("c".to_string(), Value::Array(items));
    serde_json::to_string(&Value::Object(object))
        .unwrap_or_else(|_| "{\"v\":2,\"c\":[]}".to_string())
}

/// Baca format ringkas baru atau array `Chapter` lama.
pub fn decode_chapters(raw: &str) -> Vec<Chapter> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    if raw.starts_with('{') {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            return Vec::new();
        };
        let Some(object) = value.as_object() else {
            return Vec::new();
        };
        let base = object.get("b").and_then(Value::as_str).unwrap_or("");
        let prefix = object.get("p").and_then(Value::as_str).unwrap_or("");
        let Some(items) = object.get("c").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut chapters = Vec::with_capacity(items.len());
        for item in items {
            let Some(entry) = item.as_array() else {
                continue;
            };
            let num_text = entry.first().and_then(Value::as_str).unwrap_or("");
            let date = entry
                .get(1)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let suffix = entry.get(2).and_then(Value::as_str).unwrap_or("");
            let label = entry
                .get(3)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{prefix}{num_text}"));
            let num = entry
                .get(4)
                .and_then(Value::as_f64)
                .or_else(|| num_text.parse::<f64>().ok())
                .unwrap_or(0.0);
            let url = if suffix.is_empty() {
                String::new()
            } else if suffix.starts_with("http://") || suffix.starts_with("https://") {
                suffix.to_string()
            } else {
                format!("{base}{suffix}")
            };
            chapters.push(Chapter {
                num,
                url,
                label,
                date,
            });
        }
        return chapters;
    }
    serde_json::from_str::<Vec<Chapter>>(raw).unwrap_or_default()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MangaDetail {
    pub title: String,
    pub cover: String,
    pub desc: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(
        default,
        rename = "sourceLabel",
        skip_serializing_if = "String::is_empty"
    )]
    pub source_label: String,
    #[serde(
        default,
        rename = "externalUrl",
        skip_serializing_if = "String::is_empty"
    )]
    pub external_url: String,
    #[serde(default, rename = "readerExternal")]
    pub reader_external: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_adult: Option<bool>,
}

impl MangaDetail {
    pub fn to_value(&self) -> Value {
        let mut value = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        if let Value::Object(map) = &mut value {
            map.insert("chapter_count".to_string(), json!(self.chapters.len()));
            map.insert(
                "latest_chapter".to_string(),
                serde_json::to_value(self.chapters.first()).unwrap_or(Value::Null),
            );
            map.insert(
                "first_chapter".to_string(),
                serde_json::to_value(self.chapters.last()).unwrap_or(Value::Null),
            );
            let get = |key: &str| -> String {
                self.metadata
                    .get(key)
                    .or_else(|| self.metadata.get(key.trim_end_matches(':')))
                    .cloned()
                    .unwrap_or_default()
            };
            let first = |keys: &[&str]| -> String {
                keys.iter()
                    .map(|key| get(key))
                    .find(|value| !value.is_empty())
                    .unwrap_or_default()
            };
            map.insert(
                "author".to_string(),
                json!(first(&["Author:", "Pengarang:"])),
            );
            map.insert(
                "alt_title".to_string(),
                json!(first(&["Judul Alternatif:", "Judul alternatif:"])),
            );
            map.insert("status".to_string(), json!(get("Status:")));
            map.insert("type".to_string(), json!(first(&["Tipe:", "Type:"])));
            map.insert("theme".to_string(), json!(first(&["Tema:", "Theme:"])));
            map.insert(
                "reading_dir".to_string(),
                json!(first(&["Cara Baca:", "Reading Direction:"])),
            );
            map.insert("rating".to_string(), json!(get("Rating:")));
            let pembaca = first(&["Pembaca:"]);
            let mut weekly = String::new();
            let mut total = String::new();
            for line in pembaca.split(['\n', '|']) {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let lower = line.to_ascii_lowercase();
                if lower.contains("minggu") || lower.contains("week") {
                    weekly = line.to_string();
                } else if lower.contains("total") {
                    total = line.to_string();
                }
            }
            map.insert("views_weekly".to_string(), json!(weekly));
            map.insert("views_total".to_string(), json!(total));
        }
        value
    }
}

pub fn metadata_with_extra(detail: &mut MangaDetail) {
    detail.metadata.insert(
        "_chapter_count".to_string(),
        detail.chapters.len().to_string(),
    );
    detail.metadata.insert(
        "_latest_chapter".to_string(),
        detail
            .chapters
            .first()
            .map(|chapter| chapter.label.clone())
            .unwrap_or_default(),
    );
    let chapter_date = detail
        .chapters
        .first()
        .map(|chapter| chapter.date.clone())
        .unwrap_or_default();
    // Sumber seperti CGBUM menaruh tanggal update terakhir di halaman detail,
    // bukan di daftar chapter. Jangan hapus nilai itu saat chapter tidak punya
    // tanggal sendiri.
    if !chapter_date.is_empty() || !detail.metadata.contains_key("_latest_chapter_date") {
        detail
            .metadata
            .insert("_latest_chapter_date".to_string(), chapter_date);
    }
    detail.metadata.insert(
        "_last_updated".to_string(),
        format!(
            "{:.0}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0)
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_roundtrip_wurmz() {
        let chapters = vec![
            Chapter {
                num: 12.0,
                url: "https://wurmz.net/detail/manga/x/chapter/12".to_string(),
                label: "Ch. 12".to_string(),
                date: String::new(),
            },
            Chapter {
                num: 11.0,
                url: "https://wurmz.net/detail/manga/x/chapter/11".to_string(),
                label: "Ch. 11".to_string(),
                date: String::new(),
            },
        ];
        let encoded = encode_chapters(&chapters);
        assert!(encoded.starts_with('{'));
        assert!(encoded.len() < serde_json::to_string(&chapters).unwrap().len());
        assert_eq!(decode_chapters(&encoded), chapters);
    }

    #[test]
    fn compact_roundtrip_komiku_keeps_leading_zero() {
        let chapters = vec![
            Chapter {
                num: 1.0,
                url: "https://komiku.org/x-chapter-01/".to_string(),
                label: "Chapter 01".to_string(),
                date: "01/02/2020".to_string(),
            },
            Chapter {
                num: 2.0,
                url: "https://komiku.org/x-chapter-02/".to_string(),
                label: "Chapter 02".to_string(),
                date: String::new(),
            },
        ];
        let encoded = encode_chapters(&chapters);
        assert_eq!(decode_chapters(&encoded), chapters);
    }

    #[test]
    fn compact_roundtrip_keeps_exceptions() {
        let chapters = vec![
            Chapter {
                num: 12.5,
                url: "https://other.example/ch/12.5".to_string(),
                label: "Ch. 12 (END)".to_string(),
                date: "01/02/2020".to_string(),
            },
            Chapter {
                num: 3.0,
                url: String::new(),
                label: String::new(),
                date: String::new(),
            },
            Chapter {
                num: 4.0,
                url: "https://wurmz.net/detail/manga/x/chapter/04".to_string(),
                label: "Ch. 04".to_string(),
                date: String::new(),
            },
        ];
        let encoded = encode_chapters(&chapters);
        assert_eq!(decode_chapters(&encoded), chapters);
    }

    #[test]
    fn legacy_array_still_decodes() {
        let raw = r#"[{"num":1.0,"url":"https://a.example/1","label":"Ch. 1","date":""}]"#;
        let chapters = decode_chapters(raw);
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].url, "https://a.example/1");
        assert_eq!(chapters[0].label, "Ch. 1");
    }

    #[test]
    fn empty_chapters_roundtrip() {
        assert!(decode_chapters("").is_empty());
        assert!(decode_chapters("[]").is_empty());
        assert!(decode_chapters(&encode_chapters(&[])).is_empty());
    }
}
