import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import {
  CheckCircle2,
  Download,
  HardDrive,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  TriangleAlert,
  X,
} from 'lucide-react';
import {
  clearFinishedDownloads,
  formatDuration,
  itemElapsedMs,
  itemPercent,
  pauseDownloadQueue,
  removeDownload,
  removeDownloadByUrl,
  resumeDownloadQueue,
  retryDownload,
  retryFailedDownloads,
  useDownloadQueue,
} from '../lib/downloadQueue';
import { supportsOfflineDownloads } from '../lib/mobileApp';

const formatDate = (value) => {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleDateString('id-ID', { day: 'numeric', month: 'short', year: 'numeric' });
};

const formatBytes = (value) => {
  const bytes = Number(value);
  if (!Number.isFinite(bytes) || bytes < 0) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let size = bytes;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size.toFixed(unit === 0 || size >= 10 ? 0 : 1)} ${units[unit]}`;
};

const STATUS_LABEL = {
  queued: 'Menunggu',
  active: 'Mengunduh…',
  done: 'Tersimpan',
  error: 'Gagal',
};

const STATUS_ORDER = { active: 0, queued: 1, error: 2, done: 3 };

// Chapter titles and URLs both carry the number ("Chapter 25", "...-chapter-25/").
// Sorting by it keeps a downloaded volume in reading order inside its manga card.
const chapterNumber = (item) => {
  for (const source of [item.chapter_title, item.chapter_url]) {
    const match = String(source || '').match(/(?:chapter|ch\.?)[\s/_-]*([0-9]+(?:\.[0-9]+)?)/i);
    if (match) return Number(match[1]);
  }
  return Number.POSITIVE_INFINITY;
};

// One card per manga instead of one huge card per chapter. `items` already
// arrives newest-first, so the first chapter seen also fixes the group order.
const groupDownloads = (items) => {
  const groups = [];
  const index = new Map();
  for (const item of items) {
    const key = `${item.manga_slug || ''}::${item.manga_title || ''}`;
    let group = index.get(key);
    if (!group) {
      group = {
        key,
        slug: item.manga_slug || '',
        title: item.manga_title || 'Manga',
        cover: '',
        chapters: [],
      };
      index.set(key, group);
      groups.push(group);
    }
    if (!group.cover && item.cover) group.cover = item.cover;
    group.chapters.push(item);
  }
  for (const group of groups) {
    group.chapters.sort((left, right) => {
      const leftNumber = chapterNumber(left);
      const rightNumber = chapterNumber(right);
      if (leftNumber !== rightNumber) return leftNumber - rightNumber;
      return String(left.chapter_title || '').localeCompare(
        String(right.chapter_title || ''),
        'id',
      );
    });
  }
  return groups;
};

function DownloadsUnavailable() {
  return (
    <main className="downloads-main">
      <header className="downloads-head">
        <p className="kicker">Rak offline</p>
        <h1 className="page-title">Unduhan</h1>
        <p className="downloads-sub">
          Penyimpanan chapter offline hanya tersedia di aplikasi HP dan desktop.
          Di browser, chapter diunduh sebagai berkas PDF.
        </p>
      </header>
      <div className="downloads-empty">
        <Download aria-hidden="true" />
        <h2>Unduhan PDF lewat Reader</h2>
        <p>
          Buka chapter yang ingin disimpan, lalu tekan tombol unduh di Reader.
          Omnitoon akan menyiapkan PDF chapter tersebut untuk diunduh.
        </p>
        <Link to="/pustaka" className="btn-primary">
          Jelajahi pustaka
        </Link>
      </div>
    </main>
  );
}

export default function Downloads() {
  return supportsOfflineDownloads() ? <DownloadsContent /> : <DownloadsUnavailable />;
}

function DownloadsContent() {
  const queue = useDownloadQueue();
  const [items, setItems] = useState([]);
  const [storage, setStorage] = useState(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(null);
  const [notice, setNotice] = useState('');

  const load = async (silent = false) => {
    if (!silent) setLoading(true);
    setError(null);
    try {
      const res = await fetch('/api/downloads');
      if (!res.ok) throw new Error(`Server membalas ${res.status}.`);
      const data = await res.json();
      setItems(Array.isArray(data.downloads) ? data.downloads : []);
      if (Number(data.pruned) > 0) {
        setNotice(`${data.pruned} unduhan lama dihapus otomatis sesuai batas penyimpanan.`);
      }

      const storageRes = await fetch('/api/storage').catch(() => null);
      if (storageRes?.ok) {
        const storageData = await storageRes.json().catch(() => null);
        if (storageData) setStorage(storageData);
      }
    } catch (err) {
      setError(err.message || 'Tidak bisa menghubungi server Omnitoon.');
      setItems([]);
    } finally {
      if (!silent) setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const doneCount = queue.items.filter((item) => item.status === 'done').length;
  const finishedRef = useRef(doneCount);
  useEffect(() => {
    if (doneCount > finishedRef.current) {
      finishedRef.current = doneCount;
      load(true);
      return;
    }
    finishedRef.current = doneCount;
  }, [doneCount]);

  const remove = async (item) => {
    if (!window.confirm(`Hapus unduhan "${item.manga_title}" (${item.chapter_title})?`)) return;
    setNotice('');
    try {
      const res = await fetch(`/api/downloads?url=${encodeURIComponent(item.chapter_url)}`, {
        method: 'DELETE',
      });
      if (!res.ok) throw new Error(`Server membalas ${res.status}.`);
      setItems((prev) => prev.filter((entry) => entry.chapter_url !== item.chapter_url));
      removeDownloadByUrl(item.chapter_url);
      setNotice(`"${item.chapter_title}" dihapus dari perangkat.`);
    } catch {
      setNotice('Unduhan gagal dihapus. Coba lagi.');
    }
  };

  const activeItem = queue.items.find((item) => item.status === 'active');
  const pendingCount = queue.items.filter((item) => item.status === 'active' || item.status === 'queued').length;
  const errorCount = queue.items.filter((item) => item.status === 'error').length;
  const queueOrder = new Map(queue.items.map((item, index) => [item.id, index]));
  const orderedQueue = [...queue.items].sort((a, b) => {
    const order = STATUS_ORDER[a.status] - STATUS_ORDER[b.status];
    return order !== 0 ? order : queueOrder.get(a.id) - queueOrder.get(b.id);
  });
  const activePercent = itemPercent(activeItem);
  const activeElapsed = formatDuration(itemElapsedMs(activeItem));
  const groups = groupDownloads(items);
  const queueHeading = activeItem
    ? queue.paused
      ? `Menyelesaikan chapter aktif · ${activePercent}%`
      : `Mengunduh ${doneCount + 1} dari ${queue.items.length} · ${activePercent}%`
    : pendingCount > 0
      ? `${pendingCount} chapter ${queue.paused ? 'dijeda' : 'menunggu'}`
      : errorCount > 0
        ? `${errorCount} unduhan gagal`
        : `${doneCount} chapter selesai`;

  return (
    <main className="downloads-main">
      <header className="downloads-head">
        <p className="kicker">Rak offline</p>
        <div className="downloads-head-row">
          <h1 className="page-title">Unduhan</h1>
          {!loading && !error && (
            <span className="section-count">
              {groups.length} komik · {items.length} chapter
            </span>
          )}
        </div>
        <p className="downloads-sub">
          Chapter yang disimpan bisa dibaca tanpa internet. Biarkan aplikasi
          tetap terbuka sampai proses simpan selesai.
        </p>
        {storage && formatBytes(storage.available) && formatBytes(storage.total) && (
          <p className="downloads-storage">
            <HardDrive aria-hidden="true" />
            Sisa ruang {formatBytes(storage.available)} dari {formatBytes(storage.total)}
          </p>
        )}
      </header>

      {notice && (
        <p className="downloads-notice" role="status">
          {notice}
        </p>
      )}

      {queue.items.length > 0 && (
        <section className="downloads-queue" aria-labelledby="downloads-queue-heading">
          <div className="downloads-queue-head">
            <div>
              <p className="settings-label">Antrean</p>
              <h2 id="downloads-queue-heading">{queueHeading}</h2>
              <p className="downloads-queue-sub">
                {queue.paused
                  ? activeItem
                    ? `Antrean dijeda setelah chapter ini selesai (${activeElapsed} berjalan). Chapter aktif tetap diselesaikan.`
                    : 'Antrean dijeda. Tekan lanjutkan untuk meneruskan unduhan.'
                  : activeItem
                    ? 'Chapter diunduh satu per satu agar sumber tidak terbebani. Jeda akan berlaku setelah chapter ini selesai.'
                    : errorCount > 0
                      ? 'Tekan ulangi untuk mencoba chapter yang gagal.'
                      : 'Tambahkan chapter lain dari halaman detail manga.'}
              </p>
            </div>
            <div className="downloads-queue-actions">
              {pendingCount > 0 && (
                <button
                  type="button"
                  className="btn-secondary"
                  onClick={queue.paused ? resumeDownloadQueue : pauseDownloadQueue}
                >
                  {queue.paused ? <Play aria-hidden="true" /> : <Pause aria-hidden="true" />}
                  {queue.paused ? 'Lanjutkan' : activeItem ? 'Jeda setelah chapter ini' : 'Jeda'}
                </button>
              )}
              {errorCount > 0 && (
                <button type="button" className="btn-secondary" onClick={retryFailedDownloads}>
                  <RotateCcw aria-hidden="true" />
                  Ulangi gagal
                </button>
              )}
              {doneCount > 0 && (
                <button type="button" className="btn-text" onClick={clearFinishedDownloads}>
                  Bersihkan selesai
                </button>
              )}
            </div>
          </div>

          <ul className="downloads-queue-list">
            {orderedQueue.map((item) => {
              const percent = itemPercent(item);
              const elapsed = formatDuration(itemElapsedMs(item));
              const isActive = item.status === 'active';
              const info = isActive
                ? item.pagesTotal
                  ? `${item.pagesDone}/${item.pagesTotal} halaman · ${percent}% · ${elapsed}`
                  : `${item.phase === 'saving' ? 'Menyimpan halaman' : 'Menyiapkan halaman'} · ${elapsed}`
                : item.status === 'done'
                  ? `Tersimpan · ${elapsed}`
                  : item.status === 'queued' && item.priority
                    ? 'Menunggu · Prioritas'
                    : STATUS_LABEL[item.status];
              return (
                <li key={item.id} className={`downloads-queue-row is-${item.status}`}>
                  <span className="downloads-queue-icon" aria-hidden="true">
                    {isActive ? (
                      <Loader2 className="animate-spin" />
                    ) : item.status === 'done' ? (
                      <CheckCircle2 />
                    ) : item.status === 'error' ? (
                      <TriangleAlert />
                    ) : (
                      <Download />
                    )}
                  </span>
                  <div className="downloads-queue-meta">
                    <p className="downloads-title">{item.mangaTitle || 'Manga'}</p>
                    <p className="downloads-chapter">{item.chapterTitle || 'Chapter'}</p>
                    {item.status === 'error' ? (
                      <p className="downloads-queue-error">{item.error || 'Unduhan gagal.'}</p>
                    ) : (
                      <p className="downloads-info">{info}</p>
                    )}
                    {isActive && (
                      <div
                        className={`downloads-progress ${item.pagesTotal ? '' : 'is-indeterminate'}`}
                        role="progressbar"
                        aria-label={`Progres unduhan ${item.chapterTitle}`}
                        aria-valuemin="0"
                        aria-valuemax="100"
                        aria-valuenow={item.pagesTotal ? percent : undefined}
                      >
                        <span style={{ width: `${item.pagesTotal ? percent : 35}%` }} />
                      </div>
                    )}
                  </div>
                  <div className="downloads-queue-row-actions">
                    {item.status === 'error' && (
                      <button
                        type="button"
                        className="icon-btn"
                        onClick={() => retryDownload(item.id)}
                        aria-label={`Ulangi unduhan ${item.chapterTitle}`}
                      >
                        <RotateCcw aria-hidden="true" />
                      </button>
                    )}
                    {item.status !== 'active' && (
                      <button
                        type="button"
                        className="icon-btn"
                        onClick={() => removeDownload(item.id)}
                        aria-label={`Keluarkan ${item.chapterTitle} dari antrean`}
                      >
                        <X aria-hidden="true" />
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </section>
      )}

      {loading ? (
        <div className="downloads-state" role="status">
          <Loader2 className="animate-spin" aria-hidden="true" />
          <p>Memuat unduhan...</p>
        </div>
      ) : error ? (
        <div className="downloads-empty is-error" role="alert">
          <TriangleAlert aria-hidden="true" />
          <h2>Unduhan tidak bisa dimuat</h2>
          <p>{error} Periksa koneksi ke server Omnitoon, lalu coba lagi.</p>
          <button type="button" className="btn-secondary" onClick={() => load()}>
            Coba lagi
          </button>
        </div>
      ) : items.length === 0 ? (
        <div className="downloads-empty">
          <Download aria-hidden="true" />
          <h2>Belum ada unduhan</h2>
          <p>
            Buka halaman detail manga, tekan <strong>Pilih</strong>, lalu tandai beberapa chapter
            untuk masuk antrean. Kamu juga bisa menyalakan unduh otomatis di Pengaturan.
          </p>
          <Link to="/pustaka" className="btn-primary">
            Jelajahi pustaka
          </Link>
        </div>
      ) : (
        <>
          <h2 className="settings-label downloads-groups-label">Tersimpan</h2>
          <ul className="downloads-groups">
            {groups.map((group) => {
              const detailPath = group.slug ? `/manga/${encodeURIComponent(group.slug)}` : '';
              const totalPages = group.chapters.reduce(
                (sum, chapter) => sum + (Number(chapter.page_count) || 0),
                0,
              );
              const cover = group.cover ? (
                <img
                  src={group.cover}
                  alt=""
                  width="48"
                  height="62"
                  loading="lazy"
                  referrerPolicy="no-referrer"
                />
              ) : (
                <span aria-hidden="true">{group.title.slice(0, 1)}</span>
              );
              return (
                <li key={group.key} className="downloads-group">
                  <div className="downloads-group-head">
                    {detailPath ? (
                      <Link
                        to={detailPath}
                        className="downloads-cover"
                        aria-label={`Buka ${group.title}`}
                      >
                        {cover}
                      </Link>
                    ) : (
                      <span className="downloads-cover" aria-hidden="true">{cover}</span>
                    )}
                    <div className="downloads-group-meta">
                      {detailPath ? (
                        <Link to={detailPath} className="downloads-group-title">
                          {group.title}
                        </Link>
                      ) : (
                        <span className="downloads-group-title">{group.title}</span>
                      )}
                      <p className="downloads-info">
                        {group.chapters.length} chapter
                        {totalPages > 0 ? ` · ${totalPages} halaman` : ''}
                      </p>
                    </div>
                  </div>
                  <ul className="downloads-chapters">
                    {group.chapters.map((item) => {
                      const chapterPath = `/read/${encodeURIComponent(item.manga_slug)}/${encodeURIComponent(item.chapter_url)}`;
                      return (
                        <li key={item.chapter_url} className="downloads-chapter-row">
                          <div className="downloads-chapter-meta">
                            <p className="downloads-chapter-name">{item.chapter_title}</p>
                            <p className="downloads-info">
                              {item.page_count} halaman
                              {formatDate(item.created_at) ? ` · ${formatDate(item.created_at)}` : ''}
                            </p>
                          </div>
                          <div className="downloads-chapter-actions">
                            <Link to={chapterPath} className="btn-secondary">
                              Baca
                            </Link>
                            <button
                              type="button"
                              className="icon-btn"
                              onClick={() => remove(item)}
                              aria-label={`Hapus unduhan ${item.chapter_title}`}
                            >
                              <Trash2 aria-hidden="true" />
                            </button>
                          </div>
                        </li>
                      );
                    })}
                </ul>
              </li>
            );
            })}
          </ul>
        </>
      )}
    </main>
  );
}
