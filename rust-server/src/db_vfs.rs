//! Compressed SQLite storage for ToonAmora.
//!
//! The logical database (`play.db`) is stored as fixed-size chunks inside an
//! ordinary SQLite container (`play.db.omz`). Each chunk is compressed with
//! Zstandard and committed in the same transaction as its metadata. A small
//! custom VFS presents the container to SQLite as a normal read/write database
//! file, so the app never has to unpack the 200+ MiB database.
//!
//! Design notes:
//!
//! * The container is a normal SQLite database, so SQLite handles B-trees,
//!   free-page reuse and crash recovery. We only translate a byte range of the
//!   logical file into a chunk row.
//! * Every SQLite connection gets its own container connection. That gives us
//!   read-your-writes for the writer and stable snapshots for readers without
//!   sharing an outer transaction between connections.
//! * The inner database must use a rollback journal (`journal_mode=DELETE`).
//!   WAL needs shared memory and is not supported by this VFS.
//! * Reads cache decoded chunks per connection. A global commit generation
//!   invalidates caches after another connection commits.
//!
//! The packer is deliberately separate from the VFS: [`pack`] snapshots a raw
//! database with SQLite's backup API, so a live WAL database is handled
//! correctly.

// All VFS entry points below are `unsafe extern "C"` because SQLite hands us
// raw pointers. Edition 2024 asks for an inner `unsafe` block in every one of
// them; the whole module is already audited as one unsafe boundary.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Component, Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::ffi::{
    self, sqlite3_file, sqlite3_int64, sqlite3_io_methods, sqlite3_vfs,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

/// Name used by `SQLITE_OPEN_VFS` / `Connection::open_with_flags_and_vfs`.
pub const VFS_NAME: &str = "toonamora";

/// Marker stored in the container's `meta` table.
pub const FORMAT: &str = "toonamora-zstd-v1";

/// Container marker written before the rename. Still accepted so the bundled
/// catalog opens until it is repacked with the current format.
pub const LEGACY_FORMAT: &str = "omnitoon-zstd-v1";

/// Default container chunk size. Setiap koneksi SQLite membuka cache chunk
/// sendiri, jadi chunk besar membuat pembacaan acak jauh lebih lambat.
/// Benchmark katalog: 512 KiB ±24 ms/detail, 2 MiB ±106 ms/detail.
pub const DEFAULT_CHUNK_SIZE: usize = 512 * 1024;

/// Rewriting a chunk with level 9 is fast enough for UI writes and keeps the
/// container close to its original size.
pub const DEFAULT_WRITE_LEVEL: i32 = 9;

const DEFAULT_CACHE_BYTES: usize = 16 * 1024 * 1024;
const DIRTY_FLUSH_BYTES: usize = 32 * 1024 * 1024;

const LOCK_NONE: c_int = 0;
const LOCK_SHARED: c_int = 1;
const LOCK_RESERVED: c_int = 2;
const LOCK_PENDING: c_int = 3;
const LOCK_EXCLUSIVE: c_int = 4;

type Result<T> = std::result::Result<T, String>;

// ---------------------------------------------------------------------------
// Paths and registry
// ---------------------------------------------------------------------------

/// Container path for a logical database: `play.db` -> `play.db.omz`.
pub fn container_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(".omz");
    PathBuf::from(name)
}

/// Lexically absolute path. The file does not need to exist.
pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::Prefix(_) => out.push(component.as_os_str()),
            Component::Normal(part) => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

struct Shared {
    container: PathBuf,
    chunk_size: usize,
    logical_size: AtomicU64,
    generation: AtomicU64,
    locks: Mutex<LockState>,
    next_handle: AtomicU64,
}

#[derive(Default)]
struct LockState {
    shared: u32,
    reserved: Option<u64>,
    pending: Option<u64>,
    exclusive: Option<u64>,
}

#[derive(Default)]
struct Registry {
    by_logical: HashMap<PathBuf, Arc<Shared>>,
    by_container: HashMap<PathBuf, Arc<Shared>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone)]
pub struct ContainerMeta {
    pub chunk_size: usize,
    pub logical_size: u64,
    pub chunks: u64,
}

/// Read and validate the container metadata without touching the VFS.
pub fn read_meta(container: &Path) -> Result<ContainerMeta> {
    // Prefer read-write so a hot outer journal from a crash is rolled back
    // before the metadata is read. Read-only files still work via the
    // fallback.
    let conn = Connection::open_with_flags(container, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .or_else(|_| {
            Connection::open_with_flags(container, OpenFlags::SQLITE_OPEN_READ_ONLY)
        })
        .map_err(|err| format!("buka container {}: {err}", container.display()))?;
    let _ = conn.busy_timeout(Duration::from_secs(30));
    let format: String = conn
        .query_row("SELECT value FROM meta WHERE key='format'", [], |row| {
            row.get(0)
        })
        .map_err(|err| format!("container tidak dikenal (meta.format): {err}"))?;
    if format != FORMAT && format != LEGACY_FORMAT {
        return Err(format!(
            "format container {format:?} tidak didukung (butuh {FORMAT:?} atau {LEGACY_FORMAT:?})"
        ));
    }
    let chunk_size: i64 = read_meta_i64(&conn, "chunk_size")?;
    let logical_size: i64 = read_meta_i64(&conn, "logical_size")?;
    if chunk_size < 4096 || chunk_size > 16 * 1024 * 1024 || !(chunk_size as u64).is_power_of_two() {
        return Err(format!("chunk_size container tidak valid: {chunk_size}"));
    }
    if logical_size < 0 {
        return Err(format!("logical_size container tidak valid: {logical_size}"));
    }
    let chunks: i64 = conn
        .query_row("SELECT COUNT(*) FROM chunks", [], |row| row.get(0))
        .map_err(|err| format!("hitung chunk container: {err}"))?;
    let expected = if logical_size == 0 {
        0
    } else {
        (logical_size as u64).div_ceil(chunk_size as u64)
    };
    if chunks as u64 != expected {
        return Err(format!(
            "jumlah chunk tidak cocok: ada {chunks}, seharusnya {expected}"
        ));
    }
    Ok(ContainerMeta {
        chunk_size: chunk_size as usize,
        logical_size: logical_size as u64,
        chunks: chunks as u64,
    })
}

fn read_meta_i64(conn: &Connection, key: &str) -> Result<i64> {
    let raw: String = conn
        .query_row("SELECT value FROM meta WHERE key=?1", [key], |row| row.get(0))
        .map_err(|err| format!("meta.{key}: {err}"))?;
    raw.parse::<i64>()
        .map_err(|err| format!("meta.{key} bukan angka: {err}"))
}

/// Register a logical database path so the VFS maps it to `container`.
///
/// Re-registering the same logical path replaces the mapping. Existing open
/// connections keep their old state, so do not repack a container while the
/// app is running.
pub fn register_compressed(logical: &Path, container: &Path) -> Result<()> {
    ensure_registered()?;
    let logical = normalize_path(logical);
    let container = normalize_path(container);
    {
        let mut registry = lock_unpoisoned(registry());
        if let Some(existing) = registry.by_container.get(&container).cloned() {
            registry.by_logical.insert(logical, existing);
            return Ok(());
        }
    }
    let meta = read_meta(&container)?;
    let shared = Arc::new(Shared {
        container: container.clone(),
        chunk_size: meta.chunk_size,
        logical_size: AtomicU64::new(meta.logical_size),
        generation: AtomicU64::new(0),
        locks: Mutex::new(LockState::default()),
        next_handle: AtomicU64::new(1),
    });
    let mut registry = lock_unpoisoned(registry());
    if let Some(existing) = registry.by_container.get(&container).cloned() {
        registry.by_logical.insert(logical, existing);
        return Ok(());
    }
    registry
        .by_container
        .insert(container, Arc::clone(&shared));
    registry.by_logical.insert(logical, shared);
    Ok(())
}

/// Remove the mapping for a logical path. Open connections keep working.
pub fn unregister_compressed(logical: &Path) {
    let logical = normalize_path(logical);
    let mut registry = lock_unpoisoned(registry());
    if let Some(shared) = registry.by_logical.remove(&logical) {
        let container = shared.container.clone();
        let still_used = registry
            .by_logical
            .values()
            .any(|other| Arc::ptr_eq(other, &shared));
        if !still_used {
            registry.by_container.remove(&container);
        }
    }
}

fn find_shared(logical: &Path) -> Option<Arc<Shared>> {
    lock_unpoisoned(registry())
        .by_logical
        .get(logical)
        .cloned()
}

fn is_registered(logical: &Path) -> bool {
    lock_unpoisoned(registry())
        .by_logical
        .contains_key(logical)
}

/// Open a container through a synthetic logical path. Useful for the packer
/// verifier and for the one-time migration, without disturbing `play.db`.
pub fn open_container(container: &Path) -> Result<Connection> {
    open_container_with_flags(container, OpenFlags::SQLITE_OPEN_READ_WRITE)
}

pub fn open_container_with_flags(
    container: &Path,
    flags: OpenFlags,
) -> Result<Connection> {
    let container = normalize_path(container);
    let mut logical_name = container.as_os_str().to_os_string();
    logical_name.push(".logical");
    let logical = normalize_path(Path::new(&logical_name));
    register_compressed(&logical, &container)?;
    let result = Connection::open_with_flags_and_vfs(&logical, flags, VFS_NAME)
        .map_err(|err| format!("buka container {} lewat VFS: {err}", container.display()));
    unregister_compressed(&logical);
    result
}

/// Close cached state for tests and callers that are about to replace a file.
pub fn clear_registry() {
    let mut registry = lock_unpoisoned(registry());
    registry.by_logical.clear();
    registry.by_container.clear();
}

// ---------------------------------------------------------------------------
// Chunk cache and store
// ---------------------------------------------------------------------------

struct CacheEntry {
    data: Arc<Vec<u8>>,
    generation: u64,
    last_used: u64,
}

struct Cache {
    map: HashMap<u32, CacheEntry>,
    bytes: usize,
    max_bytes: usize,
    tick: u64,
}

impl Cache {
    fn new(max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            bytes: 0,
            max_bytes,
            tick: 0,
        }
    }

    fn get(&mut self, id: u32, generation: u64) -> Option<Arc<Vec<u8>>> {
        if let Some(entry) = self.map.get(&id) {
            if entry.generation == generation {
                self.tick += 1;
                let tick = self.tick;
                let data = Arc::clone(&entry.data);
                if let Some(entry) = self.map.get_mut(&id) {
                    entry.last_used = tick;
                }
                return Some(data);
            }
            if let Some(removed) = self.map.remove(&id) {
                self.bytes = self.bytes.saturating_sub(removed.data.len());
            }
        }
        None
    }

    fn take(&mut self, id: u32) -> Option<Vec<u8>> {
        let entry = self.map.remove(&id)?;
        self.bytes = self.bytes.saturating_sub(entry.data.len());
        Some(
            Arc::try_unwrap(entry.data)
                .unwrap_or_else(|shared| shared.as_ref().clone()),
        )
    }

    fn insert(&mut self, id: u32, data: Vec<u8>, generation: u64) {
        if data.len() > self.max_bytes {
            return;
        }
        if let Some(old) = self.map.remove(&id) {
            self.bytes = self.bytes.saturating_sub(old.data.len());
        }
        while self.bytes + data.len() > self.max_bytes && !self.map.is_empty() {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(id, _)| *id);
            if let Some(id) = oldest {
                if let Some(removed) = self.map.remove(&id) {
                    self.bytes = self.bytes.saturating_sub(removed.data.len());
                }
            } else {
                break;
            }
        }
        self.tick += 1;
        self.bytes += data.len();
        self.map.insert(
            id,
            CacheEntry {
                data: Arc::new(data),
                generation,
                last_used: self.tick,
            },
        );
    }

    fn retain_below(&mut self, limit: u64) {
        let before = self.map.len();
        self.map.retain(|id, entry| {
            if (*id as u64) < limit {
                true
            } else {
                self.bytes = self.bytes.saturating_sub(entry.data.len());
                false
            }
        });
        let _ = before;
    }

    fn clear(&mut self) {
        self.map.clear();
        self.bytes = 0;
    }
}

fn io_err(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(err.to_string())
}

struct Store {
    shared: Arc<Shared>,
    conn: Connection,
    cache: Cache,
    dirty: HashMap<u32, Vec<u8>>,
    flushed: HashSet<u32>,
    in_txn: bool,
    pending_size: Option<u64>,
    handle: u64,
    lock_level: c_int,
    read_only: bool,
}

impl Store {
    fn open(shared: Arc<Shared>, read_only: bool) -> Result<Self> {
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let conn = Connection::open_with_flags(&shared.container, flags)
            .map_err(|err| format!("buka container {}: {err}", shared.container.display()))?;
        conn.busy_timeout(Duration::from_secs(30))
            .map_err(|err| format!("busy_timeout container: {err}"))?;
        if !read_only {
            let mode: String = conn
                .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
                .map_err(|err| format!("journal_mode container: {err}"))?;
            if !mode.eq_ignore_ascii_case("delete") {
                return Err(format!(
                    "container harus memakai journal_mode=DELETE, bukan {mode}"
                ));
            }
            let _ = conn.pragma_update(None, "synchronous", "FULL");
        }
        let _ = conn.pragma_update(None, "cache_size", -4096i64);
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let handle = shared.next_handle.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            shared,
            conn,
            cache: Cache::new(cache_bytes()),
            dirty: HashMap::new(),
            flushed: HashSet::new(),
            in_txn: false,
            pending_size: None,
            handle,
            lock_level: LOCK_NONE,
            read_only,
        })
    }

    fn logical_size(&self) -> u64 {
        self.pending_size
            .unwrap_or_else(|| self.shared.logical_size.load(Ordering::Acquire))
    }

    fn read(&mut self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let size = self.logical_size();
        if offset >= size {
            out.fill(0);
            return Ok(0);
        }
        let end = offset.saturating_add(out.len() as u64).min(size);
        let chunk_size = self.shared.chunk_size as u64;
        let mut done = 0usize;
        while (offset + done as u64) < end {
            let absolute = offset + done as u64;
            let id = (absolute / chunk_size) as u32;
            let in_chunk = (absolute % chunk_size) as usize;
            let want = ((chunk_size - in_chunk as u64) as usize).min((end - absolute) as usize);
            self.read_chunk_part(id, in_chunk, &mut out[done..done + want])?;
            done += want;
        }
        if done < out.len() {
            out[done..].fill(0);
        }
        Ok(done)
    }

    fn read_chunk_part(&mut self, id: u32, offset: usize, out: &mut [u8]) -> io::Result<()> {
        if let Some(buf) = self.dirty.get(&id) {
            copy_chunk(buf, offset, out);
            return Ok(());
        }
        if self.flushed.contains(&id) {
            let raw = self.fetch_chunk(id)?;
            copy_chunk(&raw, offset, out);
            return Ok(());
        }
        let generation = self.shared.generation.load(Ordering::Acquire);
        if let Some(buf) = self.cache.get(id, generation) {
            copy_chunk(&buf, offset, out);
            return Ok(());
        }
        let raw = self.fetch_chunk(id)?;
        copy_chunk(&raw, offset, out);
        self.cache.insert(id, raw, generation);
        Ok(())
    }

    fn fetch_chunk(&mut self, id: u32) -> io::Result<Vec<u8>> {
        let start = id as u64 * self.shared.chunk_size as u64;
        if start >= self.logical_size() {
            return Ok(Vec::new());
        }
        let row = self
            .conn
            .query_row(
                "SELECT raw_len, crc, data FROM chunks WHERE id=?1",
                params![id as i64],
                |row| {
                    let raw_len: i64 = row.get(0)?;
                    let crc: i64 = row.get(1)?;
                    let data: Vec<u8> = row.get(2)?;
                    Ok((raw_len, crc, data))
                },
            )
            .optional()
            .map_err(io_err)?;
        let Some((raw_len, crc, blob)) = row else {
            return Ok(Vec::new());
        };
        if raw_len < 0 || raw_len as usize > self.shared.chunk_size {
            return Err(io_err(format!("raw_len chunk {id} tidak valid: {raw_len}")));
        }
        let raw = zstd::bulk::decompress(&blob, raw_len as usize).map_err(io_err)?;
        if raw.len() != raw_len as usize {
            return Err(io_err(format!(
                "panjang chunk {id} tidak cocok: {} != {raw_len}",
                raw.len()
            )));
        }
        if crc32fast::hash(&raw) != crc as u32 {
            return Err(io_err(format!("checksum chunk {id} rusak")));
        }
        Ok(raw)
    }

    fn take_chunk_buf(&mut self, id: u32) -> io::Result<Vec<u8>> {
        if let Some(buf) = self.dirty.remove(&id) {
            return Ok(buf);
        }
        self.flushed.remove(&id);
        if let Some(buf) = self.cache.take(id) {
            return Ok(buf);
        }
        self.fetch_chunk(id)
    }

    fn write(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        if self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::ReadOnlyFilesystem,
                "container dibuka read-only",
            ));
        }
        if data.is_empty() {
            return Ok(());
        }
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or_else(|| io_err("offset write meluap"))?;
        self.ensure_txn()?;
        let chunk_size = self.shared.chunk_size;
        let mut done = 0usize;
        while done < data.len() {
            let absolute = offset + done as u64;
            let id = (absolute / chunk_size as u64) as u32;
            let in_chunk = (absolute % chunk_size as u64) as usize;
            let want = (chunk_size - in_chunk).min(data.len() - done);
            let mut buf = self.take_chunk_buf(id)?;
            if buf.len() < in_chunk + want {
                buf.resize(in_chunk + want, 0);
            }
            buf[in_chunk..in_chunk + want].copy_from_slice(&data[done..done + want]);
            self.dirty.insert(id, buf);
            done += want;
        }
        if end > self.logical_size() {
            self.pending_size = Some(end);
        }
        self.maybe_flush()?;
        Ok(())
    }

    fn truncate(&mut self, size: u64) -> io::Result<()> {
        if self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::ReadOnlyFilesystem,
                "container dibuka read-only",
            ));
        }
        self.ensure_txn()?;
        self.pending_size = Some(size);
        let keep = size.div_ceil(self.shared.chunk_size as u64);
        self.dirty.retain(|id, _| (*id as u64) < keep);
        self.flushed.retain(|id| (*id as u64) < keep);
        self.cache.retain_below(keep);
        Ok(())
    }

    fn ensure_txn(&mut self) -> io::Result<()> {
        if !self.in_txn {
            self.conn.execute_batch("BEGIN IMMEDIATE").map_err(io_err)?;
            self.in_txn = true;
        }
        Ok(())
    }

    fn maybe_flush(&mut self) -> io::Result<()> {
        let bytes: usize = self.dirty.values().map(Vec::len).sum();
        if bytes >= DIRTY_FLUSH_BYTES {
            self.flush_dirty()?;
        }
        Ok(())
    }

    fn flush_dirty(&mut self) -> io::Result<()> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        let size = self.logical_size();
        let chunk_size = self.shared.chunk_size;
        let level = write_level();
        let dirty = std::mem::take(&mut self.dirty);
        {
            let mut stmt = self
                .conn
                .prepare_cached(
                    "INSERT INTO chunks(id, raw_len, crc, data) VALUES(?1, ?2, ?3, ?4)
                     ON CONFLICT(id) DO UPDATE SET
                        raw_len=excluded.raw_len, crc=excluded.crc, data=excluded.data",
                )
                .map_err(io_err)?;
            for (id, mut buf) in dirty {
                let start = id as u64 * chunk_size as u64;
                if start >= size {
                    continue;
                }
                let available = (size - start).min(chunk_size as u64) as usize;
                if buf.len() < available {
                    buf.resize(available, 0);
                }
                buf.truncate(available);
                if buf.is_empty() {
                    continue;
                }
                let crc = crc32fast::hash(&buf);
                let compressed = zstd::bulk::compress(&buf, level).map_err(io_err)?;
                stmt.execute(params![
                    id as i64,
                    buf.len() as i64,
                    crc as i64,
                    compressed
                ])
                .map_err(io_err)?;
                self.flushed.insert(id);
            }
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        if self.read_only {
            return Ok(());
        }
        if !self.in_txn && self.dirty.is_empty() && self.pending_size.is_none() {
            return Ok(());
        }
        let result = self.sync_inner();
        if result.is_err() {
            self.rollback();
        }
        result
    }

    fn sync_inner(&mut self) -> io::Result<()> {
        self.ensure_txn()?;
        self.flush_dirty()?;
        let size = self.logical_size();
        let chunk_size = self.shared.chunk_size as u64;
        let chunks = if size == 0 {
            0
        } else {
            size.div_ceil(chunk_size)
        };
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES('logical_size', ?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![size.to_string()],
            )
            .map_err(io_err)?;
        self.conn
            .execute("DELETE FROM chunks WHERE id >= ?1", params![chunks as i64])
            .map_err(io_err)?;
        self.conn.execute_batch("COMMIT").map_err(io_err)?;
        self.in_txn = false;
        self.pending_size = None;
        self.flushed.clear();
        self.shared.logical_size.store(size, Ordering::Release);
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn rollback(&mut self) {
        if self.in_txn {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        self.in_txn = false;
        self.dirty.clear();
        self.flushed.clear();
        self.pending_size = None;
        self.cache.clear();
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.in_txn {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        release_locks(&self.shared, self.handle, &mut self.lock_level, LOCK_NONE);
    }
}

fn copy_chunk(buf: &[u8], offset: usize, out: &mut [u8]) {
    if offset >= buf.len() {
        out.fill(0);
        return;
    }
    let count = out.len().min(buf.len() - offset);
    out[..count].copy_from_slice(&buf[offset..offset + count]);
    out[count..].fill(0);
}

fn cache_bytes() -> usize {
    std::env::var("TOONAMORA_DB_CACHE_MB")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .map(|value| value.saturating_mul(1024 * 1024))
        .unwrap_or(DEFAULT_CACHE_BYTES)
}

fn write_level() -> i32 {
    std::env::var("TOONAMORA_DB_WRITE_LEVEL")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .map(|value| value.clamp(1, 19))
        .unwrap_or(DEFAULT_WRITE_LEVEL)
}

// ---------------------------------------------------------------------------
// Locking
// ---------------------------------------------------------------------------

fn acquire_locks(
    shared: &Shared,
    handle: u64,
    current: &mut c_int,
    level: c_int,
) -> c_int {
    if level == *current {
        return ffi::SQLITE_OK;
    }
    if level < *current {
        return release_locks(shared, handle, current, level);
    }
    let mut state = lock_unpoisoned(&shared.locks);
    match level {
        LOCK_SHARED => {
            if state.pending.is_some() || state.exclusive.is_some() {
                return ffi::SQLITE_BUSY;
            }
            if *current == LOCK_NONE {
                state.shared = state.shared.saturating_add(1);
            }
            *current = LOCK_SHARED;
        }
        LOCK_RESERVED => {
            if *current < LOCK_SHARED {
                return ffi::SQLITE_IOERR;
            }
            if let Some(owner) = state.reserved {
                if owner != handle {
                    return ffi::SQLITE_BUSY;
                }
            } else {
                state.reserved = Some(handle);
            }
            *current = LOCK_RESERVED;
        }
        LOCK_PENDING => {
            if *current < LOCK_RESERVED {
                return ffi::SQLITE_IOERR;
            }
            if state.pending.is_some_and(|owner| owner != handle)
                || state.exclusive.is_some_and(|owner| owner != handle)
            {
                return ffi::SQLITE_BUSY;
            }
            state.pending = Some(handle);
            *current = LOCK_PENDING;
        }
        LOCK_EXCLUSIVE => {
            let own_shared = if *current >= LOCK_SHARED { 1 } else { 0 };
            if state.shared != own_shared
                || state.reserved.is_some_and(|owner| owner != handle)
                || state.pending.is_some_and(|owner| owner != handle)
                || state.exclusive.is_some_and(|owner| owner != handle)
            {
                return ffi::SQLITE_BUSY;
            }
            state.exclusive = Some(handle);
            *current = LOCK_EXCLUSIVE;
        }
        _ => return ffi::SQLITE_IOERR,
    }
    ffi::SQLITE_OK
}

fn release_locks(
    shared: &Shared,
    handle: u64,
    current: &mut c_int,
    level: c_int,
) -> c_int {
    if level >= *current {
        return ffi::SQLITE_OK;
    }
    let mut state = lock_unpoisoned(&shared.locks);
    if level < LOCK_EXCLUSIVE && state.exclusive == Some(handle) {
        state.exclusive = None;
    }
    if level < LOCK_PENDING && state.pending == Some(handle) {
        state.pending = None;
    }
    if level < LOCK_RESERVED && state.reserved == Some(handle) {
        state.reserved = None;
    }
    if level < LOCK_SHARED && *current >= LOCK_SHARED {
        state.shared = state.shared.saturating_sub(1);
    }
    *current = level;
    ffi::SQLITE_OK
}

fn check_reserved(shared: &Shared) -> bool {
    let state = lock_unpoisoned(&shared.locks);
    state.reserved.is_some() || state.pending.is_some() || state.exclusive.is_some()
}

// ---------------------------------------------------------------------------
// VFS plumbing
// ---------------------------------------------------------------------------

#[repr(C)]
struct ToonFile {
    base: sqlite3_file,
    kind: FileKind,
}

enum FileKind {
    Compressed(Box<Store>),
    Delegated {
        child: *mut sqlite3_file,
        alloc: *mut u8,
    },
}

struct VfsHolder(std::cell::UnsafeCell<sqlite3_vfs>);
unsafe impl Sync for VfsHolder {}

struct MethodsHolder(sqlite3_io_methods);
unsafe impl Sync for MethodsHolder {}
unsafe impl Send for MethodsHolder {}

static OMNI_VFS: VfsHolder = VfsHolder(std::cell::UnsafeCell::new(sqlite3_vfs {
    iVersion: 1,
    szOsFile: std::mem::size_of::<ToonFile>() as c_int,
    mxPathname: 4096,
    pNext: ptr::null_mut(),
    zName: b"toonamora\0".as_ptr() as *const c_char,
    pAppData: ptr::null_mut(),
    xOpen: Some(vfs_open),
    xDelete: Some(vfs_delete),
    xAccess: Some(vfs_access),
    xFullPathname: Some(vfs_full_pathname),
    xDlOpen: None,
    xDlError: None,
    xDlSym: None,
    xDlClose: None,
    xRandomness: Some(vfs_randomness),
    xSleep: Some(vfs_sleep),
    xCurrentTime: Some(vfs_current_time),
    xGetLastError: Some(vfs_get_last_error),
    xCurrentTimeInt64: None,
    xSetSystemCall: None,
    xGetSystemCall: None,
    xNextSystemCall: None,
}));

static COMPRESSED_IO: MethodsHolder = MethodsHolder(sqlite3_io_methods {
    iVersion: 2,
    xClose: Some(compressed_close),
    xRead: Some(compressed_read),
    xWrite: Some(compressed_write),
    xTruncate: Some(compressed_truncate),
    xSync: Some(compressed_sync),
    xFileSize: Some(compressed_file_size),
    xLock: Some(compressed_lock),
    xUnlock: Some(compressed_unlock),
    xCheckReservedLock: Some(compressed_check_reserved),
    xFileControl: Some(compressed_file_control),
    xSectorSize: Some(compressed_sector_size),
    xDeviceCharacteristics: Some(compressed_device_characteristics),
    xShmMap: Some(compressed_shm_map),
    xShmLock: Some(compressed_shm_lock),
    xShmBarrier: Some(compressed_shm_barrier),
    xShmUnmap: Some(compressed_shm_unmap),
    xFetch: None,
    xUnfetch: None,
});

static DELEGATE_IO: MethodsHolder = MethodsHolder(sqlite3_io_methods {
    iVersion: 3,
    xClose: Some(delegate_close),
    xRead: Some(delegate_read),
    xWrite: Some(delegate_write),
    xTruncate: Some(delegate_truncate),
    xSync: Some(delegate_sync),
    xFileSize: Some(delegate_file_size),
    xLock: Some(delegate_lock),
    xUnlock: Some(delegate_unlock),
    xCheckReservedLock: Some(delegate_check_reserved),
    xFileControl: Some(delegate_file_control),
    xSectorSize: Some(delegate_sector_size),
    xDeviceCharacteristics: Some(delegate_device_characteristics),
    xShmMap: Some(delegate_shm_map),
    xShmLock: Some(delegate_shm_lock),
    xShmBarrier: Some(delegate_shm_barrier),
    xShmUnmap: Some(delegate_shm_unmap),
    xFetch: Some(delegate_fetch),
    xUnfetch: Some(delegate_unfetch),
});

static VFS_READY: OnceLock<std::result::Result<(), String>> = OnceLock::new();

/// Register the VFS once per process.
pub fn ensure_registered() -> Result<()> {
    VFS_READY
        .get_or_init(|| unsafe {
            let rc = ffi::sqlite3_initialize();
            if rc != ffi::SQLITE_OK {
                return Err(format!("sqlite3_initialize gagal: {rc}"));
            }
            let ptr = OMNI_VFS.0.get();
            let rc = ffi::sqlite3_vfs_register(ptr, 0);
            if rc == ffi::SQLITE_OK {
                Ok(())
            } else {
                Err(format!("sqlite3_vfs_register gagal: {rc}"))
            }
        })
        .clone()
}

unsafe fn parent_vfs() -> Option<*mut sqlite3_vfs> {
    let parent = ffi::sqlite3_vfs_find(ptr::null());
    (!parent.is_null()).then_some(parent)
}

unsafe fn path_from_name(name: *const c_char) -> Option<PathBuf> {
    if name.is_null() {
        return None;
    }
    let text = CStr::from_ptr(name).to_string_lossy();
    Some(normalize_path(Path::new(text.as_ref())))
}

unsafe extern "C" fn vfs_open(
    _vfs: *mut sqlite3_vfs,
    name: *const c_char,
    file: *mut sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    if file.is_null() {
        return ffi::SQLITE_CANTOPEN;
    }
    let Some(path) = path_from_name(name) else {
        return ffi::SQLITE_CANTOPEN;
    };
    let Some(shared) = find_shared(&path) else {
        return delegate_open(name, file, flags, out_flags);
    };
    let read_only = flags & ffi::SQLITE_OPEN_READONLY != 0;
    match Store::open(shared, read_only) {
        Ok(store) => {
            let toon = file as *mut ToonFile;
            ptr::write(
                toon,
                ToonFile {
                    base: sqlite3_file {
                        pMethods: &COMPRESSED_IO.0,
                    },
                    kind: FileKind::Compressed(Box::new(store)),
                },
            );
            if !out_flags.is_null() {
                *out_flags = flags;
            }
            ffi::SQLITE_OK
        }
        Err(err) => {
            eprintln!("[toonamora-vfs] {err}");
            ffi::SQLITE_CANTOPEN
        }
    }
}

unsafe fn delegate_open(
    name: *const c_char,
    file: *mut sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    let Some(parent) = parent_vfs() else {
        return ffi::SQLITE_CANTOPEN;
    };
    let Some(open) = (*parent).xOpen else {
        return ffi::SQLITE_CANTOPEN;
    };
    let size = (*parent).szOsFile.max(0) as usize;
    if size < std::mem::size_of::<sqlite3_file>() {
        return ffi::SQLITE_CANTOPEN;
    }
    let buffer = ffi::sqlite3_malloc64(size as u64) as *mut u8;
    if buffer.is_null() {
        return ffi::SQLITE_NOMEM;
    }
    ptr::write_bytes(buffer, 0, size);
    // The unix VFS copies the permissions of the owning database when it
    // creates a journal or WAL file. That means stat() on the *logical*
    // database path, which only exists inside this VFS, so the real stat
    // fails with SQLITE_IOERR_FSTAT. Present the file as a temporary journal
    // instead: it needs no owner lookup and is still fsynced normally.
    let kind_bits = flags & 0x0FFF00;
    let child_flags = if kind_bits == ffi::SQLITE_OPEN_MAIN_JOURNAL
        || kind_bits == ffi::SQLITE_OPEN_SUPER_JOURNAL
        || kind_bits == ffi::SQLITE_OPEN_WAL
    {
        (flags & !0x0FFF00) | ffi::SQLITE_OPEN_TEMP_JOURNAL
    } else {
        flags
    };
    let rc = open(
        parent,
        name,
        buffer as *mut sqlite3_file,
        child_flags,
        out_flags,
    );
    if rc != ffi::SQLITE_OK {
        ffi::sqlite3_free(buffer as *mut c_void);
        return rc;
    }
    if !out_flags.is_null() {
        *out_flags = flags;
    }
    let toon = file as *mut ToonFile;
    ptr::write(
        toon,
        ToonFile {
            base: sqlite3_file {
                pMethods: &DELEGATE_IO.0,
            },
            kind: FileKind::Delegated {
                child: buffer as *mut sqlite3_file,
                alloc: buffer,
            },
        },
    );
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_delete(
    _vfs: *mut sqlite3_vfs,
    name: *const c_char,
    sync_dir: c_int,
) -> c_int {
    if let Some(path) = path_from_name(name) {
        if is_registered(&path) {
            return ffi::SQLITE_IOERR_DELETE;
        }
    }
    match parent_vfs().and_then(|parent| (*parent).xDelete) {
        Some(delete) => {
            let parent = parent_vfs().unwrap();
            delete(parent, name, sync_dir)
        }
        None => ffi::SQLITE_NOTFOUND,
    }
}

unsafe extern "C" fn vfs_access(
    _vfs: *mut sqlite3_vfs,
    name: *const c_char,
    flags: c_int,
    result: *mut c_int,
) -> c_int {
    if let Some(path) = path_from_name(name) {
        if is_registered(&path) {
            if !result.is_null() {
                *result = 1;
            }
            return ffi::SQLITE_OK;
        }
    }
    match parent_vfs().and_then(|parent| (*parent).xAccess) {
        Some(access) => {
            let parent = parent_vfs().unwrap();
            access(parent, name, flags, result)
        }
        None => ffi::SQLITE_NOTFOUND,
    }
}

unsafe extern "C" fn vfs_full_pathname(
    _vfs: *mut sqlite3_vfs,
    name: *const c_char,
    n_out: c_int,
    out: *mut c_char,
) -> c_int {
    let rc = match parent_vfs().and_then(|parent| (*parent).xFullPathname) {
        Some(full_pathname) => {
            let parent = parent_vfs().unwrap();
            full_pathname(parent, name, n_out, out)
        }
        None => ffi::SQLITE_CANTOPEN,
    };
    if rc == ffi::SQLITE_OK {
        return rc;
    }
    let Some(path) = path_from_name(name) else {
        return rc;
    };
    if !is_registered(&path) {
        return rc;
    }
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    if out.is_null() || n_out <= 0 || bytes.len() + 1 > n_out as usize {
        return ffi::SQLITE_CANTOPEN;
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
    *out.add(bytes.len()) = 0;
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_randomness(
    _vfs: *mut sqlite3_vfs,
    n_bytes: c_int,
    out: *mut c_char,
) -> c_int {
    match parent_vfs().and_then(|parent| (*parent).xRandomness) {
        Some(randomness) => {
            let parent = parent_vfs().unwrap();
            randomness(parent, n_bytes, out)
        }
        None => 0,
    }
}

unsafe extern "C" fn vfs_sleep(_vfs: *mut sqlite3_vfs, microseconds: c_int) -> c_int {
    if microseconds > 0 {
        std::thread::sleep(Duration::from_micros(microseconds as u64));
    }
    0
}

unsafe extern "C" fn vfs_current_time(_vfs: *mut sqlite3_vfs, out: *mut f64) -> c_int {
    if out.is_null() {
        return ffi::SQLITE_ERROR;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    *out = 2440587.5 + now.as_secs_f64() / 86400.0;
    ffi::SQLITE_OK
}

unsafe extern "C" fn vfs_get_last_error(
    _vfs: *mut sqlite3_vfs,
    n_bytes: c_int,
    out: *mut c_char,
) -> c_int {
    if !out.is_null() && n_bytes > 0 {
        let text = b"toonamora compressed vfs\0";
        let count = (n_bytes as usize).min(text.len());
        ptr::copy_nonoverlapping(text.as_ptr(), out as *mut u8, count);
        *out.add(count - 1) = 0;
    }
    0
}

// -- compressed file methods ------------------------------------------------

unsafe fn compressed_store<'a>(file: *mut sqlite3_file) -> Option<&'a mut Store> {
    if file.is_null() {
        return None;
    }
    let toon = &mut *(file as *mut ToonFile);
    match &mut toon.kind {
        FileKind::Compressed(store) => Some(store.as_mut()),
        FileKind::Delegated { .. } => None,
    }
}

unsafe extern "C" fn compressed_close(file: *mut sqlite3_file) -> c_int {
    if file.is_null() {
        return ffi::SQLITE_IOERR_CLOSE;
    }
    ptr::drop_in_place(file as *mut ToonFile);
    ffi::SQLITE_OK
}

unsafe extern "C" fn compressed_read(
    file: *mut sqlite3_file,
    buffer: *mut c_void,
    amount: c_int,
    offset: sqlite3_int64,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_READ;
    };
    if amount <= 0 {
        return ffi::SQLITE_OK;
    }
    if offset < 0 || buffer.is_null() {
        return ffi::SQLITE_IOERR_READ;
    }
    let out = std::slice::from_raw_parts_mut(buffer as *mut u8, amount as usize);
    match store.read(offset as u64, out) {
        Ok(read) if read == amount as usize => ffi::SQLITE_OK,
        Ok(_) => ffi::SQLITE_IOERR_SHORT_READ,
        Err(err) => {
            eprintln!("[toonamora-vfs] read: {err}");
            ffi::SQLITE_IOERR_READ
        }
    }
}

unsafe extern "C" fn compressed_write(
    file: *mut sqlite3_file,
    buffer: *const c_void,
    amount: c_int,
    offset: sqlite3_int64,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_WRITE;
    };
    if amount <= 0 {
        return ffi::SQLITE_OK;
    }
    if offset < 0 || buffer.is_null() {
        return ffi::SQLITE_IOERR_WRITE;
    }
    let data = std::slice::from_raw_parts(buffer as *const u8, amount as usize);
    match store.write(offset as u64, data) {
        Ok(()) => ffi::SQLITE_OK,
        Err(err) => {
            eprintln!("[toonamora-vfs] write: {err}");
            ffi::SQLITE_IOERR_WRITE
        }
    }
}

unsafe extern "C" fn compressed_truncate(
    file: *mut sqlite3_file,
    size: sqlite3_int64,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_TRUNCATE;
    };
    if size < 0 {
        return ffi::SQLITE_IOERR_TRUNCATE;
    }
    match store.truncate(size as u64) {
        Ok(()) => ffi::SQLITE_OK,
        Err(err) => {
            eprintln!("[toonamora-vfs] truncate: {err}");
            ffi::SQLITE_IOERR_TRUNCATE
        }
    }
}

unsafe extern "C" fn compressed_sync(
    file: *mut sqlite3_file,
    _flags: c_int,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_FSYNC;
    };
    match store.sync() {
        Ok(()) => ffi::SQLITE_OK,
        Err(err) => {
            eprintln!("[toonamora-vfs] sync: {err}");
            ffi::SQLITE_IOERR_FSYNC
        }
    }
}

unsafe extern "C" fn compressed_file_size(
    file: *mut sqlite3_file,
    out: *mut sqlite3_int64,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR;
    };
    if out.is_null() {
        return ffi::SQLITE_IOERR;
    }
    *out = store.logical_size() as sqlite3_int64;
    ffi::SQLITE_OK
}

unsafe extern "C" fn compressed_lock(
    file: *mut sqlite3_file,
    level: c_int,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_LOCK;
    };
    acquire_locks(
        &store.shared,
        store.handle,
        &mut store.lock_level,
        level,
    )
}

unsafe extern "C" fn compressed_unlock(
    file: *mut sqlite3_file,
    level: c_int,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR_UNLOCK;
    };
    release_locks(
        &store.shared,
        store.handle,
        &mut store.lock_level,
        level,
    )
}

unsafe extern "C" fn compressed_check_reserved(
    file: *mut sqlite3_file,
    out: *mut c_int,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR;
    };
    if out.is_null() {
        return ffi::SQLITE_IOERR;
    }
    *out = i32::from(check_reserved(&store.shared));
    ffi::SQLITE_OK
}

unsafe extern "C" fn compressed_file_control(
    file: *mut sqlite3_file,
    op: c_int,
    arg: *mut c_void,
) -> c_int {
    let Some(store) = compressed_store(file) else {
        return ffi::SQLITE_IOERR;
    };
    match op {
        ffi::SQLITE_FCNTL_LOCKSTATE => {
            if !arg.is_null() {
                *(arg as *mut c_int) = store.lock_level;
            }
            ffi::SQLITE_OK
        }
        ffi::SQLITE_FCNTL_SIZE_HINT => ffi::SQLITE_OK,
        _ => ffi::SQLITE_NOTFOUND,
    }
}

unsafe extern "C" fn compressed_sector_size(_file: *mut sqlite3_file) -> c_int {
    4096
}

unsafe extern "C" fn compressed_device_characteristics(
    _file: *mut sqlite3_file,
) -> c_int {
    0
}

unsafe extern "C" fn compressed_shm_map(
    _file: *mut sqlite3_file,
    _page: c_int,
    _page_size: c_int,
    _flags: c_int,
    _out: *mut *mut c_void,
) -> c_int {
    ffi::SQLITE_READONLY
}

unsafe extern "C" fn compressed_shm_lock(
    _file: *mut sqlite3_file,
    _offset: c_int,
    _count: c_int,
    _flags: c_int,
) -> c_int {
    ffi::SQLITE_READONLY
}

unsafe extern "C" fn compressed_shm_barrier(_file: *mut sqlite3_file) {}

unsafe extern "C" fn compressed_shm_unmap(
    _file: *mut sqlite3_file,
    _delete: c_int,
) -> c_int {
    ffi::SQLITE_OK
}

// -- delegated file methods -------------------------------------------------

unsafe fn delegated(
    file: *mut sqlite3_file,
) -> Option<(*mut sqlite3_file, *const sqlite3_io_methods)> {
    if file.is_null() {
        return None;
    }
    let toon = &*(file as *const ToonFile);
    match &toon.kind {
        FileKind::Delegated { child, .. } => {
            let child = *child;
            if child.is_null() {
                return None;
            }
            let methods = (*child).pMethods;
            (!methods.is_null()).then_some((child, methods))
        }
        FileKind::Compressed(_) => None,
    }
}

unsafe extern "C" fn delegate_close(file: *mut sqlite3_file) -> c_int {
    if file.is_null() {
        return ffi::SQLITE_IOERR_CLOSE;
    }
    let toon = &mut *(file as *mut ToonFile);
    let (child, alloc) = match &toon.kind {
        FileKind::Delegated { child, alloc } => (*child, *alloc),
        FileKind::Compressed(_) => return ffi::SQLITE_IOERR_CLOSE,
    };
    let mut rc = ffi::SQLITE_OK;
    if let Some(methods) = (*child).pMethods.as_ref() {
        if let Some(close) = methods.xClose {
            rc = close(child);
        }
    }
    ffi::sqlite3_free(alloc as *mut c_void);
    ptr::drop_in_place(file as *mut ToonFile);
    rc
}

unsafe extern "C" fn delegate_read(
    file: *mut sqlite3_file,
    buffer: *mut c_void,
    amount: c_int,
    offset: sqlite3_int64,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xRead {
            Some(read) => read(child, buffer, amount, offset),
            None => ffi::SQLITE_IOERR_READ,
        },
        None => ffi::SQLITE_IOERR_READ,
    }
}

unsafe extern "C" fn delegate_write(
    file: *mut sqlite3_file,
    buffer: *const c_void,
    amount: c_int,
    offset: sqlite3_int64,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xWrite {
            Some(write) => write(child, buffer, amount, offset),
            None => ffi::SQLITE_IOERR_WRITE,
        },
        None => ffi::SQLITE_IOERR_WRITE,
    }
}

unsafe extern "C" fn delegate_truncate(
    file: *mut sqlite3_file,
    size: sqlite3_int64,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xTruncate {
            Some(truncate) => truncate(child, size),
            None => ffi::SQLITE_IOERR_TRUNCATE,
        },
        None => ffi::SQLITE_IOERR_TRUNCATE,
    }
}

unsafe extern "C" fn delegate_sync(
    file: *mut sqlite3_file,
    flags: c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xSync {
            Some(sync) => sync(child, flags),
            None => ffi::SQLITE_IOERR_FSYNC,
        },
        None => ffi::SQLITE_IOERR_FSYNC,
    }
}

unsafe extern "C" fn delegate_file_size(
    file: *mut sqlite3_file,
    out: *mut sqlite3_int64,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xFileSize {
            Some(file_size) => file_size(child, out),
            None => ffi::SQLITE_IOERR,
        },
        None => ffi::SQLITE_IOERR,
    }
}

unsafe extern "C" fn delegate_lock(
    file: *mut sqlite3_file,
    level: c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xLock {
            Some(lock) => lock(child, level),
            None => ffi::SQLITE_IOERR_LOCK,
        },
        None => ffi::SQLITE_IOERR_LOCK,
    }
}

unsafe extern "C" fn delegate_unlock(
    file: *mut sqlite3_file,
    level: c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xUnlock {
            Some(unlock) => unlock(child, level),
            None => ffi::SQLITE_IOERR_UNLOCK,
        },
        None => ffi::SQLITE_IOERR_UNLOCK,
    }
}

unsafe extern "C" fn delegate_check_reserved(
    file: *mut sqlite3_file,
    out: *mut c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xCheckReservedLock {
            Some(check) => check(child, out),
            None => ffi::SQLITE_IOERR,
        },
        None => ffi::SQLITE_IOERR,
    }
}

unsafe extern "C" fn delegate_file_control(
    file: *mut sqlite3_file,
    op: c_int,
    arg: *mut c_void,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xFileControl {
            Some(control) => control(child, op, arg),
            None => ffi::SQLITE_NOTFOUND,
        },
        None => ffi::SQLITE_NOTFOUND,
    }
}

unsafe extern "C" fn delegate_sector_size(file: *mut sqlite3_file) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xSectorSize {
            Some(size) => size(child),
            None => 4096,
        },
        None => 4096,
    }
}

unsafe extern "C" fn delegate_device_characteristics(
    file: *mut sqlite3_file,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xDeviceCharacteristics {
            Some(characteristics) => characteristics(child),
            None => 0,
        },
        None => 0,
    }
}

unsafe extern "C" fn delegate_shm_map(
    file: *mut sqlite3_file,
    page: c_int,
    page_size: c_int,
    flags: c_int,
    out: *mut *mut c_void,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xShmMap {
            Some(map) => map(child, page, page_size, flags, out),
            None => ffi::SQLITE_READONLY,
        },
        None => ffi::SQLITE_READONLY,
    }
}

unsafe extern "C" fn delegate_shm_lock(
    file: *mut sqlite3_file,
    offset: c_int,
    count: c_int,
    flags: c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xShmLock {
            Some(lock) => lock(child, offset, count, flags),
            None => ffi::SQLITE_READONLY,
        },
        None => ffi::SQLITE_READONLY,
    }
}

unsafe extern "C" fn delegate_shm_barrier(file: *mut sqlite3_file) {
    if let Some((child, methods)) = delegated(file) {
        if let Some(barrier) = (*methods).xShmBarrier {
            barrier(child);
        }
    }
}

unsafe extern "C" fn delegate_shm_unmap(
    file: *mut sqlite3_file,
    delete: c_int,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xShmUnmap {
            Some(unmap) => unmap(child, delete),
            None => ffi::SQLITE_OK,
        },
        None => ffi::SQLITE_OK,
    }
}

unsafe extern "C" fn delegate_fetch(
    file: *mut sqlite3_file,
    offset: sqlite3_int64,
    amount: c_int,
    out: *mut *mut c_void,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xFetch {
            Some(fetch) => fetch(child, offset, amount, out),
            None => ffi::SQLITE_NOTFOUND,
        },
        None => ffi::SQLITE_NOTFOUND,
    }
}

unsafe extern "C" fn delegate_unfetch(
    file: *mut sqlite3_file,
    offset: sqlite3_int64,
    data: *mut c_void,
) -> c_int {
    match delegated(file) {
        Some((child, methods)) => match (*methods).xUnfetch {
            Some(unfetch) => unfetch(child, offset, data),
            None => ffi::SQLITE_OK,
        },
        None => ffi::SQLITE_OK,
    }
}

// ---------------------------------------------------------------------------
// Packer
// ---------------------------------------------------------------------------

use sha2::{Digest, Sha256};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct PackOptions {
    pub chunk_size: usize,
    pub level: i32,
    pub verify: bool,
    pub verbose: bool,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            chunk_size: DEFAULT_CHUNK_SIZE,
            level: 19,
            verify: true,
            verbose: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PackStats {
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub chunks: u64,
    pub source_sha256: String,
    pub elapsed_ms: u128,
    pub verified: bool,
}

impl PackStats {
    pub fn ratio(&self) -> f64 {
        if self.compressed_bytes == 0 {
            0.0
        } else {
            self.raw_bytes as f64 / self.compressed_bytes as f64
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub integrity: String,
    pub journal_mode: String,
    pub tables: i64,
    pub logical_size: u64,
    pub chunks: u64,
}

/// Convert a raw SQLite database into an `omz` container.
///
/// The source is snapshotted with SQLite's backup API, so a live WAL database
/// is safe. The snapshot is forced into rollback-journal format before packing;
/// the VFS cannot provide WAL shared memory.
pub fn pack(source: &Path, container: &Path, options: &PackOptions) -> Result<PackStats> {
    if !source.is_file() {
        return Err(format!("database sumber tidak ditemukan: {}", source.display()));
    }
    if options.chunk_size < 4096
        || options.chunk_size > 16 * 1024 * 1024
        || !options.chunk_size.is_power_of_two()
    {
        return Err(format!(
            "chunk size harus pangkat dua antara 4096 dan 16777216: {}",
            options.chunk_size
        ));
    }
    if !(1..=19).contains(&options.level) {
        return Err(format!("level zstd harus 1..19: {}", options.level));
    }
    let parent = container.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|err| format!("buat folder container {}: {err}", parent.display()))?;
    let snapshot = temp_path(parent, "snapshot.db");
    let temp_container = temp_path(parent, "container.omz");
    let result = pack_inner(source, &temp_container, &snapshot, options);
    let _ = fs::remove_file(&snapshot);
    let _ = fs::remove_file(snapshot.with_extension("db-journal"));
    let _ = fs::remove_file(snapshot.with_extension("db-wal"));
    let _ = fs::remove_file(snapshot.with_extension("db-shm"));
    match result {
        Ok(mut stats) => {
            if container.exists() {
                #[cfg(windows)]
                fs::remove_file(container)
                    .map_err(|err| format!("hapus container lama {}: {err}", container.display()))?;
            }
            fs::rename(&temp_container, container).map_err(|err| {
                format!(
                    "pindahkan container {} -> {}: {err}",
                    temp_container.display(),
                    container.display()
                )
            })?;
            stats.compressed_bytes = fs::metadata(container)
                .map(|meta| meta.len())
                .unwrap_or(stats.compressed_bytes);
            Ok(stats)
        }
        Err(err) => {
            let _ = fs::remove_file(&temp_container);
            Err(err)
        }
    }
}

fn temp_path(dir: &Path, tag: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    dir.join(format!(
        ".toonamora-{tag}-{}-{stamp}",
        std::process::id()
    ))
}

fn pack_inner(
    source: &Path,
    temp_container: &Path,
    snapshot: &Path,
    options: &PackOptions,
) -> Result<PackStats> {
    let started = Instant::now();
    snapshot_source(source, snapshot)?;
    ensure_rollback_format(snapshot)?;
    let raw_bytes = fs::metadata(snapshot)
        .map_err(|err| format!("stat snapshot: {err}"))?
        .len();

    let conn = Connection::open(temp_container)
        .map_err(|err| format!("buat container sementara: {err}"))?;
    conn.execute_batch(
        "PRAGMA page_size=4096;
         PRAGMA journal_mode=OFF;
         PRAGMA synchronous=OFF;
         PRAGMA locking_mode=EXCLUSIVE;
         CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE chunks(
             id INTEGER PRIMARY KEY,
             raw_len INTEGER NOT NULL,
             crc INTEGER NOT NULL,
             data BLOB NOT NULL
         );
         BEGIN IMMEDIATE;",
    )
    .map_err(|err| format!("siapkan container: {err}"))?;

    let chunk_size = options.chunk_size;
    let mut reader = io::BufReader::with_capacity(
        chunk_size,
        File::open(snapshot).map_err(|err| format!("buka snapshot: {err}"))?,
    );
    let mut hasher = Sha256::new();
    let mut insert = conn
        .prepare("INSERT INTO chunks(id, raw_len, crc, data) VALUES(?1, ?2, ?3, ?4)")
        .map_err(|err| format!("siapkan insert chunk: {err}"))?;
    let mut id = 0u64;
    let mut buffer = vec![0u8; chunk_size];
    loop {
        let read = read_full(&mut reader, &mut buffer)
            .map_err(|err| format!("baca snapshot: {err}"))?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        hasher.update(chunk);
        let crc = crc32fast::hash(chunk);
        let compressed = zstd::bulk::compress(chunk, options.level)
            .map_err(|err| format!("kompres chunk {id}: {err}"))?;
        insert
            .execute(params![id as i64, read as i64, crc as i64, compressed])
            .map_err(|err| format!("simpan chunk {id}: {err}"))?;
        id += 1;
        if options.verbose && id % 32 == 0 {
            let done = (id as usize * chunk_size).min(raw_bytes as usize);
            let percent = if raw_bytes == 0 {
                100
            } else {
                done * 100 / raw_bytes as usize
            };
            eprintln!(
                "[toonamora-dbpack] {percent:3}%  {} / {} MiB",
                done / (1024 * 1024),
                raw_bytes as usize / (1024 * 1024)
            );
        }
    }
    drop(insert);
    let source_sha256 = hex_bytes(&hasher.finalize());

    let mut meta = conn
        .prepare("INSERT INTO meta(key, value) VALUES(?1, ?2)")
        .map_err(|err| format!("siapkan meta: {err}"))?;
    for (key, value) in [
        ("format", FORMAT.to_string()),
        ("chunk_size", chunk_size.to_string()),
        ("logical_size", raw_bytes.to_string()),
        ("source_sha256", source_sha256.clone()),
        ("pack_level", options.level.to_string()),
        (
            "created_at",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                .to_string(),
        ),
    ] {
        meta.execute(params![key, value])
            .map_err(|err| format!("simpan meta {key}: {err}"))?;
    }
    drop(meta);
    conn.execute_batch("COMMIT")
        .map_err(|err| format!("commit container: {err}"))?;
    conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA locking_mode=NORMAL;")
        .map_err(|err| format!("aktifkan journal container: {err}"))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|err| format!("integrity_check container: {err}"))?;
    if integrity != "ok" {
        return Err(format!("integrity_check container gagal: {integrity}"));
    }
    drop(conn);

    let compressed_bytes = fs::metadata(temp_container)
        .map_err(|err| format!("stat container sementara: {err}"))?
        .len();
    let mut verified = false;
    if options.verify {
        let report = check_container(temp_container)?;
        if report.integrity != "ok" {
            return Err(format!(
                "verifikasi container gagal: {}",
                report.integrity
            ));
        }
        verified = true;
    }
    Ok(PackStats {
        raw_bytes,
        compressed_bytes,
        chunks: id,
        source_sha256,
        elapsed_ms: started.elapsed().as_millis(),
        verified,
    })
}

fn snapshot_source(source: &Path, snapshot: &Path) -> Result<()> {
    let _ = fs::remove_file(snapshot);
    let source_conn = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("buka sumber {}: {err}", source.display()))?;
    let mut dest = Connection::open(snapshot)
        .map_err(|err| format!("buat snapshot {}: {err}", snapshot.display()))?;
    dest.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=OFF;")
        .map_err(|err| format!("siapkan snapshot: {err}"))?;
    {
        let backup = rusqlite::backup::Backup::new(&source_conn, &mut dest)
            .map_err(|err| format!("mulai backup: {err}"))?;
        backup
            .run_to_completion(1024, Duration::from_millis(5), None)
            .map_err(|err| format!("jalankan backup: {err}"))?;
    }
    dest.execute_batch("PRAGMA journal_mode=DELETE;")
        .map_err(|err| format!("kunci snapshot ke rollback journal: {err}"))?;
    Ok(())
}

fn ensure_rollback_format(path: &Path) -> Result<()> {
    {
        let conn = Connection::open(path)
            .map_err(|err| format!("buka snapshot untuk cek format: {err}"))?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
            .map_err(|err| format!("journal_mode snapshot: {err}"))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(format!("snapshot tidak bisa masuk mode DELETE: {mode}"));
        }
    }
    let mut file = File::open(path).map_err(|err| format!("baca header snapshot: {err}"))?;
    let mut header = [0u8; 100];
    file.read_exact(&mut header)
        .map_err(|err| format!("header snapshot terlalu pendek: {err}"))?;
    if &header[..16] != b"SQLite format 3\0" {
        return Err("snapshot bukan database SQLite".to_string());
    }
    if header[18] != 1 || header[19] != 1 {
        return Err(format!(
            "snapshot masih memakai format WAL (write={}, read={})",
            header[18], header[19]
        ));
    }
    Ok(())
}

fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut total = 0usize;
    while total < buffer.len() {
        match reader.read(&mut buffer[total..]) {
            Ok(0) => break,
            Ok(read) => total += read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(total)
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Open the container through the VFS and run SQLite's integrity check.
pub fn check_container(container: &Path) -> Result<CheckReport> {
    let meta = read_meta(container)?;
    let conn = open_container_with_flags(container, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|err| format!("integrity_check: {err}"))?;
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(|err| format!("baca journal_mode: {err}"))?;
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| format!("hitung tabel: {err}"))?;
    Ok(CheckReport {
        integrity,
        journal_mode,
        tables,
        logical_size: meta.logical_size,
        chunks: meta.chunks,
    })
}

/// Rebuild a raw database from a container. Used by `check --unpack`.
pub fn unpack(container: &Path, out: &Path) -> Result<u64> {
    let meta = read_meta(container)?;
    let conn = Connection::open_with_flags(container, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("buka container {}: {err}", container.display()))?;
    let mut stmt = conn
        .prepare("SELECT id, raw_len, crc, data FROM chunks ORDER BY id")
        .map_err(|err| format!("siapkan baca chunk: {err}"))?;
    let mut rows = stmt.query([]).map_err(|err| format!("query chunk: {err}"))?;
    let mut file = File::create(out)
        .map_err(|err| format!("buat {}: {err}", out.display()))?;
    let mut written = 0u64;
    let mut expected = 0u64;
    while let Some(row) = rows.next().map_err(|err| format!("baca chunk: {err}"))? {
        let id: i64 = row.get(0).map_err(|err| format!("kolom id: {err}"))?;
        let raw_len: i64 = row.get(1).map_err(|err| format!("kolom raw_len: {err}"))?;
        let crc: i64 = row.get(2).map_err(|err| format!("kolom crc: {err}"))?;
        let blob: Vec<u8> = row.get(3).map_err(|err| format!("kolom data: {err}"))?;
        if id < 0 || id as u64 != expected {
            return Err(format!("urutan chunk rusak: id {id}, butuh {expected}"));
        }
        let raw = zstd::bulk::decompress(&blob, raw_len as usize)
            .map_err(|err| format!("dekompres chunk {id}: {err}"))?;
        if crc32fast::hash(&raw) != crc as u32 {
            return Err(format!("checksum chunk {id} rusak"));
        }
        file.write_all(&raw)
            .map_err(|err| format!("tulis chunk {id}: {err}"))?;
        written += raw.len() as u64;
        expected += 1;
    }
    if written != meta.logical_size {
        return Err(format!(
            "ukuran hasil tidak cocok: {written} != {}",
            meta.logical_size
        ));
    }
    file.set_len(meta.logical_size)
        .map_err(|err| format!("set ukuran hasil: {err}"))?;
    file.sync_all().map_err(|err| format!("sync hasil: {err}"))?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "toonamora-vfs-test-{}-{tag}-{next}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_source(path: &Path, rows: i64) {
        let conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.execute_batch(
            "CREATE TABLE items(id INTEGER PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .unwrap();
        let payload =
            "baris katalog yang berulang-ulang untuk menguji kompresi. ".repeat(40);
        let mut stmt = conn
            .prepare("INSERT INTO items(id, payload) VALUES(?1, ?2)")
            .unwrap();
        for id in 0..rows {
            stmt.execute(params![id, format!("{id}-{payload}")]).unwrap();
        }
    }

    fn pack_fixture(dir: &Path, rows: i64) -> (PathBuf, PathBuf, PathBuf) {
        let source = dir.join("play.db");
        let container = dir.join("play.db.omz");
        let logical = dir.join("play.logical.db");
        make_source(&source, rows);
        let stats = pack(
            &source,
            &container,
            &PackOptions {
                chunk_size: 64 * 1024,
                level: 3,
                verify: true,
                verbose: false,
            },
        )
        .unwrap();
        assert!(stats.verified);
        assert!(stats.chunks >= 2);
        clear_registry();
        (container, logical, source)
    }

    #[test]
    fn pack_open_write_reopen_unpack() {
        let dir = temp_dir("roundtrip");
        let (container, logical, _source) = pack_fixture(&dir, 700);
        register_compressed(&logical, &container).unwrap();
        {
            let conn = Connection::open_with_flags_and_vfs(
                &logical,
                OpenFlags::SQLITE_OPEN_READ_WRITE,
                VFS_NAME,
            )
            .unwrap();
            let mode: String = conn
                .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
                .unwrap();
            assert_eq!(mode.to_lowercase(), "delete");
            assert_eq!(
                conn.query_row::<i64, _, _>("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                    .unwrap(),
                700
            );
            conn.execute("UPDATE items SET payload='diubah' WHERE id=42", [])
                .unwrap();
            conn.execute(
                "INSERT INTO items(id, payload) VALUES(1000, 'baru')",
                [],
            )
            .unwrap();
            conn.execute("DELETE FROM items WHERE id=7", []).unwrap();
            let integrity: String = conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .unwrap();
            assert_eq!(integrity, "ok");
        }
        clear_registry();

        let report = check_container(&container).unwrap();
        assert_eq!(report.integrity, "ok");
        assert_eq!(report.journal_mode.to_lowercase(), "delete");

        register_compressed(&logical, &container).unwrap();
        {
            let conn = Connection::open_with_flags_and_vfs(
                &logical,
                OpenFlags::SQLITE_OPEN_READ_WRITE,
                VFS_NAME,
            )
            .unwrap();
            assert_eq!(
                conn.query_row::<i64, _, _>("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                    .unwrap(),
                700
            );
            let payload: String = conn
                .query_row("SELECT payload FROM items WHERE id=42", [], |row| row.get(0))
                .unwrap();
            assert_eq!(payload, "diubah");
        }
        clear_registry();

        let unpacked = dir.join("unpacked.db");
        let bytes = unpack(&container, &unpacked).unwrap();
        assert_eq!(bytes, fs::metadata(&unpacked).unwrap().len());
        let conn = Connection::open(&unpacked).unwrap();
        assert_eq!(
            conn.query_row::<i64, _, _>("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                .unwrap(),
            700
        );
        assert_eq!(
            conn.query_row::<String, _, _>(
                "SELECT payload FROM items WHERE id=42",
                [],
                |row| row.get(0)
            )
            .unwrap(),
            "diubah"
        );
    }

    #[test]
    fn uncommitted_transaction_is_discarded() {
        let dir = temp_dir("rollback");
        let (container, logical, _source) = pack_fixture(&dir, 200);
        register_compressed(&logical, &container).unwrap();
        {
            let conn = Connection::open_with_flags_and_vfs(
                &logical,
                OpenFlags::SQLITE_OPEN_READ_WRITE,
                VFS_NAME,
            )
            .unwrap();
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 INSERT INTO items(id, payload) VALUES(5000, 'belum commit');",
            )
            .unwrap();
            // Dropping the connection rolls back both SQLite layers.
        }
        clear_registry();
        register_compressed(&logical, &container).unwrap();
        {
            let conn = Connection::open_with_flags_and_vfs(
                &logical,
                OpenFlags::SQLITE_OPEN_READ_WRITE,
                VFS_NAME,
            )
            .unwrap();
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM items WHERE id=5000", [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn concurrent_connections_see_commits() {
        let dir = temp_dir("concurrent");
        let (container, logical, _source) = pack_fixture(&dir, 100);
        register_compressed(&logical, &container).unwrap();
        let first = Connection::open_with_flags_and_vfs(
            &logical,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
            VFS_NAME,
        )
        .unwrap();
        let second = Connection::open_with_flags_and_vfs(
            &logical,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
            VFS_NAME,
        )
        .unwrap();
        first
            .execute("INSERT INTO items(id, payload) VALUES(777, 'dari koneksi satu')", [])
            .unwrap();
        let payload: String = second
            .query_row("SELECT payload FROM items WHERE id=777", [], |row| row.get(0))
            .unwrap();
        assert_eq!(payload, "dari koneksi satu");
        second
            .execute("UPDATE items SET payload='dari koneksi dua' WHERE id=777", [])
            .unwrap();
        let payload: String = first
            .query_row("SELECT payload FROM items WHERE id=777", [], |row| row.get(0))
            .unwrap();
        assert_eq!(payload, "dari koneksi dua");
    }

    #[test]
    fn vacuum_through_vfs() {
        let dir = temp_dir("vacuum");
        let (container, logical, _source) = pack_fixture(&dir, 400);
        register_compressed(&logical, &container).unwrap();
        {
            let conn = Connection::open_with_flags_and_vfs(
                &logical,
                OpenFlags::SQLITE_OPEN_READ_WRITE,
                VFS_NAME,
            )
            .unwrap();
            conn.execute("DELETE FROM items WHERE id < 300", []).unwrap();
            conn.execute_batch("VACUUM").unwrap();
            let integrity: String = conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .unwrap();
            assert_eq!(integrity, "ok");
            assert_eq!(
                conn.query_row::<i64, _, _>("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                    .unwrap(),
                100
            );
        }
        clear_registry();
        let report = check_container(&container).unwrap();
        assert_eq!(report.integrity, "ok");
    }
}




