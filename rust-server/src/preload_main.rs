//! Bulk cache warmer. Stores manga details and chapter page links per genre,
//! manga, or every chapter of one manga.

use std::io::{self, Write};

use toonamora::util::UserFilters;
use toonamora::{CoreConfig, db, init, komiku, models::MangaDetail, util};
use serde_json::Value;

const STANDARD_GENRES: &[&str] = &[
    "Academy",
    "Action",
    "Adult",
    "Adventure",
    "Blacksmith",
    "Comedy",
    "Cooking",
    "Crime",
    "Crossdressing",
    "Demon",
    "Demons",
    "Doujinshi",
    "Drama",
    "Ecchi",
    "Fantasy",
    "Game",
    "Gender Bender",
    "Genius",
    "Ghosts",
    "Gore",
    "Harem",
    "Hentai",
    "Historical",
    "Horror",
    "Isekai",
    "Josei",
    "Knight",
    "MC Rebirth",
    "Magic",
    "Martial Arts",
    "Mature",
    "Mecha",
    "Medical",
    "Military",
    "Monster",
    "Monster girls",
    "Monsters",
    "Murim",
    "Music",
    "Mystery",
    "Police",
    "Psychological",
    "Regression",
    "Reincarnation",
    "Revenge",
    "Romance",
    "School Life",
    "Sci-Fi",
    "Seinen",
    "Shoujo",
    "Shoujo Ai",
    "Shoujo(G)",
    "Shounen",
    "Shounen Ai",
    "Slice of Life",
    "Slow Life",
    "Smut",
    "Sports",
    "Strategy",
    "Super Power",
    "Supernatural",
    "Survival",
    "Sword Fight",
    "Sword Master",
    "Swormanship",
    "System",
    "Thriller",
    "Time Travel",
    "Tragedy",
    "Trauma",
    "Vampire",
    "Video Games",
    "Villainess",
    "Violence",
    "Yaoi",
    "Yuri",
    "apocalypse",
];

#[derive(Default)]
struct Options {
    reverse: bool,
    limit: Option<usize>,
    workers: usize,
}

fn filters() -> UserFilters {
    UserFilters {
        age: 99,
        blocked: Vec::new(),
    }
}

fn separator() {
    println!("{}", "=".repeat(58));
}

fn header(title: &str) {
    separator();
    println!("  {title}");
    separator();
}

fn usage() {
    println!("ToonAmora preloader (Rust)");
    println!();
    println!("Pemakaian:");
    println!("  toonamora-preload --genre <genre> [-f] [--limit N]");
    println!("  toonamora-preload --manga <slug>");
    println!("  toonamora-preload --chapter [kata-kunci]");
    println!("  toonamora-preload --slug-file <path> [--workers N]");
    println!("  toonamora-preload --all [-f] [--limit N]");
    println!();
    println!("  -f          mulai dari halaman genre terakhir");
    println!("  --limit N   batasi jumlah judul per halaman genre (untuk uji coba)");
    println!("  --workers N jumlah unduhan paralel untuk --slug-file (default 4)");
}

fn genre_path(name: &str) -> String {
    let raw = name.trim().trim_matches('/').to_ascii_lowercase();
    if raw.starts_with("genre/") || raw.starts_with("other/") || raw.starts_with("statusmanga/") {
        return raw;
    }
    match raw.as_str() {
        "berwarna" => "other/berwarna".to_string(),
        "tamat" => "statusmanga/end".to_string(),
        _ => format!("genre/{}", util::genre_slug(&raw)),
    }
}

fn slug_of(item: &Value) -> String {
    item.get("slug")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

async fn genre_items(path: &str, page: i64) -> Vec<Value> {
    komiku::pustaka_scrape("", path, page).await
}

async fn warm_genre(name: &str, options: &Options) {
    let path = genre_path(name);
    header(&format!("GENRE: {name} ({path})"));
    println!("Mode: detail manga saja");
    if options.reverse {
        println!("Urutan: halaman terakhir ke halaman 1");
    }

    let mut pages: Vec<Vec<Value>> = Vec::new();
    let mut page = 1i64;
    loop {
        let items = genre_items(&path, page).await;
        if items.is_empty() {
            break;
        }
        pages.push(items);
        page += 1;
        if page > 500 {
            break;
        }
    }
    if options.reverse {
        pages.reverse();
    }

    let mut found = 0usize;
    let mut processed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    'pages: for items in pages {
        for item in items {
            found += 1;
            if let Some(limit) = options.limit {
                if processed >= limit {
                    break 'pages;
                }
            }
            let slug = slug_of(&item);
            if slug.is_empty() {
                continue;
            }
            processed += 1;

            if db::read_detail(&slug).is_some() {
                skipped += 1;
                println!("  [=] {slug} — sudah ada di database");
                continue;
            }
            match komiku::detail(&slug, &filters()).await {
                Ok(_) => println!("  [+] {slug} — detail tersimpan"),
                Err((status, value)) => {
                    failed += 1;
                    let message = value
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("gagal mengambil detail");
                    println!("  [-] {slug} [{status}] {message}");
                }
            }
        }
    }

    header(&format!("SELESAI GENRE: {name}"));
    println!("Ditemukan {found} | diproses {processed} | skip {skipped} | gagal {failed}");
}

fn report_slug_result(
    task: Result<(usize, String, Result<bool, (u16, Value)>), tokio::task::JoinError>,
    total: usize,
    saved: &mut usize,
    skipped: &mut usize,
    failed: &mut usize,
) {
    match task {
        Ok((index, slug, Ok(true))) => {
            *saved += 1;
            println!("  [{index}/{total}] [+] {slug} — detail tersimpan");
        }
        Ok((index, slug, Ok(false))) => {
            *skipped += 1;
            println!("  [{index}/{total}] [=] {slug} — sudah ada di database");
        }
        Ok((index, slug, Err((status, value)))) => {
            *failed += 1;
            let message = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("gagal mengambil detail");
            println!("  [{index}/{total}] [-] {slug} [{status}] {message}");
        }
        Err(err) => {
            *failed += 1;
            println!("  [-] task gagal: {err}");
        }
    }
}

fn slug_from_line(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return String::new();
    }
    let tail = trimmed.split("/manga/").nth(1).unwrap_or(trimmed);
    let slug = tail.trim_matches('/');
    if slug.contains('/') || slug.contains('?') || slug.contains('#') {
        return String::new();
    }
    normalize_slug(slug)
}

async fn warm_slug_file(path: &str, options: &Options) {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("[-] Gagal membaca {path}: {err}");
            std::process::exit(1);
        }
    };

    let mut seen = std::collections::HashSet::new();
    let mut slugs = Vec::new();
    for line in content.lines() {
        let slug = slug_from_line(line);
        if slug.is_empty() || !seen.insert(slug.clone()) {
            continue;
        }
        slugs.push(slug);
    }
    if let Some(limit) = options.limit {
        slugs.truncate(limit);
    }

    let total = slugs.len();
    let workers = if options.workers == 0 {
        4
    } else {
        options.workers.clamp(1, 16)
    };
    header(&format!(
        "SLUG FILE: {path} ({total} judul, {workers} worker)"
    ));
    println!("Mode: detail dan daftar chapter saja (tanpa gambar)");

    let pending = std::sync::Arc::new(tokio::sync::Semaphore::new(workers));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut tasks = tokio::task::JoinSet::new();
    let mut saved = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for slug in slugs {
        let permit = pending
            .clone()
            .acquire_owned()
            .await
            .expect("semaphore tidak ditutup");
        let done = done.clone();
        tasks.spawn(async move {
            let _permit = permit;
            let result = if db::read_detail(&slug).is_some() {
                Ok(false)
            } else {
                komiku::detail(&slug, &filters()).await.map(|_| true)
            };
            let index = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            (index, slug, result)
        });
        while tasks.len() >= workers * 2 {
            if let Some(task) = tasks.join_next().await {
                report_slug_result(task, total, &mut saved, &mut skipped, &mut failed);
            }
        }
    }
    while let Some(task) = tasks.join_next().await {
        report_slug_result(task, total, &mut saved, &mut skipped, &mut failed);
    }

    header(&format!("SELESAI SLUG FILE: {path}"));
    println!("Ditemukan {total} | tersimpan {saved} | skip {skipped} | gagal {failed}");
}

fn normalize_slug(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .trim_matches('-')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

async fn resolve_detail(raw: &str) -> Option<(String, MangaDetail)> {
    let initial = normalize_slug(raw);
    if initial.is_empty() {
        return None;
    }

    if let Some(detail) = db::read_detail(&initial) {
        return Some((initial, detail));
    }
    match komiku::detail(&initial, &filters()).await {
        Ok(_) => {
            if let Some(detail) = db::read_detail(&initial) {
                return Some((initial, detail));
            }
        }
        Err((status, value)) => {
            let message = value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("gagal mengambil detail");
            println!("  [!] {initial} [{status}] {message}");
        }
    }

    let query = initial.replace('-', " ");
    println!("  [*] Mencari slug lewat pencarian Komiku: {query}");
    let results = komiku::search(&query, 1, &filters()).await.ok()?;
    for item in results {
        let slug = slug_of(&item);
        if slug.is_empty() {
            continue;
        }
        if db::read_detail(&slug).is_some() {
            return Some((slug.clone(), db::read_detail(&slug).unwrap()));
        }
        if komiku::detail(&slug, &filters()).await.is_ok() {
            if let Some(detail) = db::read_detail(&slug) {
                println!("  [+] Memakai slug hasil pencarian: {slug}");
                return Some((slug, detail));
            }
        }
    }
    None
}

async fn warm_manga(raw: &str) {
    let Some((slug, mut detail)) = resolve_detail(raw).await else {
        println!("[-] Manga '{raw}' tidak ditemukan di Komiku maupun database.");
        return;
    };

    header(&format!("MANGA: {} ({slug})", detail.title));
    detail.chapters.sort_by(|left, right| {
        left.num
            .partial_cmp(&right.num)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    println!("Total chapter: {}", detail.chapters.len());

    let mut cached = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for (index, chapter) in detail.chapters.iter().enumerate() {
        let label = if chapter.label.is_empty() {
            format!("Chapter {}", chapter.num)
        } else {
            chapter.label.clone()
        };
        if db::read_chapter_pages(&chapter.url).is_some() {
            skipped += 1;
            println!(
                "  [=] [{}/{}] {label} — link sudah ada",
                index + 1,
                detail.chapters.len()
            );
            continue;
        }

        println!("\n  [*] [{}/{}] {label}", index + 1, detail.chapters.len());
        let pages = match komiku::chapter_pages(&chapter.url).await {
            Ok((_, pages)) if !pages.is_empty() => pages,
            Ok(_) => {
                failed += 1;
                println!("  [-] Tidak ada gambar halaman");
                continue;
            }
            Err(err) => {
                failed += 1;
                println!("  [-] Gagal memuat chapter: {err}");
                continue;
            }
        };

        println!("  [+] {} link halaman disimpan", pages.len());
        cached += 1;
    }

    header("SELESAI MANGA");
    println!("Berhasil {cached} | skip {skipped} | gagal {failed}");
}

fn interactive_query() -> Option<String> {
    let mut rows = db::all_details();
    rows.sort_by(|left, right| left.title.to_lowercase().cmp(&right.title.to_lowercase()));
    println!("Manga di database: {}", rows.len());
    print!("Cari manga (judul/slug): ");
    io::stdout().flush().ok()?;
    let mut query = String::new();
    io::stdin().read_line(&mut query).ok()?;
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return None;
    }
    let matches: Vec<_> = rows
        .into_iter()
        .filter(|row| {
            row.slug.to_ascii_lowercase().contains(&query)
                || row.title.to_ascii_lowercase().contains(&query)
        })
        .take(15)
        .collect();
    if matches.is_empty() {
        println!("Tidak ada yang cocok. Memakai input sebagai slug langsung.");
        return Some(query);
    }
    for (index, row) in matches.iter().enumerate() {
        println!("  {}. {} — {}", index + 1, row.title, row.slug);
    }
    print!("Pilih nomor (1-{}): ", matches.len());
    io::stdout().flush().ok()?;
    let mut choice = String::new();
    io::stdin().read_line(&mut choice).ok()?;
    match choice.trim().parse::<usize>() {
        Ok(value) if value >= 1 && value <= matches.len() => Some(matches[value - 1].slug.clone()),
        _ => Some(matches[0].slug.clone()),
    }
}

fn all_genres() -> Vec<String> {
    let mut genres: Vec<String> = STANDARD_GENRES
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let mut seen: std::collections::HashSet<String> = genres
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    for genre in db::all_db_genres() {
        let key = genre.trim().to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        genres.push(genre.trim().to_string());
    }
    genres
}

#[tokio::main]
async fn main() {
    if let Err(err) = init(CoreConfig::from_env()) {
        eprintln!("[TOONAMORA PRELOAD] {err}");
        std::process::exit(1);
    }

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut options = Options::default();

    if let Some(index) = args.iter().position(|arg| arg == "-f") {
        options.reverse = true;
        args.remove(index);
    }
    if let Some(index) = args.iter().position(|arg| arg == "--limit") {
        if index + 1 < args.len() {
            options.limit = args[index + 1].parse::<usize>().ok();
            args.drain(index..=index + 1);
        } else {
            args.remove(index);
        }
    }
    if let Some(index) = args.iter().position(|arg| arg == "--workers") {
        if index + 1 < args.len() {
            options.workers = args[index + 1].parse::<usize>().unwrap_or(4);
            args.drain(index..=index + 1);
        } else {
            args.remove(index);
        }
    }
    if args.is_empty() {
        usage();
        return;
    }

    let command = args.remove(0);
    match command.as_str() {
        "--help" | "-h" => usage(),
        "--all" | "--downloadgenre" => {
            let genres = all_genres();
            header(&format!("PRELOAD SEMUA GENRE ({} genre)", genres.len()));
            for genre in genres {
                warm_genre(&genre, &options).await;
            }
        }
        "--genre" => {
            if args.is_empty() {
                eprintln!("[-] --genre butuh nama genre.");
                std::process::exit(1);
            }
            warm_genre(&args[0], &options).await;
        }
        "--manga" => {
            if args.is_empty() {
                eprintln!("[-] --manga butuh slug manga.");
                std::process::exit(1);
            }
            warm_manga(&args[0]).await;
        }
        "--slug-file" => {
            if args.is_empty() {
                eprintln!("[-] --slug-file butuh path berkas.");
                std::process::exit(1);
            }
            warm_slug_file(&args[0], &options).await;
        }
        "--chapter" => {
            let query = args.first().cloned().or_else(interactive_query);
            if let Some(query) = query {
                warm_manga(&query).await;
            }
        }
        other if other.starts_with("--") => {
            let candidate = other.trim_start_matches("--");
            let as_genre = all_genres()
                .into_iter()
                .find(|genre| genre.eq_ignore_ascii_case(&candidate.replace('-', " ")));
            match as_genre {
                Some(genre) => warm_genre(&genre, &options).await,
                None => warm_manga(candidate).await,
            }
        }
        other => {
            eprintln!("[-] Perintah tidak dikenal: {other}");
            usage();
            std::process::exit(1);
        }
    }
}
