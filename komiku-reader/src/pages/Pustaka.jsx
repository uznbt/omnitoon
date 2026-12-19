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
  if (tail === 'end' || tail === 'tamat') return 'Tamat';
  if (tail === 'populer-update') return 'Katalog terbaru';
  return tail
    .replace(/-/g, ' ')
    .replace(/\b\w/g, (char) => char.toUpperCase());
};

// Matches the same genre even when one link uses a full path like
// `genre/fantasy` or `other/berwarna` and another uses the short slug.
const genreMatchKey = (slug) => {
  const tail = String(slug || '').split('/').filter(Boolean).pop() || '';
  const key = tail.toLowerCase().replace(/-/g, ' ').trim();
  return key === 'tamat' ? 'end' : key;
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
  const rawGenreParam = (searchParams.get('genre') || '').trim();
  const selectedGenres = useMemo(() => {
    const list = [];
    const seen = new Set();
    for (const part of rawGenreParam.split(',')) {
      const slug = part.trim().replace(/^\/+|\/+$/g, '');
      if (!slug) continue;
      const key = genreMatchKey(slug);
      if (!key || seen.has(key)) continue;
      seen.add(key);
      list.push(slug);
    }
    return list;
  }, [rawGenreParam]);
  const genreParam = selectedGenres.join(',');
  const activeKey = `${tipe}|${genreParam}`;
  const activeGenreKeys = new Set(selectedGenres.map(genreMatchKey));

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
    window.addEventListener('toonamora:genres-changed', refresh);
    return () => window.removeEventListener('toonamora:genres-changed', refresh);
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

    const coversBySlug = new Map();
    for (const item of apiGenres) {
      if (item?.slug && item?.cover) {
        coversBySlug.set(String(item.slug).toLowerCase(), item.cover);
      }
    }

    const merged = [];
    const seen = new Set();
    for (const item of PRIMARY_GENRES) {
      if (isHidden(item.slug, item.label)) continue;
      const key = item.slug.toLowerCase();
      seen.add(key);
      merged.push({ ...item, cover: coversBySlug.get(key) || '' });
    }

    const extras = apiGenres
      .filter((item) => item && item.slug)
      .map((item) => ({
        slug: item.slug,
        label: item.name || prettySlug(item.slug),
        cover: item.cover || coversBySlug.get(String(item.slug).toLowerCase()) || '',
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
    if (genreParam) params.set('genre', genreParam);
    if (!tipe && !genreParam) params.set('genre', DEFAULT_SHELF);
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
  }, [activeKey, catalog.key, catalog.page, reloadToken, tipe, genreParam]);

  const applyFilters = (nextType, nextGenres) => {
    const params = new URLSearchParams();
    if (nextType) params.set('tipe', nextType);
    const list = Array.isArray(nextGenres) ? nextGenres : [];
    if (list.length > 0) params.set('genre', list.join(','));
    const search = params.toString().replace(/%2C/gi, ',');
    navigate({ pathname: '/pustaka', search: search ? `?${search}` : '' });
  };

  const toggleGenre = (slug) => {
    const key = genreMatchKey(slug);
    const exists = activeGenreKeys.has(key);
    const next = exists
      ? selectedGenres.filter((item) => genreMatchKey(item) !== key)
      : [...selectedGenres, slug];
    applyFilters(tipe, next);
  };

  const showResults = () => {
    setGenreOpen(false);
    setGenreQuery('');
    if (window.matchMedia('(max-width: 899px)').matches) {
      window.requestAnimationFrame(() => {
        resultsRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    }
  };

  const toggleGenrePanel = () => {
    if (genreOpen) {
      setGenreOpen(false);
      setGenreQuery('');
    } else {
      setGenreOpen(true);
    }
  };

  const loadMore = () => {
    setCatalog((current) => (
      current.key === activeKey && current.hasMore && !current.loadingMore
        ? { ...current, page: current.page + 1 }
        : current
    ));
  };

  const retry = () => setReloadToken((token) => token + 1);

  const genreLabelFor = (slug) => {
    const key = genreMatchKey(slug);
    const match = visibleGenres.find((item) => genreMatchKey(item.slug) === key);
    return match?.label || prettySlug(slug);
  };
  const selectedGenreLabels = selectedGenres.map(genreLabelFor);
  const genreName = selectedGenreLabels.join(' + ');
  const normalizedGenreQuery = genreQuery.trim().toLowerCase();
  const listedGenres = visibleGenres
    .map((item, index) => ({ ...item, no: index + 1 }))
    .filter((item) => (
      !normalizedGenreQuery ||
      item.label.toLowerCase().includes(normalizedGenreQuery) ||
      item.slug.includes(normalizedGenreQuery)
    ));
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
              onClick={() => applyFilters(type.value, selectedGenres)}
            >
              {type.label}
            </button>
          ))}
        </div>
      </div>

      <div className="pustaka-layout">
        <aside
          className={`pustaka-index${genreOpen ? ' is-open' : ''}${normalizedGenreQuery ? ' has-query' : ''}`}
          aria-label="Genre"
        >
          <button
            type="button"
            className="pustaka-index-toggle"
            aria-expanded={genreOpen}
            aria-controls="pustaka-genre-list"
            onClick={toggleGenrePanel}
          >
            <span title={genreName || undefined}>{genreName || 'Pilih genre'}</span>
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

          {genreOpen && (
            <div className="pustaka-genre-actions" role="group" aria-label="Aksi filter genre">
              <button
                type="button"
                className="pustaka-genre-reset"
                onClick={() => applyFilters(tipe, [])}
              >
                Atur Ulang
              </button>
              <button
                type="button"
                className="pustaka-genre-apply"
                onClick={showResults}
              >
                Terapkan
              </button>
            </div>
          )}

          <ul id="pustaka-genre-list" className="pustaka-genre-list">
            {listedGenres.map((item) => {
              const slug = item.slug;
              const isActive = activeGenreKeys.has(genreMatchKey(slug));
              return (
                <li key={slug}>
                  <button
                    type="button"
                    className="pustaka-genre"
                    aria-pressed={isActive}
                    onClick={() => toggleGenre(slug)}
                  >
                    {item.cover && (
                      <img
                        className="pustaka-genre-art"
                        src={item.cover}
                        alt=""
                        loading="lazy"
                        decoding="async"
                        aria-hidden="true"
                        onError={(event) => {
                          event.currentTarget.style.display = 'none';
                        }}
                      />
                    )}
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
        >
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
            <div className="pustaka-empty" role="status">
              <p>
                {selectedGenres.length > 1
                  ? 'Tidak ada judul yang punya semua genre yang dipilih.'
                  : 'Tidak ada judul'}
              </p>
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
