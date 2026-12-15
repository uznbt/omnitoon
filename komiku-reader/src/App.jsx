import { Routes, Route, useLocation, useNavigate, Link } from 'react-router-dom';
import { createContext, lazy, Suspense, useEffect, useLayoutEffect, useState } from 'react';
import Navbar from './components/Navbar';
import BrandMark from './components/BrandMark';
import MobileNav from './components/MobileNav';
import SideRail from './components/SideRail';
import NotificationCenter from './components/NotificationCenter';
import WindowControls from './components/WindowControls';
import { isLocalServer, isNativeShell } from './lib/mobileApp';
import { readHomeCache } from './lib/homeCache';

import AgeGate from './components/AgeGate';
import ReaderLoadingSkeleton from './components/ReaderLoadingSkeleton';
import AuthLoadingSkeleton from './components/auth/AuthLoadingSkeleton';

// Lazy load pages agar tidak berat di HP saat pertama kali buka
const Home = lazy(() => import('./pages/Home'));
const Pustaka = lazy(() => import('./pages/Pustaka'));
const MangaDetail = lazy(() => import('./pages/MangaDetail'));
const Reader = lazy(() => import('./pages/Reader'));
const NotFound = lazy(() => import('./pages/NotFound'));
const Bookmark = lazy(() => import('./pages/Bookmark'));
const SearchMobile = lazy(() => import('./pages/SearchMobile'));
const Downloads = lazy(() => import('./pages/Downloads'));
const DownloadApp = lazy(() => import('./pages/DownloadApp'));
const Login = lazy(() => import('./pages/Login'));
const Signup = lazy(() => import('./pages/Signup'));
const Account = lazy(() => import('./pages/Account'));

const PageLoader = () => (
  <main className="page-skeleton" aria-busy="true">
    <span className="sr-only">Memuat halaman</span>
    <div aria-hidden="true">
      <div className="page-skeleton-hero skeleton-shimmer" />
      <div className="page-skeleton-section">
        <div className="page-skeleton-head">
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
        </div>
        <div className="page-skeleton-grid">
          {Array.from({ length: 6 }, (_, index) => (
            <div className="page-skeleton-card" key={index}>
              <div className="page-skeleton-cover skeleton-shimmer" />
              <span className="skeleton-shimmer" />
              <span className="skeleton-shimmer" />
            </div>
          ))}
        </div>
      </div>
    </div>
  </main>
);

// Rail state lives here so expanding or collapsing it never re-renders the
// route tree (Home carries hundreds of cards).
function RailChrome() {
  const [railCollapsed, setRailCollapsed] = useState(() => {
    try {
      return localStorage.getItem('omnitoon_rail_collapsed_v2') === '1';
    } catch {
      return false;
    }
  });

  useLayoutEffect(() => {
    document.documentElement.classList.toggle('rail-collapsed', railCollapsed);
    try {
      localStorage.setItem('omnitoon_rail_collapsed_v2', railCollapsed ? '1' : '0');
    } catch {
      /* localStorage can be unavailable; the rail still works for this session. */
    }
  }, [railCollapsed]);

  return (
    <>
      <SideRail />
      <Navbar
        railCollapsed={railCollapsed}
        onToggleRail={() => setRailCollapsed((value) => !value)}
      />
    </>
  );
}

function SiteFooter() {
  const native = isNativeShell();
  const local = isLocalServer();

  return (
    <footer className="site-footer">
      <div className="site-footer-inner">
        <div>
          <p className="footer-word"><BrandMark className="brand-o" />mni<span>toon</span></p>
          <p className="footer-note">
            Rak baca manga, manhwa, dan manhua berbahasa Indonesia. Katalog dikumpulkan dari sumber publik; hak cipta tetap milik penerbit dan kreatornya.
          </p>
        </div>
        <div>
          <nav className="footer-links" aria-label="Tautan footer">
            <Link to="/pustaka">Pustaka</Link>
            <Link to="/cari">Cari</Link>
            <Link to="/bookmark">Koleksi</Link>
            {!native && local && <Link to="/download">Aplikasi Android</Link>}
            <Link to="/akun">Akun</Link>
            <Link to="/?mobile_view=settings">Pengaturan</Link>
          </nav>
        </div>
      </div>
    </footer>
  );
}

// Scroll to top on every page navigation. The reader owns its own scroll
// position so reopening a downloaded chapter can restore the saved page
// before the first paint instead of being jumped to the top.
function ScrollToTop() {
  const { pathname } = useLocation();
  useEffect(() => {
    if (pathname.startsWith('/read/')) return;
    window.scrollTo({ top: 0, left: 0, behavior: 'instant' });
  }, [pathname]);
  return null;
}

// Global keyboard shortcuts
function GlobalShortcuts() {
  const navigate = useNavigate();
  const location = useLocation();

  useEffect(() => {
    const handleKeyDown = (e) => {
      // Cek apakah shortcut pencarian ditekan: '/' atau 'Ctrl+F' / 'Cmd+F'
      const isSearchShortcut = e.key === '/' || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f');

      if (isSearchShortcut && !location.pathname.startsWith('/read')) {
        e.preventDefault();
        if (window.innerWidth >= 1024) {
          const desktopInput = document.getElementById('search-input-desktop');
          if (desktopInput) {
            desktopInput.focus();
            desktopInput.select();
          }
        } else if (window.innerWidth >= 768) {
          const searchBtn = document.getElementById('search-toggle-btn');
          if (searchBtn) {
            searchBtn.click();
            setTimeout(() => {
              const tabletInput = document.getElementById('search-input-tablet');
              if (tabletInput) {
                tabletInput.focus();
                tabletInput.select();
              }
            }, 50);
          }
        } else {
          navigate('/cari');
        }
        return;
      }

      // Jangan trigger shortcut lain jika user sedang mengetik di input/textarea
      if (['INPUT', 'TEXTAREA'].includes(document.activeElement?.tagName)) {
        if (e.key === 'Escape') {
          document.activeElement.blur();
        }
        return;
      }

      // ESC: Kembali
      if (e.key === 'Escape') {
        if (location.pathname !== '/') {
          navigate(-1);
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [navigate, location]);

  return null;
}

export const MangaCacheContext = createContext(null);

function DeepLinkBridge() {
  const navigate = useNavigate();

  useEffect(() => {
    window.__omnitoonNavigate = (route) => navigate(route, { replace: true });
    const pending = window.__omnitoonTakeDeepLink?.();
    if (pending) navigate(pending, { replace: true });
    return () => {
      delete window.__omnitoonNavigate;
    };
  }, [navigate]);

  return null;
}

export default function App() {
  const location = useLocation();
  const isReaderPage = location.pathname.startsWith('/read/');
  const isDownloadPage = location.pathname === '/download';
  const isAuthPage = location.pathname === '/masuk' || location.pathname === '/daftar';
  const isBarePage = isReaderPage || isDownloadPage || isAuthPage;
  const readerSlug = isReaderPage
    ? decodeURIComponent(location.pathname.split('/')[2] || '')
    : '';

  const [homeCache, setHomeCache] = useState(() => readHomeCache());
  const [detailCache, setDetailCache] = useState({});

  const pageFallback = isReaderPage
    ? <ReaderLoadingSkeleton slug={readerSlug} />
    : isAuthPage
      ? <AuthLoadingSkeleton />
      : <PageLoader />;

  return (
    <MangaCacheContext.Provider value={{ homeCache, setHomeCache, detailCache, setDetailCache }}>
      <div className={`app ${isBarePage ? 'p-0' : 'desktop-shell pt-[61px] md:pt-[65px] pb-[calc(4.5rem+env(safe-area-inset-bottom))] md:pb-0'}`}>
        <WindowControls />
        {!isDownloadPage && !isAuthPage && <AgeGate />}
        <ScrollToTop />
        <DeepLinkBridge />
        <GlobalShortcuts />
        {!isBarePage && <RailChrome />}
        <Suspense fallback={pageFallback}>
          <Routes>
            <Route path="/" element={<Home />} />
            <Route path="/pustaka" element={<Pustaka />} />
            <Route path="/bookmark" element={<Bookmark />} />
            <Route path="/masuk" element={<Login />} />
            <Route path="/daftar" element={<Signup />} />
            <Route path="/akun" element={<Account />} />
            <Route path="/cari" element={<SearchMobile />} />
            <Route path="/unduhan" element={<Downloads />} />
            <Route path="/download" element={<DownloadApp />} />
            <Route path="/manga/:slug" element={<MangaDetail />} />
            <Route path="/read/:slug/:chapterUrl" element={<Reader />} />
            <Route path="*" element={<NotFound />} />
          </Routes>
        </Suspense>
        {!isBarePage && <SiteFooter />}
        {!isBarePage && <MobileNav />}
        <NotificationCenter />
      </div>
    </MangaCacheContext.Provider>
  )
}
