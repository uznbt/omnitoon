use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::models::{Chapter, MangaDetail, decode_chapters, encode_chapters};
use crate::util;

/// Normalized type used by `idx_web_manga_type_date`. Keep this expression in
/// sync with the index stored in the bundled container.
const MANGA_TYPE_EXPR: &str = "lower(coalesce(nullif(json_extract(metadata, '$.Tipe:'), ''), nullif(json_extract(metadata, '$.Tipe'), ''), 'manga'))";

/// `DD/MM/YYYY` -> `YYYY-MM-DD`, matching the ordering used by the API. The
/// source catalog stores every non-empty date in that format.
const LATEST_DATE_EXPR: &str = "CASE WHEN json_extract(metadata, '$._latest_chapter_date') GLOB '[0-9][0-9]/[0-9][0-9]/[0-9][0-9][0-9][0-9]' THEN substr(json_extract(metadata, '$._latest_chapter_date'), 7, 4) || '-' || substr(json_extract(metadata, '$._latest_chapter_date'), 4, 2) || '-' || substr(json_extract(metadata, '$._latest_chapter_date'), 1, 2) ELSE '0000-00-00' END";

pub fn parse_metadata(raw: &str) -> BTreeMap<String, String> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return BTreeMap::new();
    };
    let mut metadata = BTreeMap::new();
    if let Value::Object(map) = value {
        for (key, value) in map {
            let text = match value {
                Value::String(text) => text,
                Value::Null => String::new(),
                other => other.to_string(),
            };
            metadata.insert(key, text);
        }
    }
    metadata
}

pub(crate) fn metadata_to_json(metadata: &BTreeMap<String, String>) -> Value {
    let mut map = serde_json::Map::new();
    for (key, value) in metadata {
        if key == "_chapter_count" {
            if let Ok(number) = value.parse::<i64>() {
                map.insert(key.clone(), json!(number));
                continue;
            }
        }
        if key == "_last_updated" {
            if let Ok(number) = value.parse::<i64>() {
                map.insert(key.clone(), json!(number));
                continue;
            }
            if let Ok(number) = value.parse::<f64>() {
                map.insert(key.clone(), json!(number));
                continue;
            }
        }
        map.insert(key.clone(), Value::String(value.clone()));
    }
    Value::Object(map)
}

pub fn open() -> rusqlite::Result<Connection> {
    let path = util::db_path();
    open_at(&path)
}

/// True when `path` is an unhydrated Git LFS pointer instead of a database.
fn is_lfs_pointer(path: &Path) -> bool {
    use std::io::Read as _;

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 13];
    file.read_exact(&mut head).is_ok() && &head == b"version https"
}

/// True when `path` should be served from a compressed container instead of a
/// raw database file. A real raw file wins when both exist; an LFS pointer is
/// treated as absent so desktop can read and write the container directly.
pub fn uses_compressed(path: &Path) -> bool {
    let container = crate::db_vfs::container_path(path);
    container.is_file() && (!path.exists() || is_lfs_pointer(path))
}

pub fn open_at(path: &Path) -> rusqlite::Result<Connection> {
    let compressed = uses_compressed(path);
    let conn = if compressed {
        let container = crate::db_vfs::container_path(path);
        crate::db_vfs::register_compressed(path, &container).map_err(|err| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(err),
            )
        })?;
        Connection::open_with_flags_and_vfs(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_CREATE,
            crate::db_vfs::VFS_NAME,
        )?
    } else {
        Connection::open(path)?
    };
    conn.busy_timeout(std::time::Duration::from_secs(30))?;
    if compressed {
        // The container VFS has no shared memory, so rollback journal mode is
        // mandatory. FULL sync keeps the outer commit on disk before the
        // journal is removed.
        let mode: String = conn.query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(format!(
                    "container tidak bisa memakai journal mode DELETE: {mode}"
                )),
            ));
        }
        let _ = conn.pragma_update(None, "synchronous", "FULL");
    } else {
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
    }
    Ok(conn)
}

/// Cheap identity for the bundled catalog. Hashing a 200+ MB container on
/// every launch costs seconds on phones, while the head/tail sample is enough
/// to notice a new catalog build.
fn catalog_fingerprint(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    const SAMPLE: usize = 64 * 1024;
    let mut hasher = Sha256::new();
    hasher.update(b"toonamora-catalog-v2");
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes[..bytes.len().min(SAMPLE)]);
    hasher.update(&bytes[bytes.len().saturating_sub(SAMPLE)..]);
    hex::encode(hasher.finalize())
}

/// Install a downloaded catalog container into the writable data directory.
///
/// The first launch writes the verified `play.db.omz` into the data folder.
/// Later catalogs merge only rows that are missing from the local container,
/// so a catalog that was updated by the running app is never replaced by an
/// older copy. Offline downloads are part of the local container and
/// therefore survive, and a legacy raw `play.db` is renamed instead of
/// deleted.
pub fn seed_compressed_store_from(embedded: &[u8]) -> Result<(), String> {
    use std::io::Write as _;

    let db = util::db_path();
    let container = crate::db_vfs::container_path(&db);
    let parent = container.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("buat folder data {}: {err}", parent.display()))?;

    let embedded_hash = catalog_fingerprint(embedded);
    let stamp = container.with_extension("omz.installed");
    let installed = std::fs::read_to_string(&stamp)
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let needs_install = !container.is_file() || installed != embedded_hash;

    if needs_install {
        let merged = if container.is_file() {
            match merge_bundled_catalog(&container, embedded) {
                Ok(added) => {
                    if added > 0 {
                        eprintln!("[toonamora] katalog: {added} baris baru ditambahkan dari bundel");
                    }
                    true
                }
                Err(err) => {
                    eprintln!(
                        "[toonamora] katalog: merge gagal ({err}); memasang bundel sebagai gantinya"
                    );
                    false
                }
            }
        } else {
            false
        };

        if !merged {
            let temp = container.with_extension("omz.tmp");
            {
                let mut file = std::fs::File::create(&temp)
                    .map_err(|err| format!("tulis container {}: {err}", temp.display()))?;
                file.write_all(embedded)
                    .map_err(|err| format!("tulis container {}: {err}", temp.display()))?;
                file.sync_all()
                    .map_err(|err| format!("sync container {}: {err}", temp.display()))?;
            }
            // Carry downloads over from the previous container before replacing it.
            if container.is_file() {
                let carried = (|| -> Result<Vec<OfflineRow>, String> {
                    let old = crate::db_vfs::open_container_with_flags(
                        &container,
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )?;
                    read_offline_rows(&old)
                })();
                match carried {
                    Ok(rows) if !rows.is_empty() => {
                        let new = crate::db_vfs::open_container_with_flags(
                            &temp,
                            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
                        )?;
                        write_offline_rows(&new, &rows)?;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _ = std::fs::remove_file(&temp);
                        return Err(format!("baca unduhan offline dari container lama: {err}"));
                    }
                }
            }
            std::fs::rename(&temp, &container)
                .map_err(|err| format!("pasang container {}: {err}", container.display()))?;
        }
        std::fs::write(&stamp, format!("{embedded_hash}\n"))
            .map_err(|err| format!("tulis penanda container {}: {err}", stamp.display()))?;
    }

    // Older installs used a raw database. Import its downloads once and keep
    // the file as a backup instead of deleting user data.
    if db.is_file() {
        migrate_offline_downloads(&db, &container)?;
        for suffix in ["", "-wal", "-shm"] {
            let mut name = db.as_os_str().to_os_string();
            name.push(suffix);
            let source = PathBuf::from(name);
            if source.is_file() {
                let mut backup = source.as_os_str().to_os_string();
                backup.push(".pre-omz");
                std::fs::rename(&source, PathBuf::from(backup)).map_err(|err| {
                    format!("pindahkan database lama {}: {err}", source.display())
                })?;
            }
        }
    }
    Ok(())
}

const MERGE_TABLES: &[&str] = &[
    "web_manga_detail",
    "web_chapter_pages",
    "web_home_cache",
    "web_genre_counts",
    "web_manga_genres",
    "web_catalog_index",
    "catalog_sync_state",
    "offline_downloads",
];

fn sidecar_path(container: &Path, suffix: &str) -> PathBuf {
    let mut name = container.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn table_columns(conn: &Connection, schema: &str, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA {schema}.table_info({table})"))?;
    let columns = stmt
        .query_map([], |row| row.get(1))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(columns)
}

/// Add rows from the bundled catalog that are missing locally. Rows that
/// already exist in the local container win, because the running app may have
/// fetched fresher data than the bundle shipped with an update.
fn merge_bundled_catalog(container: &Path, embedded: &[u8]) -> Result<usize, String> {
    let bundle_container = sidecar_path(container, ".merge.omz");
    let bundle_raw = sidecar_path(container, ".merge.db");
    let result = (|| -> Result<usize, String> {
        std::fs::write(&bundle_container, embedded)
            .map_err(|err| format!("tulis bundel {}: {err}", bundle_container.display()))?;
        crate::db_vfs::unpack(&bundle_container, &bundle_raw)?;

        let conn = crate::db_vfs::open_container_with_flags(
            container,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        ensure_catalog_schema(&conn).map_err(|err| format!("siapkan skema katalog: {err}"))?;
        let bundle_path = bundle_raw.to_string_lossy().into_owned();
        conn.execute("ATTACH DATABASE ?1 AS bundled", params![bundle_path])
            .map_err(|err| format!("lampirkan bundel {}: {err}", bundle_raw.display()))?;

        let merged = (|| -> Result<usize, String> {
            let tx = conn
                .unchecked_transaction()
                .map_err(|err| format!("mulai merge katalog: {err}"))?;
            let mut added = 0usize;
            for table in MERGE_TABLES {
                let main_columns = table_columns(&tx, "main", table)
                    .map_err(|err| format!("kolom lokal {table}: {err}"))?;
                if main_columns.is_empty() {
                    continue;
                }
                let bundled_columns = table_columns(&tx, "bundled", table)
                    .map_err(|err| format!("kolom bundel {table}: {err}"))?;
                if bundled_columns.is_empty() {
                    continue;
                }
                let columns: Vec<String> = main_columns
                    .iter()
                    .filter(|column| bundled_columns.contains(column))
                    .map(|column| quote_identifier(column))
                    .collect();
                if columns.is_empty() {
                    continue;
                }
                let table_ident = quote_identifier(table);
                let column_list = columns.join(", ");
                let sql = format!(
                    "INSERT OR IGNORE INTO main.{table_ident} ({column_list}) \
                     SELECT {column_list} FROM bundled.{table_ident}"
                );
                let changed = tx
                    .execute(&sql, [])
                    .map_err(|err| format!("merge tabel {table}: {err}"))?;
                added += changed;
            }
            tx.commit()
                .map_err(|err| format!("selesai merge katalog: {err}"))?;
            Ok(added)
        })();

        let _ = conn.execute_batch("DETACH DATABASE bundled");
        merged
    })();

    let _ = std::fs::remove_file(&bundle_container);
    let _ = std::fs::remove_file(&bundle_raw);
    result
}

/// True when a usable local catalog already exists on disk: either a valid
/// compressed container or a real (non-LFS) raw database file.
///
/// Fresh installs no longer carry a catalog inside the binary, so `init()`
/// consults this before opening SQLite to avoid creating an empty database.
pub fn catalog_store_available() -> bool {
    let db = util::db_path();
    if uses_compressed(&db) {
        let container = crate::db_vfs::container_path(&db);
        return matches!(
            crate::db_vfs::read_meta(&container),
            Ok(meta) if meta.logical_size > 0
        );
    }
    db.is_file() && !is_lfs_pointer(&db)
}

struct OfflineRow {
    chapter_url: String,
    manga_slug: String,
    manga_title: String,
    chapter_title: String,
    cover: String,
    page_count: i64,
    dir: String,
    created_at: String,
}

fn read_offline_rows(conn: &Connection) -> Result<Vec<OfflineRow>, String> {
    let table: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='offline_downloads'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| format!("periksa offline_downloads: {err}"))?;
    if table == 0 {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT chapter_url, manga_slug, manga_title, chapter_title,
                    COALESCE(cover, ''), page_count, dir, created_at
             FROM offline_downloads",
        )
        .map_err(|err| format!("baca offline_downloads: {err}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(OfflineRow {
                chapter_url: row.get(0)?,
                manga_slug: row.get(1)?,
                manga_title: row.get(2)?,
                chapter_title: row.get(3)?,
                cover: row.get(4)?,
                page_count: row.get(5)?,
                dir: row.get(6)?,
                created_at: row.get(7)?,
            })
        })
        .map_err(|err| format!("query offline_downloads: {err}"))?
        .collect::<rusqlite::Result<Vec<OfflineRow>>>()
        .map_err(|err| format!("baca baris offline_downloads: {err}"))?;
    Ok(rows)
}

fn write_offline_rows(conn: &Connection, rows: &[OfflineRow]) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS offline_downloads (
            chapter_url TEXT PRIMARY KEY,
            manga_slug TEXT NOT NULL,
            manga_title TEXT NOT NULL,
            chapter_title TEXT NOT NULL,
            cover TEXT NOT NULL DEFAULT '',
            page_count INTEGER NOT NULL,
            dir TEXT NOT NULL,
            created_at TEXT NOT NULL
        );",
    )
    .map_err(|err| format!("siapkan offline_downloads di container: {err}"))?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|err| format!("mulai migrasi offline_downloads: {err}"))?;
    {
        let mut insert = tx
            .prepare(
                "INSERT INTO offline_downloads
                    (chapter_url, manga_slug, manga_title, chapter_title, cover, page_count, dir, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(chapter_url) DO UPDATE SET
                    manga_slug = excluded.manga_slug,
                    manga_title = excluded.manga_title,
                    chapter_title = excluded.chapter_title,
                    cover = excluded.cover,
                    page_count = excluded.page_count,
                    dir = excluded.dir,
                    created_at = excluded.created_at",
            )
            .map_err(|err| format!("siapkan insert migrasi: {err}"))?;
        for row in rows {
            insert
                .execute(params![
                    row.chapter_url,
                    row.manga_slug,
                    row.manga_title,
                    row.chapter_title,
                    row.cover,
                    row.page_count,
                    row.dir,
                    row.created_at
                ])
                .map_err(|err| format!("migrasi {}: {err}", row.chapter_url))?;
        }
    }
    tx.commit()
        .map_err(|err| format!("commit migrasi offline_downloads: {err}"))?;
    Ok(())
}

fn migrate_offline_downloads(raw: &Path, container: &Path) -> Result<(), String> {
    let old = Connection::open(raw)
        .map_err(|err| format!("buka database lama {}: {err}", raw.display()))?;
    let rows = read_offline_rows(&old)?;
    drop(old);
    if rows.is_empty() {
        return Ok(());
    }
    let conn = crate::db_vfs::open_container_with_flags(
        container,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    write_offline_rows(&conn, &rows)
}
fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn genre_keys(genre: &str) -> [String; 3] {
    let base = genre
        .trim_start_matches("genre/")
        .trim()
        .to_ascii_lowercase();
    let spaced = base.replace('-', " ");
    let dashed = base.replace(' ', "-");
    [base, spaced, dashed]
}

/// Build the normalized genre index used by the catalog browser. The bundled
/// container already carries it; this fills older containers once and keeps
/// them in sync through triggers when the background sync adds new rows.
fn ensure_catalog_indexes(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS web_manga_genres (
            slug TEXT NOT NULL,
            genre TEXT NOT NULL,
            key TEXT NOT NULL,
            latest_date TEXT NOT NULL DEFAULT '0000-00-00',
            PRIMARY KEY (slug, key)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS web_catalog_index (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            version INTEGER NOT NULL
        );
        "#,
    )?;

    let version: Option<i64> = conn
        .query_row(
            "SELECT version FROM web_catalog_index WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if version.unwrap_or(0) < 1 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&format!(
            r#"
            INSERT OR IGNORE INTO web_manga_genres(slug, genre, key, latest_date)
            SELECT m.slug, trim(j.value), lower(trim(j.value)), {}
            FROM web_manga_detail m, json_each(m.genres) j
            WHERE m.genres IS NOT NULL AND trim(j.value) <> '';
            INSERT OR REPLACE INTO web_catalog_index(id, version) VALUES (1, 1);
            "#,
            LATEST_DATE_EXPR.replace("metadata", "m.metadata")
        ))?;
        tx.commit()?;
    }

    conn.execute_batch(&format!(
        r#"
        CREATE INDEX IF NOT EXISTS idx_web_manga_genres_key
            ON web_manga_genres(key, latest_date DESC, slug DESC);
        CREATE INDEX IF NOT EXISTS idx_web_manga_genres_genre
            ON web_manga_genres(genre);
        CREATE INDEX IF NOT EXISTS idx_web_manga_latest
            ON web_manga_detail({latest_expr} DESC, slug DESC);
        CREATE INDEX IF NOT EXISTS idx_web_manga_type_date
            ON web_manga_detail({type_expr}, {latest_expr} DESC, slug DESC);
        "#,
        type_expr = MANGA_TYPE_EXPR,
        latest_expr = LATEST_DATE_EXPR
    ))?;

    let trigger_body = format!(
        r#"
        DELETE FROM web_manga_genres WHERE slug = NEW.slug;
        INSERT OR IGNORE INTO web_manga_genres(slug, genre, key, latest_date)
        SELECT NEW.slug, trim(j.value), lower(trim(j.value)), {latest}
        FROM json_each(NEW.genres) j
        WHERE NEW.genres IS NOT NULL AND trim(j.value) <> '';
        "#,
        latest = LATEST_DATE_EXPR.replace("metadata", "NEW.metadata")
    );
    conn.execute_batch(&format!(
        r#"
        CREATE TRIGGER IF NOT EXISTS web_manga_detail_genres_ai
        AFTER INSERT ON web_manga_detail
        BEGIN {trigger_body} END;
        CREATE TRIGGER IF NOT EXISTS web_manga_detail_genres_au
        AFTER UPDATE OF genres, metadata ON web_manga_detail
        BEGIN {trigger_body} END;
        CREATE TRIGGER IF NOT EXISTS web_manga_detail_genres_ad
        AFTER DELETE ON web_manga_detail
        BEGIN
            DELETE FROM web_manga_genres WHERE slug = OLD.slug;
        END;
        "#,
        trigger_body = trigger_body
    ))?;
    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    ddl: &str,
) -> rusqlite::Result<()> {
    let columns: Vec<String> = conn
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |row| row.get(1))?
        .collect::<rusqlite::Result<_>>()?;
    if !columns.iter().any(|name| name == column) {
        conn.execute_batch(ddl)?;
    }
    Ok(())
}

/// Buka database di `path` dan pastikan seluruh skema katalog tersedia.
pub fn init_at(path: &Path) -> rusqlite::Result<Connection> {
    let conn = open_at(path)?;
    ensure_catalog_schema(&conn)?;
    Ok(conn)
}

fn ensure_catalog_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS web_manga_detail (
            slug TEXT PRIMARY KEY,
            title TEXT,
            cover TEXT,
            desc TEXT,
            genres TEXT,
            chapters TEXT,
            metadata TEXT,
            cached_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            source TEXT DEFAULT 'komiku',
            external_url TEXT DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS web_chapter_pages (
            chapter_url TEXT PRIMARY KEY,
            title TEXT,
            pages TEXT,
            cached_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS web_home_cache (
            id TEXT PRIMARY KEY,
            data TEXT,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS web_genre_counts (
            slug TEXT PRIMARY KEY,
            count INTEGER NOT NULL,
            updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS offline_downloads (
            chapter_url TEXT PRIMARY KEY,
            manga_slug TEXT NOT NULL,
            manga_title TEXT NOT NULL,
            chapter_title TEXT NOT NULL,
            cover TEXT NOT NULL DEFAULT '',
            page_count INTEGER NOT NULL,
            dir TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS catalog_sync_state (
            source TEXT NOT NULL,
            slug TEXT NOT NULL,
            url TEXT NOT NULL,
            status TEXT NOT NULL,
            error TEXT,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (source, slug)
        );
        "#,
    )?;
    ensure_column(
        conn,
        "web_manga_detail",
        "source",
        "ALTER TABLE web_manga_detail ADD COLUMN source TEXT DEFAULT 'komiku'",
    )?;
    ensure_column(
        conn,
        "web_manga_detail",
        "external_url",
        "ALTER TABLE web_manga_detail ADD COLUMN external_url TEXT DEFAULT ''",
    )?;
    conn.execute_batch(
        r#"
        CREATE INDEX IF NOT EXISTS idx_web_manga_detail_source
            ON web_manga_detail(source);
        CREATE INDEX IF NOT EXISTS idx_catalog_sync_status
            ON catalog_sync_state(source, status);
        "#,
    )?;
    ensure_catalog_indexes(conn)?;
    Ok(())
}

pub fn init() -> rusqlite::Result<()> {
    init_at(&util::db_path()).map(|_| ())
}

pub fn read_home() -> Option<(Value, f64)> {
    let conn = open().ok()?;
    let row: Option<(String, f64)> = conn
        .query_row(
            "SELECT data, (julianday('now') - julianday(updated_at)) * 24 * 60 FROM web_home_cache WHERE id='latest'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .ok()?;
    let (raw, age) = row?;
    let data = serde_json::from_str(&raw).ok()?;
    Some((data, age))
}

pub fn write_home(data: &Value) -> Result<(), String> {
    let conn = open().map_err(|err| err.to_string())?;
    let raw = serde_json::to_string(data).map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO web_home_cache (id, data, updated_at) VALUES ('latest', ?, CURRENT_TIMESTAMP)",
        params![raw],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

/// Genre counts fetched from the upstream taxonomy. Persisting them lets a
/// cold start answer `/api/home` from SQLite instead of waiting on the network.
pub fn read_genre_counts() -> Option<(HashMap<String, i64>, f64)> {
    let conn = open().ok()?;
    let mut stmt = conn
        .prepare("SELECT slug, count FROM web_genre_counts")
        .ok()?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .ok()?;
    let counts: HashMap<String, i64> = rows.flatten().collect();
    if counts.is_empty() {
        return None;
    }
    let age_minutes: f64 = conn
        .query_row(
            "SELECT COALESCE((julianday('now') - julianday(MAX(updated_at))) * 24 * 60, 1e9) FROM web_genre_counts",
            [],
            |row| row.get(0),
        )
        .unwrap_or(1e9);
    Some((counts, age_minutes))
}

pub fn write_genre_counts(counts: &HashMap<String, i64>) -> Result<(), String> {
    if counts.is_empty() {
        return Ok(());
    }
    let mut conn = open().map_err(|err| err.to_string())?;
    let tx = conn.transaction().map_err(|err| err.to_string())?;
    tx.execute("DELETE FROM web_genre_counts", [])
        .map_err(|err| err.to_string())?;
    {
        let mut stmt = tx
            .prepare("INSERT INTO web_genre_counts (slug, count) VALUES (?, ?)")
            .map_err(|err| err.to_string())?;
        for (slug, count) in counts {
            stmt.execute(params![slug, count])
                .map_err(|err| err.to_string())?;
        }
    }
    tx.commit().map_err(|err| err.to_string())?;
    Ok(())
}

pub fn read_detail(slug: &str) -> Option<MangaDetail> {
    let conn = open().ok()?;
    let row: Option<(
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
    )> = conn
        .query_row(
            "SELECT title, cover, desc, genres, chapters, metadata, source, external_url
             FROM web_manga_detail WHERE slug=?",
            params![slug],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()
        .ok()?;
    let (title, cover, desc, genres, chapters, metadata, source, external_url) = row?;
    let source = source.filter(|source| !source.is_empty()).unwrap_or_else(|| {
        if slug.starts_with("wurmz~") {
            "wurmz".to_string()
        } else if slug.starts_with("cgbum~") {
            "cgbum".to_string()
        } else {
            "komiku".to_string()
        }
    });
    let source_label = match source.as_str() {
        "wurmz" => "Wurmz",
        "cgbum" => "CGBUM",
        _ => "Komiku",
    };
    Some(MangaDetail {
        title,
        cover,
        desc,
        genres: serde_json::from_str(&genres).unwrap_or_default(),
        chapters: decode_chapters(&chapters),
        metadata: parse_metadata(&metadata),
        source_label: source_label.to_string(),
        source,
        external_url: external_url.unwrap_or_default(),
        ..Default::default()
    })
}

pub fn write_detail(slug: &str, detail: &MangaDetail) -> Result<(), String> {
    let conn = open().map_err(|err| err.to_string())?;
    let genres = serde_json::to_string(&detail.genres).map_err(|err| err.to_string())?;
    let chapters = encode_chapters(&detail.chapters);
    let metadata = serde_json::to_string(&metadata_to_json(&detail.metadata))
        .map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO web_manga_detail (slug, title, cover, desc, genres, chapters, metadata) VALUES (?,?,?,?,?,?,?)",
        params![slug, detail.title, detail.cover, detail.desc, genres, chapters, metadata],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

/// Simpan detail Wurmz/CGBUM yang baru diambil. Berbeda dari [`write_detail`],
/// kolom `source` dan `external_url` tidak boleh kembali ke nilai default.
pub fn write_external_detail(slug: &str, detail: &MangaDetail) -> Result<(), String> {
    let source = detail.source.trim();
    if source.is_empty() {
        return Err("source detail kosong".to_string());
    }
    let conn = open().map_err(|err| err.to_string())?;
    write_external_detail_with(&conn, slug, detail, source).map_err(|err| err.to_string())
}

fn write_external_detail_with(
    conn: &Connection,
    slug: &str,
    detail: &MangaDetail,
    source: &str,
) -> rusqlite::Result<()> {
    let genres = serde_json::to_string(&detail.genres)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let chapters = encode_chapters(&detail.chapters);
    let metadata = serde_json::to_string(&metadata_to_json(&detail.metadata))
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    conn.execute(
        r#"
        INSERT INTO web_manga_detail
            (slug, title, cover, desc, genres, chapters, metadata, cached_at, source, external_url)
        VALUES
            (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, ?, ?)
        ON CONFLICT(slug) DO UPDATE SET
            title = excluded.title,
            cover = excluded.cover,
            desc = excluded.desc,
            genres = excluded.genres,
            chapters = excluded.chapters,
            metadata = excluded.metadata,
            cached_at = CURRENT_TIMESTAMP,
            source = excluded.source,
            external_url = excluded.external_url
        "#,
        params![
            slug,
            detail.title,
            detail.cover,
            detail.desc,
            genres,
            chapters,
            metadata,
            source,
            detail.external_url
        ],
    )?;
    Ok(())
}

/// Tulis satu baris hasil sync Wurmz/CGBUM. Daftar chapter memakai format
/// ringkas yang sama dengan [`write_detail`].
pub fn upsert_sync_detail(
    conn: &Connection,
    row: &crate::catalog_sync::SyncRow,
) -> rusqlite::Result<()> {
    let genres = serde_json::to_string(&row.genres)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let chapters = encode_chapters(&row.chapters);
    let metadata = serde_json::to_string(&metadata_to_json(&row.metadata))
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    conn.execute(
        r#"
        INSERT INTO web_manga_detail
            (slug, title, cover, desc, genres, chapters, metadata, cached_at, source, external_url)
        VALUES
            (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, ?, ?)
        ON CONFLICT(slug) DO UPDATE SET
            title = excluded.title,
            cover = excluded.cover,
            desc = excluded.desc,
            genres = excluded.genres,
            chapters = excluded.chapters,
            metadata = excluded.metadata,
            cached_at = CURRENT_TIMESTAMP,
            source = excluded.source,
            external_url = excluded.external_url
        "#,
        params![
            row.slug,
            row.title,
            row.cover,
            row.desc,
            genres,
            chapters,
            metadata,
            row.source,
            row.external_url
        ],
    )?;
    Ok(())
}

pub fn upsert_sync_state(
    conn: &Connection,
    source: &str,
    slug: &str,
    url: &str,
    status: &str,
    error: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        r#"
        INSERT INTO catalog_sync_state (source, slug, url, status, error, updated_at)
        VALUES (?, ?, ?, ?, ?, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
        ON CONFLICT(source, slug) DO UPDATE SET
            url = excluded.url,
            status = excluded.status,
            error = excluded.error,
            updated_at = excluded.updated_at
        "#,
        params![source, slug, url, status, error],
    )?;
    Ok(())
}

/// Slug yang sudah selesai diproses. `retry_failed` membiarkan baris `failed`
/// ikut dicoba lagi, sedangkan `ok`/`gone` selalu dilewati.
pub fn sync_done(
    conn: &Connection,
    source: &str,
    retry_failed: bool,
) -> rusqlite::Result<HashSet<String>> {
    let query = if retry_failed {
        "SELECT slug FROM catalog_sync_state WHERE source=? AND status IN ('ok', 'gone')"
    } else {
        "SELECT slug FROM catalog_sync_state WHERE source=? AND status IN ('ok', 'gone', 'failed')"
    };
    let mut stmt = conn.prepare(query)?;
    stmt.query_map(params![source], |row| row.get::<_, String>(0))?
        .collect()
}

pub fn read_chapter_pages(url: &str) -> Option<(String, Vec<String>)> {
    let conn = open().ok()?;
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT title, pages FROM web_chapter_pages WHERE chapter_url=?",
            params![url],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .ok()?;
    let (title, pages) = row?;
    let pages: Vec<String> = serde_json::from_str(&pages).unwrap_or_default();
    // Older builds cached empty page lists when the upstream markup changed.
    // Treat those rows as a miss so the parser gets another chance.
    if pages.is_empty() {
        return None;
    }
    // Rows written before Komiku retired its old image CDN still point at
    // `img.komiku.*`, whose DNS no longer resolves. Rewrite on read so every
    // reader and download path hits the current mirror.
    let pages: Vec<String> = pages
        .iter()
        .map(|page| util::normalize_legacy_image_url(page))
        .collect();
    Some((title, pages))
}

pub fn write_chapter_pages(url: &str, title: &str, pages: &[String]) -> Result<(), String> {
    let conn = open().map_err(|err| err.to_string())?;
    let pages: Vec<String> = pages
        .iter()
        .map(|page| util::normalize_legacy_image_url(page))
        .collect();
    let pages = serde_json::to_string(&pages).map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO web_chapter_pages (chapter_url, title, pages) VALUES (?,?,?)",
        params![url, title, pages],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn manga_info_map(conn: &Connection, slugs: &[String]) -> HashMap<String, Value> {
    let placeholders = std::iter::repeat_n("?", slugs.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT slug, metadata, genres, chapters FROM web_manga_detail WHERE slug IN ({placeholders})"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(slugs.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    }) else {
        return HashMap::new();
    };
    let mut map: HashMap<String, Value> = HashMap::new();
    for row in rows.flatten() {
        let (slug, metadata, genres, chapters) = row;
        let mut info = serde_json::Map::new();
        let meta = parse_metadata(&metadata);
        if let Some(rating) = meta.get("Rating:").filter(|value| !value.is_empty()) {
            info.insert("rating".to_string(), json!(rating));
        }
        if let Ok(genres) = serde_json::from_str::<Vec<String>>(&genres) {
            if !genres.is_empty() {
                info.insert("db_genres".to_string(), json!(genres));
            }
        }
        let chapters = decode_chapters(&chapters);
        if let Some(latest) = chapters.first() {
            info.insert("db_chapter".to_string(), json!(latest.label));
            info.insert("db_chapter_num".to_string(), json!(latest.num));
        }
        map.insert(slug, Value::Object(info));
    }
    map
}

fn apply_manga_info(mangas: &mut [Value], map: &HashMap<String, Value>) {
    for manga in mangas.iter_mut() {
        let Some(slug) = manga.get("slug").and_then(Value::as_str) else {
            continue;
        };
        let Some(info) = map.get(slug).and_then(Value::as_object) else {
            continue;
        };
        if let Some(obj) = manga.as_object_mut() {
            for (key, value) in info {
                obj.insert(key.clone(), value.clone());
            }
            if obj
                .get("chapter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
            {
                if let Some(label) = info.get("db_chapter") {
                    obj.insert("chapter".to_string(), label.clone());
                }
            }
        }
    }
}

pub fn enrich_manga_list(mangas: &mut [Value]) {
    let slugs: Vec<String> = mangas
        .iter()
        .filter_map(|item| item.get("slug").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    if slugs.is_empty() {
        return;
    }
    let Ok(conn) = open() else {
        return;
    };
    let map = manga_info_map(&conn, &slugs);
    apply_manga_info(mangas, &map);
}

fn collect_section_slugs(section: &Value, slugs: &mut Vec<String>) {
    let mut collect = |items: &[Value]| {
        for item in items {
            if let Some(slug) = item.get("slug").and_then(Value::as_str) {
                slugs.push(slug.to_string());
            }
        }
    };
    if let Some(items) = section.get("mangas").and_then(Value::as_array) {
        collect(items);
    }
    if section
        .get("isRanking")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        for key in ["mingguan", "harian", "total"] {
            if let Some(items) = section.get(key).and_then(Value::as_array) {
                collect(items);
            }
        }
    }
}

/// Enrich every section with one catalog query. The home feed repeats many
/// slugs across rails, so batching avoids reopening the compressed catalog for
/// each rail.
pub fn enrich_sections(sections: &mut [Value]) {
    let mut slugs = Vec::new();
    for section in sections.iter() {
        collect_section_slugs(section, &mut slugs);
    }
    slugs.sort_unstable();
    slugs.dedup();
    if slugs.is_empty() {
        return;
    }
    let Ok(conn) = open() else {
        return;
    };
    let map = manga_info_map(&conn, &slugs);
    for section in sections.iter_mut() {
        if let Some(items) = section.get_mut("mangas").and_then(Value::as_array_mut) {
            apply_manga_info(items, &map);
        }
        if section
            .get("isRanking")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            for key in ["mingguan", "harian", "total"] {
                if let Some(items) = section.get_mut(key).and_then(Value::as_array_mut) {
                    apply_manga_info(items, &map);
                }
            }
        }
    }
}

pub struct PustakaRow {
    pub slug: String,
    pub title: String,
    pub cover: String,
    pub desc: String,
    pub genres: Vec<String>,
    pub chapters: Vec<Chapter>,
    pub metadata: BTreeMap<String, String>,
}

fn pustaka_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PustakaRow> {
    Ok(PustakaRow {
        slug: row.get(0)?,
        title: row.get(1)?,
        cover: row.get(2)?,
        desc: row.get(3)?,
        genres: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
        chapters: decode_chapters(&row.get::<_, String>(5)?),
        metadata: parse_metadata(&row.get::<_, String>(6)?),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PustakaGenreFilter {
    Regular(String),
    StatusEnd,
    FullColor,
}

fn parse_pustaka_genre_filters(raw: &str) -> Vec<PustakaGenreFilter> {
    let mut filters: Vec<PustakaGenreFilter> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for part in raw.split(',') {
        let mut slug = part.trim().trim_matches('/').to_ascii_lowercase();
        if let Some(rest) = slug.strip_prefix("genre/") {
            slug = rest.to_string();
        }
        // `populer-update` is the Pustaka default shelf, not a real genre.
        if slug.is_empty() || slug == "populer-update" {
            continue;
        }
        let filter = match slug.as_str() {
            "statusmanga/end" | "tamat" | "end" => PustakaGenreFilter::StatusEnd,
            "other/berwarna" | "berwarna" => PustakaGenreFilter::FullColor,
            _ => PustakaGenreFilter::Regular(slug),
        };
        let key = match &filter {
            PustakaGenreFilter::Regular(slug) => format!("genre:{slug}"),
            PustakaGenreFilter::StatusEnd => "status-end".to_string(),
            PustakaGenreFilter::FullColor => "full-color".to_string(),
        };
        if seen.insert(key) {
            filters.push(filter);
        }
    }
    filters
}

fn status_end_clause(alias: &str) -> String {
    let status = format!(
        "LOWER(COALESCE(json_extract({alias}.metadata, '$.Status:'), json_extract({alias}.metadata, '$.Status'), ''))"
    );
    format!(
        "({status} LIKE '%tamat%' OR {status} LIKE '%end%' OR {status} LIKE '%completed%' OR {status} LIKE '%selesai%')"
    )
}

fn full_color_clause(alias: &str) -> String {
    format!(
        "(LOWER({alias}.genres) LIKE '%berwarna%' \
         OR LOWER({alias}.genres) LIKE '%full color%' \
         OR LOWER({alias}.genres) LIKE '%full colour%')"
    )
}

pub fn query_pustaka(
    tipe: &str,
    genre: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<PustakaRow>, String> {
    let conn = open().map_err(|err| err.to_string())?;
    let filters = parse_pustaka_genre_filters(genre);
    let regular_genres: Vec<&str> = filters
        .iter()
        .filter_map(|filter| match filter {
            PustakaGenreFilter::Regular(slug) => Some(slug.as_str()),
            _ => None,
        })
        .collect();
    let indexed_genre = !regular_genres.is_empty() && table_exists(&conn, "web_manga_genres");

    let mut sql = String::new();
    let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

    if indexed_genre {
        // The genre table is keyed and ordered by date, so the browser never
        // has to scan the whole catalog or sort the result. Every selected
        // genre must match (AND), not just one of them.
        sql.push_str(
            "SELECT m.slug, m.title, m.cover, m.desc, m.genres, m.chapters, m.metadata \
             FROM web_manga_genres g JOIN web_manga_detail m ON m.slug = g.slug \
             WHERE g.key IN (?, ?, ?)",
        );
        for key in genre_keys(regular_genres[0]) {
            params.push(Box::new(key));
        }
        for slug in regular_genres.iter().skip(1) {
            sql.push_str(
                " AND EXISTS (SELECT 1 FROM web_manga_genres g2 \
                 WHERE g2.slug = m.slug AND g2.key IN (?, ?, ?))",
            );
            for key in genre_keys(slug) {
                params.push(Box::new(key));
            }
        }
        for filter in &filters {
            match filter {
                PustakaGenreFilter::StatusEnd => {
                    sql.push_str(" AND ");
                    sql.push_str(&status_end_clause("m"));
                }
                PustakaGenreFilter::FullColor => {
                    sql.push_str(" AND ");
                    sql.push_str(&full_color_clause("m"));
                }
                PustakaGenreFilter::Regular(_) => {}
            }
        }
        if !tipe.is_empty() {
            sql.push_str(" AND ");
            sql.push_str(&MANGA_TYPE_EXPR.replace("metadata", "m.metadata"));
            sql.push_str(" = ?");
            params.push(Box::new(tipe.to_ascii_lowercase()));
        }
        sql.push_str(" ORDER BY g.latest_date DESC, g.slug DESC");
    } else {
        sql.push_str(
            "SELECT m.slug, m.title, m.cover, m.desc, m.genres, m.chapters, m.metadata \
             FROM web_manga_detail m",
        );
        let mut clauses: Vec<String> = Vec::new();
        for filter in &filters {
            match filter {
                PustakaGenreFilter::StatusEnd => clauses.push(status_end_clause("m")),
                PustakaGenreFilter::FullColor => clauses.push(full_color_clause("m")),
                PustakaGenreFilter::Regular(slug) => {
                    clauses.push(
                        "(LOWER(m.genres) LIKE ? OR LOWER(m.genres) LIKE ? OR LOWER(m.genres) LIKE ?)"
                            .to_string(),
                    );
                    for key in genre_keys(slug) {
                        params.push(Box::new(format!("%\"{key}\"%")));
                    }
                }
            }
        }
        if !tipe.is_empty() {
            clauses.push(format!(
                "{} = ?",
                MANGA_TYPE_EXPR.replace("metadata", "m.metadata")
            ));
            params.push(Box::new(tipe.to_ascii_lowercase()));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(&format!(
            " ORDER BY {} DESC, m.slug DESC",
            LATEST_DATE_EXPR.replace("metadata", "m.metadata")
        ));
    }

    sql.push_str(" LIMIT ? OFFSET ?");
    params.push(Box::new(limit));
    params.push(Box::new(offset));

    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let param_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|param| param.as_ref()).collect();
    let rows = stmt
        .query_map(param_refs.as_slice(), pustaka_row)
        .map_err(|err| err.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())
}

/// Text folded for matching: lowercase, common Latin accents stripped, and
/// every punctuation/whitespace run turned into one space.
fn normalize_search_text(text: &str) -> String {
    fn fold(ch: char) -> char {
        match ch {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'ý' | 'ÿ' => 'y',
            other => other,
        }
    }

    let mut out = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        let mapped = fold(ch);
        if mapped.is_alphanumeric() {
            out.push(mapped);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Normalized text with spaces removed, so "One Piece" and "onepiece" match.
fn compact_search_text(normalized: &str) -> String {
    normalized
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

struct SearchDoc {
    slug: String,
    title_norm: String,
    title_compact: String,
    alt_norm: String,
    alt_compact: String,
    slug_compact: String,
    latest: String,
}

struct SearchQuery {
    norm: String,
    compact: String,
    compact_chars: Vec<char>,
    tokens: Vec<String>,
}

impl SearchQuery {
    fn new(raw: &str) -> Option<Self> {
        let norm = normalize_search_text(raw);
        if norm.is_empty() {
            return None;
        }
        let compact = compact_search_text(&norm);
        if compact.is_empty() {
            return None;
        }
        let compact_chars = compact.chars().collect();
        let tokens = norm.split_whitespace().map(str::to_string).collect();
        Some(Self {
            norm,
            compact,
            compact_chars,
            tokens,
        })
    }
}

fn make_search_doc(slug: &str, title: &str, alt: &str, latest: &str) -> SearchDoc {
    let title_norm = normalize_search_text(title);
    let title_compact = compact_search_text(&title_norm);
    let alt_norm = normalize_search_text(alt);
    let alt_compact = compact_search_text(&alt_norm);
    let slug_compact = compact_search_text(&normalize_search_text(slug));
    SearchDoc {
        slug: slug.to_string(),
        title_norm,
        title_compact,
        alt_norm,
        alt_compact,
        slug_compact,
        latest: latest.to_string(),
    }
}

struct SearchIndex {
    key: SearchIndexKey,
    docs: Arc<Vec<SearchDoc>>,
}

#[derive(Clone, PartialEq, Eq)]
struct SearchIndexKey {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    len: u64,
}

static SEARCH_INDEX: OnceLock<Mutex<Option<SearchIndex>>> = OnceLock::new();

fn search_index_lock() -> &'static Mutex<Option<SearchIndex>> {
    SEARCH_INDEX.get_or_init(|| Mutex::new(None))
}

fn load_search_docs(conn: &Connection) -> rusqlite::Result<Vec<SearchDoc>> {
    let sql = format!(
        "SELECT COALESCE(slug, ''), COALESCE(title, ''), \
                COALESCE(CAST(json_extract(metadata, '$.Judul Alternatif:') AS TEXT), \
                         CAST(json_extract(metadata, '$.Judul Alternatif') AS TEXT), ''), \
                {LATEST_DATE_EXPR} \
         FROM web_manga_detail"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut docs = Vec::new();
    for row in rows {
        let (slug, title, alt, latest) = row?;
        if title.trim().is_empty() {
            continue;
        }
        docs.push(make_search_doc(&slug, &title, &alt, &latest));
    }
    Ok(docs)
}

/// Build the in-memory search index before the first request. The catalog is
/// small, but reading every title through the compressed database can take a
/// couple of seconds on a cold start.
pub fn warm_search_index() {
    let _ = search_docs();
}

fn search_docs() -> Result<Arc<Vec<SearchDoc>>, String> {
    let db = util::db_path();
    let path = if uses_compressed(&db) {
        crate::db_vfs::container_path(&db)
    } else {
        db
    };
    let meta = std::fs::metadata(&path).ok();
    let key = SearchIndexKey {
        path,
        modified: meta.as_ref().and_then(|m| m.modified().ok()),
        len: meta.map(|m| m.len()).unwrap_or(0),
    };

    {
        let guard = search_index_lock()
            .lock()
            .map_err(|_| "indeks pencarian tidak tersedia".to_string())?;
        if let Some(index) = guard.as_ref() {
            if index.key == key {
                return Ok(index.docs.clone());
            }
        }
    }

    let conn = open().map_err(|err| err.to_string())?;
    let docs = Arc::new(load_search_docs(&conn).map_err(|err| err.to_string())?);
    let mut guard = search_index_lock()
        .lock()
        .map_err(|_| "indeks pencarian tidak tersedia".to_string())?;
    *guard = Some(SearchIndex {
        key,
        docs: docs.clone(),
    });
    Ok(docs)
}

/// Optimal string alignment distance: like Levenshtein, but an adjacent swap
/// counts as one typo.
fn osa_distance(a: &[char], b: &[char]) -> usize {
    let m = a.len();
    let n = b.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev2: Vec<usize> = (0..=n).collect();
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut cur = vec![0usize; n + 1];
    for i in 1..=m {
        cur[0] = i;
        let left = a[i - 1];
        for j in 1..=n {
            let cost = usize::from(left != b[j - 1]);
            let mut best = (prev[j] + 1)
                .min(cur[j - 1] + 1)
                .min(prev[j - 1] + cost);
            if i > 1 && j > 1 && left == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(prev2[j - 2] + 1);
            }
            cur[j] = best;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[n]
}

/// One edit for short words, two for longer ones. Queries of three characters
/// or fewer only match exactly so typos there do not flood results.
fn max_fuzzy_distance(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=6 => 1,
        7..=10 => 2,
        _ => 3,
    }
}

/// Compare the compact query with runs of up to three adjacent title words.
/// Comparing whole words (instead of arbitrary substrings) keeps a typo like
/// "pokemon" from matching the "nokemon" inside "Mono no Kemonogurashi".
fn phrase_fuzzy_score(norm: &str, q: &SearchQuery, qlen: usize, max_dist: usize) -> Option<f64> {
    let words: Vec<&str> = norm.split_whitespace().collect();
    let mut best: Option<f64> = None;
    for start in 0..words.len() {
        let mut length = 0;
        for count in 1..=3 {
            let Some(word) = words.get(start + count - 1) else {
                break;
            };
            length += word.chars().count();
            if length > qlen + max_dist {
                break;
            }
            if length + max_dist < qlen {
                continue;
            }
            let mut phrase = Vec::with_capacity(length);
            for part in &words[start..start + count] {
                phrase.extend(part.chars());
            }
            let distance = osa_distance(&q.compact_chars, &phrase);
            if distance > max_dist {
                continue;
            }
            let similarity = 1.0 - (distance as f64 / qlen as f64);
            if similarity >= 0.72 {
                best = Some(best.map_or(similarity, |current: f64| current.max(similarity)));
            }
        }
    }
    best
}

/// Every query word must match a title/alt word, allowing a small edit.
fn token_fuzzy_score(doc: &SearchDoc, q: &SearchQuery) -> Option<f64> {
    if q.tokens.len() < 2 {
        return None;
    }
    let mut total = 0.0;
    for token in &q.tokens {
        let token_chars: Vec<char> = token.chars().collect();
        let len = token_chars.len();
        let max_dist = max_fuzzy_distance(len);
        let mut best = 0.0;
        for word in doc
            .title_norm
            .split_whitespace()
            .chain(doc.alt_norm.split_whitespace())
        {
            if word.starts_with(token.as_str()) {
                best = 1.0;
                break;
            }
            if max_dist == 0 {
                continue;
            }
            let word_chars: Vec<char> = word.chars().collect();
            if word_chars.len().abs_diff(len) > max_dist {
                continue;
            }
            let distance = osa_distance(&token_chars, &word_chars);
            if distance <= max_dist {
                let similarity = 1.0 - (distance as f64 / len as f64);
                if similarity > best {
                    best = similarity;
                }
            }
        }
        if best < 0.72 {
            return None;
        }
        total += best;
    }
    Some(total / q.tokens.len() as f64)
}

fn fuzzy_search_score(doc: &SearchDoc, q: &SearchQuery) -> Option<f64> {
    let qlen = q.compact_chars.len();
    let max_dist = max_fuzzy_distance(qlen);
    if max_dist == 0 {
        return None;
    }
    let mut best: Option<(f64, f64)> = None;
    if !doc.title_norm.is_empty() {
        if let Some(similarity) = phrase_fuzzy_score(&doc.title_norm, q, qlen, max_dist) {
            best = Some((similarity, 0.0));
        }
    }
    if !doc.alt_norm.is_empty() {
        if let Some(similarity) = phrase_fuzzy_score(&doc.alt_norm, q, qlen, max_dist) {
            let candidate = (similarity, 18.0);
            if best.map_or(true, |current| candidate.0 - candidate.1 > current.0 - current.1) {
                best = Some(candidate);
            }
        }
    }
    if let Some(similarity) = token_fuzzy_score(doc, q) {
        let candidate = (similarity, 8.0);
        if best.map_or(true, |current| candidate.0 - candidate.1 > current.0 - current.1) {
            best = Some(candidate);
        }
    }
    best.map(|(similarity, penalty)| {
        // Prefer the closest title length; two typos should surface "Naruto"
        // before "Naruto: Konoha's Story" instead of relying on dates alone.
        let extra = (doc.title_compact.chars().count() as f64 - qlen as f64)
            .abs()
            .min(30.0);
        690.0 + similarity * 90.0 - penalty - extra * 0.3
    })
}

/// Rank one catalog row against the query. Lower tiers return early so an
/// exact title never loses to a fuzzy hit.
fn score_search_doc(doc: &SearchDoc, q: &SearchQuery) -> Option<f64> {
    if doc.title_compact == q.compact || (!doc.alt_compact.is_empty() && doc.alt_compact == q.compact) {
        return Some(1000.0);
    }
    if doc.title_norm.starts_with(&q.norm) || doc.title_compact.starts_with(&q.compact) {
        let extra = doc.title_compact.chars().count().saturating_sub(q.compact.chars().count());
        return Some(920.0 - (extra as f64 * 0.2).min(40.0));
    }
    if !doc.alt_compact.is_empty() && doc.alt_compact.starts_with(&q.compact) {
        return Some(880.0);
    }
    if q.tokens.len() > 1 {
        let all_title_tokens = q.tokens.iter().all(|token| {
            doc.title_norm
                .split_whitespace()
                .any(|word| word.starts_with(token.as_str()))
        });
        if all_title_tokens {
            return Some(860.0);
        }
        let all_alt_tokens = !doc.alt_norm.is_empty()
            && q.tokens.iter().all(|token| {
                doc.alt_norm
                    .split_whitespace()
                    .any(|word| word.starts_with(token.as_str()))
            });
        if all_alt_tokens {
            return Some(830.0);
        }
    }
    if let Some(pos) = doc.title_compact.find(&q.compact) {
        let longer = doc
            .title_compact
            .chars()
            .count()
            .saturating_sub(q.compact.chars().count());
        return Some(800.0 - (pos.min(20) as f64) * 0.5 - (longer as f64 * 0.1).min(20.0));
    }
    if !doc.alt_compact.is_empty() {
        if let Some(pos) = doc.alt_compact.find(&q.compact) {
            return Some(760.0 - (pos.min(20) as f64) * 0.5);
        }
    }
    if q.compact.chars().count() >= 3 {
        if let Some(pos) = doc.slug_compact.find(&q.compact) {
            return Some(700.0 - (pos.min(20) as f64) * 0.5);
        }
    }
    if let Some(score) = fuzzy_search_score(doc, q) {
        return Some(score);
    }
    None
}

fn rank_search_docs(docs: &[SearchDoc], query: &str) -> Vec<usize> {
    let Some(q) = SearchQuery::new(query) else {
        return Vec::new();
    };
    let mut scored: Vec<(usize, f64)> = docs
        .iter()
        .enumerate()
        .filter_map(|(index, doc)| score_search_doc(doc, &q).map(|score| (index, score)))
        .collect();
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| docs[b.0].latest.cmp(&docs[a.0].latest))
            .then_with(|| docs[b.0].slug.cmp(&docs[a.0].slug))
    });
    scored.into_iter().map(|(index, _)| index).collect()
}

fn fetch_search_rows(conn: &Connection, slugs: &[String]) -> Result<Vec<PustakaRow>, String> {
    if slugs.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = (1..=slugs.len())
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT slug, title, cover, desc, genres, chapters, metadata \
         FROM web_manga_detail WHERE slug IN ({placeholders})"
    );
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(slugs.iter()), pustaka_row)
        .map_err(|err| err.to_string())?;
    let mut by_slug: HashMap<String, PustakaRow> = HashMap::new();
    for row in rows {
        let row = row.map_err(|err| err.to_string())?;
        by_slug.insert(row.slug.clone(), row);
    }
    Ok(slugs
        .iter()
        .filter_map(|slug| by_slug.remove(slug))
        .collect())
}

/// Search the local catalog with tolerant matching. Titles are compared after
/// case, punctuation, accent, and spacing normalization, then ranked from exact
/// match down through prefix, token coverage, substring, and finally a small
/// edit-distance tolerance for typos.
pub fn search(query: &str, limit: i64, offset: i64) -> Result<Vec<PustakaRow>, String> {
    if limit <= 0 || offset < 0 {
        return Ok(Vec::new());
    }
    if SearchQuery::new(query).is_none() {
        return Ok(Vec::new());
    }
    let docs = search_docs()?;
    let ranked = rank_search_docs(&docs, query);
    let start = offset as usize;
    if start >= ranked.len() {
        return Ok(Vec::new());
    }
    let end = start.saturating_add(limit as usize).min(ranked.len());
    let slugs: Vec<String> = ranked[start..end]
        .iter()
        .map(|&index| docs[index].slug.clone())
        .collect();
    let conn = open().map_err(|err| err.to_string())?;
    fetch_search_rows(&conn, &slugs)
}

/// Count genres from the catalog index so `/api/genres` never needs the live
/// taxonomy endpoint. Older containers without the index fall back to scanning
/// the `genres` column.
pub fn catalog_genre_counts() -> HashMap<String, i64> {
    let Ok(conn) = open() else {
        return HashMap::new();
    };
    let mut counts: HashMap<String, i64> = HashMap::new();
    if table_exists(&conn, "web_manga_genres") {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT key, COUNT(*) FROM web_manga_genres WHERE trim(key) <> '' GROUP BY key",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            }) {
                for (raw, count) in rows.flatten() {
                    let key = util::normalize_genre_key(&raw);
                    if !key.is_empty() {
                        *counts.entry(key).or_insert(0) += count;
                    }
                }
            }
        }
    }
    if !counts.is_empty() {
        return counts;
    }
    let Ok(mut stmt) = conn.prepare("SELECT genres FROM web_manga_detail") else {
        return counts;
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
        return counts;
    };
    for raw in rows.flatten() {
        if let Ok(genres) = serde_json::from_str::<Vec<String>>(&raw) {
            for genre in genres {
                let key = util::normalize_genre_key(genre.trim());
                if !key.is_empty() {
                    *counts.entry(key).or_insert(0) += 1;
                }
            }
        }
    }
    counts
}

/// One representative cover per genre for the Pustaka cards. Each genre picks
/// a stable offset into its newest titles, and covers already used by an
/// earlier card are skipped so a title shared by several genres does not
/// repeat across the grid.
pub fn genre_covers(slugs: &[String]) -> HashMap<String, String> {
    let Ok(conn) = open() else {
        return HashMap::new();
    };
    let mut covers: HashMap<String, String> = HashMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for slug in slugs {
        let key = util::normalize_genre_key(slug);
        if key.is_empty() {
            continue;
        }
        let keys = genre_keys(&key);
        let offset = (key
            .bytes()
            .fold(0u64, |acc, byte| {
                acc.wrapping_mul(31).wrapping_add(u64::from(byte))
            })
            % 5) as i64;
        let mut skips = vec![offset];
        if offset > 0 {
            skips.push(0);
        }
        for skip in 1..=5 {
            if !skips.contains(&skip) {
                skips.push(skip);
            }
        }
        let mut selected: Option<String> = None;
        let mut fallback: Option<String> = None;
        let mut tried: Vec<String> = Vec::new();
        for candidate in keys {
            if tried.contains(&candidate) {
                continue;
            }
            tried.push(candidate.clone());
            let mut found = false;
            for &skip in &skips {
                let cover: Option<String> = conn
                    .query_row(
                        "SELECT m.cover FROM web_manga_genres g \
                         JOIN web_manga_detail m ON m.slug = g.slug \
                         WHERE g.key = ? \
                         ORDER BY g.latest_date DESC, g.slug DESC \
                         LIMIT 1 OFFSET ?",
                        params![candidate, skip],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .ok()
                    .flatten()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty());
                let Some(cover) = cover else {
                    continue;
                };
                found = true;
                if fallback.is_none() {
                    fallback = Some(cover.clone());
                }
                if !used.contains(&cover) {
                    selected = Some(cover);
                    break;
                }
            }
            if selected.is_some() || found {
                break;
            }
        }
        let chosen = selected.or(fallback);
        if let Some(chosen) = chosen {
            used.insert(chosen.clone());
            covers.insert(key, chosen);
        }
    }
    covers
}

/// Lightweight row for genre rails. The chapter list is the largest column in
/// the catalog and is not needed to render a card, so it stays on disk.
pub struct GenreRow {
    pub slug: String,
    pub title: String,
    pub cover: String,
    pub genres: Vec<String>,
    pub metadata: BTreeMap<String, String>,
}

fn genre_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GenreRow> {
    Ok(GenreRow {
        slug: row.get(0)?,
        title: row.get(1)?,
        cover: row.get(2)?,
        genres: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or_default(),
        metadata: parse_metadata(&row.get::<_, String>(4)?),
    })
}

/// Candidates for a genre rail, ordered newest first. Returns `None` when the
/// container predates the genre index so callers can fall back to the old scan.
pub fn details_by_genre(genre_name: &str, limit: i64) -> Option<Vec<GenreRow>> {
    let conn = open().ok()?;
    if !table_exists(&conn, "web_manga_genres") {
        return None;
    }
    let keys = genre_keys(genre_name);
    let mut stmt = conn
        .prepare(
            "SELECT m.slug, m.title, m.cover, m.genres, m.metadata \
             FROM web_manga_genres g JOIN web_manga_detail m ON m.slug = g.slug \
             WHERE g.key IN (?, ?, ?) \
             ORDER BY g.latest_date DESC, g.slug DESC LIMIT ?",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![keys[0], keys[1], keys[2], limit], genre_row)
        .ok()?;
    Some(rows.flatten().collect())
}

pub fn all_db_genres() -> Vec<String> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    if table_exists(&conn, "web_manga_genres") {
        let Ok(mut stmt) =
            conn.prepare("SELECT DISTINCT genre FROM web_manga_genres WHERE trim(genre) <> '' ORDER BY genre")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
            return Vec::new();
        };
        return rows.flatten().collect();
    }
    let Ok(mut stmt) = conn.prepare("SELECT genres FROM web_manga_detail") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
        return Vec::new();
    };
    let mut genres = std::collections::BTreeSet::new();
    for raw in rows.flatten() {
        if let Ok(list) = serde_json::from_str::<Vec<String>>(&raw) {
            for genre in list {
                if !genre.trim().is_empty() {
                    genres.insert(genre.trim().to_string());
                }
            }
        }
    }
    genres.into_iter().collect()
}

pub fn count_genre_in_db(genre_name: &str) -> i64 {
    let Ok(conn) = open() else {
        return 0;
    };
    if table_exists(&conn, "web_manga_genres") {
        let keys = genre_keys(genre_name);
        return conn
            .query_row(
                "SELECT COUNT(*) FROM web_manga_genres WHERE key IN (?, ?, ?)",
                params![keys[0], keys[1], keys[2]],
                |row| row.get(0),
            )
            .unwrap_or(0);
    }
    let dashed = genre_name.replace(' ', "-");
    let spaced = genre_name.replace('-', " ");
    conn.query_row(
        "SELECT COUNT(*) FROM web_manga_detail WHERE (genres LIKE ? OR genres LIKE ? OR genres LIKE ?)",
        params![
            format!("%\"{genre_name}\"%"),
            format!("%\"{spaced}\"%"),
            format!("%\"{dashed}\"%")
        ],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

pub fn all_details() -> Vec<PustakaRow> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT slug, title, cover, desc, genres, chapters, metadata FROM web_manga_detail",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    }) else {
        return Vec::new();
    };
    rows.flatten()
        .map(
            |(slug, title, cover, desc, genres, chapters, metadata)| PustakaRow {
                slug,
                title,
                cover,
                desc,
                genres: serde_json::from_str(&genres).unwrap_or_default(),
                chapters: decode_chapters(&chapters),
                metadata: parse_metadata(&metadata),
            },
        )
        .collect()
}

pub fn fallback_home(genre_items: Vec<Value>) -> Value {
    let mut sections = vec![json!({
        "title": "Jelajahi Genre",
        "isGenre": true,
        "items": genre_items
    })];
    let Ok(conn) = open() else {
        return Value::Array(sections);
    };
    let sql = format!(
        "SELECT slug, title, cover, desc, genres, metadata FROM web_manga_detail \
         ORDER BY {LATEST_DATE_EXPR} DESC, slug DESC LIMIT 20"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Value::Array(sections);
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    }) else {
        return Value::Array(sections);
    };
    let mut mangas = Vec::new();
    for (slug, title, cover, _desc, genres, metadata) in rows.flatten() {
        let genres: Vec<String> = serde_json::from_str(&genres).unwrap_or_default();
        let metadata: BTreeMap<String, String> = parse_metadata(&metadata);
        let manga_type = metadata
            .get("Tipe:")
            .or_else(|| metadata.get("Tipe"))
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "manga".to_string());
        mangas.push(json!({
            "url": format!("https://komiku.org/manga/{slug}/"),
            "title": title,
            "cover": cover,
            "slug": slug,
            "type": manga_type,
            "desc": crate::filters::shadow_desc(&genres, &metadata),
            "chapter": metadata.get("_latest_chapter").cloned().unwrap_or_default(),
        }));
    }
    if !mangas.is_empty() {
        sections.push(json!({
            "title": "Rekomendasi Tersedia",
            "mangas": mangas
        }));
    }
    Value::Array(sections)
}

#[derive(Clone)]
pub struct OfflineDownload {
    pub chapter_url: String,
    pub manga_slug: String,
    pub manga_title: String,
    pub chapter_title: String,
    pub cover: String,
    pub page_count: i64,
    pub dir: PathBuf,
    pub created_at: String,
}

fn offline_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OfflineDownload> {
    Ok(OfflineDownload {
        chapter_url: row.get(0)?,
        manga_slug: row.get(1)?,
        manga_title: row.get(2)?,
        chapter_title: row.get(3)?,
        cover: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        page_count: row.get(5)?,
        dir: PathBuf::from(row.get::<_, String>(6)?),
        created_at: row.get(7)?,
    })
}

pub fn offline_upsert(item: &OfflineDownload) -> rusqlite::Result<()> {
    let conn = open()?;
    conn.execute(
        "INSERT INTO offline_downloads
            (chapter_url, manga_slug, manga_title, chapter_title, cover, page_count, dir, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         ON CONFLICT(chapter_url) DO UPDATE SET
            manga_slug = excluded.manga_slug,
            manga_title = excluded.manga_title,
            chapter_title = excluded.chapter_title,
            cover = excluded.cover,
            page_count = excluded.page_count,
            dir = excluded.dir",
        params![
            item.chapter_url,
            item.manga_slug,
            item.manga_title,
            item.chapter_title,
            item.cover,
            item.page_count,
            item.dir.to_string_lossy(),
        ],
    )?;
    Ok(())
}

pub fn offline_get(chapter_url: &str) -> Option<OfflineDownload> {
    let conn = open().ok()?;
    conn.query_row(
        "SELECT chapter_url, manga_slug, manga_title, chapter_title,
                COALESCE(cover, ''), page_count, dir, created_at
         FROM offline_downloads WHERE chapter_url = ?1",
        params![chapter_url],
        offline_row,
    )
    .optional()
    .ok()?
}

pub fn offline_list() -> Vec<OfflineDownload> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT chapter_url, manga_slug, manga_title, chapter_title,
                COALESCE(cover, ''), page_count, dir, created_at
         FROM offline_downloads
         ORDER BY datetime(created_at) DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], offline_row) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

pub fn offline_expired(days: u32) -> Vec<OfflineDownload> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT chapter_url, manga_slug, manga_title, chapter_title,
                COALESCE(cover, ''), page_count, dir, created_at
         FROM offline_downloads
         WHERE datetime(created_at) < datetime('now', ?1)",
    ) else {
        return Vec::new();
    };
    let cutoff = format!("-{days} days");
    stmt.query_map([cutoff], offline_row)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub fn offline_delete(chapter_url: &str) -> rusqlite::Result<Option<PathBuf>> {
    let conn = open()?;
    let dir: Option<String> = conn
        .query_row(
            "SELECT dir FROM offline_downloads WHERE chapter_url = ?1",
            params![chapter_url],
            |row| row.get(0),
        )
        .optional()?;
    conn.execute(
        "DELETE FROM offline_downloads WHERE chapter_url = ?1",
        params![chapter_url],
    )?;
    Ok(dir.map(PathBuf::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "toonamora-db-test-{}-{tag}-{next}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const OFFLINE_SCHEMA: &str = "CREATE TABLE offline_downloads (
        chapter_url TEXT PRIMARY KEY,
        manga_slug TEXT NOT NULL,
        manga_title TEXT NOT NULL,
        chapter_title TEXT NOT NULL,
        cover TEXT NOT NULL DEFAULT '',
        page_count INTEGER NOT NULL,
        dir TEXT NOT NULL,
        created_at TEXT NOT NULL
    );";

    #[test]
    fn pustaka_genre_filters_parse_multiple_genres_and_aliases() {
        assert_eq!(
            parse_pustaka_genre_filters(
                "genre/Comedy, romance, other/berwarna, end, populer-update, comedy, tamat"
            ),
            vec![
                PustakaGenreFilter::Regular("comedy".to_string()),
                PustakaGenreFilter::Regular("romance".to_string()),
                PustakaGenreFilter::FullColor,
                PustakaGenreFilter::StatusEnd,
            ]
        );
        assert!(parse_pustaka_genre_filters(" , genre/ , populer-update ").iter().all(|filter| {
            !matches!(filter, PustakaGenreFilter::Regular(slug) if slug.is_empty())
        }));
    }

    #[test]
    fn catalog_fingerprint_tracks_container_changes() {
        let base = vec![7u8; 200 * 1024];
        let fingerprint = catalog_fingerprint(&base);
        assert_eq!(fingerprint, catalog_fingerprint(&base));
        assert_ne!(fingerprint, catalog_fingerprint(&vec![8u8; 200 * 1024]));

        let mut changed_tail = base.clone();
        let last = changed_tail.len() - 1;
        changed_tail[last] = 9;
        assert_ne!(fingerprint, catalog_fingerprint(&changed_tail));
    }

    fn search_slugs(docs: &[SearchDoc], query: &str) -> Vec<String> {
        rank_search_docs(docs, query)
            .into_iter()
            .map(|index| docs[index].slug.clone())
            .collect()
    }

    fn search_fixture() -> Vec<SearchDoc> {
        vec![
            make_search_doc("one-piece", "One Piece", "", "2026-12-01"),
            make_search_doc("one-punch-man", "One Punch Man", "", "2026-12-02"),
            make_search_doc("rezero", "Re:Zero kara Hajimeru Isekai Seikatsu", "Re:Zero", "2026-12-03"),
            make_search_doc("bleach", "Bleach", "", "2026-12-04"),
            make_search_doc("naruto", "Naruto", "", "2026-12-05"),
            make_search_doc("pokemon", "Pokémon Adventures", "", "2026-12-06"),
            make_search_doc("kemono", "Mono no Kemonogurashi", "", "2026-12-07"),
            make_search_doc("invincible", "The Invincible Ancestor in Modern World", "", "2026-12-08"),
            make_search_doc("aot", "Attack on Titan", "", "2026-12-09"),
            make_search_doc("op-gakuen", "One Piece Gakuen", "", "2026-12-10"),
            make_search_doc("boruto-id", "boruto id", "Boruto: Putra Naruto", "2026-12-20"),
        ]
    }

    #[test]
    fn search_matches_compact_titles_and_small_typos() {
        let docs = search_fixture();
        assert_eq!(search_slugs(&docs, "onepiece")[0], "one-piece");
        assert_eq!(search_slugs(&docs, "ONEPIECE")[0], "one-piece");

        let typos = search_slugs(&docs, "onepice");
        assert!(typos.contains(&"one-piece".to_string()));
        assert!(typos.contains(&"op-gakuen".to_string()));
        assert!(!typos.contains(&"kemono".to_string()));
        assert!(search_slugs(&docs, "onepiecee").contains(&"one-piece".to_string()));
        assert!(search_slugs(&docs, "one peice").contains(&"one-piece".to_string()));

        assert_eq!(search_slugs(&docs, "bleahc")[0], "bleach");
        assert_eq!(search_slugs(&docs, "bleac")[0], "bleach");
        let naruto = search_slugs(&docs, "narutoo");
        assert_eq!(naruto[0], "naruto");
        assert!(naruto.contains(&"boruto-id".to_string()));
        assert_eq!(search_slugs(&docs, "rezero")[0], "rezero");
        assert_eq!(search_slugs(&docs, "pokemon")[0], "pokemon");
        assert_eq!(search_slugs(&docs, "atack on titan")[0], "aot");
    }

    #[test]
    fn search_fuzzy_matches_stay_on_word_boundaries() {
        let docs = search_fixture();
        let pokemon = search_slugs(&docs, "pokemon");
        assert!(!pokemon.contains(&"kemono".to_string()));
        let bleach = search_slugs(&docs, "bleahc");
        assert!(!bleach.contains(&"invincible".to_string()));
    }

    #[test]
    fn search_ranks_exact_before_prefix_before_contains() {
        let docs = vec![
            make_search_doc("a", "Gakuen One Piece", "", "2026-12-03"),
            make_search_doc("b", "One Piece Gakuen", "", "2026-12-02"),
            make_search_doc("c", "One Piece", "", "2026-12-01"),
        ];
        let slugs = search_slugs(&docs, "onepiece");
        assert_eq!(slugs[0], "c");
        assert_eq!(slugs[1], "b");
        assert_eq!(slugs[2], "a");

        let pieces = search_slugs(&docs, "piece");
        assert_eq!(pieces[0], "c");
    }

    #[test]
    fn search_matches_tokens_in_any_order_and_filters_noise() {
        let docs = vec![
            make_search_doc("luffy", "One Piece: Luffy", "", "2026-12-01"),
            make_search_doc("naruto", "Naruto", "", "2026-12-02"),
        ];
        assert_eq!(search_slugs(&docs, "luffy one")[0], "luffy");
        assert!(search_slugs(&docs, "zzzzzz").is_empty());
        assert!(search_slugs(&docs, "!!!").is_empty());
        assert_eq!(search_slugs(&docs, "bleach"), Vec::<String>::new());
    }

    #[test]
    fn search_breaks_ties_by_latest_date_then_slug() {
        let docs = vec![
            make_search_doc("lama", "One Piece", "", "2026-12-01"),
            make_search_doc("baru", "One Piece", "", "2026-12-05"),
        ];
        assert_eq!(search_slugs(&docs, "one piece")[0], "baru");
    }

    #[test]
    fn migrates_offline_downloads_into_container() {
        let dir = temp_dir("migrate");
        let raw = dir.join("old.db");
        let source = dir.join("source.db");
        let container = dir.join("play.db.omz");

        let old = Connection::open(&raw).unwrap();
        old.execute_batch(&format!(
            "{OFFLINE_SCHEMA}
             INSERT INTO offline_downloads
                (chapter_url, manga_slug, manga_title, chapter_title, cover, page_count, dir, created_at)
             VALUES ('vfs://uji', 'slug-uji', 'Judul', 'Chapter 1', '', 3, '/tmp/unduhan', '2026-11-17T00:00:00.000Z');"
        ))
        .unwrap();
        drop(old);

        let catalog = Connection::open(&source).unwrap();
        catalog
            .execute_batch(&format!(
                "{OFFLINE_SCHEMA} CREATE TABLE items(id INTEGER PRIMARY KEY);"
            ))
            .unwrap();
        drop(catalog);
        crate::db_vfs::pack(
            &source,
            &container,
            &crate::db_vfs::PackOptions {
                chunk_size: 64 * 1024,
                level: 3,
                verify: true,
                verbose: false,
            },
        )
        .unwrap();

        migrate_offline_downloads(&raw, &container).unwrap();

        let conn = crate::db_vfs::open_container_with_flags(
            &container,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let (slug, count): (String, i64) = conn
            .query_row(
                "SELECT manga_slug, page_count FROM offline_downloads WHERE chapter_url='vfs://uji'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(slug, "slug-uji");
        assert_eq!(count, 3);
    }

    #[test]
    fn merge_keeps_local_rows_and_adds_missing_ones() {
        let dir = temp_dir("merge-catalog");
        let local_raw = dir.join("local.db");
        let bundled_raw = dir.join("bundled.db");
        let local_container = dir.join("play.db.omz");
        let bundled_container = dir.join("bundled.omz");

        let local = init_at(&local_raw).unwrap();
        local
            .execute(
                "INSERT INTO web_manga_detail
                    (slug, title, cover, desc, genres, chapters, metadata)
                 VALUES ('lokal', 'Judul Lokal', '', '', '[]', '{}', '{}')",
                [],
            )
            .unwrap();
        local
            .execute(
                "INSERT INTO offline_downloads
                    (chapter_url, manga_slug, manga_title, chapter_title, cover, page_count, dir, created_at)
                 VALUES ('vfs://lokal', 'lokal', 'Judul Lokal', 'Chapter 1', '', 1, '/tmp/lokal', '2026-12-14T00:00:00.000Z')",
                [],
            )
            .unwrap();
        drop(local);

        let bundled = init_at(&bundled_raw).unwrap();
        bundled
            .execute(
                "INSERT INTO web_manga_detail
                    (slug, title, cover, desc, genres, chapters, metadata)
                 VALUES ('lokal', 'Judul Bundel', '', '', '[]', '{}', '{}')",
                [],
            )
            .unwrap();
        bundled
            .execute(
                "INSERT INTO web_manga_detail
                    (slug, title, cover, desc, genres, chapters, metadata)
                 VALUES ('bundel', 'Judul Baru', '', '', '[]', '{}', '{}')",
                [],
            )
            .unwrap();
        bundled
            .execute(
                "INSERT INTO web_chapter_pages (chapter_url, title, pages)
                 VALUES ('https://contoh/bundel/1', 'Chapter 1', '[]')",
                [],
            )
            .unwrap();
        drop(bundled);

        let options = crate::db_vfs::PackOptions {
            chunk_size: 64 * 1024,
            level: 3,
            verify: true,
            verbose: false,
        };
        crate::db_vfs::pack(&local_raw, &local_container, &options).unwrap();
        crate::db_vfs::pack(&bundled_raw, &bundled_container, &options).unwrap();
        let embedded = std::fs::read(&bundled_container).unwrap();

        let added = merge_bundled_catalog(&local_container, &embedded).unwrap();
        assert!(added >= 2, "baris baru yang ditambahkan: {added}");

        let conn = crate::db_vfs::open_container_with_flags(
            &local_container,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let local_title: String = conn
            .query_row(
                "SELECT title FROM web_manga_detail WHERE slug='lokal'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(local_title, "Judul Lokal");
        let bundled_title: String = conn
            .query_row(
                "SELECT title FROM web_manga_detail WHERE slug='bundel'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(bundled_title, "Judul Baru");
        let downloads: i64 = conn
            .query_row("SELECT COUNT(*) FROM offline_downloads", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(downloads, 1);
    }

    #[test]
    fn external_detail_keeps_source_and_external_url() {
        let dir = temp_dir("external-detail");
        let path = dir.join("play.db");
        let conn = init_at(&path).unwrap();
        let slug = "wurmz~manhwa/uji";
        conn.execute(
            "INSERT INTO web_manga_detail
                (slug, title, cover, desc, genres, chapters, metadata, source, external_url)
             VALUES (?, 'Lama', '', '', '[]', '{}', '{}', 'wurmz', 'https://wurmz.net/detail/manhwa/uji')",
            params![slug],
        )
        .unwrap();
        let detail = MangaDetail {
            title: "Baru".to_string(),
            cover: "https://wurmz.net/cover.jpg".to_string(),
            desc: "Sinopsis".to_string(),
            genres: vec!["Action".to_string()],
            chapters: vec![Chapter {
                num: 2.0,
                url: "https://wurmz.net/detail/manhwa/uji/chapter/2".to_string(),
                label: "Ch. 2".to_string(),
                date: "2 hari lalu".to_string(),
            }],
            metadata: BTreeMap::from([
                ("Tipe:".to_string(), "Manhwa".to_string()),
                ("_chapter_interval_days".to_string(), "7.00".to_string()),
            ]),
            source: "wurmz".to_string(),
            source_label: "Wurmz".to_string(),
            external_url: "https://wurmz.net/detail/manhwa/uji".to_string(),
            ..Default::default()
        };

        write_external_detail_with(&conn, slug, &detail, "wurmz").unwrap();

        let (title, source, external, chapters): (String, String, String, String) = conn
            .query_row(
                "SELECT title, source, external_url, chapters FROM web_manga_detail WHERE slug=?",
                params![slug],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(title, "Baru");
        assert_eq!(source, "wurmz");
        assert_eq!(external, detail.external_url);
        assert_eq!(decode_chapters(&chapters).len(), 1);
    }

    #[test]
    fn sync_detail_roundtrip_uses_compact_chapters() {
        let dir = temp_dir("sync");
        let path = dir.join("play.db");
        let conn = init_at(&path).unwrap();
        let row = crate::catalog_sync::SyncRow {
            source: "wurmz".to_string(),
            slug: "wurmz~manhwa/uji".to_string(),
            title: "Uji".to_string(),
            cover: "https://wurmz.net/cover.jpg".to_string(),
            desc: "Sinopsis".to_string(),
            genres: vec!["Action".to_string()],
            chapters: vec![Chapter {
                num: 1.0,
                url: "https://wurmz.net/detail/manhwa/uji/chapter/1".to_string(),
                label: "Chapter 1".to_string(),
                date: "01/02/2024".to_string(),
            }],
            metadata: BTreeMap::from([
                ("_source".to_string(), "wurmz".to_string()),
                ("_chapter_count".to_string(), "1".to_string()),
            ]),
            external_url: "https://wurmz.net/detail/manhwa/uji".to_string(),
            is_adult: false,
        };

        upsert_sync_detail(&conn, &row).unwrap();
        upsert_sync_state(&conn, "wurmz", &row.slug, &row.external_url, "ok", None).unwrap();

        let (title, chapters, source, external): (String, String, String, String) = conn
            .query_row(
                "SELECT title, chapters, source, external_url FROM web_manga_detail WHERE slug=?",
                params![row.slug],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(title, "Uji");
        assert!(chapters.starts_with('{'));
        let decoded = decode_chapters(&chapters);
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].label, "Chapter 1");
        assert_eq!(source, "wurmz");
        assert_eq!(external, row.external_url);

        let genres: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM web_manga_genres WHERE slug=?",
                params![row.slug],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(genres, 1);
        assert!(sync_done(&conn, "wurmz", false).unwrap().contains(&row.slug));
    }

    #[test]
    fn lfs_pointer_prefers_compressed_container() {
        let dir = temp_dir("lfs-pointer");
        let raw = dir.join("play.db");
        let container = dir.join("play.db.omz");

        std::fs::write(&raw, "version https://git-lfs.github.com/spec/v1\n").unwrap();
        std::fs::write(&container, b"").unwrap();
        assert!(uses_compressed(&raw));

        std::fs::write(&raw, b"SQLite format 3\0").unwrap();
        assert!(!uses_compressed(&raw));

        std::fs::remove_file(&raw).unwrap();
        assert!(uses_compressed(&raw));

        std::fs::remove_file(&container).unwrap();
        assert!(!uses_compressed(&raw));
    }
}
