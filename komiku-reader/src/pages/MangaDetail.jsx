import { useState, useEffect, useRef, useContext } from 'react';
import { useParams, Link } from 'react-router-dom';
import { ArrowLeft, ArrowDownUp, Bookmark, BookOpen, Check, CheckCircle2, ChevronRight, Download, ExternalLink, Loader2, Share2 } from 'lucide-react';
import { MangaCacheContext } from '../App';
import MangaCard from '../components/MangaCard';
import NotFound from './NotFound';
import { cleanChapterLabel, sourceFor, sourceLabelFor } from '../lib/format';
import { readChapterSet, markChapterRead } from '../lib/readChapters';
import { addToDownloadQueue, useDownloadQueue } from '../lib/downloadQueue';
import { useSmartBack } from '../lib/navigation';
import { supportsOfflineDownloads } from '../lib/mobileApp';
import { mangaShareUrl, shareLink } from '../lib/shareLink';

const chapterPath = (url) => {
  const parts = url.split('/').filter(Boolean);
  return parts[parts.length - 1];
};

const chapterTitle = (chapter) => {
  const label = cleanChapterLabel(chapter?.label || '');
  if (!label) return 'Chapter';
  const match = label.match(/^Ch\.\s*(.+)$/i);
  return match ? `Chapter ${match[1]}` : label;
};

const chapterKey = (url) => {
  const clean = String(url || '').split(/[?#]/)[0].replace(/\/+$/, '');
  return clean.split('/').filter(Boolean).pop()?.toLowerCase() || '';
};

// Two manga can both have a `chapter-1`, so a bare chapter number is not a
// safe identity for the offline checkmark. Compare the whole chapter URL
// (minus query/hash and trailing slash) instead.
const chapterUrlKey = (url) => {
  const clean = String(url || '').split(/[?#]/)[0].replace(/\/+$/, '');
  return clean.toLowerCase();
};

function ChapterLink({ manga, slug, chapter, className, children, onSelect, selected }) {
  if (!chapter) return null;
  if (typeof onSelect === 'function') {
    return (
      <button
        type="button"
        onClick={() => onSelect(chapter)}
        className={`${className} is-selectable${selected ? ' is-selected' : ''}`}
        aria-pressed={selected}
      >
        {children}
        <span className="chapter-check" aria-hidden="true">
          {selected && <Check />}
        </span>
      </button>
    );
  }
  if (manga?.readerExternal) {
    return (
      <a href={chapter.url} target="_blank" rel="noopener noreferrer" className={className}>
        {children}
      </a>
    );
  }
  return (
    <Link
      to={`/read/${encodeURIComponent(slug)}/${chapterPath(chapter.url)}`}
      state={{ fromDetail: slug, fromDetailIdx: window.history.state?.idx }}
      className={className}
    >
      {children}
    </Link>
  );
}

export default function MangaDetail() {
  const { slug } = useParams();
  const goBack = useSmartBack('/');
  const { detailCache, setDetailCache } = useContext(MangaCacheContext);
  const offlineDownloads = supportsOfflineDownloads();

  const [manga, setManga] = useState(detailCache[slug] || null);
  const [loading, setLoading] = useState(!detailCache[slug]);
  const [error, setError] = useState(null);
  const [chapterFilter, setChapterFilter] = useState('all');
  const [sortOrder, setSortOrder] = useState('desc');
  const [isBookmarked, setIsBookmarked] = useState(false);
  const [activeTab, setActiveTab] = useState('chapter');
  const [blockedGenre, setBlockedGenre] = useState(null);
  const [historyItem, setHistoryItem] = useState(null);
  const [readChapters, setReadChapters] = useState(() => readChapterSet(slug));
  const [savedChapterKeys, setSavedChapterKeys] = useState(() => new Set());
  const downloadQueue = useDownloadQueue();
  const [selectMode, setSelectMode] = useState(false);
  const [selectedChapters, setSelectedChapters] = useState(() => new Set());
  const [queueNote, setQueueNote] = useState('');
  const [shareNote, setShareNote] = useState('');

  const [previewData, setPreviewData] = useState(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState(null);

  const [similarData, setSimilarData] = useState(null);
  const [similarLoading, setSimilarLoading] = useState(false);
  const [similarError, setSimilarError] = useState(null);
  const [isDesktop, setIsDesktop] = useState(window.innerWidth >= 768);

  useEffect(() => {
    const handleResize = () => setIsDesktop(window.innerWidth >= 768);
    window.addEventListener('resize', handleResize);
    return () => window.removeEventListener('resize', handleResize);
  }, []);

  const [showFullInfo, setShowFullInfo] = useState(false);
  const [hasClippedSynopsis, setHasClippedSynopsis] = useState(false);
  const infoSectionRef = useRef(null);
  const synopsisRef = useRef(null);

  useEffect(() => {
    window.scrollTo(0, 0);
    setShowFullInfo(false);
    setChapterFilter('all');
    setSelectMode(false);
    setSelectedChapters(new Set());
    setQueueNote('');
  }, [slug]);

  useEffect(() => {
    if (!offlineDownloads) {
      setSavedChapterKeys(new Set());
      return undefined;
    }
    let cancelled = false;
    fetch('/api/downloads')
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (cancelled || !data) return;
        setSavedChapterKeys(new Set(
          (data.downloads || []).map((item) => chapterUrlKey(item.chapter_url)),
        ));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [offlineDownloads]);

  useEffect(() => {
    if (showFullInfo) return;

    const el = synopsisRef.current;
    if (!el) {
      setHasClippedSynopsis(false);
      return;
    }

    let cancelled = false;
    const measure = () => {
      if (!cancelled) setHasClippedSynopsis(el.scrollHeight > el.clientHeight + 1);
    };

    measure();
    window.addEventListener('resize', measure);
    document.fonts?.ready?.then(measure).catch(() => {});

    return () => {
      cancelled = true;
      window.removeEventListener('resize', measure);
    };
  }, [manga?.desc, showFullInfo, isDesktop, slug]);

  useEffect(() => {
    const cached = detailCache[slug];
    if (cached) {
      setManga(cached);
      setLoading(false);
      setError(null);
      setBlockedGenre(null);
      setPreviewData(null);
      setSimilarData(null);
      setActiveTab('chapter');
    } else {
      setLoading(true);
      setError(null);
      setManga(null);
      setBlockedGenre(null);
      setPreviewData(null);
      setSimilarData(null);
      setActiveTab('chapter');
    }

    const fetchManga = async () => {
      try {
        const res = await fetch(`/api/manga?slug=${encodeURIComponent(slug)}`);
        const data = await res.json();
        if (data.error) {
          // A timeout or an offline server error is not a content block.
          // Only a real 403 may hide this title from the home feed.
          if (res.status === 403) {
            try {
              const blockedSlugs = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
              if (!blockedSlugs.includes(slug)) {
                blockedSlugs.push(slug);
                localStorage.setItem('local_blocked_slugs', JSON.stringify(blockedSlugs));
              }
            } catch (e) {}
          }
          throw new Error(data.error);
        }
        setManga(data);
        setDetailCache(prev => ({ ...prev, [slug]: data }));
        // Heal entries that older builds added on network failures.
        try {
          const blockedSlugs = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
          if (blockedSlugs.includes(slug)) {
            localStorage.setItem(
              'local_blocked_slugs',
              JSON.stringify(blockedSlugs.filter((value) => value !== slug)),
            );
          }
        } catch (e) {}

        const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
        if (data.metadata && data.metadata['Rating:']) {
          const match = data.metadata['Rating:'].match(/(\d+)\+/);
          if (match) {
            const reqAge = parseInt(match[1]);
            if (userAge < reqAge) {
              setBlockedGenre(`Rating ${reqAge}+`);
              try {
                const blockedSlugs = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
                if (!blockedSlugs.includes(slug)) {
                  blockedSlugs.push(slug);
                  localStorage.setItem('local_blocked_slugs', JSON.stringify(blockedSlugs));
                }
              } catch (e) {}
              setLoading(false);
              return;
            }
          }
        }

        if (data.genres && data.genres.length > 0) {
          const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
          const blocked = data.genres.find(g => inactiveList.includes(g.toLowerCase()));
          if (blocked) {
            setBlockedGenre(blocked);
            try {
              const blockedSlugs = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
              if (!blockedSlugs.includes(slug)) {
                blockedSlugs.push(slug);
                localStorage.setItem('local_blocked_slugs', JSON.stringify(blockedSlugs));
              }
            } catch (e) {}
            setLoading(false);
            return;
          }
        }

        if (data.genres && data.genres.length > 0) {
          const visits = JSON.parse(localStorage.getItem('komiku_visits') || '[]');
          const existing = visits.findIndex(v => v.slug === slug);
          const type = data.metadata?.['Tipe:']?.toLowerCase() || 'manga';
          const visitItem = {
            slug,
            title: data.title,
            genres: data.genres,
            type,
            timestamp: Date.now(),
            visitCount: existing >= 0 ? (visits[existing].visitCount || 1) + 1 : 1,
          };
          if (existing >= 0) visits.splice(existing, 1);
          visits.unshift(visitItem);
          localStorage.setItem('komiku_visits', JSON.stringify(visits.slice(0, 50)));
        }
      } catch (err) {
        setError(err.message);
      } finally {
        setLoading(false);
      }
    };
    fetchManga();
  }, [slug]);

  useEffect(() => {
    if (manga) {
      const savedBookmarks = JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
      setIsBookmarked(savedBookmarks.some(b => b.slug === slug));
    }
  }, [manga, slug]);

  useEffect(() => {
    try {
      const history = JSON.parse(localStorage.getItem('komiku_history') || '[]');
      const item = history.find(entry => entry.slug === slug) || null;
      setHistoryItem(item);
      if (item?.chapterUrl) {
        markChapterRead(slug, item.chapterUrl);
      }
    } catch {
      setHistoryItem(null);
    }
    setReadChapters(readChapterSet(slug));
  }, [slug]);

  // Sinkronisasi bisa mengubah bookmark/riwayat/chapter terbaca saat halaman
  // detail sedang terbuka. Segarkan penanda tanpa perlu reload.
  useEffect(() => {
    const refreshBookmark = () => {
      try {
        const saved = JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
        setIsBookmarked(Array.isArray(saved) && saved.some((entry) => entry.slug === slug));
      } catch {
        /* biarkan nilai sebelumnya */
      }
    };
    const refreshHistory = () => {
      try {
        const history = JSON.parse(localStorage.getItem('komiku_history') || '[]');
        setHistoryItem(Array.isArray(history)
          ? history.find((entry) => entry.slug === slug) || null
          : null);
      } catch {
        /* biarkan nilai sebelumnya */
      }
    };
    const refreshRead = () => setReadChapters(readChapterSet(slug));

    window.addEventListener('toonamora:bookmarks', refreshBookmark);
    window.addEventListener('toonamora:history', refreshHistory);
    window.addEventListener('toonamora:read-chapters', refreshRead);
    return () => {
      window.removeEventListener('toonamora:bookmarks', refreshBookmark);
      window.removeEventListener('toonamora:history', refreshHistory);
      window.removeEventListener('toonamora:read-chapters', refreshRead);
    };
  }, [slug]);

  const toggleBookmark = () => {
    if (!manga) return;
    const savedBookmarks = JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
    const existingIdx = savedBookmarks.findIndex(b => b.slug === slug);

    if (existingIdx >= 0) {
      savedBookmarks.splice(existingIdx, 1);
      setIsBookmarked(false);
    } else {
      savedBookmarks.unshift({
        slug,
        title: manga.title,
        cover: manga.cover,
        type: manga.metadata?.['Tipe:']?.toLowerCase() || 'manga',
        source: sourceFor(manga),
        sourceLabel: manga.sourceLabel || '',
        timestamp: Date.now(),
      });
      setIsBookmarked(true);
    }
    localStorage.setItem('komiku_bookmarks', JSON.stringify(savedBookmarks));
    window.dispatchEvent(new Event('toonamora:bookmarks'));
  };

  const handleShare = async () => {
    if (!manga) return;
    const result = await shareLink({
      title: manga.title,
      text: `${manga.title} di ToonAmora`,
      url: mangaShareUrl(slug),
    });
    if (result === 'copied') {
      setShareNote('Link disalin. Tempel di WhatsApp atau aplikasi lain.');
    } else if (result === 'failed') {
      setShareNote('Link gagal disalin. Coba lagi.');
    } else {
      return;
    }
    window.setTimeout(() => setShareNote(''), 4000);
  };

  useEffect(() => {
    if (activeTab === 'preview' && !manga?.readerExternal && manga?.chapters?.length > 0 && !previewData && !previewLoading) {
      const fetchPreview = async () => {
        setPreviewLoading(true);
        try {
          const firstChapter = manga.chapters[manga.chapters.length - 1];
          const res = await fetch(`/api/chapter?url=${encodeURIComponent(firstChapter.url)}`);
          const data = await res.json();
          if (data.error) throw new Error(data.error);
          setPreviewData(data);
        } catch (err) {
          setPreviewError(err.message);
        } finally {
          setPreviewLoading(false);
        }
      };
      fetchPreview();
    }
  }, [activeTab, manga, previewData, previewLoading]);

  useEffect(() => {
    if (!(activeTab === 'similar' || isDesktop) || similarData || similarLoading) return;

    const mangaGenres = [...new Set((manga?.genres || []).map(g => String(g).trim()).filter(Boolean))];
    if (mangaGenres.length === 0) return;

    const fetchSimilar = async () => {
      setSimilarLoading(true);
      setSimilarError(null);
      try {
        // Ambil beberapa genre teratas. Dua genre saja sering menghasilkan
        // sangat sedikit judul (mis. genre pertama cuma 4 dan genre kedua
        // kosong), jadi tab Mirip terlihat sepi.
        const sourceGenres = mangaGenres.slice(0, 4);
        const wantedGenres = new Set(sourceGenres.map(g => g.toLowerCase()));

        const settled = await Promise.allSettled(sourceGenres.map(async (genre) => {
          const genreSlug = genre.toLowerCase().replace(/\s+/g, '-');
          const res = await fetch(`/api/pustaka?genre=genre/${encodeURIComponent(genreSlug)}`);
          const data = await res.json();
          if (data.error) throw new Error(data.error);
          return { genre, results: data.results || [] };
        }));

        const responses = settled.filter(r => r.status === 'fulfilled').map(r => r.value);
        if (responses.length === 0) throw new Error('Gagal memuat rekomendasi.');

        const candidates = new Map();
        responses.forEach(({ genre, results }) => {
          results.forEach(item => {
            if (!item?.slug || item.slug === slug) return;

            const existing = candidates.get(item.slug) || { manga: item, hits: 0, shared: 0 };
            existing.hits += 1;

            const itemGenres = Array.isArray(item.db_genres) && item.db_genres.length > 0
              ? item.db_genres.map(g => String(g).toLowerCase())
              : [genre.toLowerCase()];
            const shared = itemGenres.filter(g => wantedGenres.has(g)).length;
            existing.shared = Math.max(existing.shared, shared);

            candidates.set(item.slug, existing);
          });
        });

        const currentType = String(manga.type || '').toLowerCase();
        const ranked = [...candidates.values()]
          .sort((a, b) => {
            if (b.shared !== a.shared) return b.shared - a.shared;
            if (b.hits !== a.hits) return b.hits - a.hits;
            const aType = String(a.manga.type || '').toLowerCase() === currentType ? 1 : 0;
            const bType = String(b.manga.type || '').toLowerCase() === currentType ? 1 : 0;
            return bType - aType;
          })
          .slice(0, 12)
          .map(item => item.manga);

        setSimilarData(ranked);
      } catch (err) {
        setSimilarError(err.message);
      } finally {
        setSimilarLoading(false);
      }
    };
    fetchSimilar();
  }, [activeTab, isDesktop, manga, similarData, similarLoading, slug]);

  if (loading) {
    return (
      <main className="detail-main animate-fade-in">
        <div className="detail-topbar">
          <div className="skeleton-shimmer h-9 w-24" />
          <div className="skeleton-shimmer hidden h-3 w-32 sm:block" />
        </div>
        <div className="detail-hero">
          <div className="detail-aside">
            <div className="detail-cover skeleton-shimmer" />
            <div className="detail-actions">
              <div className="skeleton-shimmer h-10 w-full" />
              <div className="skeleton-shimmer h-10 w-full" />
            </div>
          </div>
          <div className="detail-content">
            <div className="skeleton-shimmer h-2.5 w-24" />
            <div className="skeleton-shimmer mt-4 h-12 w-4/5" />
            <div className="skeleton-shimmer mt-3 h-12 w-3/5" />
            <div className="mt-5 flex gap-2">
              <div className="skeleton-shimmer h-5 w-16" />
              <div className="skeleton-shimmer h-5 w-20" />
              <div className="skeleton-shimmer h-5 w-14" />
            </div>
            <div className="skeleton-shimmer mt-7 h-3 w-full" />
            <div className="skeleton-shimmer mt-2 h-3 w-11/12" />
            <div className="skeleton-shimmer mt-2 h-3 w-9/12" />
            <div className="detail-meta mt-7">
              {[...Array(4)].map((_, i) => (
                <div key={i} className="detail-meta-item">
                  <div className="skeleton-shimmer h-2 w-14" />
                  <div className="skeleton-shimmer mt-2 h-3 w-24" />
                </div>
              ))}
            </div>
          </div>
        </div>
        <div className="detail-section">
          <div className="skeleton-shimmer h-6 w-40" />
          <div className="chapter-grid mt-5">
            {[...Array(8)].map((_, i) => (
              <div key={i} className="skeleton-shimmer h-14" />
            ))}
          </div>
        </div>
      </main>
    );
  }

  if (error || !manga || blockedGenre) {
    return <NotFound message="Ini bukanlah komik yang Anda cari. Konten ini mungkin telah dihapus, tautannya salah, atau ditarik oleh sistem." />;
  }

  const chapters = manga.chapters || [];
  const firstChapter = chapters[chapters.length - 1];
  const latestChapter = chapters[0];

  const downloadedChapterKeys = new Set(offlineDownloads ? savedChapterKeys : []);
  if (offlineDownloads) {
    downloadQueue.items.forEach((item) => {
      if (item.status === 'done') downloadedChapterKeys.add(chapterUrlKey(item.url));
    });
  }
  const downloadedCount = chapters.filter(
    (chapter) => downloadedChapterKeys.has(chapterUrlKey(chapter.url)),
  ).length;

  const toggleSelectMode = () => {
    setSelectMode((prev) => !prev);
    setSelectedChapters(new Set());
    setQueueNote('');
  };

  const toggleChapterSelection = (chapter) => {
    setSelectedChapters((prev) => {
      const next = new Set(prev);
      if (next.has(chapter.url)) next.delete(chapter.url);
      else next.add(chapter.url);
      return next;
    });
  };

  const queueSelectedChapters = () => {
    if (!offlineDownloads) return;
    const chosen = chapters.filter((chapter) => selectedChapters.has(chapter.url));
    if (!chosen.length) return;
    const added = addToDownloadQueue(chosen.map((chapter) => ({
      url: chapter.url,
      mangaSlug: slug,
      mangaTitle: manga.title || slug,
      chapterTitle: chapterTitle(chapter),
      cover: manga.cover || '',
    })));
    if (added) {
      const skipped = chosen.length - added;
      setQueueNote(
        `${added} chapter masuk antrean unduhan${skipped ? `, ${skipped} sudah tersimpan` : ''}. Buka halaman Unduhan untuk memantau.`,
      );
      setSelectMode(false);
      setSelectedChapters(new Set());
    } else {
      setQueueNote('Chapter yang dipilih sudah ada di antrean atau sudah tersimpan.');
    }
  };

  // Turn the last history entry into a concrete next chapter. A finished
  // chapter moves the button to the next one instead of leaving it at "Mulai".
  const orderedChapters = [...chapters].sort((a, b) => {
    const left = Number(a.num);
    const right = Number(b.num);
    if (Number.isFinite(left) && Number.isFinite(right) && left !== right) return left - right;
    return 0;
  });
  const readProgress = Math.max(0, Math.min(100, Number(historyItem?.progress) || 0));
  const readIndex = historyItem?.chapterUrl
    ? orderedChapters.findIndex(ch => chapterKey(ch.url) === chapterKey(historyItem.chapterUrl))
    : -1;
  const continueChapter = readIndex === -1
    ? null
    : readProgress >= 100
      ? (orderedChapters[readIndex + 1] || null)
      : orderedChapters[readIndex];
  const finishedAll = readIndex !== -1 && readProgress >= 100 && !continueChapter;
  const primaryChapter = finishedAll ? firstChapter : (continueChapter || firstChapter);
  const primaryLabel = readIndex === -1
    ? `Mulai dari ${cleanChapterLabel(firstChapter?.label) || 'awal'}`
    : finishedAll
      ? 'Selesai — baca ulang'
      : `Lanjutkan ${cleanChapterLabel(continueChapter?.label) || 'chapter terakhir'}`;

  const typeLabel = manga.metadata?.['Tipe:'] || manga.type || 'Manga';
  const sourceName = manga.sourceLabel || sourceLabelFor(manga.source) || 'Komiku';
  const metadataEntries = Object.entries(manga.metadata || {}).filter(([key]) => !key.startsWith('_'));
  let splitIndex = metadataEntries.findIndex(([key]) => key.replace(/:+$/, '').toLowerCase() === 'cara baca');
  if (splitIndex === -1) splitIndex = 3;
  const visibleEntries = metadataEntries.slice(0, splitIndex + 1);
  const hiddenEntries = metadataEntries.slice(splitIndex + 1);

  const renderMetaEntry = ([key, value], isHiddenEntry = false) => {
    const cleanKey = key.replace(/:+$/, '');
    let displayValue = value;
    if (cleanKey.toLowerCase() === 'pembaca' && typeof value === 'string' && value.includes(',')) {
      displayValue = value.split(',').reverse().map((part, i) => (
        <span key={i} className="detail-meta-line">{part.trim()}</span>
      ));
    } else if (cleanKey.toLowerCase() === 'genre' && manga.genres?.length > 0) {
      displayValue = manga.genres.join(', ');
    }

    return (
      <div
        key={key}
        className={`detail-meta-item ${isHiddenEntry && !showFullInfo ? 'is-collapsed' : ''}`}
      >
        <span className="detail-meta-key">{cleanKey}</span>
        <span className="detail-meta-value">{displayValue}</span>
      </div>
    );
  };

  return (
    <main className="detail-main animate-fade-in">
      <div className="detail-topbar">
        <button type="button" onClick={goBack} className="detail-back" aria-label="Kembali">
          <ArrowLeft aria-hidden="true" />
          <span>Kembali</span>
        </button>
        <div className="detail-topbar-end">
          <p className="detail-breadcrumb">
            Katalog <span aria-hidden="true">/</span> {typeLabel}
          </p>
          <button
            type="button"
            onClick={handleShare}
            className="detail-share"
            title="Bagikan manga"
            aria-label="Bagikan manga"
          >
            <Share2 aria-hidden="true" />
          </button>
        </div>
      </div>

      <section className="detail-hero">
        <aside className="detail-aside">
          <div className="detail-cover">
            {manga.cover ? (
              <img src={manga.cover} alt={manga.title} loading="lazy" decoding="async" />
            ) : (
              <span className="detail-cover-empty">Tanpa sampul</span>
            )}
          </div>

          <div className="detail-actions">
            {manga.readerExternal && manga.externalUrl ? (
              <a
                href={firstChapter?.url || manga.externalUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="btn-primary"
              >
                <ExternalLink aria-hidden="true" />
                Baca di {sourceName}
              </a>
            ) : primaryChapter ? (
              <ChapterLink manga={manga} slug={slug} chapter={primaryChapter} className="btn-primary">
                <BookOpen aria-hidden="true" />
                {primaryLabel}
              </ChapterLink>
            ) : null}

            <button
              type="button"
              onClick={toggleBookmark}
              aria-pressed={isBookmarked}
              className={`btn-secondary ${isBookmarked ? 'is-active' : ''}`}
            >
              <Bookmark className={isBookmarked ? 'fill-current' : ''} aria-hidden="true" />
              {isBookmarked ? 'Tersimpan' : 'Simpan'}
            </button>
          </div>

          <dl className="detail-facts">
            <div>
              <dt>Chapter</dt>
              <dd>{chapters.length}</dd>
            </div>
            <div>
              <dt>Genre</dt>
              <dd>{manga.genres?.length || 0}</dd>
            </div>
            <div>
              <dt>Sumber</dt>
              <dd>{sourceName}</dd>
            </div>
          </dl>
        </aside>

        <div className="detail-content">
          {sourceName && (
            <div className="detail-source-line">
              <span className={`detail-source is-${(manga.source || '').toLowerCase()}`}>{sourceName}</span>
              <span>{manga.readerExternal ? 'Katalog sumber luar' : 'Reader in-app'}</span>
            </div>
          )}

          <h1 className="detail-title">{manga.title}</h1>

          {manga.genres?.length > 0 && (
            <div className="detail-genres" aria-label="Genre">
              {manga.genres.map(genre => (
                <span key={genre} className="detail-genre">{genre}</span>
              ))}
            </div>
          )}

          <div className={`detail-synopsis ${showFullInfo ? 'is-expanded' : ''}`}>
            <h2>Sinopsis</h2>
            <p ref={synopsisRef}>{manga.desc || 'Belum ada sinopsis untuk judul ini.'}</p>
          </div>

          {metadataEntries.length > 0 && (
            <div className="detail-meta">
              {visibleEntries.map(entry => renderMetaEntry(entry))}
              {hiddenEntries.map(entry => renderMetaEntry(entry, true))}
            </div>
          )}

          {(hiddenEntries.length > 0 || hasClippedSynopsis || showFullInfo) && (
            <div ref={infoSectionRef} className="detail-more-wrap">
              <button
                type="button"
                className="detail-more"
                aria-expanded={showFullInfo}
                onClick={() => {
                  if (showFullInfo) {
                    setShowFullInfo(false);
                    window.setTimeout(() => {
                      infoSectionRef.current?.scrollIntoView({ behavior: 'smooth', block: 'center' });
                    }, 50);
                  } else {
                    setShowFullInfo(true);
                  }
                }}
              >
                {showFullInfo ? 'Ringkas info' : 'Info lengkap'}
              </button>
            </div>
          )}
        </div>
      </section>

      {!isDesktop && (
        <div className="detail-tabs" role="tablist" aria-label="Bagian detail komik">
          {[
            ['preview', 'Preview'],
            ['chapter', 'Chapter'],
            ['similar', 'Mirip'],
          ].map(([key, label]) => (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={activeTab === key}
              aria-pressed={activeTab === key}
              onClick={() => setActiveTab(key)}
            >
              {label}
            </button>
          ))}
        </div>
      )}

      {!isDesktop && activeTab === 'preview' && (
        <section className="detail-section" aria-labelledby="preview-heading">
          <div className="detail-section-head">
            <div>
              <p className="kicker">Cicipi halaman</p>
              <h2 id="preview-heading">Preview chapter awal</h2>
            </div>
            {firstChapter && (
              <ChapterLink manga={manga} slug={slug} chapter={firstChapter} className="section-link">
                Baca chapter
              </ChapterLink>
            )}
          </div>

          {manga.readerExternal ? (
            <div className="detail-panel-note">
              <p>Preview tidak tersedia di sini. Baca chapter lengkap langsung di {sourceName}.</p>
              <a
                href={firstChapter?.url || manga.externalUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="btn-primary"
              >
                <ExternalLink aria-hidden="true" />
                Buka reader sumber
              </a>
            </div>
          ) : previewLoading ? (
            <div className="detail-panel-note">
              <Loader2 className="h-6 w-6 animate-spin" aria-hidden="true" />
              <p>Memuat halaman chapter...</p>
            </div>
          ) : previewError ? (
            <div className="detail-panel-note is-error">
              <p>Gagal memuat preview: {previewError}</p>
            </div>
          ) : previewData?.pages ? (
            <div className="detail-preview">
              {previewData.pages.slice(0, 15).map((imageUrl, i) => (
                <img key={i} src={imageUrl} alt={`Halaman preview ${i + 1}`} loading="lazy" />
              ))}
              {previewData.pages.length > 15 && (
                <div className="detail-preview-foot">
                  <p>{previewData.pages.length - 15} halaman lagi.</p>
                  <ChapterLink manga={manga} slug={slug} chapter={firstChapter} className="btn-primary">
                    Lanjut baca chapter ini
                  </ChapterLink>
                </div>
              )}
            </div>
          ) : null}
        </section>
      )}

      {!isDesktop && activeTab === 'similar' && (
        <section className="detail-section" aria-labelledby="similar-mobile-heading">
          <div className="detail-section-head">
            <div>
              <p className="kicker">Lanjut jelajah</p>
              <h2 id="similar-mobile-heading">Mungkin Anda suka</h2>
            </div>
          </div>
          {similarLoading ? (
            <div className="detail-panel-note">
              <Loader2 className="h-6 w-6 animate-spin" aria-hidden="true" />
              <p>Mencari manga serupa...</p>
            </div>
          ) : similarError ? (
            <div className="detail-panel-note is-error"><p>Gagal memuat rekomendasi.</p></div>
          ) : similarData?.length > 0 ? (
            <div className="manga-grid is-catalog">
              {similarData.slice(0, 12).map(item => (
                <MangaCard key={item.slug} manga={item} showDescription={false} />
              ))}
            </div>
          ) : (
            <div className="detail-panel-note"><p>Belum ada rekomendasi serupa.</p></div>
          )}
        </section>
      )}

      <section
        className={`detail-section detail-chapter-panel ${!isDesktop && activeTab !== 'chapter' ? 'is-hidden-mobile' : ''}`}
        aria-labelledby="chapter-heading"
      >
        <div className="detail-section-head">
          <div>
            <p className="kicker">Arsip chapter</p>
            <h2 id="chapter-heading">{chapters.length} chapter</h2>
            {downloadedCount > 0 && (
              <p className="chapter-saved-note">
                <CheckCircle2 aria-hidden="true" />
                {downloadedCount} chapter tersimpan offline
              </p>
            )}
          </div>
          <div className="chapter-toolbar">
            {firstChapter && latestChapter && firstChapter !== latestChapter && (
              <div className="chapter-jump">
                <ChapterLink manga={manga} slug={slug} chapter={firstChapter} className="chapter-jump-link">
                  Awal
                </ChapterLink>
                <span aria-hidden="true">/</span>
                <ChapterLink manga={manga} slug={slug} chapter={latestChapter} className="chapter-jump-link">
                  Terbaru
                </ChapterLink>
              </div>
            )}
            <button
              type="button"
              onClick={() => setSortOrder(prev => (prev === 'desc' ? 'asc' : 'desc'))}
              className="chapter-sort"
              aria-label={sortOrder === 'desc' ? 'Urutkan chapter dari terlama' : 'Urutkan chapter dari terbaru'}
            >
              <ArrowDownUp aria-hidden="true" />
              {sortOrder === 'desc' ? 'Terbaru' : 'Terlama'}
            </button>
            {offlineDownloads && !manga.readerExternal && (
              <button
                type="button"
                onClick={toggleSelectMode}
                className="chapter-sort"
                aria-pressed={selectMode}
              >
                <Download aria-hidden="true" />
                {selectMode ? 'Batal' : 'Pilih'}
              </button>
            )}
          </div>
        </div>

        {chapters.length > 0 ? (() => {
          const maxChapter = Math.max(...chapters.map(c => c.num || 0), 0);

          let chunkSize = 100;
          if (maxChapter <= 50) chunkSize = 10;
          else if (maxChapter <= 200) chunkSize = 20;
          else if (maxChapter <= 500) chunkSize = 50;

          const chunkCount = Math.ceil(maxChapter / chunkSize);

          const filteredChapters = chapters.filter(ch => {
            if (chapterFilter === 'all') return true;
            const min = parseInt(chapterFilter.split('-')[0]);
            const max = parseInt(chapterFilter.split('-')[1]);
            const num = ch.num || 0;
            return num >= min && num <= max;
          });

          const sortedChapters = sortOrder === 'desc' ? filteredChapters : [...filteredChapters].reverse();

          return (
            <>
              {selectMode && (
                <div className="chapter-selectbar" role="region" aria-label="Pilihan unduhan">
                  <div className="chapter-selectbar-info">
                    <span className="chapter-selectbar-count">{selectedChapters.size} dipilih</span>
                    <button
                      type="button"
                      className="chapter-selectbar-link"
                      onClick={() => setSelectedChapters(new Set(sortedChapters.map(ch => ch.url)))}
                    >
                      Pilih semua
                    </button>
                    {selectedChapters.size > 0 && (
                      <button
                        type="button"
                        className="chapter-selectbar-link"
                        onClick={() => setSelectedChapters(new Set())}
                      >
                        Kosongkan
                      </button>
                    )}
                  </div>
                  <button
                    type="button"
                    className="btn-primary chapter-selectbar-action"
                    onClick={queueSelectedChapters}
                    disabled={selectedChapters.size === 0}
                  >
                    <Download aria-hidden="true" />
                    Unduh
                  </button>
                </div>
              )}

              {queueNote && (
                <p className="chapter-queue-note" role="status">{queueNote}</p>
              )}

              {chunkCount > 1 && (
                <div className="chapter-filter" role="group" aria-label="Rentang chapter">
                  <button
                    type="button"
                    aria-pressed={chapterFilter === 'all'}
                    onClick={() => setChapterFilter('all')}
                    className="chip"
                  >
                    Semua
                  </button>
                  {[...Array(Math.min(3, chunkCount))].map((_, i) => {
                    const min = i * chunkSize + 1;
                    const max = (i + 1) * chunkSize;
                    const range = `${min}-${max}`;
                    return (
                      <button
                        key={range}
                        type="button"
                        aria-pressed={chapterFilter === range}
                        onClick={() => setChapterFilter(range)}
                        className="chip"
                      >
                        {min}–{max}
                      </button>
                    );
                  })}
                  {chunkCount > 3 && (
                    <select
                      value={chapterFilter.includes('-') && parseInt(chapterFilter.split('-')[0]) > (3 * chunkSize) ? chapterFilter : 'lainnya'}
                      onChange={(event) => {
                        if (event.target.value !== 'lainnya') setChapterFilter(event.target.value);
                      }}
                      className="chapter-select"
                      aria-label="Rentang chapter lainnya"
                    >
                      <option value="lainnya" disabled>Lainnya</option>
                      {[...Array(chunkCount - 3)].map((_, i) => {
                        const min = (i + 3) * chunkSize + 1;
                        const max = (i + 4) * chunkSize;
                        const range = `${min}-${max}`;
                        return <option key={range} value={range}>{min}–{max}</option>;
                      })}
                    </select>
                  )}
                </div>
              )}

              <div className="chapter-grid">
                {sortedChapters.map(ch => {
                  const isRead = readChapters.has(chapterKey(ch.url));
                  return (
                    <ChapterLink
                      key={ch.url}
                      manga={manga}
                      slug={slug}
                      chapter={ch}
                      className={`chapter-link${isRead ? ' is-read' : ''}`}
                      onSelect={selectMode ? toggleChapterSelection : undefined}
                      selected={selectedChapters.has(ch.url)}
                    >
                      <span className="chapter-label">{chapterTitle(ch)}</span>
                      {ch.date ? (
                        <span className="chapter-date">{ch.date}</span>
                      ) : (
                        <span className="chapter-read">Baca</span>
                      )}
                      {downloadedChapterKeys.has(chapterUrlKey(ch.url)) && (
                        <span
                          className="chapter-saved"
                          role="img"
                          aria-label="Tersimpan offline"
                          title="Tersimpan offline"
                        >
                          <CheckCircle2 aria-hidden="true" />
                        </span>
                      )}
                      <ChevronRight className="chapter-arrow" aria-hidden="true" />
                    </ChapterLink>
                  );
                })}
              </div>
            </>
          );
        })() : (
          <div className="detail-panel-note"><p>Belum ada chapter yang tersedia.</p></div>
        )}
      </section>

      {isDesktop && (
        <section className="detail-section" aria-labelledby="similar-heading">
          <div className="detail-section-head">
            <div>
              <p className="kicker">Lanjut jelajah</p>
              <h2 id="similar-heading">Mungkin Anda suka</h2>
            </div>
            <Link to="/pustaka" className="section-link">Buka pustaka</Link>
          </div>
          {similarLoading ? (
            <div className="detail-panel-note">
              <Loader2 className="h-6 w-6 animate-spin" aria-hidden="true" />
              <p>Mencari rekomendasi untuk Anda...</p>
            </div>
          ) : similarError ? (
            <div className="detail-panel-note is-error"><p>Gagal memuat rekomendasi.</p></div>
          ) : similarData?.length > 0 ? (
            <div className="manga-rail">
              {similarData.slice(0, 12).map(item => (
                <MangaCard key={item.slug} manga={item} showDescription={false} />
              ))}
            </div>
          ) : (
            <div className="detail-panel-note"><p>Belum ada rekomendasi untuk manga ini.</p></div>
          )}
        </section>
      )}

      {shareNote && (
        <p className="reader-toast" role="status">{shareNote}</p>
      )}
    </main>
  );
}
