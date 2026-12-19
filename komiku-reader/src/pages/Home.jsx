import { useState, useEffect, useRef, useCallback, useContext } from 'react';
import { createPortal } from 'react-dom';
import { Link, useSearchParams, useLocation } from 'react-router-dom';
import { Loader2, X, ChevronRight } from 'lucide-react';
import { MangaCacheContext } from '../App';
import MangaCard, { CoverBadges } from '../components/MangaCard';
import LibraryTile from '../components/LibraryTile';
import SettingsMobile from '../components/SettingsMobile';
import HomeMobileHero from '../components/HomeMobileHero';
import { removeHistoryItem } from '../lib/history';
import { cleanChapterLabel, cleanDescToGenreAndView, parseRankingMeta, sourceLabelFor } from '../lib/format';
import { buildProfileSignature, readRecommendationCache, writeRecommendationCache } from '../lib/recommendations';
import { coverFullSize, coverHeroSize } from '../lib/covers';
import { writeHomeCache } from '../lib/homeCache';
import useMediaQuery from '../lib/useMediaQuery';
import '../HomeLayout.css';

const GENRE_KEY_ALIASES = {
  fantasi: 'fantasy',
  aksi: 'action',
  petualangan: 'adventure',
  romantis: 'romance',
  komedi: 'comedy',
  horor: 'horror',
  misteri: 'mystery',
  sejarah: 'historical',
  psikologis: 'psychological',
  olahraga: 'sports',
  'bela diri': 'martial arts',
  'martial art': 'martial arts',
  'fiksi ilmiah': 'sci fi',
  supranatural: 'supernatural',
  'kehidupan sekolah': 'school life',
  'potongan kehidupan': 'slice of life',
};

const normalizeGenreKey = (value) => {
  const key = String(value || '').toLowerCase().replace(/[-_]/g, ' ').replace(/\s+/g, ' ').trim();
  return GENRE_KEY_ALIASES[key] || key;
};

const genreSectionName = (section) => {
  const title = String(section?.title || '');
  if (!/^komik\s+/i.test(title)) return null;
  return title.replace(/^komik\s+/i, '').trim();
};

/**
 * Urutkan section "Komik <genre>" mengikuti minat pembaca (genre teratas
 * dari histori baca, kunjungan, dan bookmark). Section non-genre tetap di
 * posisinya; genre yang tidak ada di profil mempertahankan urutan sumber.
 */
const orderGenreSections = (sections, priority) => {
  if (!Array.isArray(sections) || sections.length < 2 || !priority?.length) return sections;

  const rank = new Map(priority.map((genre, index) => [normalizeGenreKey(genre), index]));
  const genreSections = sections
    .map((section, index) => ({ section, index, name: genreSectionName(section) }))
    .filter(entry => entry.name)
    .sort((a, b) => {
      const rankA = rank.has(normalizeGenreKey(a.name)) ? rank.get(normalizeGenreKey(a.name)) : Number.MAX_SAFE_INTEGER;
      const rankB = rank.has(normalizeGenreKey(b.name)) ? rank.get(normalizeGenreKey(b.name)) : Number.MAX_SAFE_INTEGER;
      if (rankA !== rankB) return rankA - rankB;
      return a.index - b.index;
    })
    .map(entry => entry.section);

  let cursor = 0;
  return sections.map(section => (genreSectionName(section) ? genreSections[cursor++] : section));
};

const formatCompactCount = (value) => {
  const count = Number(value);
  if (!Number.isFinite(count) || count <= 0) return '';
  if (count >= 1000000) return `${(count / 1000000).toFixed(1).replace('.0', '').replace('.', ',')}jt`;
  if (count >= 1000) return `${(count / 1000).toFixed(1).replace('.0', '').replace('.', ',')}rb`;
  return count.toLocaleString('id-ID');
};

export default function Home() {
  const [searchParams] = useSearchParams();
  const location = useLocation();
  const query = searchParams.get('s') || searchParams.get('q') || '';
  const tipe = searchParams.get('tipe') || '';
  const genre = searchParams.get('genre') || '';
  // /bookmark path → treat as mobile_view=bookmark
  const mobileView = location.pathname === '/bookmark' ? 'bookmark' : (searchParams.get('mobile_view') || '');

  const { homeCache, setHomeCache, detailCache, setDetailCache } = useContext(MangaCacheContext);

  const [results, setResults] = useState([]);
  const [page, setPage] = useState(1);
  const [hasMore, setHasMore] = useState(true);
  const [latest, setLatest] = useState(homeCache || []);
  const [loading, setLoading] = useState(false);
  const [loadingLatest, setLoadingLatest] = useState(!homeCache);
  const [homeRetry, setHomeRetry] = useState(0);
  const [error, setError] = useState(null);
  const [activeRankTab, setActiveRankTab] = useState('mingguan');
  const [activeBaruTab, setActiveBaruTab] = useState('Semua');
  const [activeDesktopGenre, setActiveDesktopGenre] = useState('');
  const [activeLibraryTab, setActiveLibraryTab] = useState(() => {
    const mv = window.location.pathname === '/bookmark' ? 'bookmark'
      : new URLSearchParams(window.location.search).get('mobile_view') || '';
    if (mv === 'bookmark') return 'bookmark';
    if (mv === 'history') return 'histori';
    return 'lanjut';
  });
  const [heroToast, setHeroToast] = useState(null);
  const [heroIndex, setHeroIndex] = useState(0);
  const isPhone = useMediaQuery('(max-width: 767px)');
  const [heroDetail, setHeroDetail] = useState({ slug: '', data: null });
  const [history, setHistory] = useState(() => {
    try {
      return JSON.parse(localStorage.getItem('komiku_history') || '[]');
    } catch {
      return [];
    }
  });
  const [bookmarks, setBookmarks] = useState(() => {
    try {
      return JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
    } catch {
      return [];
    }
  });
  const [genreModalOpen, setGenreModalOpen] = useState(false);
  const [genreCovers, setGenreCovers] = useState({});
  const genreTriggerRef = useRef(null);
  const genreCloseRef = useRef(null);

  const observer = useRef();
  const lastElementRef = useCallback(node => {
    if (loading) return;
    if (observer.current) observer.current.disconnect();
    observer.current = new IntersectionObserver(entries => {
      if (entries[0].isIntersecting && hasMore) {
        setPage(prevPage => prevPage + 1);
      }
    });
    if (node) observer.current.observe(node);
  }, [loading, hasMore]);

  useEffect(() => {
    setGenreModalOpen(false);
  }, [location.pathname, location.search]);

  useEffect(() => {
    let cancelled = false;
    fetch('/api/genres')
      .then((response) => response.json())
      .then((data) => {
        if (cancelled || !Array.isArray(data?.genres)) return;
        const covers = {};
        for (const item of data.genres) {
          if (item?.slug && item?.cover) {
            covers[String(item.slug).toLowerCase()] = item.cover;
          }
        }
        setGenreCovers(covers);
      })
      .catch(() => {});
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    if (mobileView === 'bookmark') setActiveLibraryTab('bookmark');
    else if (mobileView === 'history') setActiveLibraryTab('histori');
  }, [mobileView]);

  // Sinkronisasi latar belakang menulis langsung ke localStorage. Muat ulang
  // state rak saat data berubah supaya daftar tidak menampilkan versi basi.
  useEffect(() => {
    const readList = (key) => {
      try {
        const parsed = JSON.parse(localStorage.getItem(key) || '[]');
        return Array.isArray(parsed) ? parsed : [];
      } catch {
        return [];
      }
    };
    const refreshBookmarks = () => setBookmarks(readList('komiku_bookmarks'));
    const refreshHistory = () => setHistory(readList('komiku_history'));
    window.addEventListener('toonamora:bookmarks', refreshBookmarks);
    window.addEventListener('toonamora:history', refreshHistory);
    return () => {
      window.removeEventListener('toonamora:bookmarks', refreshBookmarks);
      window.removeEventListener('toonamora:history', refreshHistory);
    };
  }, []);

  const closeGenreModal = useCallback(() => {
    setGenreModalOpen(false);
    window.requestAnimationFrame(() => genreTriggerRef.current?.focus());
  }, []);

  useEffect(() => {
    if (!genreModalOpen) return;
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const handleKeyDown = (event) => {
      if (event.key === 'Escape') closeGenreModal();
    };
    document.addEventListener('keydown', handleKeyDown);
    const focusTimer = window.setTimeout(() => genreCloseRef.current?.focus(), 50);
    return () => {
      document.body.style.overflow = previousOverflow;
      document.removeEventListener('keydown', handleKeyDown);
      window.clearTimeout(focusTimer);
    };
  }, [genreModalOpen, closeGenreModal]);

  const handleGenreModalKeyDown = (event) => {
    if (event.key !== 'Tab') return;
    const focusable = event.currentTarget.querySelectorAll('a[href], button:not([disabled])');
    if (!focusable.length) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (!event.currentTarget.contains(document.activeElement)) {
      event.preventDefault();
      first.focus();
      return;
    }
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  const [recommendations, setRecommendations] = useState(null);
  const [genrePriority, setGenrePriority] = useState([]);

  useEffect(() => {
    const isSmartOn = localStorage.getItem('komiku_smart_recommendation') !== 'false';
    if (!isSmartOn) {
      setRecommendations(null);
      setGenrePriority([]);
      return;
    }

    const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
    const isMangaAllowed = (m) => {
      if (!m) return false;
      const localBlocked = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
      if (m.slug && localBlocked.includes(m.slug)) return false;
      if (m.rating) {
        const match = m.rating.match(/(\d+)\+/);
        if (match) {
          const reqAge = parseInt(match[1]);
          const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
          if (userAge < reqAge) return false;
        }
      }
      if (m.db_genres && m.db_genres.length > 0) {
        const dbGenresStr = m.db_genres.join(' ').toLowerCase().replace(/-/g, ' ');
        if (inactiveList.some(bad => dbGenresStr.includes(bad.toLowerCase().replace(/-/g, ' ')))) return false;
      }
      const str = `${m.title || m.name || ''} ${m.slug || ''} ${m.desc || ''}`.toLowerCase().replace(/-/g, ' ');
      return !inactiveList.some(bad => str.includes(bad.toLowerCase().replace(/-/g, ' ')));
    };

    const visits = JSON.parse(localStorage.getItem('komiku_visits') || '[]');
    const profileSignature = buildProfileSignature(history, bookmarks, visits);

    // === STEP 1: Build User Profile from READS + VISITS ===
    const now = Date.now();
    const genreScores = {};
    const typeCounts = { manga: 0, manhwa: 0, manhua: 0 };
    let hasGenres = false;

    // --- Source 1: Reading history (weight: 1.0x) ---
    history.forEach(item => {
      const timestamp = Number(item.timestamp) || now;
      const daysSince = Math.max(0, (now - timestamp) / (1000 * 60 * 60 * 24));
      const recencyWeight = 1 / (1 + daysSince * 0.15);
      const progress = Math.min(100, Math.max(0, Number(item.progress) || 0));
      const engagementWeight = (progress / 100) * 0.7 + 0.3;
      const combinedWeight = recencyWeight * engagementWeight;

      const t = (item.type || 'manga').toLowerCase();
      if (typeCounts[t] !== undefined) typeCounts[t]++;

      if (item.genres && item.genres.length > 0) {
        hasGenres = true;
        item.genres.forEach(g => {
          genreScores[g] = (genreScores[g] || 0) + combinedWeight;
        });
      }
    });

    // --- Source 2: Visit history / kunjungan (weight: 0.4x) ---
    const historySlugsSet = new Set(history.map(h => h.slug));

    visits.forEach(item => {
      const timestamp = Number(item.timestamp) || now;
      const daysSince = Math.max(0, (now - timestamp) / (1000 * 60 * 60 * 24));
      const recencyWeight = 1 / (1 + daysSince * 0.15);
      const visitCount = Math.max(1, Number(item.visitCount) || 1);
      const visitBoost = Math.min(1.0, 0.4 + (visitCount - 1) * 0.15);
      const alreadyRead = historySlugsSet.has(item.slug);
      const combinedWeight = alreadyRead ? 0 : recencyWeight * visitBoost;

      if (combinedWeight === 0) return;

      const t = (item.type || 'manga').toLowerCase();
      if (typeCounts[t] !== undefined) typeCounts[t]++;

      if (item.genres && item.genres.length > 0) {
        hasGenres = true;
        item.genres.forEach(g => {
          genreScores[g] = (genreScores[g] || 0) + combinedWeight;
        });
      }
    });

    // --- Source 3: Bookmarks = minat kuat (weight: 0.8x) ---
    bookmarks.forEach(item => {
      if (historySlugsSet.has(item.slug)) return; // sudah dihitung di history

      const rawTimestamp = item.timestamp;
      const timestamp = typeof rawTimestamp === 'number'
        ? rawTimestamp
        : (new Date(rawTimestamp || now).getTime() || now);
      const daysSince = Math.max(0, (now - timestamp) / (1000 * 60 * 60 * 24));
      const recencyWeight = 1 / (1 + daysSince * 0.15);
      const combinedWeight = recencyWeight * 0.8; // bookmark = niat kuat

      const t = (item.type || 'manga').toLowerCase();
      if (typeCounts[t] !== undefined) typeCounts[t]++;

      // Bookmark mungkin tidak punya genres, coba extract dari visits
      let genres = item.genres || [];
      if (genres.length === 0) {
        const visitMatch = visits.find(v => v.slug === item.slug);
        if (visitMatch) genres = visitMatch.genres || [];
      }

      if (genres.length > 0) {
        hasGenres = true;
        genres.forEach(g => {
          genreScores[g] = (genreScores[g] || 0) + combinedWeight;
        });
      }
    });

    if (!hasGenres) {
      setGenrePriority([]);
      return;
    }

    // === STEP 2: Normalize genre affinity ===
    const totalScore = Object.values(genreScores).reduce((a, b) => a + b, 0);
    if (!Number.isFinite(totalScore) || totalScore <= 0) {
      setGenrePriority([]);
      return;
    }
    const genreAffinity = {};
    Object.entries(genreScores).forEach(([g, s]) => {
      genreAffinity[g] = s / totalScore;
    });

    // Lookup case-insensitive untuk mencocokkan genre kandidat dari DB.
    const genreLookup = {};
    Object.entries(genreAffinity).forEach(([g, affinity]) => {
      genreLookup[g.toLowerCase()] = affinity;
    });

    // ALL genres sorted by affinity (highest first): semua genre dihitung!
    const sortedGenres = Object.entries(genreAffinity).sort((a, b) => b[1] - a[1]);
    const allGenres = sortedGenres.map(([g]) => g);

    // Type preference
    const preferredType = Object.entries(typeCounts).sort((a, b) => b[1] - a[1])[0][0];

    // Section genre di beranda mengikuti urutan minat pembaca.
    setGenrePriority(allGenres);

    const cached = readRecommendationCache();
    if (cached && cached.signature === profileSignature) {
      const filteredList = (cached.data.list || []).filter(isMangaAllowed);
      setRecommendations({ ...cached.data, list: filteredList });
      return;
    }

    let cancelled = false;

    // === STEP 3: Fetch candidates from ALL genres ===
    const fetchRekomendasi = async () => {
      try {
        const historySlugs = new Set(history.map(h => h.slug));
        const allCandidates = new Map(); // slug -> manga object with score

        // Fetch from ALL genres, batched 3 at a time agar tidak overload
        const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');

        // Remove blocked genres from the fetch list entirely
        const safeGenres = allGenres.filter(g => {
          const gLower = g.toLowerCase().replace(/-/g, ' ');
          return !inactiveList.some(bad => {
            const badLower = bad.toLowerCase().replace(/-/g, ' ');
            if (gLower.includes(badLower)) return true;
            const translateMap = {
              'action': 'aksi', 'adventure': 'petualangan', 'fantasy': 'fantasi',
              'romance': 'romantis', 'comedy': 'komedi', 'sci fi': 'fiksi ilmiah',
              'sports': 'olahraga', 'horror': 'horor', 'martial arts': 'bela diri',
              'historical': 'sejarah', 'psychological': 'psikologis', 'mystery': 'misteri',
              'slice of life': 'slice of life', 'school life': 'school life'
            };
            if (translateMap[badLower] && gLower.includes(translateMap[badLower])) return true;
            return false;
          });
        });

        for (let i = 0; i < safeGenres.length; i += 3) {
          const batch = safeGenres.slice(i, i + 3);
          const fetches = batch.map(async (genre) => {
            try {
              const slug = genre.toLowerCase().replace(/\s+/g, '-');
              const res = await fetch(`/api/pustaka?genre=genre/${encodeURIComponent(slug)}`);
              const data = await res.json();
              return { genre, results: data.results || [] };
            } catch { return { genre, results: [] }; }
          });

          const batchResults = await Promise.all(fetches);

          batchResults.forEach(({ genre, results }) => {
            const genreRank = allGenres.indexOf(genre);
            // Rank bonus: #1 genre → 0.30, descending, min 0.05
            const rankBonus = Math.max(0.05, 0.30 - genreRank * 0.025);

            results.forEach(manga => {
              if (historySlugs.has(manga.slug)) return;

              // Filter out blocked genres
              const str = `${manga.title || ''} ${manga.slug || ''} ${manga.desc || ''}`.toLowerCase().replace(/-/g, ' ');
              const isBlocked = inactiveList.some(bad => {
                const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
                if (str.includes(lowerBad)) return true;
                const translateMap = {
                  'action': 'aksi', 'adventure': 'petualangan', 'fantasy': 'fantasi',
                  'romance': 'romantis', 'comedy': 'komedi', 'sci fi': 'fiksi ilmiah',
                  'sports': 'olahraga', 'horror': 'horor', 'martial arts': 'bela diri',
                  'historical': 'sejarah', 'psychological': 'psikologis', 'mystery': 'misteri',
                  'slice of life': 'slice of life', 'school life': 'school life'
                };
                if (translateMap[lowerBad] && str.includes(translateMap[lowerBad])) return true;
                return false;
              });
              if (isBlocked) return;

              const existing = allCandidates.get(manga.slug);

              // Skor kecocokan genre memakai genre asli kandidat (db_genres).
              // Deskripsi dari API biasanya berisi jumlah view, bukan genre.
              const candidateGenres = Array.isArray(manga.db_genres) && manga.db_genres.length > 0
                ? manga.db_genres
                : [genre];
              let genreMatch = 0;
              candidateGenres.forEach(g => {
                genreMatch += genreLookup[String(g).toLowerCase()] || 0;
              });
              genreMatch = Math.min(1, genreMatch);

              genreMatch += rankBonus;

              // Type bonus
              const mangaType = (manga.type || 'manga').toLowerCase();
              const typeBonus = mangaType === preferredType ? 0.15 : 0;

              const finalScore = genreMatch + typeBonus;

              if (existing) {
                // Muncul di beberapa genre → akumulasi (cross-genre bonus)
                existing._score += finalScore * 0.5;
                existing._genreHits = (existing._genreHits || 1) + 1;
              } else {
                allCandidates.set(manga.slug, { ...manga, _score: finalScore, _genreHits: 1 });
              }
            });
          });
        }

        // === STEP 4: Cross-genre diversity bonus ===
        allCandidates.forEach((manga) => {
          if (manga._genreHits > 1) {
            manga._score *= (1 + (manga._genreHits - 1) * 0.1);
          }
        });

        // === STEP 5: Rank & filter blocked genres & return top 10 ===
        const isMangaAllowed = (m) => {
          if (!m) return false;
          const localBlocked = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
          if (m.slug && localBlocked.includes(m.slug)) return false;
          if (m.rating) {
            const match = m.rating.match(/(\d+)\+/);
            if (match) {
              const reqAge = parseInt(match[1]);
              const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
              if (userAge < reqAge) return false;
            }
          }
          if (m.db_genres && m.db_genres.length > 0) {
            const dbGenresStr = m.db_genres.join(' ').toLowerCase().replace(/-/g, ' ');
            if (inactiveList.some(bad => dbGenresStr.includes(bad.toLowerCase().replace(/-/g, ' ')))) return false;
          }
          const str = `${m.title || m.name || ''} ${m.slug || ''} ${m.desc || ''}`.toLowerCase().replace(/-/g, ' ');
          return !inactiveList.some(bad => str.includes(bad.toLowerCase().replace(/-/g, ' ')));
        };

        const ranked = [...allCandidates.values()]
          .filter(isMangaAllowed)
          .sort((a, b) => b._score - a._score)
          .slice(0, 10);

        if (cancelled || ranked.length === 0) return;

        const topLabel = allGenres.slice(0, 2).join(' & ');
        const recData = { genre: topLabel, list: ranked };
        setRecommendations(recData);
        writeRecommendationCache(recData, profileSignature);
      } catch (e) {
        console.error("Failed to fetch recommendations", e);
      }
    };
    fetchRekomendasi();
    return () => { cancelled = true; };
  }, [history, bookmarks]);

  useEffect(() => {
    let retryTimer = null;
    const fetchLatest = async () => {
      if (!homeCache || homeCache.length === 0) {
        setLoadingLatest(true);
      }
      let gotFeed = false;
      try {
        const res = await fetch('/api/home');
        const data = await res.json();
        if (data.sections) {
          const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');

          const isMangaAllowed = (m) => {
            if (!m) return false;
            const localBlocked = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
            if (m.slug && localBlocked.includes(m.slug)) return false;
            if (m.rating) {
              const match = m.rating.match(/(\d+)\+/);
              if (match) {
                const reqAge = parseInt(match[1]);
                const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
                if (userAge < reqAge) return false;
              }
            }
            if (m.db_genres && m.db_genres.length > 0) {
              const dbGenresStr = m.db_genres.join(' ').toLowerCase().replace(/-/g, ' ');
              if (inactiveList.some(bad => dbGenresStr.includes(bad.toLowerCase().replace(/-/g, ' ')))) return false;
            }
            const str = `${m.title} ${m.slug} ${m.desc || ''}`.toLowerCase().replace(/-/g, ' ');
            return !inactiveList.some(bad => {
              const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
              if (str.includes(lowerBad)) return true;

              const translateMap = {
                'action': 'aksi',
                'adventure': 'petualangan',
                'fantasy': 'fantasi',
                'romance': 'romantis',
                'comedy': 'komedi',
                'sci fi': 'fiksi ilmiah',
                'sports': 'olahraga',
                'horror': 'horor',
                'martial arts': 'bela diri',
                'historical': 'sejarah',
                'psychological': 'psikologis',
                'mystery': 'misteri',
                'slice of life': 'slice of life',
                'school life': 'school life'
              };
              if (translateMap[lowerBad] && str.includes(translateMap[lowerBad])) return true;
              return false;
            });
          };

          const filteredSections = data.sections
            .filter(sec => {
              if (sec.title) {
                const titleLower = sec.title.toLowerCase().replace(/-/g, ' ');
                const isSectionBlocked = inactiveList.some(bad => {
                  const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
                  if (titleLower.includes(lowerBad)) return true;

                  const translateMap = {
                    'action': 'aksi',
                    'adventure': 'petualangan',
                    'fantasy': 'fantasi',
                    'romance': 'romantis',
                    'comedy': 'komedi',
                    'sci fi': 'fiksi ilmiah',
                    'sports': 'olahraga',
                    'horror': 'horor',
                    'martial arts': 'bela diri',
                    'historical': 'sejarah',
                    'psychological': 'psikologis',
                    'mystery': 'misteri',
                    'slice of life': 'slice of life',
                    'school life': 'school life'
                  };
                  if (translateMap[lowerBad] && titleLower.includes(translateMap[lowerBad])) return true;
                  return false;
                });
                if (isSectionBlocked) return false;
              }
              return true;
            })
            .map(sec => {
              if (sec.isGenre) {
                const activeItems = sec.items.filter(item => {
                  const slugPart = (item.slug || '').split('/').pop().toLowerCase().replace(/-/g, ' ');
                  return !inactiveList.some(bad => slugPart.includes(bad.toLowerCase().replace(/-/g, ' ')));
                });
                return { ...sec, items: activeItems };
              }
              if (sec.isRanking) {
                return {
                  ...sec,
                  mingguan: (sec.mingguan || []).filter(isMangaAllowed),
                  harian: (sec.harian || []).filter(isMangaAllowed),
                  total: (sec.total || []).filter(isMangaAllowed)
                };
              }
              if (sec.mangas) {
                return {
                  ...sec,
                  mangas: sec.mangas.filter(isMangaAllowed)
                };
              }
              return sec;
            })
            .filter(sec => {
              if (sec.mangas && sec.mangas.length === 0) return false;
              if (sec.isGenre && sec.items && sec.items.length === 0) return false;
              return true;
            });
          gotFeed = filteredSections.some(section => {
            if (section.mangas && section.mangas.length > 0) return true;
            if (section.isRanking) {
              return ['mingguan', 'harian', 'total'].some(key => (section[key] || []).length > 0);
            }
            return false;
          });
          setLatest(filteredSections);
          setHomeCache(filteredSections);
          if (gotFeed) writeHomeCache(filteredSections);
        } else if (data.results) {
          const listRes = [{ title: "Baru Update", mangas: data.results }];
          gotFeed = data.results.length > 0;
          setLatest(listRes);
          setHomeCache(listRes);
          if (gotFeed) writeHomeCache(listRes);
        }
      } catch (err) {
        console.error("Failed to fetch latest:", err);
      } finally {
        setLoadingLatest(false);
        // A fresh install answers with genres first while the catalog is still
        // being scraped. Retry quietly until real comic sections arrive.
        if (!gotFeed && homeRetry < 6) {
          retryTimer = setTimeout(() => setHomeRetry(count => count + 1), 2500);
        }
      }
    };
    if (!query && !tipe && !genre) {
      fetchLatest();
    }
    return () => {
      if (retryTimer) clearTimeout(retryTimer);
    };
  }, [query, tipe, genre, homeRetry]);

  useEffect(() => {
    setResults([]);
    setPage(1);
    setHasMore(true);
    setHomeRetry(0);
    window.scrollTo(0, 0);
  }, [query, tipe, genre]);

  useEffect(() => {
    let cancelled = false;
    const fetchResults = async () => {
      if (!query.trim() && !tipe.trim() && !genre.trim()) {
        return;
      }
      if (!hasMore) return;

      if (genre) {
        const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
        const slugPart = (genre || '').split('/').pop().toLowerCase().replace(/-/g, ' ');
        if (inactiveList.some(bad => slugPart.includes(bad.toLowerCase().replace(/-/g, ' ')))) {
          setHasMore(false);
          setLoading(false);
          return;
        }
      }

      setLoading(true);
      setError(null);
      try {
        let endpoint = '';
        if (query) {
          endpoint = `/api/search?q=${encodeURIComponent(query)}&page=${page}`;
        } else if (genre) {
          endpoint = `/api/pustaka?genre=${encodeURIComponent(genre)}&page=${page}`;
        } else if (tipe) {
          endpoint = `/api/pustaka?tipe=${encodeURIComponent(tipe)}&page=${page}`;
        }

        const res = await fetch(endpoint);
        const data = await res.json();
        if (cancelled) return;
        if (data.error) throw new Error(data.error);

        const rawResults = data.results || [];
        const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');

        const isMangaAllowed = (m) => {
          if (m.rating) {
            const match = m.rating.match(/(\d+)\+/);
            if (match) {
              const reqAge = parseInt(match[1]);
              const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
              if (userAge < reqAge) return false;
            }
          }
          if (m.db_genres && m.db_genres.length > 0) {
            const dbGenresStr = m.db_genres.join(' ').toLowerCase().replace(/-/g, ' ');
            if (inactiveList.some(bad => dbGenresStr.includes(bad.toLowerCase().replace(/-/g, ' ')))) return false;
          }
          const str = `${m.title} ${m.slug} ${m.desc || ''}`.toLowerCase().replace(/-/g, ' ');
          return !inactiveList.some(bad => {
            const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
            if (str.includes(lowerBad)) return true;

            const translateMap = {
              'action': 'aksi',
              'adventure': 'petualangan',
              'fantasy': 'fantasi',
              'romance': 'romantis',
              'comedy': 'komedi',
              'sci fi': 'fiksi ilmiah',
              'sports': 'olahraga',
              'horror': 'horor',
              'martial arts': 'bela diri',
              'historical': 'sejarah',
              'psychological': 'psikologis',
              'mystery': 'misteri',
              'slice of life': 'slice of life',
              'school life': 'school life'
            };
            if (translateMap[lowerBad] && str.includes(translateMap[lowerBad])) return true;
            return false;
          });
        };

        const newResults = rawResults.filter(isMangaAllowed);


        if (rawResults.length === 0) {
          setHasMore(false);
        } else {
          // Prevent duplicates by checking against current results state
          const existingSlugs = new Set(results.map(r => r.slug));
          const filtered = newResults.filter(r => !existingSlugs.has(r.slug));

          setResults(prev => [...prev, ...filtered]);

          // Stop if: fewer than 10 items (last page)
          if (rawResults.length < 10) {
            setHasMore(false);
          }
        }
      } catch (err) {
        if (!cancelled) setError(err.message);
      } finally {
        if (!cancelled) setLoading(false);
      }
    };

    // Slight delay to prevent double-fetching on rapid mounts
    const timeout = setTimeout(() => {
      fetchResults();
    }, 100);
    return () => {
      cancelled = true;
      clearTimeout(timeout);
    };
  }, [query, tipe, genre, page]);

  const getPageTitle = () => {
    if (query) return `Hasil Pencarian: "${query}"`;
    if (genre) {
      const parts = genre.split('/');
      const genreName = parts[parts.length - 1];
      const displayName = genreName === 'end' ? 'Tamat' : genreName;
      return `Pustaka: ${displayName.charAt(0).toUpperCase() + displayName.slice(1)}`;
    }
    if (tipe) return `Pustaka: Komik ${tipe.charAt(0).toUpperCase() + tipe.slice(1)}`;
    return "Hasil Pencarian";
  };

  const isHomeView = mobileView === '';
  const isLibraryView = mobileView === 'bookmark' || mobileView === 'history';
  const isSettingsView = mobileView === 'settings';
  const libraryTab = activeLibraryTab;

  const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
  const isMangaAllowed = (m) => {
    if (!m) return false;
    const localBlocked = JSON.parse(localStorage.getItem('local_blocked_slugs') || '[]');
    if (m.slug && localBlocked.includes(m.slug)) return false;
    if (m.rating) {
      const match = m.rating.match(/(\d+)\+/);
      if (match) {
        const reqAge = parseInt(match[1]);
        const userAge = parseInt(localStorage.getItem('komiku_user_age') || '99');
        if (userAge < reqAge) return false;
      }
    }
    if (m.db_genres && m.db_genres.length > 0) {
      const dbGenresStr = m.db_genres.join(' ').toLowerCase().replace(/-/g, ' ');
      if (inactiveList.some(bad => dbGenresStr.includes(bad.toLowerCase().replace(/-/g, ' ')))) return false;
    }
    const str = `${m.title || m.name || ''} ${m.slug || ''} ${m.desc || ''}`.toLowerCase().replace(/-/g, ' ');
    return !inactiveList.some(bad => {
      const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
      if (str.includes(lowerBad)) return true;

      const translateMap = {
        'action': 'aksi',
        'adventure': 'petualangan',
        'fantasy': 'fantasi',
        'romance': 'romantis',
        'comedy': 'komedi',
        'sci fi': 'fiksi ilmiah',
        'sports': 'olahraga',
        'horror': 'horor',
        'martial arts': 'bela diri',
        'historical': 'sejarah',
        'psychological': 'psikologis',
        'mystery': 'misteri',
        'slice of life': 'slice of life',
        'school life': 'school life'
      };
      if (translateMap[lowerBad] && str.includes(translateMap[lowerBad])) return true;
      return false;
    });
  };

  // Get daily manga for the lead hero
  let dailyHeroManga = null;
  const todaySeed = Math.floor(Date.now() / 86400000);
  const cachedHero = JSON.parse(localStorage.getItem('komiku_daily_hero') || 'null');

  if (cachedHero && cachedHero.seed === todaySeed && cachedHero.manga && isMangaAllowed(cachedHero.manga)) {
    dailyHeroManga = cachedHero.manga;
  } else if (recommendations && recommendations.list && recommendations.list.length > 0) {
    const allowedRecs = recommendations.list.filter(isMangaAllowed);
    if (allowedRecs.length > 0) {
      dailyHeroManga = allowedRecs[todaySeed % allowedRecs.length];
      localStorage.setItem('komiku_daily_hero', JSON.stringify({ seed: todaySeed, manga: dailyHeroManga }));
    }
  } else if (latest && latest.length > 0) {
    const allMangas = [];
    latest.forEach(section => {
      if (section.mangas) allMangas.push(...section.mangas);
      if (section.isRanking) {
        if (section.mingguan) allMangas.push(...section.mingguan);
        if (section.total) allMangas.push(...section.total);
      }
    });
    const allowedAll = allMangas.filter(isMangaAllowed);
    if (allowedAll.length > 0) {
      dailyHeroManga = allowedAll[todaySeed % allowedAll.length];
      localStorage.setItem('komiku_daily_hero', JSON.stringify({ seed: todaySeed, manga: dailyHeroManga }));
    }
  }

  const toggleBookmark = (manga) => {
    if (!manga) return;
    const saved = JSON.parse(localStorage.getItem('komiku_bookmarks') || '[]');
    const exists = saved.find(item => item.slug === manga.slug);
    const next = exists
      ? saved.filter(item => item.slug !== manga.slug)
      : [...saved, {
        title: manga.title,
        slug: manga.slug,
        cover: manga.cover,
        type: manga.type || '',
        timestamp: Date.now(),
      }];
    localStorage.setItem('komiku_bookmarks', JSON.stringify(next));
    setBookmarks(next);
    window.dispatchEvent(new Event('toonamora:bookmarks'));
  };
  const heroSaved = Boolean(dailyHeroManga && bookmarks.find(item => item.slug === dailyHeroManga.slug));

  // Lead carousel: the daily pick first, then the reader's ranked
  // recommendations, and finally the newest feed items for cold starts.
  const heroSlides = [];
  const heroSlideSlugs = new Set();
  const pushHeroSlide = (manga) => {
    if (heroSlides.length >= 4) return;
    if (!manga?.slug || heroSlideSlugs.has(manga.slug) || !isMangaAllowed(manga)) return;
    heroSlideSlugs.add(manga.slug);
    heroSlides.push(manga);
  };
  if (dailyHeroManga) pushHeroSlide(dailyHeroManga);
  (recommendations?.list || []).forEach(pushHeroSlide);
  if (heroSlides.length < 4) {
    latest.forEach(section => {
      (section.mangas || []).forEach(pushHeroSlide);
      if (section.isRanking) {
        (section.mingguan || []).forEach(pushHeroSlide);
        (section.total || []).forEach(pushHeroSlide);
      }
    });
  }
  const heroCount = heroSlides.length;
  const safeHeroIndex = heroCount > 0 ? heroIndex % heroCount : 0;
  const activeHero = heroSlides[safeHeroIndex] || null;
  const activeHeroSlug = activeHero?.slug || '';

  useEffect(() => {
    if (!activeHeroSlug) {
      setHeroDetail({ slug: '', data: null });
      return;
    }
    const cached = detailCache[activeHeroSlug];
    if (cached) {
      setHeroDetail({ slug: activeHeroSlug, data: cached });
      return;
    }
    const controller = new AbortController();
    setHeroDetail({ slug: activeHeroSlug, data: null });
    fetch(`/api/manga?slug=${encodeURIComponent(activeHeroSlug)}`, { signal: controller.signal })
      .then(res => res.json())
      .then(data => {
        if (!data || data.error) return;
        setHeroDetail({ slug: activeHeroSlug, data });
        setDetailCache(prev => ({ ...prev, [activeHeroSlug]: data }));
      })
      .catch(() => {});
    return () => controller.abort();
  }, [activeHeroSlug, detailCache, setDetailCache]);

  const activeHeroDetail = heroDetail.slug === activeHeroSlug ? heroDetail.data : null;
  const heroGenres = (activeHeroDetail?.genres?.length
    ? activeHeroDetail.genres
    : activeHero?.db_genres || []).slice(0, 3);
  const heroSynopsis = activeHeroDetail?.desc
    || (activeHero?.desc && activeHero.desc.length > 80 ? activeHero.desc : '');
  const heroImage = activeHeroDetail?.cover || activeHero?.cover || '';

  const orderedLatest = orderGenreSections(latest, genrePriority);
  const desktopGenreSections = orderedLatest.filter(section =>
    !section.isRanking &&
    !section.isGenre &&
    /^komik\s+/i.test(section.title || '') &&
    Array.isArray(section.mangas) &&
    section.mangas.length > 0
  );
  const activeDesktopGenreSection = desktopGenreSections.find(
    section => genreSectionName(section) === activeDesktopGenre
  ) || desktopGenreSections[0];
  const mainLatestSection = latest.find(section => !section.source && /baca komik terbaru/i.test(section.title || ''));
  const feedBuckets = [];
  const mainLatestItems = (mainLatestSection?.mangas || [])
    .filter(isMangaAllowed)
    .map(manga => ({ ...manga, source: 'komiku', sourceLabel: 'Komiku' }));
  if (mainLatestItems.length > 0) {
    feedBuckets.push({ id: 'komiku', label: 'Komiku', items: mainLatestItems });
  }
  latest.forEach(section => {
    if (section.source !== 'wurmz' && section.source !== 'cgbum') return;
    const items = (section.mangas || [])
      .filter(isMangaAllowed)
      .map(manga => ({
        ...manga,
        source: section.source,
        sourceLabel: sourceLabelFor(section.source),
      }));
    if (items.length > 0) {
      feedBuckets.push({
        id: section.source,
        label: sourceLabelFor(section.source),
        items,
      });
    }
  });
  const combinedFeed = [];
  {
    const seen = new Set();
    let cursor = 0;
    while (combinedFeed.length < 36) {
      let added = false;
      for (const bucket of feedBuckets) {
        const manga = bucket.items[cursor];
        if (!manga) continue;
        added = true;
        const key = manga.slug || manga.title;
        if (!seen.has(key)) {
          seen.add(key);
          combinedFeed.push(manga);
        }
      }
      if (!added) break;
      cursor += 1;
    }
  }
  const feedSectionIndex = orderedLatest.findIndex(section =>
    section === mainLatestSection ||
    section.source === 'wurmz' ||
    section.source === 'cgbum' ||
    /baca komik terbaru/i.test(section.title || '')
  );
  const genreCoverFor = (item) => {
    const slugTail = String(item?.slug || '').split('/').filter(Boolean).pop() || '';
    const cover = slugTail ? genreCovers[slugTail.toLowerCase()] : '';
    return cover || item?.cover || '';
  };

  return (
    <main className="home-main flex-1 w-full mx-auto px-4 sm:px-6 py-8 md:py-12 relative min-h-screen">

      {/* MOBILE SETTINGS VIEW */}
      {isSettingsView && <SettingsMobile />}


      {isHomeView && !query && !tipe && !genre && (activeHero || loadingLatest) && (
        isPhone ? (
          <HomeMobileHero
            manga={dailyHeroManga}
            saved={heroSaved}
            onToggleSave={toggleBookmark}
          />
        ) : (
        <section
          className="home-hero animate-fade-in"
          aria-labelledby="home-hero-title"
          aria-roledescription="korsel"
          aria-label="Rekomendasi utama"
        >
          {activeHero ? (
            <>
              <Link
                to={`/manga/${encodeURIComponent(activeHero.slug)}`}
                className="home-hero-media"
                aria-label={`Buka ${activeHero.title}`}
              >
                <img
                  key={activeHero.slug}
                  src={coverHeroSize(heroImage)}
                  alt=""
                  width="1200"
                  height="900"
                  fetchPriority="high"
                  decoding="async"
                  onError={(event) => {
                    const img = event.currentTarget;
                    if (img.dataset.fallback === 'full') {
                      img.style.display = 'none';
                      return;
                    }
                    img.dataset.fallback = 'full';
                    const full = coverFullSize(heroImage);
                    if (full && full !== img.src) img.src = full;
                    else img.style.display = 'none';
                  }}
                />
                <span className="home-hero-scrim" aria-hidden="true" />
              </Link>

              <div className="home-hero-copy" key={activeHero.slug}>
                {heroGenres.length > 0 && (
                  <div className="home-hero-genres">
                    {heroGenres.map(genre => (
                      <span key={genre} className="home-hero-genre">{genre}</span>
                    ))}
                  </div>
                )}
                <h1 id="home-hero-title" className="home-hero-title">
                  <Link to={`/manga/${encodeURIComponent(activeHero.slug)}`}>{activeHero.title}</Link>
                </h1>
                <p className="home-hero-desc">{heroSynopsis}</p>
                <Link to={`/manga/${encodeURIComponent(activeHero.slug)}`} className="home-hero-cta">
                  <span className="home-hero-cta-label">Lihat lebih lanjut</span>
                  <span className="home-hero-cta-icon" aria-hidden="true">
                    <ChevronRight />
                  </span>
                </Link>
              </div>

              {heroCount > 1 && (
                <>
                  <button
                    type="button"
                    className="home-hero-arrow is-prev"
                    aria-label="Rekomendasi sebelumnya"
                    onClick={() => setHeroIndex(index => (index - 1 + heroCount) % heroCount)}
                  >
                    <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
                      <path
                        d="M16.5 2 7 12l9.5 10"
                        stroke="currentColor"
                        strokeWidth="3"
                        strokeLinecap="square"
                        strokeLinejoin="miter"
                      />
                    </svg>
                  </button>
                  <button
                    type="button"
                    className="home-hero-arrow is-next"
                    aria-label="Rekomendasi berikutnya"
                    onClick={() => setHeroIndex(index => (index + 1) % heroCount)}
                  >
                    <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
                      <path
                        d="M7.5 2 17 12l-9.5 10"
                        stroke="currentColor"
                        strokeWidth="3"
                        strokeLinecap="square"
                        strokeLinejoin="miter"
                      />
                    </svg>
                  </button>
                  <div className="home-hero-dots" role="group" aria-label="Pilih rekomendasi">
                    {heroSlides.map((manga, index) => (
                      <button
                        key={manga.slug}
                        type="button"
                        className={`home-hero-dot${index === safeHeroIndex ? ' is-active' : ''}`}
                        aria-label={`Rekomendasi ${index + 1}: ${manga.title}`}
                        aria-current={index === safeHeroIndex ? 'true' : undefined}
                        onClick={() => setHeroIndex(index)}
                      />
                    ))}
                  </div>
                  <p className="sr-only" aria-live="polite">
                    Rekomendasi {safeHeroIndex + 1} dari {heroCount}: {activeHero.title}
                  </p>
                </>
              )}
            </>
          ) : (
            <div className="home-hero-skeleton" aria-hidden="true">
              <span className="skeleton-shimmer" />
              <span className="skeleton-shimmer" />
              <span className="skeleton-shimmer" />
            </div>
          )}
        </section>
        )
      )}

      {/* Search moved to Navbar */}

      {error && (
        <div className="text-red-400 text-center mb-8 bg-red-400/10 py-3 max-w-2xl mx-auto border border-red-400/20">
          Error: {error}
        </div>
      )}

      {results.length > 0 && (
        <div className={`mb-12 ${isHomeView ? 'block' : 'hidden md:block'}`}>
          <div className="section-head">
            <div>
              <p className="kicker">Hasil katalog</p>
              <h2>{getPageTitle()}</h2>
            </div>
            <span className="section-count">{results.length} judul</span>
          </div>
          <div className="manga-grid is-catalog">
            {results.map((manga, index) => (
              <MangaCard key={`${manga.slug}-${index}`} manga={manga} />
            ))}

          </div>
          <div ref={lastElementRef} className="h-4 w-full" />
          {loading && results.length > 0 && (
            <div className="w-full flex justify-center mt-8 pb-4">
              <Loader2 className="h-8 w-8 animate-spin text-[var(--ui-accent)]" />
            </div>
          )}
          {!hasMore && results.length > 0 && (
            <div className="w-full text-center mt-8 pb-4 text-slate-500 text-sm">
              Semua komik telah ditampilkan.
            </div>
          )}
        </div>
      )}

      {results.length === 0 && !loading && !error && (query || tipe || genre) && (
        <div className="search-empty">
          <p className="kicker">Nol hasil</p>
          <h3>Tidak ada judul yang cocok.</h3>
          <p>
            Tidak menemukan hasil untuk {query ? `“${query}”` : genre ? `kategori “${genre}”` : `kategori “${tipe}”`}. Coba kata kunci lain atau telusuri indeks genre.
          </p>
        </div>
      )}

      {/* Perpustakaan Saya Section */}
      {results.length === 0 && !query && !tipe && !genre && (isLibraryView || history.length > 0 || bookmarks.length > 0) && (
        <div id="library-section" className={`mb-12 animate-fade-in ${isLibraryView ? 'block' : 'hidden md:block'}`}>
          {/* Tabs */}
          <div className="mb-6">
            <div className="segmented" role="group" aria-label="Filter perpustakaan">
              <button type="button" aria-pressed={libraryTab === 'lanjut'} onClick={() => setActiveLibraryTab('lanjut')}>
                Lanjutkan
              </button>
              <button type="button" aria-pressed={libraryTab === 'histori'} onClick={() => setActiveLibraryTab('histori')}>
                Riwayat
              </button>
              <button type="button" aria-pressed={libraryTab === 'bookmark'} onClick={() => setActiveLibraryTab('bookmark')}>
                Bookmark
              </button>
            </div>
          </div>

          {(() => {
            let list = [];
            if (libraryTab === 'lanjut') {
              list = history
                .filter(item => (item.progress || 0) < 100)
                .sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0));
            } else if (libraryTab === 'histori') {
              list = [...history].sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0));
            } else if (libraryTab === 'bookmark') {
              list = [...bookmarks].sort((a, b) => (b.timestamp || 0) - (a.timestamp || 0));
            }

            if (list.length === 0) {
              if (libraryTab === 'bookmark') {
                const suggestions = recommendations?.list?.length
                  ? recommendations.list
                  : combinedFeed;
                return (
                  <div className="w-full">
                    <div className={`library-empty ${suggestions.length > 0 ? 'has-recs' : ''}`} role="status">
                      <p>Belum ada bookmark</p>
                    </div>
                    {suggestions.length > 0 && (
                      <div className="library-recs mt-6 w-full">
                        <p className="kicker mb-3">Coba baca ini dulu</p>
                        <div className="manga-grid is-two">
                          {suggestions.slice(0, 6).map((rec, idx) => (
                            <MangaCard key={`rec-book-${idx}`} manga={rec} showDescription={false} />
                          ))}
                        </div>
                      </div>
                    )}
                  </div>
                );
              }
              if (libraryTab === 'histori') {
                return (
                  <div className="library-empty" role="status">
                    <p>Belum ada riwayat</p>
                  </div>
                );
              }
              if (libraryTab === 'lanjut') {
                return (
                  <div className="library-empty" role="status">
                    <p>Tidak ada yang perlu dilanjutkan</p>
                  </div>
                );
              }
              return <div className="text-center py-8 text-slate-500">Belum ada komik di bagian ini.</div>;
            }

            return (
              <div className="manga-grid">
                {list.map((item, idx) => {
                  const slugPart = encodeURIComponent(item.slug);
                  let targetUrl = `/manga/${slugPart}`;
                  if (libraryTab !== 'bookmark') {
                    if (item.chapterUrl) {
                      targetUrl = `/read/${slugPart}/${encodeURIComponent(item.chapterUrl)}`;
                    } else {
                      const hItem = history.find(h => h.slug === item.slug);
                      if (hItem && hItem.chapterUrl) {
                        targetUrl = `/read/${slugPart}/${encodeURIComponent(hItem.chapterUrl)}`;
                      } else if (item.latestChapterUrl) {
                        targetUrl = `/read/${slugPart}/${encodeURIComponent(item.latestChapterUrl)}`;
                      }
                    }
                  }

                  const canRemove = libraryTab === 'histori' || libraryTab === 'lanjut';

                  return (
                    <LibraryTile
                      key={`lib-${libraryTab}-${item.slug}-${idx}`}
                      manga={item}
                      to={targetUrl}
                      progress={libraryTab !== 'bookmark' && item.chapterUrl ? item.progress || 0 : null}
                      description={libraryTab !== 'bookmark' && item.latestChapterName && !item.chapterUrl ? `Buka: ${item.latestChapterName}` : undefined}
                      onRemove={canRemove ? () => removeHistoryItem(item.slug) : undefined}
                      removeLabel={libraryTab === 'lanjut'
                        ? `Hapus ${item.title || 'judul ini'} dari Lanjutkan`
                        : `Hapus ${item.title || 'judul ini'} dari Riwayat`}
                    />
                  );
                })}
              </div>
            );
          })()}
        </div>
      )}

      {/* Skeleton loader for Home feed when loadingLatest is true */}
      {results.length === 0 && !query && !tipe && !genre && loadingLatest && (
        <div className={`mb-10 space-y-8 md:space-y-12 animate-fade-in ${isHomeView ? 'block' : 'hidden'}`}>
          <div>
            <div className="section-head">
              <div className="h-6 w-40 rounded skeleton-shimmer"></div>
            </div>
            <div className="segmented mb-4">
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
            </div>
            <div className="grid grid-cols-1 gap-x-6 sm:grid-cols-2">
              {[...Array(6)].map((_, idx) => (
                <div key={idx} className="flex min-h-[66px] items-center gap-3 border-b border-slate-700/60 py-2 pl-8 relative">
                  <div className="absolute left-0 top-2.5 h-3 w-5 rounded skeleton-shimmer"></div>
                  <div className="h-[56px] w-[44px] rounded skeleton-shimmer"></div>
                  <div className="flex-1 space-y-2">
                    <div className="h-3 w-10/12 rounded skeleton-shimmer"></div>
                    <div className="h-2.5 w-5/12 rounded skeleton-shimmer"></div>
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div>
            <div className="feed-head">
              <div className="feed-head-row">
                <div className="space-y-2">
                  <div className="h-2.5 w-32 rounded skeleton-shimmer"></div>
                  <div className="h-6 w-44 rounded skeleton-shimmer"></div>
                </div>
                <div className="segmented">
                  <div className="h-8 w-16 rounded skeleton-shimmer"></div>
                  <div className="h-8 w-16 rounded skeleton-shimmer"></div>
                </div>
              </div>
            </div>
            <div className="manga-rail">
              {[...Array(6)].map((_, idx) => (
                <div key={idx} className="manga-tile" aria-hidden="true">
                  <div className="manga-tile-cover skeleton-shimmer" />
                  <div className="manga-tile-body">
                    <div className="skeleton-shimmer h-3 w-11/12" />
                    <div className="skeleton-shimmer mt-1.5 h-2.5 w-6/12" />
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div>
            <div className="section-head">
              <div className="h-6 w-40 rounded skeleton-shimmer"></div>
              <div className="h-4 w-20 rounded skeleton-shimmer"></div>
            </div>
            <div className="segmented mb-4">
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
              <div className="h-8 flex-1 rounded skeleton-shimmer"></div>
            </div>
            <div className="manga-grid">
              {[...Array(12)].map((_, idx) => (
                <div key={idx} className="manga-tile" aria-hidden="true">
                  <div className="manga-tile-cover skeleton-shimmer" />
                  <div className="manga-tile-body">
                    <div className="skeleton-shimmer h-3 w-11/12" />
                    <div className="skeleton-shimmer mt-1.5 h-2.5 w-8/12" />
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div>
            <div className="section-head">
              <div className="h-6 w-32 rounded skeleton-shimmer"></div>
            </div>
            <div className="genre-index">
              {[...Array(8)].map((_, idx) => (
                <div key={idx} className="genre-index-item">
                  <div className="h-2.5 w-5 rounded skeleton-shimmer"></div>
                  <div className="h-3 w-20 rounded skeleton-shimmer"></div>
                  <div className="h-2.5 w-8 rounded skeleton-shimmer"></div>
                </div>
              ))}
            </div>
          </div>

          {[...Array(2)].map((_, sidx) => (
            <div key={sidx}>
              <div className="section-head">
                <div className="h-6 w-36 rounded skeleton-shimmer"></div>
                <div className="h-4 w-16 rounded skeleton-shimmer"></div>
              </div>
              <div className="manga-rail">
                {[...Array(6)].map((_, idx) => (
                  <div key={idx} className="manga-tile" aria-hidden="true">
                    <div className="manga-tile-cover skeleton-shimmer" />
                    <div className="manga-tile-body">
                      <div className="skeleton-shimmer h-3 w-11/12" />
                      <div className="skeleton-shimmer mt-1.5 h-2.5 w-6/12" />
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Show Latest if not searching */}
      {results.length === 0 && !query && !tipe && !genre && latest.length > 0 && (
        <div className={`home-sections mb-10 animate-fade-in space-y-6 md:space-y-10 ${isHomeView ? 'block' : 'hidden'}`}>

          {activeDesktopGenreSection && (
            <div className="home-genre-browser">
              <div className="section-head">
                <div>
                  <p className="kicker">Rak genre</p>
                  <h2>Jelajahi genre</h2>
                </div>
                <Link to="/pustaka" className="section-link">Semua genre</Link>
              </div>
              <div className="genre-tabs" role="tablist" aria-label="Pilih genre">
                {desktopGenreSections.map((section) => {
                  const name = genreSectionName(section);
                  return (
                    <button
                      key={name}
                      type="button"
                      role="tab"
                      aria-selected={activeDesktopGenreSection === section}
                      onClick={() => setActiveDesktopGenre(name)}
                    >
                      {name}
                    </button>
                  );
                })}
              </div>
              <div className="manga-grid genre-browser-grid">
                {activeDesktopGenreSection.mangas.slice(0, 6).map((manga, idx) => (
                  <MangaCard key={`desktop-genre-${manga.slug}-${idx}`} manga={manga} />
                ))}
              </div>
            </div>
          )}

          {recommendations && recommendations.list.length > 0 && (
            <div className="home-rec">
              <div className="section-head">
                <div>
                  <p className="kicker">Dipilih untukmu</p>
                  <h2>Rekomendasi Untukmu</h2>
                </div>
                <span className="section-count max-w-[58%] truncate">
                  Karena kamu membaca {recommendations.genre}
                </span>
              </div>
              <div className="manga-rail">
                {recommendations.list.map((manga, idx) => (
                  <MangaCard key={`rec-${manga.slug}-${idx}`} manga={manga} />
                ))}
              </div>
            </div>
          )}

          {orderedLatest.map((section, sidx) => {
            // Strict filtering for blocked genres
            const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
            const titleLower = (section.title || '').toLowerCase().replace(/-/g, ' ');
            const isBlocked = inactiveList.some(bad => {
              const lowerBad = bad.toLowerCase().replace(/-/g, ' ');
              if (titleLower.includes(lowerBad)) return true;
              return false;
            });
            if (isBlocked) return null;

            const isFeedSection = section === mainLatestSection ||
              section.source === 'wurmz' ||
              section.source === 'cgbum' ||
              titleLower.includes('baca komik terbaru');
            if (isFeedSection && feedBuckets.length > 0) {
              if (sidx !== feedSectionIndex) return null;
              return (
                <div key={sidx} id="update-terbaru" className="home-feed">
                  <div className="feed-head">
                    <div className="feed-head-row">
                      <div>
                        <h2 className="feed-title">Update Terbaru</h2>
                        <p className="feed-sub">Chapter baru dari katalog ToonAmora.</p>
                      </div>
                      <Link to="/pustaka" className="section-link">Semua</Link>
                    </div>
                  </div>
                  <div className="manga-rail">
                    {combinedFeed.map((manga, idx) => (
                      <MangaCard key={`${manga.slug}-${idx}`} manga={manga} showDescription={false} />
                    ))}
                  </div>
                  {combinedFeed.length === 0 && (
                    <p className="py-8 text-center text-sm text-slate-500">Belum ada update dari sumber ini.</p>
                  )}
                </div>
              );
            }

            if (section.isRanking) {
              const rankTabs = [
                { key: 'harian', label: 'Harian' },
                { key: 'mingguan', label: 'Mingguan' },
                { key: 'total', label: 'Total' },
              ].filter(tab => Array.isArray(section[tab.key]) && section[tab.key].length > 0);
              const effectiveRankTab = rankTabs.some(tab => tab.key === activeRankTab)
                ? activeRankTab
                : rankTabs[0]?.key;
              const activeList = (effectiveRankTab && section[effectiveRankTab]) || section.mingguan || section.harian || section.mangas || [];
              const displayedRankList = activeList.slice(0, 10);
              const rankRows = displayedRankList.map(manga => ({
                manga,
                meta: parseRankingMeta(manga.desc),
              }));
              const rankPeakViews = rankRows.reduce((peak, row) => Math.max(peak, row.meta.views), 0);
              return (
                <div key={sidx} className="home-ranking mb-2">
                  <div className="section-head">
                    <div>
                      <p className="kicker">Papan pilihan</p>
                      <h2>Peringkat ToonAmora</h2>
                    </div>
                  </div>

                  {rankTabs.length > 0 && (
                    <div className="segmented mb-4" role="group" aria-label="Periode peringkat">
                      {rankTabs.map(tab => (
                        <button
                          key={tab.key}
                          type="button"
                          aria-pressed={effectiveRankTab === tab.key}
                          onClick={() => setActiveRankTab(tab.key)}
                        >
                          {tab.label}
                        </button>
                      ))}
                    </div>
                  )}

                  <div id="ranking-section">
                    {activeList.length === 0 && (
                      <p className="py-8 text-center text-sm text-slate-500">Peringkat belum tersedia.</p>
                    )}
                    {rankRows.map(({ manga, meta }, idx) => {
                      const viewLabel = formatCompactCount(meta.views);
                      const typeLabel = (manga.type || '').toUpperCase();
                      const meterWidth = rankPeakViews > 0
                        ? Math.max(6, Math.round((meta.views / rankPeakViews) * 100))
                        : 0;
                      return (
                        <Link
                          key={`${manga.slug}-${idx}`}
                          to={`/manga/${encodeURIComponent(manga.slug)}`}
                          className="group flex items-center"
                        >
                          <span className={`ranking-rank ${idx < 3 ? 'is-top' : ''}`} aria-hidden="true">
                            {idx + 1}
                          </span>
                          <div className="ranking-cover flex-shrink-0 relative overflow-hidden bg-slate-900">
                            {manga.cover && (
                              <img
                                src={manga.cover}
                                alt={manga.title}
                                className="h-full w-full object-cover"
                                loading="lazy"
                                decoding="async"
                                onError={(event) => { event.currentTarget.style.display = 'none'; }}
                              />
                            )}
                            <span className="manga-tile-badges ranking-badge">
                              <CoverBadges manga={manga} />
                            </span>
                          </div>
                          <div className="ranking-body flex min-w-0 flex-1 flex-col justify-center">
                            <h3 className="ranking-title line-clamp-2 leading-snug">{manga.title}</h3>
                            <div className="ranking-foot">
                              <span className="ranking-chapter">{cleanChapterLabel(manga.chapter) || 'Tanpa chapter'}</span>
                              <span className="ranking-inline-meta">
                                {meta.genre && <span className="ranking-inline-genre">{meta.genre}</span>}
                                {viewLabel && (
                                  <span className="ranking-inline-views">
                                    {meta.genre ? ' · ' : ''}{viewLabel} views
                                  </span>
                                )}
                              </span>
                            </div>
                          </div>
                          <div className="ranking-meta">
                            <div className="ranking-meta-top">
                              {meta.genre && <span className="ranking-meta-genre">{meta.genre}</span>}
                              {typeLabel && <span className="ranking-meta-type">{typeLabel}</span>}
                            </div>
                            {viewLabel ? (
                              <div className="ranking-meta-views">
                                <span className="ranking-meta-number">{viewLabel}</span>
                                <span className="ranking-meta-unit">views</span>
                              </div>
                            ) : (
                              <div className="ranking-meta-views ranking-meta-views--muted">
                                Peringkat {manga.rank || idx + 1}
                              </div>
                            )}
                            {meterWidth > 0 && (
                              <div className="ranking-meter" aria-hidden="true">
                                <span style={{ width: `${meterWidth}%` }} />
                              </div>
                            )}
                          </div>
                        </Link>
                      );
                    })}
                  </div>
                </div>
              );
            }

            if (section.isGenre) {
              const inactiveList = JSON.parse(localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]');
              const filteredItems = (section.items || []).filter(item => {
                const slugPart = (item.slug || '').split('/').pop().toLowerCase().replace(/-/g, ' ');
                return !inactiveList.some(bad => slugPart.includes(bad.toLowerCase().replace(/-/g, ' ')));
              });

              const visibleGenres = filteredItems.slice(0, 12);
              const dropdownGenres = filteredItems.slice(12);

              return (
                <div key={sidx} id="genre-index">
                  <div className="section-head">
                    <div>
                      <p className="kicker">Katalog A-Z</p>
                      <h2>Genre</h2>
                    </div>
                    {dropdownGenres.length > 0 && (
                      <button
                        ref={genreTriggerRef}
                        type="button"
                        onClick={() => setGenreModalOpen(true)}
                        aria-haspopup="dialog"
                        aria-expanded={genreModalOpen}
                        aria-controls="genre-modal"
                        className="section-link"
                      >
                        Semua genre
                      </button>
                    )}
                  </div>

                  <div className="genre-index">
                    {visibleGenres.map((genItem, idx) => {
                      const cover = genreCoverFor(genItem);
                      return (
                        <Link
                          key={`genre-${idx}`}
                          to={`/pustaka?genre=${encodeURIComponent(genItem.slug)}`}
                          title={genItem.count ? `${genItem.count.toLocaleString('id-ID')} komik di Komiku` : undefined}
                          aria-label={`Baca genre ${genItem.name}${genItem.count ? `, ${genItem.count.toLocaleString('id-ID')} komik di Komiku` : ''}`}
                          className="genre-index-item"
                        >
                          {cover && (
                            <img
                              className="genre-index-art"
                              src={cover}
                              alt=""
                              loading="eager"
                              decoding="async"
                              aria-hidden="true"
                              onError={(event) => {
                                event.currentTarget.style.display = 'none';
                              }}
                            />
                          )}
                          <span className="genre-index-no">{String(idx + 1).padStart(2, '0')}</span>
                          <span className="genre-index-name">{genItem.name}</span>
                          <span className="genre-index-count">{genItem.count ? formatCompactCount(genItem.count) : ''}</span>
                        </Link>
                      );
                    })}
                  </div>

                  {genreModalOpen && dropdownGenres.length > 0 && createPortal(
                    <div
                      className="native-sheet-overlay fixed inset-x-0 top-0 bottom-[calc(4.5rem+env(safe-area-inset-bottom))] z-[1000] flex items-end justify-center bg-black/60 p-0 pb-2 sm:inset-0 sm:items-center sm:p-6"
                      onClick={closeGenreModal}
                    >
                      <div
                        id="genre-modal"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="genre-modal-title"
                        aria-describedby="genre-modal-desc"
                        className="relative flex max-h-full w-full flex-col overflow-hidden border border-slate-700 bg-slate-900 sm:max-h-[85vh] sm:max-w-xl"
                        onClick={(event) => event.stopPropagation()}
                        onKeyDown={handleGenreModalKeyDown}
                      >
                        <div className="flex shrink-0 items-start justify-between gap-4 border-b border-slate-700 px-5 py-4">
                          <div>
                            <p className="kicker">Indeks lengkap</p>
                            <h3 id="genre-modal-title" className="mt-1 text-lg font-extrabold text-slate-100">Genre lainnya</h3>
                            <p id="genre-modal-desc" className="mt-1 text-xs text-slate-400">Pilih kategori lain. Angka menunjukkan total judul di Komiku.</p>
                          </div>
                          <button
                            ref={genreCloseRef}
                            type="button"
                            onClick={closeGenreModal}
                            aria-label="Tutup daftar genre"
                            className="icon-btn"
                          >
                            <X className="h-4 w-4" aria-hidden="true" />
                          </button>
                        </div>
                        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-4">
                          <div className="genre-index">
                            {dropdownGenres.map((gen, idx) => (
                              <Link
                                key={`genre-modal-${idx}`}
                                to={`/pustaka?genre=${encodeURIComponent(gen.slug)}`}
                                onClick={closeGenreModal}
                                className="genre-index-item"
                              >
                                <span className="genre-index-no">{String(idx + 1).padStart(2, '0')}</span>
                                <span className="genre-index-name">{gen.name}</span>
                                <span className="genre-index-count">{gen.count ? formatCompactCount(gen.count) : ''}</span>
                              </Link>
                            ))}
                          </div>
                        </div>
                      </div>
                    </div>,
                    document.body
                  )}
                </div>
              );
            }

            if (section.title === 'Baru Ditambahkan') {
              const tabs = ['Semua', 'Manga', 'Manhwa', 'Manhua'];
              let filteredList = section.mangas;
              if (activeBaruTab !== 'Semua') {
                filteredList = section.mangas.filter(m => m.type === activeBaruTab.toLowerCase());
              }
              const displayList = filteredList.slice(0, 12); // Show up to 12 items

              return (
                <div id="baru-ditambahkan" key={sidx} className="mb-8">
                  <div className="section-head">
                    <div>
                      <p className="kicker">Katalog masuk</p>
                      <h2>{section.title}</h2>
                    </div>
                    <Link to="/pustaka" className="section-link">
                      Selengkapnya
                    </Link>
                  </div>

                  {/* Tabs */}
                  <div className="segmented mb-4" role="group" aria-label="Filter tipe komik">
                    {tabs.map(tab => (
                      <button
                        key={tab}
                        type="button"
                        aria-pressed={activeBaruTab === tab}
                        onClick={() => setActiveBaruTab(tab)}
                      >
                        {tab}
                      </button>
                    ))}
                  </div>

                  <div className="manga-grid">
                    {displayList.map((manga, idx) => (
                      <MangaCard
                        key={`baru-${manga.slug}-${idx}`}
                        manga={manga}
                        description={manga.desc}
                      />
                    ))}
                  </div>
                  {displayList.length === 0 && (
                    <div className="text-center py-8 text-slate-500 text-sm">
                      Tidak ada {activeBaruTab !== 'Semua' ? activeBaruTab : 'komik'} baru ditambahkan.
                    </div>
                  )}
                </div>
              );
            }

            const isGenreSection = section.title.toLowerCase().startsWith('komik') ||
              section.title.toLowerCase().includes('update') ||
              section.title.toLowerCase().includes('terbaru') ||
              section.title.toLowerCase().includes('ditambahkan') ||
              section.title.toLowerCase().includes('genre');
            const isGenreShelf = /^komik\s+/i.test(section.title || '');

            return (
              <div key={sidx} className={`${isGenreSection ? 'mb-4' : ''} ${isGenreShelf ? 'home-genre-shelf' : ''}`.trim()}>
                <div className="section-head">
                  <h2 className="flex min-w-0 items-center gap-2">
                    <span className="truncate">{section.title}</span>
                    {section.total_db !== undefined && (
                      <span
                        className="shrink-0 text-xs font-normal text-slate-400 sm:text-sm"
                        title="Total komik di Komiku"
                        aria-label={`${section.total_db.toLocaleString('id-ID')} komik`}
                      >
                        {section.total_db.toLocaleString('id-ID')}
                      </span>
                    )}
                  </h2>
                  {section.externalUrl ? (
                    <a
                      href={section.externalUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="section-link"
                    >
                      Selengkapnya
                    </a>
                  ) : (
                    <Link
                      to={
                        section.title.toLowerCase().includes('terbaru') ? '/pustaka' :
                          section.title.toLowerCase().includes('hot') ? '/pustaka?tipe=manga' :
                            `/pustaka?genre=genre/${section.title.toLowerCase().replace('komik ', '').replace(/\s+/g, '-')}`
                      }
                      className="section-link"
                    >
                      Selengkapnya
                    </Link>
                  )}
                </div>
                <div className="manga-rail">
                  {section.mangas.map((manga, idx) => (
                    <MangaCard key={`${manga.slug}-${idx}`} manga={manga} />
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </main>
  );
}
