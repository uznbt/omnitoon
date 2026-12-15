import { useState, useEffect } from 'react';
import { Link, Navigate } from 'react-router-dom';
import MangaCard from '../components/MangaCard';
import { readRecommendationCache } from '../lib/recommendations';
import { readHomeCache } from '../lib/homeCache';

export default function Bookmark() {
  if (window.innerWidth < 768) {
    return <Navigate to="/?mobile_view=bookmark" replace />;
  }
  return <BookmarkDesktop />;
}

function BookmarkDesktop() {
  const [bookmarks, setBookmarks] = useState([]);
  const [history, setHistory] = useState([]);
  const [recommendations, setRecommendations] = useState(null);
  const [tab, setTab] = useState('bookmark');

  useEffect(() => {
    const refreshLists = () => {
      const savedBookmarks = JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
      setBookmarks(savedBookmarks.sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0)));

      const savedHistory = JSON.parse(localStorage.getItem('komiku_history') || '[]');
      setHistory(Array.isArray(savedHistory) ? savedHistory : []);
    };

    refreshLists();
    window.addEventListener('omnitoon:bookmarks', refreshLists);
    window.addEventListener('omnitoon:history', refreshLists);

    const cachedRecs = readRecommendationCache();
    if (cachedRecs?.data?.list?.length) {
      setRecommendations(cachedRecs.data);
    } else {
      const processFallback = (data) => {
        if (!data.sections) return;
        const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
        const isMangaAllowed = (m) => {
          const str = `${m.title || ''} ${m.slug || ''} ${m.desc || ''}`.toLowerCase();
          return !inactiveList.some(bad => str.includes(bad.toLowerCase()));
        };

        const rankSection = data.sections.find(s => s.isRanking);
        if (rankSection && rankSection.mingguan) {
          setRecommendations({ list: rankSection.mingguan.filter(isMangaAllowed) });
        } else {
          const firstSection = data.sections.find(s => s.mangas && s.mangas.length > 0);
          if (firstSection) setRecommendations({ list: firstSection.mangas.filter(isMangaAllowed) });
        }
      };

      const cachedSections = readHomeCache();
      if (cachedSections) {
        processFallback({ sections: cachedSections });
      } else {
        fetch('/api/home')
          .then(res => res.json())
          .then(data => processFallback(data))
          .catch(err => console.error(err));
      }
    }

    return () => {
      window.removeEventListener('omnitoon:bookmarks', refreshLists);
      window.removeEventListener('omnitoon:history', refreshLists);
    };
  }, []);

  const orderedHistory = [...history].sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0));
  const continueList = orderedHistory.filter(item => (item.progress || 0) < 100);
  const list = tab === 'histori'
    ? orderedHistory
    : tab === 'lanjut'
      ? continueList
      : [...bookmarks].sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0));
  const count = list.length;
  const heading = tab === 'bookmark' ? 'Koleksi' : tab === 'histori' ? 'Riwayat Membaca' : 'Lanjutkan Membaca';
  const lede = tab === 'bookmark'
    ? 'Judul yang kamu simpan tersimpan di perangkat ini. Buka lagi kapan saja tanpa perlu mencari ulang.'
    : tab === 'histori'
      ? 'Semua komik yang pernah kamu buka, terbaru di atas. Pilih salah satu untuk melanjutkan.'
      : 'Lanjutkan dari chapter terakhir yang belum selesai kamu baca.';

  const targetFor = (item) => {
    const slugPart = encodeURIComponent(item.slug);
    if (item.chapterUrl) return `/read/${slugPart}/${encodeURIComponent(item.chapterUrl)}`;
    const historyItem = history.find(h => h.slug === item.slug);
    if (historyItem?.chapterUrl) return `/read/${slugPart}/${encodeURIComponent(historyItem.chapterUrl)}`;
    if (item.latestChapterUrl) return `/read/${slugPart}/${encodeURIComponent(item.latestChapterUrl)}`;
    return `/manga/${slugPart}`;
  };

  return (
    <main className="bookmark-main">
      <header className="bookmark-head">
        <p className="kicker">Rak simpanan</p>
        <div className="bookmark-head-row">
          <h1 className="page-title">{heading}</h1>
          <span className="section-count">{count} judul</span>
        </div>
        <p className="page-lede">{lede}</p>
      </header>

      <div className="mb-6">
        <div className="segmented" role="group" aria-label="Filter koleksi">
          <button type="button" aria-pressed={tab === 'bookmark'} onClick={() => setTab('bookmark')}>
            Bookmark
          </button>
          <button type="button" aria-pressed={tab === 'histori'} onClick={() => setTab('histori')}>
            Riwayat
          </button>
          <button type="button" aria-pressed={tab === 'lanjut'} onClick={() => setTab('lanjut')}>
            Lanjutkan
          </button>
        </div>
      </div>

      {list.length === 0 && tab === 'bookmark' ? (
        <section className="bookmark-empty" aria-labelledby="bookmark-empty-title">
          <p className="kicker">Masih kosong</p>
          <h2 id="bookmark-empty-title">Belum ada judul yang disimpan.</h2>
          <p>
            Tekan tombol Simpan di halaman detail komik. Sebagai permulaan, coba salah satu judul pilihan ini.
          </p>

          {recommendations?.list?.length > 0 && (
            <div className="bookmark-recs">
              <div className="section-head">
                <div>
                  <p className="kicker">Mulai dari sini</p>
                  <h2>Pilihan untukmu</h2>
                </div>
                <Link to="/pustaka" className="section-link">Buka pustaka</Link>
              </div>
              <div className="manga-grid">
                {recommendations.list.slice(0, 5).map((rec, idx) => (
                  <MangaCard key={`rec-book-${idx}`} manga={rec} showDescription={false} />
                ))}
              </div>
            </div>
          )}
        </section>
      ) : list.length === 0 ? (
        <section className="bookmark-empty">
          <p className="kicker">Masih kosong</p>
          <h2>{tab === 'histori' ? 'Belum ada riwayat.' : 'Tidak ada yang perlu dilanjutkan.'}</h2>
          <p>
            {tab === 'histori'
              ? 'Komik yang sudah kamu baca akan otomatis muncul di sini.'
              : 'Mulai baca komik, lalu kembali ke sini untuk melanjutkan dari chapter terakhir.'}
          </p>
        </section>
      ) : (
        <div className="manga-grid">
          {list.map((item, idx) => (
            <MangaCard
              key={`lib-${tab}-${item.slug}-${idx}`}
              manga={item}
              to={targetFor(item)}
              progress={item.chapterUrl ? item.progress || 0 : null}
              description={item.latestChapterName && !item.chapterUrl ? `Buka: ${item.latestChapterName}` : undefined}
            />
          ))}
        </div>
      )}
    </main>
  );
}
