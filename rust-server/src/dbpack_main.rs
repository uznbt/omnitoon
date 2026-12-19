use std::path::PathBuf;
use std::process::ExitCode;

use toonamora::db_vfs::{self, PackOptions};
use toonamora::models::{decode_chapters, encode_chapters};
use rusqlite::{Connection, params};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        usage();
        return ExitCode::FAILURE;
    };
    let rest: Vec<String> = args.collect();
    let result = match command.as_str() {
        "pack" => pack(&rest),
        "compact" => compact(&rest),
        "check" => check(&rest),
        "info" => info(&rest),
        "unpack" => unpack(&rest),
        "sql" => sql(&rest),
        "help" | "-h" | "--help" => {
            usage();
            Ok(())
        }
        other => Err(format!("perintah tidak dikenal: {other}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[toonamora-dbpack] {err}");
            ExitCode::FAILURE
        }
    }
}

fn usage() {
    eprintln!(
        "pemakaian:
  toonamora-dbpack compact <play.db>
  toonamora-dbpack pack <play.db> [play.db.omz] [--chunk-size N] [--level 1..19] [--no-verify] [--quiet]
  toonamora-dbpack info <play.db.omz>
  toonamora-dbpack check <play.db.omz>
  toonamora-dbpack unpack <play.db.omz> <hasil.db>
  toonamora-dbpack sql <play.db.omz> \"<sql>\""
    );
}

fn option_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn positional(args: &[String]) -> Vec<&String> {
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if arg == "--chunk-size" || arg == "--level" {
            skip = true;
            continue;
        }
        if arg.starts_with("--") {
            continue;
        }
        out.push(arg);
    }
    out
}

fn pack(args: &[String]) -> Result<(), String> {
    let positional = positional(args);
    let source = positional
        .first()
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "sumber play.db belum diberikan".to_string())?;
    let container = positional
        .get(1)
        .map(|value| PathBuf::from(value.as_str()))
        .unwrap_or_else(|| db_vfs::container_path(&source));
    let chunk_size = option_value(args, "--chunk-size")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|err| format!("--chunk-size tidak valid: {err}"))
        })
        .transpose()?
        .unwrap_or(db_vfs::DEFAULT_CHUNK_SIZE);
    let level = option_value(args, "--level")
        .map(|value| {
            value
                .parse::<i32>()
                .map_err(|err| format!("--level tidak valid: {err}"))
        })
        .transpose()?
        .unwrap_or(19);
    let options = PackOptions {
        chunk_size,
        level,
        verify: !args.iter().any(|arg| arg == "--no-verify"),
        verbose: !args.iter().any(|arg| arg == "--quiet"),
    };
    eprintln!(
        "[toonamora-dbpack] pack {} -> {} (chunk {} KiB, zstd {level})",
        source.display(),
        container.display(),
        chunk_size / 1024
    );
    let stats = db_vfs::pack(&source, &container, &options)?;
    println!("container : {}", container.display());
    println!("mentah    : {} byte", stats.raw_bytes);
    println!("terkompres: {} byte", stats.compressed_bytes);
    println!("chunk     : {}", stats.chunks);
    println!("rasio     : {:.2}x", stats.ratio());
    println!("sha256    : {}", stats.source_sha256);
    println!("waktu     : {:.1} s", stats.elapsed_ms as f64 / 1000.0);
    println!(
        "verifikasi: {}",
        if stats.verified { "ok" } else { "dilewati" }
    );
    Ok(())
}

fn compact(args: &[String]) -> Result<(), String> {
    let positional = positional(args);
    let path = positional
        .first()
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "database belum diberikan".to_string())?;
    let before = std::fs::metadata(&path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let conn = Connection::open(&path).map_err(|err| format!("buka {}: {err}", path.display()))?;
    let rows: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT slug, chapters FROM web_manga_detail")
            .map_err(|err| format!("siapkan query: {err}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|err| format!("baca chapter: {err}"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|err| format!("baca baris: {err}"))?
    };
    let total = rows.len();
    let mut changed = 0usize;
    let tx = conn
        .unchecked_transaction()
        .map_err(|err| format!("mulai transaksi: {err}"))?;
    {
        let mut stmt = tx
            .prepare("UPDATE web_manga_detail SET chapters=? WHERE slug=?")
            .map_err(|err| format!("siapkan update: {err}"))?;
        for (slug, raw) in rows {
            let compact = encode_chapters(&decode_chapters(&raw));
            if compact != raw {
                stmt.execute(params![compact, slug])
                    .map_err(|err| format!("update {slug}: {err}"))?;
                changed += 1;
            }
        }
    }
    tx.commit().map_err(|err| format!("commit: {err}"))?;
    conn.execute_batch("VACUUM;")
        .map_err(|err| format!("vacuum: {err}"))?;
    let after = std::fs::metadata(&path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    println!("database : {}", path.display());
    println!("baris    : {total}");
    println!("diubah   : {changed}");
    println!("ukuran   : {before} -> {after} byte");
    Ok(())
}

fn info(args: &[String]) -> Result<(), String> {
    let positional = positional(args);
    let container = positional
        .first()
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "container belum diberikan".to_string())?;
    let meta = db_vfs::read_meta(&container)?;
    println!("format      : {}", db_vfs::FORMAT);
    println!("ukuran logis: {} byte", meta.logical_size);
    println!("chunk size  : {} byte", meta.chunk_size);
    println!("jumlah chunk: {}", meta.chunks);
    let conn = db_vfs::open_container_with_flags(&container, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .map_err(|err| format!("daftar tabel: {err}"))?;
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .map_err(|err| format!("query tabel: {err}"))?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(|err| format!("baca tabel: {err}"))?;
    for table in tables {
        let quoted = table.replace('"', "\"\"");
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM \"{quoted}\""), [], |row| {
                row.get(0)
            })
            .map_err(|err| format!("hitung {table}: {err}"))?;
        println!("{table:24} {count}");
    }
    Ok(())
}

fn check(args: &[String]) -> Result<(), String> {
    let positional = positional(args);
    let container = positional
        .first()
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "container belum diberikan".to_string())?;
    let report = db_vfs::check_container(&container)?;
    println!("integrity   : {}", report.integrity);
    println!("journal_mode: {}", report.journal_mode);
    println!("tabel       : {}", report.tables);
    println!("ukuran logis: {}", report.logical_size);
    println!("chunk       : {}", report.chunks);
    if report.integrity != "ok" {
        return Err("integrity_check gagal".to_string());
    }
    Ok(())
}

fn unpack(args: &[String]) -> Result<(), String> {
    let positional = positional(args);
    let container = positional
        .first()
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "container belum diberikan".to_string())?;
    let out = positional
        .get(1)
        .map(|value| PathBuf::from(value.as_str()))
        .ok_or_else(|| "path hasil belum diberikan".to_string())?;
    let written = db_vfs::unpack(&container, &out)?;
    println!("{} -> {} ({} byte)", container.display(), out.display(), written);
    Ok(())
}

fn sql(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("butuh <container> dan <sql>".to_string());
    }
    let container = PathBuf::from(&args[0]);
    let query = args[1..].join(" ");
    let conn = db_vfs::open_container_with_flags(
        &container,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(30))
        .map_err(|err| format!("busy_timeout: {err}"))?;
    let mut stmt = conn
        .prepare(&query)
        .map_err(|err| format!("siapkan SQL: {err}"))?;
    if stmt.column_count() == 0 {
        drop(stmt);
        conn.execute_batch(&query)
            .map_err(|err| format!("jalankan SQL: {err}"))?;
        return Ok(());
    }
    let columns = stmt.column_count();
    let names: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    println!("{}", names.join("|"));
    let mut rows = stmt.query([]).map_err(|err| format!("query: {err}"))?;
    while let Some(row) = rows.next().map_err(|err| format!("baris: {err}"))? {
        let mut values = Vec::with_capacity(columns);
        for index in 0..columns {
            let value: rusqlite::types::Value = row
                .get(index)
                .map_err(|err| format!("kolom {index}: {err}"))?;
            values.push(match value {
                rusqlite::types::Value::Null => "NULL".to_string(),
                rusqlite::types::Value::Integer(number) => number.to_string(),
                rusqlite::types::Value::Real(number) => number.to_string(),
                rusqlite::types::Value::Text(text) => text,
                rusqlite::types::Value::Blob(blob) => {
                    format!("<{} byte>", blob.len())
                }
            });
        }
        println!("{}", values.join("|"));
    }
    Ok(())
}
