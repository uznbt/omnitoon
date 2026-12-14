import { Fragment, useState, useEffect, useLayoutEffect, useRef, useCallback } from 'react';
import { useParams, useNavigate, useLocation } from 'react-router-dom';
import { ArrowLeft, ArrowRight, Loader2, Maximize, Minimize, ChevronLeft, ChevronRight, ChevronUp, Download, CheckCircle2, Clock, TriangleAlert, MoreVertical, X, Play, Pause, ExternalLink, Share2, RotateCw } from 'lucide-react';
import { sourceFor } from '../lib/format';
import { markChapterRead } from '../lib/readChapters';
import {
  addToDownloadQueue,
  retryDownload,
  useDownloadQueue,
  itemElapsedMs,
  itemPercent,
  formatDuration,
} from '../lib/downloadQueue';
import { readReaderPosition, saveReaderPosition, readPageSizes, savePageSizes, clearReaderPosition } from '../lib/readerScroll';
import { useReaderBack } from '../lib/navigation';
import { supportsOfflineDownloads } from '../lib/mobileApp';
import { chapterShareUrl, shareLink } from '../lib/shareLink';
import ReaderLoadingSkeleton from '../components/ReaderLoadingSkeleton';

const AUTO_SCROLL_SPEEDS = [30, 45, 60, 90, 120];
const AUTO_SCROLL_LABELS = ['0.5x', '0.75x', '1x', '1.5x', '2x'];

// Panel batas chapter baru muncul setelah pembaca menarik melewati dasar
// halaman. Jarak tarik menentukan tinggi panel; ambangnya membuka chapter
// berikutnya, sedangkan tarikan yang kurang kembali ke nol.
const GATE_PULL_MAX = 180;
const GATE_PULL_THRESHOLD = 120;
const GATE_PULL_HOLD_MS = 320;

const historyUrl = (url) => {
  let short = String(url || '');
  if (short.includes('komiku.org/')) short = short.split('komiku.org/')[1];
  return short.replace(/\/$/, '');
};

const chapterKey = (url) => {
  const clean = String(url || '').split(/[?#]/)[0].replace(/\/+$/, '');
  return clean.split('/').filter(Boolean).pop()?.toLowerCase() || '';
};

const pdfFilename = (title, disposition) => {
  const match = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(disposition || '');
  if (match?.[1]) {
    try {
      return decodeURIComponent(match[1].trim());
    } catch {
      return match[1].trim();
    }
  }
  const safe = String(title || 'chapter')
    .replace(/[^a-zA-Z0-9_\- ]/g, '')
    .trim()
    .replace(/\s+/g, '_');
  return `${safe || 'chapter'}.pdf`;
};

// Satu observer dipakai bersama oleh semua halaman supaya daftar chapter yang
// panjang tidak membuat ratusan observer. Halaman di sekitar viewport dimuat
// lebih awal, termasuk halaman yang didatangi lewat pemulihan posisi.
const preloadTargets = new Map();
let preloadObserver = null;

const getPreloadObserver = () => {
  if (preloadObserver || typeof IntersectionObserver === 'undefined') return preloadObserver;
  preloadObserver = new IntersectionObserver(
    (entries) => {
      entries.forEach((entry) => {
        if (!entry.isIntersecting) return;
        const callback = preloadTargets.get(entry.target);
        preloadTargets.delete(entry.target);
        preloadObserver?.unobserve(entry.target);
        callback?.();
      });
    },
    { rootMargin: '1400px 0px 1400px 0px' },
  );
  return preloadObserver;
};

function usePreloadWhenNear(ref, eager) {
  const [near, setNear] = useState(eager);

  useEffect(() => {
    if (eager) {
      setNear(true);
      return undefined;
    }
    if (near) return undefined;
    const node = ref.current;
    const observer = getPreloadObserver();
    if (!node || !observer) {
      setNear(true);
      return undefined;
    }
    const handleNear = () => setNear(true);
    preloadTargets.set(node, handleNear);
    observer.observe(node);
    return () => {
      preloadTargets.delete(node);
      observer.unobserve(node);
    };
  }, [eager, near, ref]);

  return near;
}

const withRetryParam = (raw, attempt) => {
  if (!attempt) return raw;
  try {
    const url = new URL(raw, window.location.href);
    if (url.origin === window.location.origin) {
      url.searchParams.set('_retry', String(attempt));
      return url.toString();
    }
  } catch {
    // Keep the original URL when it cannot be parsed.
  }
  return raw;
};

function ReaderTile({ src, alt, width, height, eager = false, onLoad, onError }) {
  const tileRef = useRef(null);
  const [loaded, setLoaded] = useState(false);
  const near = usePreloadWhenNear(tileRef, eager);

  return (
    <span
      ref={tileRef}
      className="reader-page-tile"
      style={width && height ? { aspectRatio: `${width} / ${height}` } : undefined}
    >
      {near && !loaded && (
        <span className="reader-page-loader" aria-hidden="true">
          <Loader2 className="animate-spin" />
        </span>
      )}
      {near && (
        <img
          src={src}
          alt={alt}
          loading="eager"
          decoding="sync"
          referrerPolicy="no-referrer"
          onLoad={() => {
            setLoaded(true);
            onLoad?.();
          }}
          onError={onError}
        />
      )}
    </span>
  );
}

// Broken pages keep the reader in place and offer the same single-button
// retry Webtoon uses instead of replacing the panel with an error label.
function ReaderPage({ src, index, size, tiles, eager = false, onSize }) {
  const pageRef = useRef(null);
  const [attempt, setAttempt] = useState(0);
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const near = usePreloadWhenNear(pageRef, eager);
  const tileList = Array.isArray(tiles) && tiles.length > 0 ? tiles : null;
  const retrySrc = withRetryParam(src, attempt);
  const alt = `Halaman ${index + 1}`;

  const retry = (event) => {
    event.stopPropagation();
    setFailed(false);
    setLoaded(false);
    setAttempt((value) => value + 1);
  };

  const handleError = () => setFailed(true);

  return (
    <div
      ref={pageRef}
      className={`reader-page${failed ? ' is-failed' : ''}`}
      style={size ? { aspectRatio: `${size[0]} / ${size[1]}` } : undefined}
    >
      {near && !failed && (tileList ? (
        <div key={attempt} className="reader-page-tiles">
          {tileList.map((tile, tileIndex) => (
            <ReaderTile
              key={`${tileIndex}-${attempt}`}
              src={withRetryParam(tile.url, attempt)}
              alt={tileIndex === 0 ? alt : ''}
              width={tile.width || size?.[0]}
              height={tile.height}
              eager={eager && tileIndex === 0}
              onError={handleError}
            />
          ))}
        </div>
      ) : (
        <>
          {!loaded && (
            <span className="reader-page-loader" aria-hidden="true">
              <Loader2 className="animate-spin" />
            </span>
          )}
          <img
            key={attempt}
            src={retrySrc}
            alt={alt}
            loading="eager"
            decoding="sync"
            referrerPolicy="no-referrer"
            onLoad={(event) => {
              setLoaded(true);
              const img = event.currentTarget;
              onSize?.(img.naturalWidth, img.naturalHeight);
            }}
            onError={handleError}
          />
        </>
      ))}
      {failed && (
        <button
          type="button"
          className="reader-page-retry"
          onClick={retry}
          aria-label={`Muat ulang halaman ${index + 1}`}
          title="Muat ulang halaman"
        >
          <RotateCw aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

export default function Reader() {
  const { slug, chapterUrl } = useParams();
  const navigate = useNavigate();
  const location = useLocation();
  const goBackToDetail = useReaderBack(slug);
  const offlineDownloads = supportsOfflineDownloads();

  const [mangaChapters, setMangaChapters] = useState([]);
  const [loadedChapters, setLoadedChapters] = useState([]); // Array of { url, title, pages }
  const [activeChapter, setActiveChapter] = useState(null); // { url, title }
  const [loading, setLoading] = useState(true);
  const [loadingNext, setLoadingNext] = useState(false);
  const [nextLoadError, setNextLoadError] = useState('');
  const [gatePercent, setGatePercent] = useState(0);
  const [gateAtBottom, setGateAtBottom] = useState(false);
  const [error, setError] = useState(null);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [isGeneratingPdf, setIsGeneratingPdf] = useState(false);
  const [savedDownloads, setSavedDownloads] = useState({});
  const downloadQueue = useDownloadQueue();
  const [downloadNote, setDownloadNote] = useState(null);
  const noteTimerRef = useRef(null);
  const [showMobileMenu, setShowMobileMenu] = useState(false);
  const [isAutoScrolling, setIsAutoScrolling] = useState(false);
  const [readProgress, setReadProgress] = useState(0);
  const [autoScrollSpeedIndex, setAutoScrollSpeedIndex] = useState(() => {
    const saved = parseInt(localStorage.getItem('komiku_autoscroll_speed') || '2', 10);
    return Number.isInteger(saved) && saved >= 0 && saved < AUTO_SCROLL_SPEEDS.length ? saved : 2;
  });
  const gateRef = useRef(null);
  const gatePullRef = useRef(0);
  const gateSpringRafRef = useRef(0);
  const gateReleaseTimerRef = useRef(null);
  const gateCommittingRef = useRef(false);
  const gateCommitCountRef = useRef(0);
  const isAutoScrollingRef = useRef(false);
  const wakeLockRef = useRef(null);
  const videoRef = useRef(null);
  const stageRef = useRef(null);
  const pinchRef = useRef(null);
  const zoomRef = useRef(1);
  const readerBackHandlerRef = useRef(null);
  const restoreRef = useRef(null);
  const restoredRef = useRef(false);
  const positionReadyRef = useRef(false);
  const lastPositionSaveRef = useRef(0);
  const latestPositionRef = useRef(null);
  const bottomClearedRef = useRef('');
  const pageSizesRef = useRef(new Map());
  const dirtySizesRef = useRef(new Set());
  const sizeSaveTimerRef = useRef(null);

  const [mangaInfo, setMangaInfo] = useState(null);
  const [savedChapterItems, setSavedChapterItems] = useState([]);

  useEffect(() => {
    if (!offlineDownloads) return undefined;
    let cancelled = false;
    fetch('/api/downloads')
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (cancelled || !data) return;
        const saved = {};
        (data.downloads || []).forEach((item) => {
          if (item.chapter_url) saved[item.chapter_url] = true;
        });
        setSavedDownloads(saved);
        setSavedChapterItems(data.downloads || []);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [offlineDownloads]);

  useEffect(() => () => {
    if (noteTimerRef.current) window.clearTimeout(noteTimerRef.current);
  }, []);

  const flashDownloadNote = useCallback((message, tone = 'ok', holdMs = 4000) => {
    if (noteTimerRef.current) window.clearTimeout(noteTimerRef.current);
    setDownloadNote({ message, tone });
    if (holdMs > 0) {
      noteTimerRef.current = window.setTimeout(() => setDownloadNote(null), holdMs);
    }
  }, []);

  // Catat ukuran asli tiap halaman agar kunjungan berikutnya bisa menyiapkan
  // tinggi yang sama sebelum gambar dimuat.
  const recordPageSize = useCallback((chapterUrl, index, width, height) => {
    if (!width || !height) return;

    const sizes = pageSizesRef.current.get(chapterUrl) || [];
    sizes[index] = [width, height];
    pageSizesRef.current.set(chapterUrl, sizes);
    dirtySizesRef.current.add(chapterUrl);

    if (sizeSaveTimerRef.current) window.clearTimeout(sizeSaveTimerRef.current);
    sizeSaveTimerRef.current = window.setTimeout(() => {
      dirtySizesRef.current.forEach((url) => {
        const saved = pageSizesRef.current.get(url);
        if (saved) savePageSizes(slug, url, saved);
      });
      dirtySizesRef.current.clear();
    }, 600);
  }, [slug]);

  const normalizeUrl = (u) => u.replace(/\/$/, '');
  let currentChapterIndex = -1;
  if (mangaChapters.length > 0 && activeChapter) {
    const activeUrl = activeChapter.url;
    currentChapterIndex = mangaChapters.findIndex(
      (c) => normalizeUrl(c.url) === normalizeUrl(activeUrl) || normalizeUrl(decodeURIComponent(activeUrl)) === normalizeUrl(c.url)
    );
  }
  const prevChapter = currentChapterIndex > 0 ? mangaChapters[currentChapterIndex - 1] : null;
  const nextChapter = currentChapterIndex >= 0 && currentChapterIndex < mangaChapters.length - 1 ? mangaChapters[currentChapterIndex + 1] : null;

  // The gate at the bottom belongs to the last chapter already rendered. It
  // uses last-loaded state, not the chapter currently under the viewport, so
  // the title and progress never lag behind while scrolling through the gate.
  const lastLoadedChapter = loadedChapters[loadedChapters.length - 1] || null;
  let lastLoadedIndex = -1;
  if (mangaChapters.length > 0 && lastLoadedChapter) {
    const lastUrl = lastLoadedChapter.url;
    lastLoadedIndex = mangaChapters.findIndex(
      (c) => normalizeUrl(c.url) === normalizeUrl(lastUrl)
        || normalizeUrl(decodeURIComponent(lastUrl)) === normalizeUrl(c.url)
    );
  }
  const gatePrevChapter = lastLoadedIndex > 0 ? mangaChapters[lastLoadedIndex - 1] : null;
  const gateNextChapter = lastLoadedIndex >= 0 && lastLoadedIndex < mangaChapters.length - 1
    ? mangaChapters[lastLoadedIndex + 1]
    : null;
  const gateChapterTitle = lastLoadedChapter?.title || 'Chapter';
  const gateFollowingLabel = gateNextChapter
    ? gateNextChapter.title || gateNextChapter.label || `Chapter ${gateNextChapter.num ?? ''}`.trim()
    : '';

  // Keep the next few chapters ready offline when the reader advances. The
  // queue dedupes by URL, so repeated renders never enqueue the same chapter.
  useEffect(() => {
    if (!offlineDownloads) return;
    const autoCount = parseInt(localStorage.getItem('omnitoon_auto_download_next') || '0', 10);
    if (!autoCount || autoCount < 1 || !navigator.onLine) return;
    if (!mangaInfo || currentChapterIndex < 0) return;

    const upcoming = mangaChapters
      .slice(currentChapterIndex + 1, currentChapterIndex + 1 + autoCount)
      .filter((chapter) => !savedDownloads[chapter.url]);
    if (!upcoming.length) return;

    addToDownloadQueue(upcoming.map((chapter) => ({
      url: chapter.url,
      mangaSlug: slug,
      mangaTitle: mangaInfo.title || slug,
      chapterTitle: chapter.title || `Chapter ${chapter.num ?? ''}`.trim(),
      cover: mangaInfo.cover || '',
    })));
  }, [mangaInfo, mangaChapters, currentChapterIndex, savedDownloads, slug, offlineDownloads]);

  const handleNavigateChapter = (chapter) => {
    if (!chapter) return;
    setIsAutoScrolling(false);
    const urlPart = chapter.url.split('/').filter(Boolean).pop();
    // Replace instead of push: pindah chapter bukan halaman baru. Kalau
    // di-push, tombol kembali HP akan berjalan mundur lewat chapter lama.
    navigate(`/read/${encodeURIComponent(slug)}/${urlPart}`, { replace: true, state: location.state });
  };

  const toggleAutoScroll = useCallback(() => {
    setIsAutoScrolling(prev => !prev);
  }, []);

  const selectAutoScrollSpeed = useCallback((index) => {
    setAutoScrollSpeedIndex(index);
    localStorage.setItem('komiku_autoscroll_speed', String(index));
  }, []);

  const cycleAutoScrollSpeed = useCallback(() => {
    setAutoScrollSpeedIndex(prev => {
      const next = (prev + 1) % AUTO_SCROLL_SPEEDS.length;
      localStorage.setItem('komiku_autoscroll_speed', String(next));
      return next;
    });
  }, []);

  const toggleFullscreen = () => {
    // Android WebView does not implement the Fullscreen API. The native shell
    // exposes an immersive-mode bridge instead.
    const nativeBridge = window.OmnitoonNative;
    if (nativeBridge && typeof nativeBridge.setImmersive === 'function') {
      const next = !isFullscreen;
      nativeBridge.setImmersive(next);
      setIsFullscreen(next);
      setShowNav(!next);
      return;
    }

    if (!document.fullscreenElement) {
      document.documentElement.requestFullscreen().then(() => {
        setIsFullscreen(true);
        setShowNav(false);
      }).catch(err => {
        console.error(`Error attempting to enable fullscreen: ${err.message}`);
      });
    } else {
      if (document.exitFullscreen) {
        document.exitFullscreen().then(() => {
          setIsFullscreen(false);
          setShowNav(true);
        });
      }
    }
  };

  // Keep the latest back behaviour available to the native bridge without
  // re-registering it on every render.
  readerBackHandlerRef.current = () => {
    if (showMobileMenu) {
      setShowMobileMenu(false);
      return;
    }
    if (isFullscreen) {
      toggleFullscreen();
      return;
    }
    goBackToDetail();
  };

  useEffect(() => {
    const bridge = window.OmnitoonNative;
    window.__omnitoonReaderBack = () => {
      readerBackHandlerRef.current?.();
      return true;
    };
    if (bridge && typeof bridge.setReaderBack === 'function') {
      try { bridge.setReaderBack(true); } catch (e) {}
    }
    return () => {
      delete window.__omnitoonReaderBack;
      if (bridge && typeof bridge.setReaderBack === 'function') {
        try { bridge.setReaderBack(false); } catch (e) {}
      }
    };
  }, []);

  // Reader-only pinch zoom. The stage is scaled with CSS `zoom` and widened to
  // match, so the fixed reader bars stay the same size and the zoomed panels
  // can be panned sideways instead of being clipped at the viewport edge.
  const applyReaderZoom = useCallback((nextZoom, anchorX, anchorY) => {
    const stage = stageRef.current;
    if (!stage) return;

    const clamped = Math.min(3, Math.max(1, nextZoom));
    const previous = zoomRef.current;
    if (Math.abs(clamped - previous) < 0.005) return;

    const rect = stage.getBoundingClientRect();
    const stageLeft = rect.left + window.scrollX;
    const stageTop = rect.top + window.scrollY;
    const anchorRatioX = rect.width > 0
      ? (window.scrollX + anchorX - stageLeft) / rect.width
      : 0.5;
    const anchorRatioY = rect.height > 0
      ? (window.scrollY + anchorY - stageTop) / rect.height
      : 0.5;

    zoomRef.current = clamped;
    stage.style.zoom = clamped === 1 ? '' : String(clamped);
    stage.style.width = clamped === 1 ? '' : `${clamped * 100}%`;
    document.documentElement.classList.toggle('reader-zoomed', clamped > 1.005);

    const nextRect = stage.getBoundingClientRect();
    const left = clamped > 1.005
      ? nextRect.left + window.scrollX + anchorRatioX * nextRect.width - anchorX
      : 0;
    const top = nextRect.top + window.scrollY + anchorRatioY * nextRect.height - anchorY;
    window.scrollTo(Math.max(0, left), Math.max(0, top));
  }, []);

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return undefined;

    const onTouchStart = (event) => {
      if (event.touches.length !== 2) return;
      const [a, b] = event.touches;
      const distance = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
      if (distance < 12) return;
      pinchRef.current = { distance, zoom: zoomRef.current };
      setIsAutoScrolling(false);
      setShowNav(false);
      event.preventDefault();
    };

    const onTouchMove = (event) => {
      const pinch = pinchRef.current;
      if (!pinch || event.touches.length !== 2) return;
      const [a, b] = event.touches;
      const distance = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
      if (distance < 1) return;
      const anchorX = (a.clientX + b.clientX) / 2;
      const anchorY = (a.clientY + b.clientY) / 2;
      applyReaderZoom(pinch.zoom * (distance / pinch.distance), anchorX, anchorY);
      event.preventDefault();
    };

    const onTouchEnd = (event) => {
      if (event.touches.length >= 2) return;
      pinchRef.current = null;
      if (zoomRef.current < 1.02) {
        applyReaderZoom(1, window.innerWidth / 2, window.innerHeight / 2);
      }
    };

    stage.addEventListener('touchstart', onTouchStart, { passive: false });
    stage.addEventListener('touchmove', onTouchMove, { passive: false });
    stage.addEventListener('touchend', onTouchEnd, { passive: true });
    stage.addEventListener('touchcancel', onTouchEnd, { passive: true });
    return () => {
      stage.removeEventListener('touchstart', onTouchStart);
      stage.removeEventListener('touchmove', onTouchMove);
      stage.removeEventListener('touchend', onTouchEnd);
      stage.removeEventListener('touchcancel', onTouchEnd);
    };
  }, [applyReaderZoom, loading, loadedChapters.length]);

  useEffect(() => () => {
    const nativeBridge = window.OmnitoonNative;
    if (nativeBridge && typeof nativeBridge.setImmersive === 'function') {
      nativeBridge.setImmersive(false);
    }
    pinchRef.current = null;
    zoomRef.current = 1;
    document.documentElement.classList.remove('reader-zoomed');
    if (stageRef.current) {
      stageRef.current.style.zoom = '';
      stageRef.current.style.width = '';
    }
    window.scrollTo(0, window.scrollY);
  }, []);

  // Screen Wake Lock API
  useEffect(() => {
    const requestWakeLock = async () => {
      try {
        if ('wakeLock' in navigator) {
          wakeLockRef.current = await navigator.wakeLock.request('screen');
        }
      } catch (err) {
        console.error('Wake Lock error:', err.message);
      }
    };

    requestWakeLock();

    const handleVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        requestWakeLock();
      }
    };

    document.addEventListener('visibilitychange', handleVisibilityChange);

    return () => {
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      if (wakeLockRef.current !== null) {
        wakeLockRef.current.release().then(() => {
          wakeLockRef.current = null;
        }).catch(() => { });
      }
    };
  }, []);

  // Auto-hide nav on scroll. Phones start with a clean reading surface; tap
  // the page to bring the controls back.
  const [showNav, setShowNav] = useState(
    () => !window.matchMedia('(max-width: 767px)').matches
  );
  const [lastScrollY, setLastScrollY] = useState(0);
  const [navHovered, setNavHovered] = useState(false);

  // Phones get a clean reading surface: controls show on entry or tap, then
  // slide away instead of parking over the top of the panels. On desktop both
  // bars follow the same rule: they hide on scroll down and come back on
  // scroll up or when the pointer reaches the screen edge.
  useEffect(() => {
    if (!showNav || showMobileMenu || loading) return undefined;
    if (!window.matchMedia('(max-width: 767px)').matches) return undefined;
    const timer = window.setTimeout(() => setShowNav(false), 2400);
    return () => window.clearTimeout(timer);
  }, [showNav, showMobileMenu, loading, chapterUrl]);

  // Hide the frameless caption buttons together with the reader bars so the
  // page can use the full screen while reading.
  useEffect(() => {
    document.documentElement.classList.toggle('reader-chrome-hidden', !showNav);
    return () => document.documentElement.classList.remove('reader-chrome-hidden');
  }, [showNav]);

  // Native immersive mode adds the display-cutout inset to the page. Mirror
  // the state in CSS so the mobile bars only reserve that space when the
  // WebView really reaches the screen edges.
  useEffect(() => {
    document.documentElement.classList.toggle('reader-immersive', isFullscreen);
    return () => document.documentElement.classList.remove('reader-immersive');
  }, [isFullscreen]);

  useEffect(() => {
    const handleScroll = () => {
      const currentScrollY = window.scrollY;
      const delta = currentScrollY - lastScrollY;
      // Ignore the tiny scroll shifts caused by lazy images settling.
      if (delta > 8) {
        setShowNav(false); // scroll down
      } else if (delta < -8) {
        setShowNav(true); // scroll up
      }
      setLastScrollY(currentScrollY);
    };

    const handleMouseMove = (e) => {
      const nearTop = e.clientY < 80;
      const nearBottom = e.clientY > window.innerHeight - 110;
      if (nearTop || nearBottom) {
        setNavHovered(true);
        setShowNav(true);
      } else if (e.clientY > 100) {
        if (navHovered) {
          setNavHovered(false);
          // Only auto-hide if we are scrolled down
          if (window.scrollY > 100) {
            setShowNav(false);
          }
        }
      }
    };

    window.addEventListener('scroll', handleScroll, { passive: true });
    window.addEventListener('mousemove', handleMouseMove, { passive: true });
    return () => {
      window.removeEventListener('scroll', handleScroll);
      window.removeEventListener('mousemove', handleMouseMove);
    };
  }, [lastScrollY, navHovered]);

  // Auto-scroll while reading
  useEffect(() => {
    if (!isAutoScrolling) return;

    let frameId = null;
    let lastTime = null;
    let accumulator = 0;
    const speed = AUTO_SCROLL_SPEEDS[autoScrollSpeedIndex] || 60;

    const step = (time) => {
      if (lastTime === null) lastTime = time;
      const delta = Math.min(time - lastTime, 100);
      lastTime = time;
      accumulator += (speed * delta) / 1000;

      const pixels = Math.floor(accumulator);
      if (pixels > 0) {
        accumulator -= pixels;
        window.scrollBy(0, pixels);
      }

      // Auto-scroll berhenti tepat di dasar halaman supaya batas chapter
      // terbuka penuh dan bisa ditarik. Chapter berikutnya tetap baru
      // terbuka kalau pembaca sendiri menarik dan melepasnya.
      const atBottom = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4;
      if (atBottom) {
        // Snap ke dasar supaya gate langsung terbaca "tarik layar" dan
        // tarikan pertama tidak cuma menghabiskan sisa beberapa piksel.
        window.scrollTo(0, document.documentElement.scrollHeight);
        // Lepas kunci tarikan segera, tanpa menunggu effect sinkronisasi.
        isAutoScrollingRef.current = false;
        setIsAutoScrolling(false);
        setShowNav(true);
        return;
      }

      frameId = window.requestAnimationFrame(step);
    };

    frameId = window.requestAnimationFrame(step);
    return () => {
      if (frameId !== null) window.cancelAnimationFrame(frameId);
    };
  }, [isAutoScrolling, autoScrollSpeedIndex]);

  // Pause auto-scroll when the reader is dragged or wheeled manually
  useEffect(() => {
    if (!isAutoScrolling) return;

    let touchStartY = null;
    const stop = () => setIsAutoScrolling(false);
    const handleWheel = (event) => {
      if (event.deltaY !== 0) stop();
    };
    const handleTouchStart = (event) => {
      touchStartY = event.touches[0]?.clientY ?? null;
    };
    const handleTouchMove = (event) => {
      const currentY = event.touches[0]?.clientY;
      if (touchStartY !== null && typeof currentY === 'number' && Math.abs(currentY - touchStartY) > 12) {
        stop();
      }
    };

    window.addEventListener('wheel', handleWheel, { passive: true });
    window.addEventListener('touchstart', handleTouchStart, { passive: true });
    window.addEventListener('touchmove', handleTouchMove, { passive: true });
    return () => {
      window.removeEventListener('wheel', handleWheel);
      window.removeEventListener('touchstart', handleTouchStart);
      window.removeEventListener('touchmove', handleTouchMove);
    };
  }, [isAutoScrolling]);

  useEffect(() => {
    setIsAutoScrolling(false);
    setReadProgress(0);
  }, [chapterUrl]);

  useEffect(() => {
    const handleFullscreenChange = () => setIsFullscreen(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', handleFullscreenChange);
    return () => document.removeEventListener('fullscreenchange', handleFullscreenChange);
  }, []);

  // Keyboard Shortcuts for Reader
  useEffect(() => {
    const handleKeyDown = (e) => {
      // Jangan trigger jika user sedang mengetik di input/textarea
      if (['INPUT', 'TEXTAREA'].includes(document.activeElement?.tagName)) return;

      if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(e.key)) {
        setIsAutoScrolling(false);
      }

      switch (e.key) {
        case 'ArrowLeft':
        case 'a':
        case 'A':
          if (prevChapter) {
            handleNavigateChapter(prevChapter);
          }
          break;
        case 'ArrowRight':
        case 'd':
        case 'D':
          if (nextChapter) {
            handleNavigateChapter(nextChapter);
          }
          break;
        case 'f':
        case 'F':
          toggleFullscreen();
          break;
        default:
          break;
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [prevChapter, nextChapter, slug]);

  // 1. Fetch Manga Details to get the chapter list
  useEffect(() => {
    const fetchMangaInfo = async () => {
      try {
        const res = await fetch(`/api/manga?slug=${encodeURIComponent(slug)}`);
        const data = await res.json();
        setMangaInfo(data);
        if (Array.isArray(data.chapters) && data.chapters.length > 0) {
          const sorted = [...data.chapters].sort((a, b) => a.num - b.num);
          setMangaChapters(sorted);
        }
      } catch (err) {
        console.error("Failed to fetch manga info", err);
      }
    };
    fetchMangaInfo();
  }, [slug]);

  // Older builds could return a detail payload without chapters while the
  // source is unreachable. The saved downloads still know the chapter order,
  // so keep the next downloaded chapter reachable instead of showing the end.
  useEffect(() => {
    if (mangaChapters.length > 0 || !offlineDownloads) return;
    const chapterNum = (item) => {
      for (const value of [item.chapter_title, item.chapter_url]) {
        const match = String(value || '').match(
          /(?:chapter|ch\.?)[\s/_-]*([0-9]+(?:\.[0-9]+)?)/i,
        );
        if (match) return Number(match[1]);
      }
      return Number.POSITIVE_INFINITY;
    };
    const downloaded = savedChapterItems
      .filter((item) => item.manga_slug === slug && item.chapter_url)
      .map((item) => ({
        url: item.chapter_url,
        label: item.chapter_title || '',
        title: item.chapter_title || '',
        num: chapterNum(item),
      }))
      .sort((left, right) => left.num - right.num);
    if (downloaded.length > 0) setMangaChapters(downloaded);
  }, [mangaChapters.length, savedChapterItems, slug, offlineDownloads]);

  // Save the chapter the reader is actually on, not the last chapter that
  // happened to be prefetched at the bottom. Progress is kept when the same
  // chapter is reopened and reset when the visible chapter changes.
  useEffect(() => {
    if (!mangaInfo || !activeChapter) return;
    const history = JSON.parse(localStorage.getItem('komiku_history') || '[]');
    const idx = history.findIndex(item => item.slug === slug);
    const previous = idx !== -1 ? history[idx] : null;
    const shortUrl = historyUrl(activeChapter.url);
    const sameChapter = previous && chapterKey(previous.chapterUrl) === chapterKey(shortUrl);

    const newItem = {
      slug: slug,
      title: mangaInfo.title || slug,
      cover: mangaInfo.cover,
      chapter: activeChapter.title,
      chapterUrl: shortUrl,
      timestamp: Date.now(),
      progress: sameChapter ? (previous.progress || 0) : 0,
      genres: mangaInfo.genres || [],
      type: mangaInfo.metadata?.['Tipe:']?.toLowerCase() || 'manga',
      source: sourceFor({ source: mangaInfo.source, slug }),
      sourceLabel: mangaInfo.sourceLabel || ''
    };

    const filtered = history.filter(item => item.slug !== slug);
    filtered.unshift(newItem);

    localStorage.setItem('komiku_history', JSON.stringify(filtered.slice(0, 30)));
    window.dispatchEvent(new Event('omnitoon:history'));
  }, [mangaInfo, activeChapter, slug]);

  // Chapter dianggap sudah dibuka begitu muncul di reader, bukan hanya saat
  // progress mencapai 100%. Penanda ini yang membuat daftar chapter redup.
  useEffect(() => {
    if (activeChapter?.url) markChapterRead(slug, activeChapter.url);
  }, [activeChapter, slug]);

  // Track reading progress
  useEffect(() => {
    if (!activeChapter || !slug) return;

    const handleScroll = () => {
      const container = document.querySelector(`[data-chapter-url="${activeChapter.url}"]`);
      if (container) {
        const rect = container.getBoundingClientRect();
        const windowHeight = window.innerHeight;
        const atBottom = rect.bottom <= windowHeight;
        let progress = 0;

        if (rect.top > windowHeight) {
          progress = 0;
        } else if (atBottom) {
          progress = 100;
        } else {
          const scrolled = windowHeight - rect.top;
          const totalDistance = rect.height;
          progress = Math.min(100, Math.max(0, (scrolled / totalDistance) * 100));
        }

        const history = JSON.parse(localStorage.getItem('komiku_history') || '[]');
        const idx = history.findIndex(item => item.slug === slug);
        const newProgress = Math.round(progress);
        setReadProgress(newProgress);

        // Kalau chapter sudah tembus sampai bawah, posisi terakhirnya tidak
        // perlu diingat lagi. Saat dibuka ulang, pembaca mulai dari atas.
        if (atBottom) {
          if (positionReadyRef.current && bottomClearedRef.current !== activeChapter.url) {
            bottomClearedRef.current = activeChapter.url;
            clearReaderPosition(slug, activeChapter.url);
            if (latestPositionRef.current?.url === activeChapter.url) {
              latestPositionRef.current = null;
            }
          }
        } else if (bottomClearedRef.current === activeChapter.url) {
          bottomClearedRef.current = '';
        }

        if (idx !== -1) {
          const currentProgress = history[idx].progress || 0;
          // Only update if changed by at least 1% to reduce localStorage writes
          if (Math.abs(currentProgress - newProgress) >= 1 || newProgress === 100) {
            const shortUrl = historyUrl(activeChapter.url);
            history[idx].chapter = activeChapter.title;
            history[idx].chapterUrl = shortUrl;
            history[idx].progress = newProgress;
            history[idx].timestamp = Date.now();
            localStorage.setItem('komiku_history', JSON.stringify(history));
          }
        }

        // Simpan halaman yang sedang terlihat, bukan persentase chapter, agar
        // posisi tetap akurat meski tinggi gambar berbeda-beda.
        const now = Date.now();
        if (!atBottom && positionReadyRef.current && rect.bottom > 0 && rect.top < windowHeight && now - lastPositionSaveRef.current >= 250) {
          const pages = container.querySelectorAll('.reader-page');
          if (pages.length > 0) {
            let pageIndex = pages.length - 1;
            let pageRatio = 1;
            for (let i = 0; i < pages.length; i += 1) {
              const pageRect = pages[i].getBoundingClientRect();
              if (pageRect.bottom > 0) {
                pageIndex = i;
                pageRatio = pageRect.height > 0
                  ? Math.min(1, Math.max(0, -pageRect.top / pageRect.height))
                  : 0;
                break;
              }
            }
            const position = { url: activeChapter.url, page: pageIndex, ratio: pageRatio };
            latestPositionRef.current = position;
            saveReaderPosition(slug, position.url, position.page, position.ratio);
            lastPositionSaveRef.current = now;
          }
        }
      }
    };

    let ticking = false;
    const onScroll = () => {
      if (!ticking) {
        window.requestAnimationFrame(() => {
          handleScroll();
          ticking = false;
        });
        ticking = true;
      }
    };

    window.addEventListener('scroll', onScroll, { passive: true });
    // Initial check
    handleScroll();

    return () => window.removeEventListener('scroll', onScroll);
  }, [activeChapter, slug]);

  // Kembalikan posisi baca sebelum frame pertama dilukis. Ukuran halaman dari
  // server/cache sudah menyiapkan tinggi gambar sebelum bitmapnya selesai
  // dimuat, jadi WebView langsung merasterisasi area yang benar.
  useLayoutEffect(() => {
    if (loading || error || restoredRef.current) return undefined;
    restoredRef.current = true;
    const target = restoreRef.current;

    const apply = () => {
      if (!target) {
        positionReadyRef.current = true;
        window.scrollTo(0, 0);
        return;
      }
      const container = stageRef.current?.querySelector('.chapter-container');
      const page = container?.querySelectorAll('.reader-page')[target.page];
      if (!page) {
        positionReadyRef.current = true;
        window.scrollTo(0, 0);
        return;
      }
      const rect = page.getBoundingClientRect();
      positionReadyRef.current = true;
      lastPositionSaveRef.current = 0;
      window.scrollTo(0, Math.max(0, rect.top + window.scrollY + rect.height * target.ratio));
      if (loadedChapters[0]) {
        saveReaderPosition(slug, loadedChapters[0].url, target.page, target.ratio);
      }
    };

    apply();
    const chapter = loadedChapters[0];
    const hasAllSizes = Boolean(
      chapter?.sizes?.length === chapter?.pages?.length
      && chapter.sizes.every(Boolean)
    );
    if (hasAllSizes || !target) return undefined;
    const frame = window.requestAnimationFrame(apply);
    return () => window.cancelAnimationFrame(frame);
  }, [loading, error, loadedChapters, slug]);

  // Simpan posisi terakhir saat chapter berganti atau pembaca ditutup, supaya
  // gulungan yang terjadi sesaat sebelum keluar tidak hilang.
  useEffect(() => {
    if (!activeChapter) return undefined;
    return () => {
      const latest = latestPositionRef.current;
      if (latest && latest.url === activeChapter.url) {
        saveReaderPosition(slug, latest.url, latest.page, latest.ratio);
      }
    };
  }, [slug, activeChapter]);

  useEffect(() => () => {
    if (sizeSaveTimerRef.current) window.clearTimeout(sizeSaveTimerRef.current);
    dirtySizesRef.current.forEach((url) => {
      const sizes = pageSizesRef.current.get(url);
      if (sizes) savePageSizes(slug, url, sizes);
    });
    dirtySizesRef.current.clear();
  }, [slug]);

  // Helper to fetch a single chapter's data
  const fetchChapterData = async (url) => {
    const res = await fetch(`/api/chapter?url=${encodeURIComponent(decodeURIComponent(url))}`);
    const data = await res.json();
    if (data.error) throw new Error(data.error);
    const merged = { url, ...data };
    const pageMeta = Array.isArray(data.page_meta) ? data.page_meta : [];
    const cachedSizes = readPageSizes(slug, merged.url);
    const sizes = Array.isArray(data.pages)
      ? data.pages.map((_, index) => {
        const meta = pageMeta[index];
        if (meta && meta.width > 0 && meta.height > 0) {
          return [meta.width, meta.height];
        }
        return cachedSizes?.[index] || null;
      })
      : (cachedSizes || []);
    const tiles = Array.isArray(data.pages)
      ? data.pages.map((_, index) => {
        const meta = pageMeta[index];
        return meta && Array.isArray(meta.tiles) && meta.tiles.length > 0
          ? meta.tiles
          : null;
      })
      : [];
    if (sizes.some(Boolean)) pageSizesRef.current.set(merged.url, sizes);
    return { ...merged, sizes, tiles };
  };

  // 2. Initial load of the requested chapter
  useEffect(() => {
    const loadInitial = async () => {
      restoredRef.current = false;
      restoreRef.current = null;
      positionReadyRef.current = false;
      setLoading(true);
      setError(null);
      try {
        const decodedSlug = decodeURIComponent(chapterUrl);
        let fullUrl = decodedSlug;
        if (!decodedSlug.startsWith('http')) {
          if (slug.startsWith('wurmz~')) {
            const sourceSlug = slug.slice('wurmz~'.length).replaceAll('~', '/');
            fullUrl = `https://wurmz.net/detail/${sourceSlug}/chapter/${decodedSlug}`;
          } else if (slug.startsWith('cgbum~')) {
            const sourceSlug = slug.slice('cgbum~'.length);
            fullUrl = `https://cgbum.com/baca/${sourceSlug}/chapter/${decodedSlug}`;
          } else {
            fullUrl = `https://komiku.org/${decodedSlug}/`;
          }
        }
        const data = await fetchChapterData(fullUrl);
        restoreRef.current = readReaderPosition(slug, data.url);
        setLoadedChapters([data]);
        setActiveChapter(data);
      } catch (err) {
        setError(err.message);
      } finally {
        setLoading(false);
      }
    };
    loadInitial();
  }, [chapterUrl, slug]);

  // 3. Load the next chapter
  const loadNextChapter = useCallback(async () => {
    if (!mangaChapters.length || !loadedChapters.length || loadingNext) return false;

    // Find the current last loaded chapter in the mangaChapters list
    const lastLoadedUrl = loadedChapters[loadedChapters.length - 1].url;
    // We compare decoded URLs. (Some might have trailing slashes)
    const normalize = (u) => u.replace(/\/$/, '');

    const currentIndex = mangaChapters.findIndex(
      (c) => normalize(c.url) === normalize(lastLoadedUrl) || normalize(decodeURIComponent(lastLoadedUrl)) === normalize(c.url)
    );

    if (currentIndex >= 0 && currentIndex < mangaChapters.length - 1) {
      const nextChapterUrl = mangaChapters[currentIndex + 1].url;
      setLoadingNext(true);
      try {
        const data = await fetchChapterData(nextChapterUrl);
        setNextLoadError('');
        setLoadedChapters(prev => {
          return [...prev, data];
        });
        return true;
      } catch (err) {
        console.error("Gagal memuat chapter selanjutnya:", err);
        setNextLoadError(
          'Gagal memuat chapter berikutnya. Tarik layar ke atas lagi untuk mencoba.'
        );
        return false;
      } finally {
        setLoadingNext(false);
      }
    }
    return false;
  }, [mangaChapters, loadedChapters, loadingNext]);

  useEffect(() => {
    isAutoScrollingRef.current = isAutoScrolling;
  }, [isAutoScrolling]);

  // Browser tidak boleh mengambil alih tarikan di dasar chapter sebagai
  // pull-to-refresh atau overscroll bounce.
  useEffect(() => {
    document.documentElement.classList.toggle('reader-pullable', !!gateNextChapter);
    return () => document.documentElement.classList.remove('reader-pullable');
  }, [gateNextChapter]);

  // Gate adalah panel tetap di bawah layar. Tarikan menggesernya naik dari
  // luar layar, jadi halaman tetap berhenti di halaman terakhir. Meter hanya
  // mengikuti tarikan dan kembali ke nol saat dilepas.
  const applyGatePull = useCallback((value) => {
    const pull = Math.min(GATE_PULL_MAX, Math.max(0, value));
    gatePullRef.current = pull;
    const gate = gateRef.current;
    if (gate) {
      const reveal = Math.min(1, pull / GATE_PULL_THRESHOLD);
      gate.style.transform = `translate3d(0, ${((1 - reveal) * 100).toFixed(2)}%, 0)`;
      gate.style.visibility = pull > 0.5 ? 'visible' : 'hidden';
      gate.style.pointerEvents = pull > 0.5 ? 'auto' : 'none';
    }
    setGatePercent(Math.min(100, Math.round((pull / GATE_PULL_THRESHOLD) * 100)));
  }, []);

  // Lepas sebelum ambang: kembali ke posisi semula, bukan cuma berhenti di
  // tengah tarikan.
  const springGatePull = useCallback((duration = 280) => {
    window.cancelAnimationFrame(gateSpringRafRef.current);
    const from = gatePullRef.current;
    if (from <= 0.5) {
      applyGatePull(0);
      return;
    }
    const startedAt = performance.now();
    const step = (now) => {
      const progress = Math.min(1, (now - startedAt) / duration);
      const eased = 1 - Math.pow(1 - progress, 3);
      applyGatePull(from * (1 - eased));
      if (progress < 1) {
        gateSpringRafRef.current = window.requestAnimationFrame(step);
      } else {
        gateSpringRafRef.current = 0;
      }
    };
    gateSpringRafRef.current = window.requestAnimationFrame(step);
  }, [applyGatePull]);

  // Chapter baru sudah masuk DOM: sembunyikan panel lalu lompat ke awal
  // chapter yang baru, bukan berhenti di batas chapter lama.
  const settleGatePull = useCallback((chapterUrl) => {
    window.cancelAnimationFrame(gateSpringRafRef.current);
    gateSpringRafRef.current = 0;
    gatePullRef.current = 0;
    const gate = gateRef.current;
    if (gate) {
      gate.style.transform = 'translate3d(0, 100%, 0)';
      gate.style.visibility = 'hidden';
      gate.style.pointerEvents = 'none';
    }
    setGatePercent(0);
    window.requestAnimationFrame(() => {
      const node = chapterUrl
        ? Array.from(document.querySelectorAll('[data-chapter-url]')).find(
          (element) => element.getAttribute('data-chapter-url') === chapterUrl
        )
        : null;
      if (!node) return;
      const top = node.getBoundingClientRect().top + window.scrollY;
      window.scrollTo(0, Math.max(0, top));
    });
  }, []);

  useEffect(() => () => {
    window.clearTimeout(gateReleaseTimerRef.current);
    window.cancelAnimationFrame(gateSpringRafRef.current);
  }, []);

  const commitGate = useCallback(() => {
    if (gateCommittingRef.current) return;
    window.cancelAnimationFrame(gateSpringRafRef.current);
    gateSpringRafRef.current = 0;
    gateCommittingRef.current = true;
    gateCommitCountRef.current = loadedChapters.length;
    setGatePercent(100);
    setNextLoadError('');
    loadNextChapter().then((loaded) => {
      if (!loaded) {
        gateCommittingRef.current = false;
        springGatePull();
      }
    });
  }, [loadedChapters.length, loadNextChapter, springGatePull]);

  // 4. Chapter gate. Gate meluncur sebagai panel dari bawah saat pembaca
  // menarik ekstra di dasar dokumen; halaman berhenti di halaman terakhir.
  useEffect(() => {
    if (!gateNextChapter) {
      gatePullRef.current = 0;
      setGatePercent(0);
      setGateAtBottom(false);
      return undefined;
    }

    const stage = stageRef.current;
    let updateFrame = 0;
    let touchStartY = null;
    let touchPulling = false;

    const atPageBottom = () => (
      window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2
    );

    const update = () => {
      updateFrame = 0;
      const node = gateRef.current;
      if (!node) return;

      setGateAtBottom(atPageBottom());
      if (!gateCommittingRef.current) {
        setGatePercent(Math.min(
          100,
          Math.round((gatePullRef.current / GATE_PULL_THRESHOLD) * 100)
        ));
      }
    };

    const scheduleUpdate = () => {
      if (!updateFrame) updateFrame = window.requestAnimationFrame(update);
    };

    const release = () => {
      if (gateCommittingRef.current) return;
      if (gatePullRef.current >= GATE_PULL_THRESHOLD) {
        commitGate();
      } else {
        springGatePull();
      }
    };

    const armRelease = () => {
      window.clearTimeout(gateReleaseTimerRef.current);
      gateReleaseTimerRef.current = window.setTimeout(() => {
        gateReleaseTimerRef.current = null;
        release();
      }, GATE_PULL_HOLD_MS);
    };

    const onWheel = (event) => {
      if (event.ctrlKey) return;
      if (isAutoScrollingRef.current || gateCommittingRef.current) return;
      const delta = event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
      if (!delta) return;

      if (!atPageBottom()) {
        if (gatePullRef.current > 0.5) springGatePull(160);
        return;
      }

      if (delta > 0) {
        // Gulungan habis, jadi wheel berikutnya dipakai sebagai tarikan.
        event.preventDefault();
        window.cancelAnimationFrame(gateSpringRafRef.current);
        gateSpringRafRef.current = 0;
        setNextLoadError((current) => (current ? '' : current));
        const pull = gatePullRef.current;
        const stepSize = Math.min(160, Math.abs(delta)) * 0.72;
        const next = Math.min(
          GATE_PULL_MAX,
          pull + stepSize * (1 - Math.min(1, pull / GATE_PULL_MAX) * 0.75)
        );
        applyGatePull(next);
        armRelease();
      } else if (gatePullRef.current > 0.5) {
        event.preventDefault();
        applyGatePull(gatePullRef.current - Math.min(160, Math.abs(delta)) * 0.9);
        armRelease();
      }
    };

    const onTouchStart = (event) => {
      if (event.touches.length !== 1) return;
      touchPulling = false;
      // Saat halaman diperbesar, satu jari dipakai untuk menggeser panel.
      touchStartY = (
        zoomRef.current <= 1.005
        && !isAutoScrollingRef.current
        && !gateCommittingRef.current
        && atPageBottom()
      ) ? event.touches[0].clientY : null;
    };

    const onTouchMove = (event) => {
      if (touchStartY === null || event.touches.length !== 1) return;
      if (zoomRef.current > 1.005 || gateCommittingRef.current || !atPageBottom()) {
        touchStartY = null;
        touchPulling = false;
        return;
      }

      const dy = touchStartY - event.touches[0].clientY;
      if (dy <= 0) {
        if (touchPulling) {
          event.preventDefault();
          touchPulling = false;
          applyGatePull(0);
          armRelease();
        }
        return;
      }

      event.preventDefault();
      window.cancelAnimationFrame(gateSpringRafRef.current);
      gateSpringRafRef.current = 0;
      setNextLoadError((current) => (current ? '' : current));
      touchPulling = true;
      applyGatePull(GATE_PULL_MAX * (1 - Math.exp(-dy / 220)));
    };

    const onTouchEnd = () => {
      if (touchStartY === null) return;
      touchStartY = null;
      if (!touchPulling) return;
      touchPulling = false;
      release();
    };

    const onScroll = () => {
      if (gateCommittingRef.current) return;
      // Scrollbar atau tombol keyboard yang membawa pembaca naik juga
      // membatalkan tarikan, bukan meninggalkan halaman dalam posisi ketarik.
      if (!atPageBottom() && gatePullRef.current > 0.5) {
        springGatePull(160);
      }
      scheduleUpdate();
    };

    const onResize = () => {
      scheduleUpdate();
    };

    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', onResize);
    window.addEventListener('wheel', onWheel, { passive: false });
    if (stage) {
      stage.addEventListener('touchstart', onTouchStart, { passive: true });
      stage.addEventListener('touchmove', onTouchMove, { passive: false });
      stage.addEventListener('touchend', onTouchEnd, { passive: true });
      stage.addEventListener('touchcancel', onTouchEnd, { passive: true });
    }
    update();

    return () => {
      if (updateFrame) window.cancelAnimationFrame(updateFrame);
      window.clearTimeout(gateReleaseTimerRef.current);
      gateReleaseTimerRef.current = null;
      window.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', onResize);
      window.removeEventListener('wheel', onWheel);
      if (stage) {
        stage.removeEventListener('touchstart', onTouchStart);
        stage.removeEventListener('touchmove', onTouchMove);
        stage.removeEventListener('touchend', onTouchEnd);
        stage.removeEventListener('touchcancel', onTouchEnd);
      }
      if (!gateCommittingRef.current && !gateSpringRafRef.current) {
        gatePullRef.current = 0;
      }
    };
  }, [gateNextChapter, loadNextChapter, commitGate, applyGatePull, springGatePull]);

  // 4b. Chapter baru sudah masuk DOM: tutup gate lalu pindah ke awalnya.
  useEffect(() => {
    if (!gateCommittingRef.current) return;
    if (nextLoadError) {
      gateCommittingRef.current = false;
      springGatePull();
      return;
    }
    if (loadedChapters.length > gateCommitCountRef.current) {
      gateCommittingRef.current = false;
      const newestChapter = loadedChapters[loadedChapters.length - 1];
      settleGatePull(newestChapter?.url);
    }
  }, [loadedChapters, nextLoadError, settleGatePull, springGatePull]);

  // 5. Update URL on Scroll based on visible chapter
  useEffect(() => {
    if (loadedChapters.length === 0) return;
    let active = true;

    const observer = new IntersectionObserver(
      (entries) => {
        if (!active) return;
        entries.forEach(entry => {
          if (entry.isIntersecting) {
            const url = entry.target.getAttribute('data-chapter-url');
            if (url) {
              const urlPart = url.split('/').filter(Boolean).pop();
              // Pertahankan state React Router (idx/key/usr) saat menyinkronkan
              // URL dengan chapter yang sedang terlihat. replaceState(null, ...)
              // menghapus state itu dan membuat tombol kembali kehilangan arah.
              window.history.replaceState(window.history.state, '', `/read/${encodeURIComponent(slug)}/${urlPart}`);

              const chapterObj = loadedChapters.find(c => c.url === url);
              if (chapterObj) {
                setActiveChapter(chapterObj);
              }
            }
          }
        });
      },
      { rootMargin: '-20% 0px -80% 0px' } // Triggers when the top of the chapter reaches the top 20% of viewport
    );

    const chapterContainers = document.querySelectorAll('.chapter-container');
    chapterContainers.forEach(c => observer.observe(c));

    return () => {
      active = false;
      observer.disconnect();
    };
  }, [loadedChapters, slug]);

  if (loading) {
    return <ReaderLoadingSkeleton slug={slug} />;
  }

  if (error || !loadedChapters.length) {
    const cgbumFallbackUrl = mangaInfo?.source === 'cgbum' && slug.startsWith('cgbum~')
      ? `https://cgbum.com/baca/${slug.slice('cgbum~'.length)}/chapter/${decodeURIComponent(chapterUrl || '')}`
      : null;
    return (
      <div className="reader-state is-error">
        <p className="kicker">Gagal memuat</p>
        <h1>Chapter ini tidak bisa dibuka.</h1>
        <p>{error || 'Halaman kosong atau diblokir oleh sumber.'}</p>
        <div className="reader-state-actions">
          <button type="button" onClick={goBackToDetail} className="btn-primary">
            <ArrowLeft aria-hidden="true" />
            Kembali ke detail
          </button>
          {cgbumFallbackUrl && (
            <a href={cgbumFallbackUrl} target="_blank" rel="noopener noreferrer" className="btn-secondary">
              <ExternalLink aria-hidden="true" />
              Buka di CGBUM
            </a>
          )}
        </div>
      </div>
    );
  }

  const queueItem = offlineDownloads && activeChapter
    ? downloadQueue.items.find((item) => item.url === activeChapter.url)
    : null;
  const chapterSaved = Boolean(offlineDownloads && activeChapter && (
    savedDownloads[activeChapter.url] || queueItem?.status === 'done'
  ));
  const chapterQueued = queueItem?.status === 'queued';
  const chapterDownloading = queueItem?.status === 'active';
  const chapterFailed = queueItem?.status === 'error';
  const chapterPercent = itemPercent(queueItem);
  const chapterElapsed = formatDuration(itemElapsedMs(queueItem));
  const downloadBusy = offlineDownloads ? chapterDownloading : isGeneratingPdf;
  const downloadFailed = offlineDownloads && chapterFailed;
  const downloadTitle = !offlineDownloads
    ? isGeneratingPdf ? 'Menyiapkan PDF chapter...' : 'Unduh chapter (PDF)'
    : chapterDownloading
      ? `Menyimpan chapter ${chapterPercent}%`
      : chapterQueued
        ? downloadQueue.paused ? 'Di antrean (dijeda)' : 'Di antrean unduhan'
        : chapterFailed
          ? 'Gagal disimpan, tekan untuk coba lagi'
          : chapterSaved
            ? 'Tersimpan offline'
            : 'Simpan chapter offline';
  const downloadAria = !offlineDownloads
    ? isGeneratingPdf ? 'Menyiapkan PDF chapter' : 'Unduh chapter sebagai PDF'
    : chapterDownloading
      ? `Menyimpan chapter ${chapterPercent} persen`
      : chapterQueued
        ? 'Chapter ada di antrean unduhan'
        : chapterFailed
          ? 'Chapter gagal disimpan, tekan untuk coba lagi'
          : chapterSaved
            ? 'Chapter tersimpan offline'
            : 'Simpan chapter offline';
  const downloadRowLabel = !offlineDownloads
    ? isGeneratingPdf ? 'Menyiapkan PDF...' : 'Unduh chapter (PDF)'
    : chapterDownloading
      ? `Menyimpan chapter... ${chapterPercent}%`
      : chapterQueued
        ? downloadQueue.paused ? 'Di antrean (dijeda)' : 'Di antrean unduhan'
        : chapterFailed
          ? 'Gagal disimpan'
          : chapterSaved
            ? 'Tersimpan offline'
            : 'Simpan chapter';
  const downloadRowMeta = !offlineDownloads
    ? isGeneratingPdf
      ? 'Chapter sedang diubah menjadi PDF. Tunggu sebentar.'
      : 'Chapter akan diunduh sebagai berkas PDF.'
    : chapterDownloading
      ? queueItem?.pagesTotal
        ? `${queueItem.pagesDone}/${queueItem.pagesTotal} halaman · ${chapterElapsed} berjalan. Jangan tutup aplikasi.`
        : `Menyiapkan halaman · ${chapterElapsed} berjalan. Jangan tutup aplikasi.`
      : chapterQueued
        ? 'Menunggu giliran di depan antrean. Unduhan lain tetap berjalan satu per satu.'
        : chapterFailed
          ? 'Tekan untuk mencoba ulang chapter ini.'
          : chapterSaved
            ? 'Chapter ini bisa dibaca tanpa koneksi.'
            : 'Masuk antrean prioritas dan disimpan satu per satu.';

  const handleDownload = async ({ closeSheetOnSuccess = false } = {}) => {
    if (!activeChapter) return false;
    if (closeSheetOnSuccess) setShowMobileMenu(false);

    if (!offlineDownloads) {
      if (isGeneratingPdf) return false;
      setIsGeneratingPdf(true);
      flashDownloadNote('Menyiapkan PDF chapter...', 'progress', 0);
      try {
        const response = await fetch(
          `/api/download_chapter?url=${encodeURIComponent(activeChapter.url)}`,
        );
        if (!response.ok) {
          const data = await response.json().catch(() => ({}));
          throw new Error(data.error || `Server membalas ${response.status}.`);
        }
        const blob = await response.blob();
        const filename = pdfFilename(
          activeChapter.title,
          response.headers.get('content-disposition'),
        );
        const objectUrl = window.URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = objectUrl;
        link.download = filename;
        link.style.display = 'none';
        document.body.appendChild(link);
        link.click();
        link.remove();
        window.setTimeout(() => window.URL.revokeObjectURL(objectUrl), 1000);
        flashDownloadNote(`PDF ${filename} siap diunduh.`, 'ok', 6000);
        return true;
      } catch (err) {
        flashDownloadNote(err.message || 'Gagal membuat PDF chapter.', 'error', 7000);
        return false;
      } finally {
        setIsGeneratingPdf(false);
      }
    }

    if (chapterDownloading) {
      flashDownloadNote(`Chapter ini sedang disimpan (${chapterPercent}%).`, 'progress', 5000);
      return false;
    }
    if (chapterQueued) {
      flashDownloadNote(
        downloadQueue.paused
          ? 'Chapter ini sudah di antrean, tetapi antrean sedang dijeda.'
          : 'Chapter ini sudah ada di antrean unduhan.',
        'ok',
        5000
      );
      return false;
    }
    if (chapterFailed) {
      retryDownload(queueItem.id);
      flashDownloadNote('Mencoba ulang penyimpanan chapter ini...', 'ok', 5000);
      return true;
    }
    if (chapterSaved) {
      flashDownloadNote('Chapter ini sudah tersimpan offline.', 'ok', 5000);
      return false;
    }

    const added = addToDownloadQueue([{
      url: activeChapter.url,
      mangaSlug: slug,
      mangaTitle: mangaInfo?.title || slug,
      chapterTitle: activeChapter.title || 'Chapter',
      cover: mangaInfo?.cover || '',
    }], { front: true });

    if (!added) {
      flashDownloadNote('Chapter ini sudah ada di antrean atau sudah tersimpan.', 'ok', 5000);
      return false;
    }
    flashDownloadNote(
      downloadQueue.paused
        ? 'Chapter masuk antrean prioritas. Antrean sedang dijeda; lanjutkan dari halaman Unduhan.'
        : 'Chapter masuk antrean prioritas dan akan segera disimpan.',
      'ok',
      6000
    );
    return true;
  };

  const isReadingOffline = offlineDownloads && activeChapter?.source === 'offline';

  const currentTitle = activeChapter?.title || loadedChapters[0]?.title || 'Chapter';

  const handleShareChapter = async () => {
    const result = await shareLink({
      title: currentTitle,
      text: `${mangaInfo?.title || 'Omnitoon'} — ${currentTitle}`,
      url: chapterShareUrl(slug, chapterUrl),
    });
    if (result === 'copied') {
      flashDownloadNote('Link chapter disalin.', 'ok', 4000);
    } else if (result === 'failed') {
      flashDownloadNote('Link chapter gagal disalin.', 'error', 5000);
    }
  };
  const chapterPosition = currentChapterIndex >= 0 ? `${currentChapterIndex + 1} / ${mangaChapters.length}` : '';
  const stopVideoFallback = () => {
    if (videoRef.current) {
      videoRef.current.play().catch(() => {});
    }
  };

  return (
    <main className="reader-main">
      <video
        ref={videoRef}
        playsInline
        autoPlay
        muted
        loop
        style={{ width: '1px', height: '1px', opacity: 0.01, position: 'absolute', pointerEvents: 'none' }}
      >
        <source src="data:video/webm;base64,GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibUKHgQJChYECGFOAZwEAAAAAAAARhxEAAASmQoOBAUKFgQKbgwEAAAAAAAAB2BSBwXgBAAAAAAAASZkHAE8oAQAAAAAAADmBwXgBAAAAAAAASZkGAE8oAQAAAAAAADmBwXgBAAAAAAAASZkFAEkqAQAAAAAAADmBwXgBAAAAAAAASZkEAE8qAQAAAAAAADmBwXgBAAAAAAAASZkEAE8qAQAAAAAAADuBwXgBAAAAAAAASZkEAE8qAQAAAAAAADqBwXgBAAAAAAAASZkD" type="video/webm" />
      </video>

      <header
        className={`reader-topbar ${showNav ? '' : 'is-hidden'}`}
        data-tauri-drag-region
      >
        <div className="reader-topbar-inner" data-tauri-drag-region>
          <button
            type="button"
            onClick={goBackToDetail}
            className="reader-back"
            title="Kembali ke daftar chapter"
          >
            <ArrowLeft aria-hidden="true" />
            <span>Detail</span>
          </button>

          <div className="reader-meta" data-tauri-drag-region>
            <p className="reader-eyebrow">
              {mangaInfo?.title || 'Reader'}
              {isReadingOffline && <span className="reader-offline-tag"> · Offline</span>}
            </p>
            <h1>{currentTitle}</h1>
          </div>

          <div className="reader-tools">
            <div className="reader-autoscroll">
              <button
                type="button"
                onClick={toggleAutoScroll}
                aria-pressed={isAutoScrolling}
                aria-label={isAutoScrolling ? 'Jeda scroll otomatis' : 'Mulai scroll otomatis'}
                title={isAutoScrolling ? 'Jeda scroll otomatis' : 'Mulai scroll otomatis'}
              >
                {isAutoScrolling ? <Pause aria-hidden="true" /> : <Play aria-hidden="true" />}
                <span>{isAutoScrolling ? 'Jeda' : 'Auto'}</span>
              </button>
              <span className="reader-divider" aria-hidden="true" />
              <button
                type="button"
                onClick={cycleAutoScrollSpeed}
                className="reader-speed"
                title={`Kecepatan scroll: ${AUTO_SCROLL_LABELS[autoScrollSpeedIndex]}`}
                aria-label={`Kecepatan scroll ${AUTO_SCROLL_LABELS[autoScrollSpeedIndex]}`}
              >
                {AUTO_SCROLL_LABELS[autoScrollSpeedIndex]}
              </button>
            </div>

            <button
              type="button"
              onClick={toggleFullscreen}
              className="reader-icon-btn"
              title={isFullscreen ? 'Keluar layar penuh' : 'Layar penuh'}
              aria-label={isFullscreen ? 'Keluar layar penuh' : 'Layar penuh'}
            >
              {isFullscreen ? <Minimize aria-hidden="true" /> : <Maximize aria-hidden="true" />}
            </button>

            <button
              type="button"
              onClick={handleShareChapter}
              className="reader-icon-btn"
              title="Bagikan chapter"
              aria-label="Bagikan chapter"
            >
              <Share2 aria-hidden="true" />
            </button>

            <button
              type="button"
              onClick={() => handleDownload()}
              className={`reader-icon-btn ${downloadFailed ? 'is-error' : ''}`}
              title={downloadTitle}
              aria-label={downloadAria}
            >
              {downloadBusy ? (
                <Loader2 className="animate-spin" aria-hidden="true" />
              ) : !offlineDownloads ? (
                <Download aria-hidden="true" />
              ) : chapterQueued ? (
                <Clock aria-hidden="true" />
              ) : chapterFailed ? (
                <TriangleAlert aria-hidden="true" />
              ) : chapterSaved ? (
                <CheckCircle2 aria-hidden="true" />
              ) : (
                <Download aria-hidden="true" />
              )}
            </button>
          </div>
        </div>
        <div className="reader-progress" aria-hidden="true">
          <span style={{ width: `${readProgress}%` }} />
        </div>
      </header>

      <header className={`reader-mobile-top ${showNav ? '' : 'is-hidden'}`}>
        <button
          type="button"
          onClick={goBackToDetail}
          className="reader-mobile-back"
          aria-label="Kembali ke detail komik"
        >
          <ArrowLeft aria-hidden="true" />
        </button>
        <div className="reader-mobile-meta">
          <p>{mangaInfo?.title || 'Reader'}</p>
          <h1>{currentTitle}</h1>
        </div>
        <button
          type="button"
          onClick={toggleAutoScroll}
          aria-pressed={isAutoScrolling}
          aria-label={isAutoScrolling ? 'Jeda scroll otomatis' : 'Mulai scroll otomatis'}
          className="reader-mobile-icon"
        >
          {isAutoScrolling ? <Pause aria-hidden="true" /> : <Play aria-hidden="true" />}
        </button>
        <button
          type="button"
          onClick={() => setShowMobileMenu(true)}
          aria-label="Buka pilihan chapter"
          aria-expanded={showMobileMenu}
          aria-controls="reader-mobile-menu"
          className="reader-mobile-icon"
        >
          <MoreVertical aria-hidden="true" />
        </button>
      </header>

      <div className="reader-progress reader-mobile-progress" aria-hidden="true">
        <span style={{ width: `${readProgress}%` }} />
      </div>

      <nav
        className={`reader-bottom-nav ${showNav ? '' : 'is-hidden'}`}
        aria-label="Navigasi chapter"
      >
        <div className="reader-bottom-nav-inner">
          <button
            type="button"
            onClick={() => handleNavigateChapter(prevChapter)}
            disabled={!prevChapter}
            className="reader-bottom-step"
          >
            <ChevronLeft aria-hidden="true" />
            <span>Sebelumnya</span>
          </button>
          <button
            type="button"
            onClick={() => setShowMobileMenu(true)}
            className="reader-bottom-position reader-bottom-position-menu"
            aria-label="Buka daftar pilihan"
          >
            {chapterPosition || AUTO_SCROLL_LABELS[autoScrollSpeedIndex]}
          </button>
          <span className="reader-bottom-position reader-bottom-position-static">
            {chapterPosition || '—'}
          </span>
          <button
            type="button"
            onClick={() => handleNavigateChapter(nextChapter)}
            disabled={!nextChapter}
            className="reader-bottom-step"
          >
            <span>Selanjutnya</span>
            <ChevronRight aria-hidden="true" />
          </button>
        </div>
      </nav>

      <div
        className={`reader-sheet-overlay ${showMobileMenu ? 'is-open' : ''}`}
        onClick={() => setShowMobileMenu(false)}
        aria-hidden="true"
      />

      <div
        id="reader-mobile-menu"
        className={`mobile-reader-sheet reader-sheet ${showMobileMenu ? 'is-open' : ''}`}
        role="dialog"
        aria-modal="true"
        aria-hidden={!showMobileMenu}
        aria-labelledby="reader-menu-title"
      >
        <div className="mobile-reader-sheet-head">
          <div className="min-w-0">
            <p className="kicker">Reader</p>
            <h3 id="reader-menu-title" className="mt-1">Pilihan</h3>
            <p className="mobile-reader-sheet-sub">
              {currentTitle}
              {isReadingOffline && <span className="reader-offline-tag"> · Offline</span>}
            </p>
          </div>
          <button type="button" onClick={() => setShowMobileMenu(false)} aria-label="Tutup pilihan chapter" className="icon-btn">
            <X aria-hidden="true" />
          </button>
        </div>

        <div className="mobile-reader-sheet-body">
          <button
            type="button"
            onClick={() => { toggleFullscreen(); setShowMobileMenu(false); }}
            className="mobile-reader-row"
          >
            {isFullscreen ? <Minimize aria-hidden="true" /> : <Maximize aria-hidden="true" />}
            <span>
              <span className="mobile-reader-row-label">{isFullscreen ? 'Keluar layar penuh' : 'Layar penuh'}</span>
              <span className="mobile-reader-row-meta">Penuhi layar bacaan.</span>
            </span>
          </button>

          <button
            type="button"
            onClick={() => { handleShareChapter(); setShowMobileMenu(false); }}
            className="mobile-reader-row"
          >
            <Share2 aria-hidden="true" />
            <span>
              <span className="mobile-reader-row-label">Bagikan chapter</span>
              <span className="mobile-reader-row-meta">Kirim link chapter ini ke WhatsApp atau aplikasi lain.</span>
            </span>
          </button>

          <button
            type="button"
            onClick={() => handleDownload({ closeSheetOnSuccess: true })}
            className="mobile-reader-row"
          >
            {downloadBusy ? (
              <Loader2 className="animate-spin" aria-hidden="true" />
            ) : !offlineDownloads ? (
              <Download aria-hidden="true" />
            ) : chapterQueued ? (
              <Clock aria-hidden="true" />
            ) : chapterFailed ? (
              <TriangleAlert aria-hidden="true" />
            ) : chapterSaved ? (
              <CheckCircle2 aria-hidden="true" />
            ) : (
              <Download aria-hidden="true" />
            )}
            <span>
              <span className="mobile-reader-row-label">{downloadRowLabel}</span>
              <span className="mobile-reader-row-meta">{downloadRowMeta}</span>
              {offlineDownloads && chapterDownloading && (
                <span
                  className="downloads-progress reader-download-progress"
                  role="progressbar"
                  aria-valuemin="0"
                  aria-valuemax="100"
                  aria-valuenow={chapterPercent}
                >
                  <span style={{ width: `${chapterPercent}%` }} />
                </span>
              )}
            </span>
          </button>

          <div className="mobile-reader-auto">
            <div className="mobile-reader-auto-head">
              <div className="min-w-0">
                <p>Scroll otomatis</p>
                <small>Ikuti bacaan tanpa perlu geser layar.</small>
              </div>
              <button
                type="button"
                onClick={() => { toggleAutoScroll(); setShowMobileMenu(false); }}
                aria-pressed={isAutoScrolling}
                className="mobile-reader-auto-btn"
              >
                {isAutoScrolling ? <Pause aria-hidden="true" /> : <Play aria-hidden="true" />}
                {isAutoScrolling ? 'Jeda' : 'Mulai'}
              </button>
            </div>

            <div className="mobile-reader-speed">
              <div className="mobile-reader-speed-head">
                <span>Kecepatan</span>
                <span>{AUTO_SCROLL_LABELS[autoScrollSpeedIndex]}</span>
              </div>
              <div className="mobile-reader-speed-grid" role="group" aria-label="Kecepatan scroll otomatis">
                {AUTO_SCROLL_LABELS.map((label, index) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() => selectAutoScrollSpeed(index)}
                    aria-pressed={autoScrollSpeedIndex === index}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </div>
      </div>

      <div
        ref={stageRef}
        className="reader-stage"
        onClick={() => {
          stopVideoFallback();
          if (isAutoScrolling) {
            setIsAutoScrolling(false);
            setShowNav(true);
            return;
          }
          if (window.innerWidth < 768) setShowNav(prev => !prev);
        }}
      >
        {loadedChapters.map((chapter, cIdx) => {
          return (
            <Fragment key={chapter.url}>
              <section className="reader-chapter chapter-container" data-chapter-url={chapter.url}>
                {cIdx > 0 && (
                  <div className="reader-chapter-sep">
                    <span aria-hidden="true" />
                    <div>
                      <p className="kicker">
                        Chapter baru
                        {chapter.source === 'offline' && <span className="reader-offline-tag"> · Offline</span>}
                      </p>
                      <h2>{chapter.title}</h2>
                    </div>
                    <span aria-hidden="true" />
                  </div>
                )}

                <div className="reader-pages">
                  {chapter.pages.map((imgUrl, i) => (
                    <ReaderPage
                      key={`${chapter.url}-${i}`}
                      src={imgUrl}
                      index={i}
                      size={chapter.sizes?.[i]}
                      tiles={chapter.tiles?.[i]}
                      eager={i === 0 || i === restoreRef.current?.page}
                      onSize={(width, height) => recordPageSize(chapter.url, i, width, height)}
                    />
                  ))}
                </div>
              </section>
            </Fragment>
          );
        })}
      </div>

      {gateNextChapter && (
        <section
          ref={gateRef}
          className={`reader-gate${gatePercent >= 100 && !nextLoadError ? ' is-ready' : ''}`}
          aria-label={`Batas ${gateChapterTitle}`}
          onClick={(event) => event.stopPropagation()}
        >
          <div className="reader-gate-inner">
            <p className="reader-gate-copy">
              {nextLoadError || (
                gatePercent >= 100 ? (
                  <>
                    Lepas untuk membuka{' '}
                    <strong>{gateFollowingLabel || 'chapter berikutnya'}</strong>.
                  </>
                ) : gateAtBottom ? (
                  <>
                    Tarik layar ke atas untuk membuka{' '}
                    <strong>{gateFollowingLabel || 'chapter berikutnya'}</strong>.
                    Lepas untuk membatalkan.
                  </>
                ) : (
                  <>
                    Terus gulir untuk membuka{' '}
                    <strong>{gateFollowingLabel || 'chapter berikutnya'}</strong>.
                  </>
                )
              )}
            </p>
            <div
              className="reader-gate-meter"
              role="progressbar"
              aria-label={`Progres membuka ${gateFollowingLabel || 'chapter berikutnya'}`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={gatePercent}
            >
              <span style={{ width: `${gatePercent}%` }} />
            </div>
            <p className={`reader-gate-status${nextLoadError ? ' is-error' : ''}`}>
              {nextLoadError ? (
                <TriangleAlert aria-hidden="true" />
              ) : loadingNext ? (
                <Loader2 className="animate-spin" aria-hidden="true" />
              ) : (
                <ChevronUp aria-hidden="true" />
              )}
              <span>
                {nextLoadError
                  ? 'Gagal memuat · tarik lagi untuk mencoba'
                  : loadingNext
                    ? `Membuka ${gateFollowingLabel || 'chapter berikutnya'}...`
                    : gatePercent >= 100
                      ? 'Lepas untuk membuka'
                      : gateAtBottom
                        ? gatePercent > 0
                          ? `${gatePercent}% · tarik layar ke atas`
                          : 'Tarik layar ke atas'
                        : 'Terus gulir'}
              </span>
            </p>
          </div>
        </section>
      )}

      {!gateNextChapter && (
        <div className="reader-footer">
          <div className="reader-end">
            <p className="kicker">Akhir chapter</p>
            <h2>{gateChapterTitle}</h2>
            <p className="reader-end-copy">
              Kamu sudah di chapter terakhir yang tersedia.
            </p>
            <div className="reader-end-actions">
              {gatePrevChapter && (
                <button
                  type="button"
                  onClick={() => handleNavigateChapter(gatePrevChapter)}
                  className="btn-secondary"
                >
                  <ChevronLeft aria-hidden="true" />
                  Sebelumnya
                </button>
              )}
              <button type="button" onClick={goBackToDetail} className="btn-primary">
                Selesai membaca
                <ArrowRight aria-hidden="true" />
              </button>
            </div>
          </div>
        </div>
      )}

      {downloadNote && (
        <p
          className={`reader-toast ${downloadNote.tone === 'error' ? 'is-error' : ''} ${downloadNote.tone === 'progress' ? 'is-progress' : ''}`}
          role="status"
        >
          {downloadNote.tone === 'progress' && <Loader2 className="animate-spin" aria-hidden="true" />}
          <span>{downloadNote.message}</span>
        </p>
      )}
    </main>
  );
}
