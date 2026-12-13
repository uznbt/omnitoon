import { useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { ChevronDown, Loader2, Search, X } from 'lucide-react';
import MangaCard from '../components/MangaCard';
import './Pustaka.css';

const DEFAULT_SHELF = 'populer-update';

const TYPES = [
  { value: '', label: 'Semua' },
  { value: 'manga', label: 'Manga' },
  { value: 'manhwa', label: 'Manhwa' },
  { value: 'manhua', label: 'Manhua' },
];

const TYPE_LABEL = {
  manga: 'Manga',
  manhwa: 'Manhwa',
  manhua: 'Manhua',
};

// The upstream genre feed is a tag soup with duplicates and adult tags.
// Pustaka keeps an editorial index of the genres a reader actually browses.
const PRIMARY_GENRES = [
  { slug: 'action', label: 'Action' },
  { slug: 'adventure', label: 'Adventure' },
  { slug: 'comedy', label: 'Comedy' },
  { slug: 'drama', label: 'Drama' },
  { slug: 'fantasy', label: 'Fantasy' },
  { slug: 'game', label: 'Game' },
  { slug: 'gender-bender', label: 'Gender Bender' },
  { slug: 'romance', label: 'Romance' },
  { slug: 'school-life', label: 'School Life' },
  { slug: 'slice-of-life', label: 'Slice of Life' },
  { slug: 'cooking', label: 'Cooking' },
  { slug: 'music', label: 'Music' },
  { slug: 'supernatural', label: 'Supernatural' },
  { slug: 'super-power', label: 'Super Power' },
  { slug: 'mystery', label: 'Mystery' },
  { slug: 'horror', label: 'Horror' },
  { slug: 'psychological', label: 'Psychological' },
  { slug: 'historical', label: 'Historical' },
  { slug: 'military', label: 'Military' },
  { slug: 'murim', label: 'Murim' },
  { slug: 'martial-arts', label: 'Martial Arts' },
  { slug: 'sports', label: 'Sports' },
  { slug: 'sci-fi', label: 'Sci-Fi' },
  { slug: 'medical', label: 'Medical' },
  { slug: 'isekai', label: 'Isekai' },
  { slug: 'reincarnation', label: 'Reincarnation' },
  { slug: 'magic', label: 'Magic' },
  { slug: 'shounen', label: 'Shounen' },
  { slug: 'seinen', label: 'Seinen' },
  { slug: 'villainess', label: 'Villainess' },
  { slug: 'shoujo', label: 'Shoujo' },
  { slug: 'josei', label: 'Josei' },
  { slug: 'mecha', label: 'Mecha' },
  { slug: 'tragedy', label: 'Tragedy' },
];

const prettySlug = (slug) => {
  const tail = String(slug || '').split('/').filter(Boolean).pop() || '';
  if (!tail) return '';
  if (tail === 'end') return 'Tamat';
  if (tail === 'populer-update') return 'Katalog terbaru';
  return tail
    .replace(/-/g, ' ')
    .replace(/\b\w/g, (char) => char.toUpperCase());
};

const readHiddenGenres = () => {
  try {
    const saved = JSON.parse(localStorage.getItem('hidden_genres') || '[]');
    return Array.isArray(saved)
      ? saved.map((item) => String(item).toLowerCase().trim()).filter(Boolean)
      : [];
  } catch {
    return [];
  }
};

function CatalogSkeleton() {
  return (
    <div className="pustaka-skeleton" aria-hidden="true">
      {Array.from({ length: 8 }).map((_, index) => (
        <div key={index} className="pustaka-skeleton-tile">
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
        </div>
      ))}
    </div>
  );
}

export default function Pustaka() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();

  const rawType = (searchParams.get('tipe') || '').toLowerCase();
  const tipe = TYPE_LABEL[rawType] ? rawType : '';
  const genre = (searchParams.get('genre') || '')
    .trim()
    .replace(/^\/+|\/+$/g, '');
  const activeKey = `${tipe}|${genre}`;
  const genreTail = (genre.split('/').filter(Boolean).pop() || '').replace(/-/g, ' ').toLowerCase();

  const [apiGenres, setApiGenres] = useState([]);
  const [genreRevision, setGenreRevision] = useState(0);
  const [genreOpen, setGenreOpen] = useState(false);

  useEffect(() => {
    let cancelled = false;
    fetch('/api/genres')
      .then((response) => response.json())
      .then((data) => {
        if (!cancelled && Array.isArray(data?.genres)) setApiGenres(data.genres);
      })
      .catch(() => {});
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    const refresh = () => setGenreRevision((value) => value + 1);
    window.addEventListener('omnitoon:genres-changed', refresh);
    return () => window.removeEventListener('omnitoon:genres-changed', refresh);
  }, []);

  const visibleGenres = useMemo(() => {
    const hidden = readHiddenGenres();
    const canonical = (value) => String(value || '')
      .toLowerCase()
      .replace(/-/g, ' ')
      .trim();
    const isHidden = (slug, label) => {
      const keys = [canonical(slug), canonical(label)];
      return hidden.some((blocked) => keys.includes(canonical(blocked)));
    };

    const merged = [];
    const seen = new Set();
    for (const item of PRIMARY_GENRES) {
      if (isHidden(item.slug, item.label)) continue;
      seen.add(item.slug.toLowerCase());
      merged.push(item);
    }

    const extras = apiGenres
      .filter((item) => item && item.slug)
      .map((item) => ({
        slug: item.slug,
        label: item.name || prettySlug(item.slug),
      }))
      .filter((item) => {
        const key = item.slug.toLowerCase();
        return !seen.has(key) && !isHidden(item.slug, item.label);
      })
      .sort((a, b) => a.label.localeCompare(b.label, 'id'));

    for (const item of extras) {
      const key = item.slug.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      merged.push(item);
    }
    return merged;
  }, [apiGenres, genreRevision]);
  const [genreQuery, setGenreQuery] = useState('');
  const [reloadToken, setReloadToken] = useState(0);
  const [catalog, setCatalog] = useState({
    key: activeKey,
    page: 1,
    items: [],
    hasMore: true,
    loading: true,
    loadingMore: false,
    error: '',
  });
  const resultsRef = useRef(null);

  useEffect(() => {
    if (catalog.key === activeKey) return;
    setCatalog({
      key: activeKey,
      page: 1,
      items: [],
      hasMore: true,
      loading: true,
      loadingMore: false,
      error: '',
    });
    setGenreOpen(false);
    if (window.matchMedia('(max-width: 899px)').matches) {
      window.requestAnimationFrame(() => {
        resultsRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    } else {
      window.scrollTo({ top: 0, behavior: 'smooth' });
    }
  }, [activeKey, catalog.key]);

  useEffect(() => {
    if (catalog.key !== activeKey) return undefined;

    const controller = new AbortController();
    let cancelled = false;

    setCatalog((current) => (
      current.key === activeKey
        ? {
            ...current,
            loading: current.page === 1,
            loadingMore: current.page > 1,
            error: '',
          }
        : current
    ));

    const params = new URLSearchParams();
    if (tipe) params.set('tipe', tipe);
    if (genre) params.set('genre', genre);
    if (!tipe && !genre) params.set('genre', DEFAULT_SHELF);
    params.set('page', String(catalog.page));

    fetch(`/api/pustaka?${params.toString()}`, { signal: controller.signal })
      .then(async (response) => {
        const data = await response.json().catch(() => ({}));
        if (!response.ok) throw new Error(data?.error || 'Katalog tidak dapat dimuat.');
        return data;
      })
      .then((data) => {
        if (cancelled) return;
        const list = Array.isArray(data?.results) ? data.results : [];
        setCatalog((current) => {
          if (current.key !== activeKey) return current;
          const items = current.page === 1 ? list : [...current.items, ...list];
          return {
            ...current,
            items,
            hasMore: list.length > 0 && current.page < 40,
            loading: false,
            loadingMore: false,
            error: '',
          };
        });
      })
      .catch((error) => {
        if (cancelled || error?.name === 'AbortError') return;
        setCatalog((current) => (
          current.key === activeKey
            ? {
                ...current,
                loading: false,
                loadingMore: false,
                error: error?.message || 'Katalog tidak dapat dimuat.',
              }
            : current
        ));
      });

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [activeKey, catalog.key, catalog.page, reloadToken, tipe, genre]);

  const applyFilters = (nextType, nextGenre) => {
    const params = new URLSearchParams();
    if (nextType) params.set('tipe', nextType);
    if (nextGenre) params.set('genre', nextGenre);
    const search = params.toString();
    navigate({ pathname: '/pustaka', search: search ? `?${search}` : '' });
  };

  const resetFilters = () => {
    setGenreOpen(false);
    setGenreQuery('');
    applyFilters('', '');
  };

  const selectGenre = (slug) => {
    setGenreOpen(false);
    setGenreQuery('');
    const slugKey = slug.toLowerCase().replace(/-/g, ' ');
    applyFilters(tipe, genreTail && slugKey === genreTail ? '' : slug);
  };

  const loadMore = () => {
    setCatalog((current) => (
      current.key === activeKey && current.hasMore && !current.loadingMore
        ? { ...current, page: current.page + 1 }
        : current
    ));
  };

  const retry = () => setReloadToken((token) => token + 1);

  const activeGenre = visibleGenres.find((item) => {
    const slug = item.slug.toLowerCase();
    return slug === genre.toLowerCase() || slug.replace(/-/g, ' ') === genreTail;
  });
  const genreName = activeGenre?.label || prettySlug(genre);
  const normalizedGenreQuery = genreQuery.trim().toLowerCase();
  const listedGenres = visibleGenres
    .map((item, index) => ({ ...item, no: index + 1 }))
    .filter((item) => (
      !normalizedGenreQuery ||
      item.label.toLowerCase().includes(normalizedGenreQuery) ||
      item.slug.includes(normalizedGenreQuery)
    ));
  const typeName = TYPE_LABEL[tipe] || '';
  const hasFilter = Boolean(tipe || genre);
  const resultTitle = genre && typeName
    ? `${typeName} · ${genreName}`
    : genre
      ? genreName
      : typeName
        ? `Katalog ${typeName}`
        : 'Katalog terbaru';
  const resultKicker = hasFilter ? 'Hasil saringan' : 'Seluruh rak';
  const loadedCount = catalog.items.length;
  const showFirstLoading = catalog.loading && loadedCount === 0;

  return (
    <main className="pustaka-main">
      <h1 className="pustaka-sr-only">Pustaka</h1>

      <div className="pustaka-toolbar">
        <div className="pustaka-types" role="group" aria-label="Jenis komik">
          {TYPES.map((type) => (
            <button
              key={type.value || 'semua'}
              type="button"
              className="pustaka-type"
              aria-pressed={tipe === type.value}
              onClick={() => applyFilters(type.value, genre)}
            >
              {type.label}
            </button>
          ))}
        </div>
        {hasFilter && (
          <button type="button" className="pustaka-reset" onClick={resetFilters}>
            Atur ulang
          </button>
        )}
      </div>

      <div className="pustaka-layout">
        <aside
          className={`pustaka-index${genreOpen ? ' is-open' : ''}${normalizedGenreQuery ? ' has-query' : ''}`}
          aria-label="Genre"
        >
          <div className="pustaka-index-head">
            <p className="kicker">Genre</p>
            <button
              type="button"
              className="pustaka-index-reset"
              onClick={() => applyFilters(tipe, '')}
              disabled={!genre}
            >
              Semua
            </button>
          </div>

          <button
            type="button"
            className="pustaka-index-toggle"
            aria-expanded={genreOpen}
            aria-controls="pustaka-genre-list"
            onClick={() => setGenreOpen((open) => !open)}
          >
            <span>{genreName || 'Pilih genre'}</span>
            <ChevronDown aria-hidden="true" />
          </button>

          <div className="pustaka-genre-search">
            <Search className="pustaka-genre-search-icon" aria-hidden="true" />
            <input
              type="search"
              className="pustaka-genre-search-input"
              value={genreQuery}
              placeholder="Cari genre…"
              aria-label="Cari genre"
              onChange={(event) => setGenreQuery(event.target.value)}
              onFocus={() => setGenreOpen(true)}
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  event.preventDefault();
                  setGenreQuery('');
                }
              }}
            />
            {genreQuery && (
              <button
                type="button"
                className="pustaka-genre-search-clear"
                aria-label="Hapus pencarian genre"
                onClick={() => setGenreQuery('')}
              >
                <X aria-hidden="true" />
              </button>
            )}
          </div>

          <ul id="pustaka-genre-list" className="pustaka-genre-list">
            {listedGenres.map((item) => {
              const slug = item.slug;
              const isActive = Boolean(genre) && (
                slug.toLowerCase() === genre.toLowerCase() ||
                slug.replace(/-/g, ' ') === genreTail
              );
              return (
                <li key={slug}>
                  <button
                    type="button"
                    className="pustaka-genre"
                    aria-pressed={isActive}
                    onClick={() => selectGenre(slug)}
                  >
                    <span className="pustaka-genre-no" aria-hidden="true">
                      {String(item.no).padStart(2, '0')}
                    </span>
                    <span className="pustaka-genre-name">{item.label}</span>
                  </button>
                </li>
              );
            })}
          </ul>

          {listedGenres.length === 0 && (
            <p className="pustaka-genre-none" role="status">
              Tidak ada genre yang cocok dengan “{genreQuery.trim()}”.
            </p>
          )}
        </aside>

        <section
          className="pustaka-results"
          ref={resultsRef}
          aria-busy={catalog.loading || catalog.loadingMore}
          aria-labelledby="pustaka-results-title"
        >
          <div className="pustaka-result-head">
            <div>
              <p className="kicker">{resultKicker}</p>
              <h2 id="pustaka-results-title">{resultTitle}</h2>
            </div>
            <span className="section-count" aria-live="polite">
              {catalog.loading && loadedCount === 0 ? 'Memuat…' : `${loadedCount} judul`}
            </span>
          </div>

          {showFirstLoading && <CatalogSkeleton />}

          {!showFirstLoading && loadedCount > 0 && (
            <div className="pustaka-grid">
              {catalog.items.map((manga, index) => (
                <MangaCard key={`${manga.slug || 'judul'}-${index}`} manga={manga} />
              ))}
            </div>
          )}

          {catalog.error && loadedCount === 0 && (
            <div className="pustaka-state" role="alert">
              <p className="kicker">Katalog terputus</p>
              <h3>Daftar judul gagal dimuat.</h3>
              <p>Periksa koneksi, lalu coba muat ulang katalog ini.</p>
              <button type="button" className="btn-text" onClick={retry}>
                Coba lagi
              </button>
            </div>
          )}

          {!catalog.loading && !catalog.error && loadedCount === 0 && (
            <div className="pustaka-state">
              <p className="kicker">Nol judul</p>
              <h3>Belum ada judul untuk saringan ini.</h3>
              <p>Lepas salah satu saringan, atau mulai lagi dari seluruh katalog.</p>
              <button type="button" className="btn-text" onClick={resetFilters}>
                Buka seluruh katalog
              </button>
            </div>
          )}

          {catalog.error && loadedCount > 0 && (
            <div className="pustaka-inline-error" role="alert">
              <span>Judul berikutnya gagal dimuat.</span>
              <button type="button" className="pustaka-retry" onClick={retry}>
                Coba lagi
              </button>
            </div>
          )}

          {catalog.hasMore && !catalog.loading && !catalog.error && loadedCount > 0 && (
            <div className="pustaka-more">
              <button
                type="button"
                className="btn-text"
                onClick={loadMore}
                disabled={catalog.loadingMore}
              >
                {catalog.loadingMore ? (
                  <>
                    <Loader2 aria-hidden="true" /> Memuat judul…
                  </>
                ) : (
                  'Muat judul berikutnya'
                )}
              </button>
            </div>
          )}

          {!catalog.hasMore && loadedCount > 0 && !catalog.error && (
            <p className="pustaka-end">Akhir indeks · {loadedCount} judul</p>
          )}
        </section>
      </div>
    </main>
  );
}
