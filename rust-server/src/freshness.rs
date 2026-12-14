use once_cell::sync::Lazy;
use regex::Regex;

use crate::models::MangaDetail;

/// Cooldown minimum supaya judul harian tidak dicek berkali-kali dalam sehari.
const MIN_INTERVAL_DAYS: f64 = 1.0;
/// Cooldown maksimum. Judul bulanan tetap dicek sekitar sebulan sekali.
const MAX_INTERVAL_DAYS: f64 = 30.0;
/// Dipakai saat riwayat tanggal chapter belum cukup untuk menghitung ritme.
const DEFAULT_INTERVAL_DAYS: f64 = 7.0;
const MANHUA_INTERVAL_DAYS: f64 = 3.0;
/// Kalau chapter terakhir jauh lebih lama dari ritme biasanya, judul dianggap
/// dorman dan cukup dicek sebulan sekali.
const DORMANT_AFTER_DAYS: i64 = 90;
const DORMANT_INTERVAL_DAYS: f64 = 30.0;

const SECONDS_PER_DAY: u64 = 86_400;

static RE_DATE_DMY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(\d{1,2})/(\d{1,2})/(\d{4})$").expect("regex tanggal DD/MM/YYYY"));
static RE_DATE_YMD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})$").expect("regex tanggal YYYY-MM-DD"));
static RE_DATE_DMY_NAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)^(\d{1,2})\s+(januari|februari|maret|april|mei|juni|juli|agustus|september|oktober|november|desember|january|february|march|may|june|july|august|october|december)\s+(\d{4})$",
    )
    .expect("regex tanggal DD Bulan YYYY")
});
static RE_RELATIVE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(\d+)\s*(detik|menit|jam|hari|minggu|bulan|tahun|second|minute|hour|day|week|month|year)s?\s+(?:(?:yang|yg)\s+)?(?:lalu|ago)",
    )
    .expect("regex tanggal relatif")
});
static RE_JUST_NOW: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(baru saja|just now)\b").expect("regex waktu sekarang"));

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Ubah teks tanggal chapter menjadi waktu absolut (detik epoch).
///
/// Sumber menyimpan tanggal dalam beberapa bentuk: `DD/MM/YYYY` dari Komiku,
/// `YYYY-MM-DD`, atau teks relatif seperti `2 hari lalu`. Tanggal relatif
/// dihitung terhadap `reference`, yaitu waktu pengambilan data, bukan waktu
/// sekarang, supaya baris lama tidak bergeser artinya.
fn parse_date(text: &str, reference: Option<u64>) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(timestamp) = parse_absolute_date(text) {
        return Some(timestamp);
    }
    parse_relative_date(text, reference?)
}

fn parse_absolute_date(text: &str) -> Option<u64> {
    if let Some(captures) = RE_DATE_DMY.captures(text) {
        let day = captures.get(1)?.as_str().parse().ok()?;
        let month = captures.get(2)?.as_str().parse().ok()?;
        let year = captures.get(3)?.as_str().parse().ok()?;
        return civil_timestamp(year, month, day);
    }
    if let Some(captures) = RE_DATE_YMD.captures(text) {
        let year = captures.get(1)?.as_str().parse().ok()?;
        let month = captures.get(2)?.as_str().parse().ok()?;
        let day = captures.get(3)?.as_str().parse().ok()?;
        return civil_timestamp(year, month, day);
    }
    if let Some(captures) = RE_DATE_DMY_NAME.captures(text) {
        let day = captures.get(1)?.as_str().parse().ok()?;
        let month = month_number(captures.get(2)?.as_str())?;
        let year = captures.get(3)?.as_str().parse().ok()?;
        return civil_timestamp(year, month, day);
    }
    None
}

fn month_number(name: &str) -> Option<u32> {
    match name.to_ascii_lowercase().as_str() {
        "januari" | "january" => Some(1),
        "februari" | "february" => Some(2),
        "maret" | "march" => Some(3),
        "april" => Some(4),
        "mei" | "may" => Some(5),
        "juni" | "june" => Some(6),
        "juli" | "july" => Some(7),
        "agustus" | "august" => Some(8),
        "september" => Some(9),
        "oktober" | "october" => Some(10),
        "november" => Some(11),
        "desember" | "december" => Some(12),
        _ => None,
    }
}

fn parse_relative_date(text: &str, reference: u64) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    if RE_JUST_NOW.is_match(&lower) || lower.contains("hari ini") || lower.contains("today") {
        return Some(reference);
    }
    if lower.contains("kemarin") || lower.contains("yesterday") {
        return Some(reference.saturating_sub(SECONDS_PER_DAY));
    }
    let captures = RE_RELATIVE.captures(&lower)?;
    let count: u64 = captures.get(1)?.as_str().parse().ok()?;
    let unit = captures.get(2)?.as_str();
    let seconds = match unit {
        "detik" | "second" => 1,
        "menit" | "minute" => 60,
        "jam" | "hour" => 3_600,
        "hari" | "day" => SECONDS_PER_DAY,
        "minggu" | "week" => 7 * SECONDS_PER_DAY,
        "bulan" | "month" => 30 * SECONDS_PER_DAY,
        "tahun" | "year" => 365 * SECONDS_PER_DAY,
        _ => return None,
    };
    Some(reference.saturating_sub(count.saturating_mul(seconds)))
}

fn civil_timestamp(year: i64, month: u32, day: u32) -> Option<u64> {
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let (check_year, check_month, check_day) = civil_from_days(days);
    if (check_year, check_month, check_day) != (year, month, day) {
        return None;
    }
    u64::try_from(days.checked_mul(SECONDS_PER_DAY as i64)?).ok()
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * i64::from(if month > 2 { month - 3 } else { month + 9 }) + 2) / 5
        + i64::from(day)
        - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_position + 2) / 5 + 1;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    };
    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

fn metadata_u64(detail: &MangaDetail, key: &str) -> Option<u64> {
    detail
        .metadata
        .get(key)
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value as u64)
}

pub fn last_updated(detail: &MangaDetail) -> Option<u64> {
    metadata_u64(detail, "_last_updated")
}

fn latest_at_with_reference(detail: &MangaDetail, reference: Option<u64>) -> Option<u64> {
    let mut latest = detail
        .metadata
        .get("_latest_chapter_date")
        .and_then(|raw| parse_date(raw, reference));
    for chapter in &detail.chapters {
        if let Some(timestamp) = parse_date(&chapter.date, reference) {
            latest = Some(latest.map_or(timestamp, |current| current.max(timestamp)));
        }
    }
    latest
}

pub fn latest_chapter_at(detail: &MangaDetail) -> Option<u64> {
    if let Some(stored) = metadata_u64(detail, "_latest_chapter_at") {
        return Some(stored);
    }
    latest_at_with_reference(detail, last_updated(detail))
}

fn interval_from_chapters(
    chapters: &[crate::models::Chapter],
    reference: Option<u64>,
) -> Option<f64> {
    let mut days: Vec<i64> = chapters
        .iter()
        .filter_map(|chapter| parse_date(&chapter.date, reference))
        .map(|timestamp| (timestamp / SECONDS_PER_DAY) as i64)
        .collect();
    days.sort_unstable();
    days.dedup();
    let recent = &days[days.len().saturating_sub(11)..];
    let mut gaps: Vec<i64> = recent
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| (1..=365).contains(gap))
        .collect();
    // Dua jeda berarti minimal tiga tanggal berbeda; cukup untuk median.
    if gaps.len() < 2 {
        return None;
    }
    gaps.sort_unstable();
    let middle = gaps.len() / 2;
    let median = if gaps.len() % 2 == 0 {
        (gaps[middle - 1] as f64 + gaps[middle] as f64) / 2.0
    } else {
        gaps[middle] as f64
    };
    Some(median)
}

fn default_interval_days(detail: &MangaDetail) -> f64 {
    let kind = detail
        .metadata
        .get("Tipe:")
        .or_else(|| detail.metadata.get("Tipe"))
        .or_else(|| detail.metadata.get("Type:"))
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if kind.contains("manhua") {
        MANHUA_INTERVAL_DAYS
    } else {
        DEFAULT_INTERVAL_DAYS
    }
}

fn type_interval_days(detail: &MangaDetail) -> f64 {
    detail
        .metadata
        .get("_chapter_interval_days")
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or_else(|| {
            interval_from_chapters(&detail.chapters, last_updated(detail))
                .unwrap_or_else(|| default_interval_days(detail))
        })
        .clamp(MIN_INTERVAL_DAYS, MAX_INTERVAL_DAYS)
}

fn refresh_due_at(detail: &MangaDetail, now: u64) -> bool {
    let interval_seconds = (type_interval_days(detail) * SECONDS_PER_DAY as f64).round() as u64;
    let latest = latest_chapter_at(detail).map(|timestamp| timestamp.min(now));
    let checked = last_updated(detail).map(|timestamp| timestamp.min(now));
    let base = match (latest, checked) {
        (Some(latest), Some(checked)) => latest.max(checked),
        (Some(timestamp), None) | (None, Some(timestamp)) => timestamp,
        (None, None) => return true,
    };

    let interval_seconds = if latest.is_some_and(|latest| {
        (now.saturating_sub(latest) / SECONDS_PER_DAY) as i64 >= DORMANT_AFTER_DAYS
    }) {
        (DORMANT_INTERVAL_DAYS * SECONDS_PER_DAY as f64).round() as u64
    } else {
        interval_seconds
    };
    now.saturating_sub(base) >= interval_seconds
}

/// True kalau sudah waktunya mencoba sumber online lagi.
pub fn refresh_due(detail: &MangaDetail, now: u64) -> bool {
    refresh_due_at(detail, now)
}

/// Simpan waktu pengambilan dan hasil hitungan ritme ke metadata.
pub fn stamp_fetched(detail: &mut MangaDetail, now: u64) {
    let latest = latest_at_with_reference(detail, Some(now));
    let interval = interval_from_chapters(&detail.chapters, Some(now));
    crate::models::metadata_with_extra(detail);
    detail
        .metadata
        .insert("_last_updated".to_string(), now.to_string());
    match latest {
        Some(timestamp) => {
            detail
                .metadata
                .insert("_latest_chapter_at".to_string(), timestamp.to_string());
        }
        None => {
            detail.metadata.remove("_latest_chapter_at");
        }
    }
    match interval {
        Some(days) => {
            detail
                .metadata
                .insert("_chapter_interval_days".to_string(), format!("{days:.2}"));
        }
        None => {
            detail.metadata.remove("_chapter_interval_days");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::models::Chapter;

    const NOW: u64 = 1_800_000_000;

    fn detail(kind: &str, dates: &[&str]) -> MangaDetail {
        let mut metadata = BTreeMap::new();
        metadata.insert("Tipe:".to_string(), kind.to_string());
        metadata.insert("_last_updated".to_string(), NOW.to_string());
        MangaDetail {
            chapters: dates
                .iter()
                .enumerate()
                .map(|(index, date)| Chapter {
                    num: (dates.len() - index) as f64,
                    date: date.to_string(),
                    ..Default::default()
                })
                .collect(),
            metadata,
            ..Default::default()
        }
    }

    #[test]
    fn parses_absolute_and_relative_dates() {
        let first = parse_date("13/02/2020", None).expect("tanggal absolut");
        let second = parse_date("14/02/2020", None).expect("tanggal absolut");
        assert_eq!(second - first, SECONDS_PER_DAY);
        assert_eq!(
            parse_date("2020-02-14", None),
            parse_date("14/02/2020", None)
        );
        assert_eq!(
            parse_date("15 Mei 2026", None),
            parse_date("15/05/2026", None)
        );
        assert_eq!(
            parse_date("16 May 2026", None),
            parse_date("16/05/2026", None)
        );
        assert_eq!(
            parse_date("15 Mei 2026", None),
            Some(1_778_803_200)
        );
        assert_eq!(
            parse_date("2 hari lalu", Some(NOW)),
            Some(NOW - 2 * SECONDS_PER_DAY)
        );
        assert_eq!(
            parse_date("3 days ago", Some(NOW)),
            Some(NOW - 3 * SECONDS_PER_DAY)
        );
        assert_eq!(parse_date("2 hari lalu", None), None);
        assert_eq!(parse_date("31/02/2020", None), None);
        assert_eq!(parse_date("bukan tanggal", Some(NOW)), None);
    }

    #[test]
    fn uses_median_of_recent_distinct_dates() {
        let row = detail(
            "Manga",
            &[
                "01/01/2026",
                "01/01/2026",
                "04/01/2026",
                "07/01/2026",
                "10/01/2026",
            ],
        );
        assert_eq!(type_interval_days(&row), 3.0);
    }

    #[test]
    fn falls_back_to_type_interval() {
        assert_eq!(type_interval_days(&detail("Manhua", &[])), 3.0);
        assert_eq!(type_interval_days(&detail("Manhwa", &[])), 7.0);
        assert_eq!(type_interval_days(&detail("Manga", &[])), 7.0);
    }

    #[test]
    fn waits_for_interval_after_last_check() {
        let mut row = detail("Manhwa", &[]);
        row.metadata
            .insert("_chapter_interval_days".to_string(), "7".to_string());
        row.metadata.insert(
            "_latest_chapter_at".to_string(),
            (NOW - 20 * SECONDS_PER_DAY).to_string(),
        );
        row.metadata.insert(
            "_last_updated".to_string(),
            (NOW - 2 * SECONDS_PER_DAY).to_string(),
        );
        assert!(!refresh_due(&row, NOW));
        row.metadata.insert(
            "_last_updated".to_string(),
            (NOW - 8 * SECONDS_PER_DAY).to_string(),
        );
        assert!(refresh_due(&row, NOW));
    }

    #[test]
    fn dormant_titles_are_checked_monthly() {
        let mut row = detail("Manhwa", &[]);
        row.metadata
            .insert("_chapter_interval_days".to_string(), "7".to_string());
        row.metadata.insert(
            "_latest_chapter_at".to_string(),
            (NOW - 400 * SECONDS_PER_DAY).to_string(),
        );
        row.metadata.insert(
            "_last_updated".to_string(),
            (NOW - 10 * SECONDS_PER_DAY).to_string(),
        );
        assert!(!refresh_due(&row, NOW));
        row.metadata.insert(
            "_last_updated".to_string(),
            (NOW - 31 * SECONDS_PER_DAY).to_string(),
        );
        assert!(refresh_due(&row, NOW));
    }

    #[test]
    fn stamping_records_latest_chapter_and_rhythm() {
        let mut row = detail("Manhwa", &["3 hari lalu", "10 hari lalu", "17 hari lalu"]);
        row.metadata.remove("_last_updated");
        row.metadata.remove("_latest_chapter_date");
        stamp_fetched(&mut row, NOW);
        let latest = (NOW - 3 * SECONDS_PER_DAY).to_string();
        let checked = NOW.to_string();
        assert_eq!(row.metadata.get("_latest_chapter_at"), Some(&latest));
        assert_eq!(
            row.metadata
                .get("_chapter_interval_days")
                .map(String::as_str),
            Some("7.00")
        );
        assert_eq!(row.metadata.get("_last_updated"), Some(&checked));
        assert!(!refresh_due(&row, NOW));
    }
}
