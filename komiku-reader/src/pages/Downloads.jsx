import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { Download, Loader2, Trash2, TriangleAlert } from 'lucide-react';

const formatDate = (value) => {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleDateString('id-ID', { day: 'numeric', month: 'short', year: 'numeric' });
};

export default function Downloads() {
  const [items, setItems] = useState([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(null);
  const [notice, setNotice] = useState('');

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await fetch('/api/downloads');
      if (!res.ok) throw new Error(`Server membalas ${res.status}.`);
      const data = await res.json();
      setItems(Array.isArray(data.downloads) ? data.downloads : []);
      if (Number(data.pruned) > 0) {
        setNotice(`${data.pruned} unduhan lama dihapus otomatis sesuai batas penyimpanan.`);
      }
    } catch (err) {
      setError(err.message || 'Tidak bisa menghubungi server Omnitoon.');
      setItems([]);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const remove = async (item) => {
    if (!window.confirm(`Hapus unduhan "${item.manga_title}" (${item.chapter_title})?`)) return;
    setNotice('');
    try {
      const res = await fetch(`/api/downloads?url=${encodeURIComponent(item.chapter_url)}`, {
        method: 'DELETE',
      });
      if (!res.ok) throw new Error(`Server membalas ${res.status}.`);
      setItems((prev) => prev.filter((entry) => entry.chapter_url !== item.chapter_url));
      setNotice(`"${item.chapter_title}" dihapus dari perangkat.`);
    } catch {
      setNotice('Unduhan gagal dihapus. Coba lagi.');
    }
  };

  return (
    <main className="downloads-main">
      <header className="downloads-head">
        <p className="kicker">Rak offline</p>
        <div className="downloads-head-row">
          <h1 className="page-title">Unduhan</h1>
          {!loading && !error && <span className="section-count">{items.length} chapter</span>}
        </div>
        <p className="downloads-sub">
          Chapter yang disimpan tetap bisa dibaca tanpa koneksi. Unduhan tersimpan di perangkat ini.
          Proses simpan bisa memakan waktu; biarkan aplikasi tetap terbuka sampai selesai.
        </p>
      </header>

      {notice && (
        <p className="downloads-notice" role="status">
          {notice}
        </p>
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
          <button type="button" className="btn-secondary" onClick={load}>
            Coba lagi
          </button>
        </div>
      ) : items.length === 0 ? (
        <div className="downloads-empty">
          <Download aria-hidden="true" />
          <h2>Belum ada unduhan</h2>
          <p>
            Buka sebuah chapter, lalu tekan tombol unduh di reader. Chapter akan muncul di sini dan
            bisa dibaca kapan saja.
          </p>
          <Link to="/pustaka" className="btn-primary">
            Jelajahi pustaka
          </Link>
        </div>
      ) : (
        <ul className="downloads-list">
          {items.map((item) => {
            const chapterPath = `/read/${encodeURIComponent(item.manga_slug)}/${encodeURIComponent(item.chapter_url)}`;
            return (
              <li key={item.chapter_url} className="downloads-row">
                <Link to={chapterPath} className="downloads-cover" aria-label={`Baca ${item.manga_title}`}>
                  {item.cover ? (
                    <img
                      src={item.cover}
                      alt=""
                      width="54"
                      height="70"
                      loading="lazy"
                      referrerPolicy="no-referrer"
                    />
                  ) : (
                    <span aria-hidden="true">{item.manga_title.slice(0, 1)}</span>
                  )}
                </Link>
                <div className="downloads-meta">
                  <p className="downloads-title">{item.manga_title}</p>
                  <p className="downloads-chapter">{item.chapter_title}</p>
                  <p className="downloads-info">
                    {item.page_count} halaman
                    {formatDate(item.created_at) ? ` · ${formatDate(item.created_at)}` : ''}
                  </p>
                </div>
                <div className="downloads-actions">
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
      )}
    </main>
  );
}
