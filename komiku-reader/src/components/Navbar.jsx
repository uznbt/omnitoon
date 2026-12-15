import { Link, useNavigate, useLocation } from 'react-router-dom';
import { useState, useEffect, useRef } from 'react';
import { ArrowRight, Bookmark, LibraryBig, PanelLeftClose, PanelLeftOpen, Search, Settings, Moon, Sun, UserRound, X } from 'lucide-react';
import BrandMark from './BrandMark';
import DiamondAvatar from './DiamondAvatar';
import RailDiamond from './RailDiamond';
import RailOriginIcon from './RailOriginIcon';
import { useAuth } from '../lib/auth';
import { isTunnelCommand, tunnelPassphrase, tunnelPlatform, tunnelResultNote, unlockTunnel } from '../lib/tunnel';

const DEFAULT_INACTIVE = ['harem', 'ecchi', 'adult', 'smut', 'doujinshi', 'gore', 'yaoi', 'yuri', 'hentai', 'mature'];

const NAV_LINKS = [
  { to: '/pustaka', label: 'Pustaka', match: 'pustaka' },
  { to: '/pustaka?tipe=manga', label: 'Manga', type: 'manga', flag: 'manga' },
  { to: '/pustaka?tipe=manhwa', label: 'Manhwa', type: 'manhwa', flag: 'manhwa' },
  { to: '/pustaka?tipe=manhua', label: 'Manhua', type: 'manhua', flag: 'manhua' },
];

export default function Navbar({ railCollapsed = false, onToggleRail }) {
  const navigate = useNavigate();
  const location = useLocation();
  const { user, initial } = useAuth();
  const activeType = new URLSearchParams(location.search).get('tipe');
  const [searchQuery, setSearchQuery] = useState('');
  const [showRules, setShowRules] = useState(false);
  const [showSearchBox, setShowSearchBox] = useState(false);
  const [isLightMode, setIsLightMode] = useState(false);
  const [keyNote, setKeyNote] = useState(null);
  const [unlocking, setUnlocking] = useState(false);
  const menuRef = useRef(null);
  const searchRef = useRef(null);

  const [allGenresList, setAllGenresList] = useState([
    { name: 'Action', slug: 'action' },
    { name: 'Adventure', slug: 'adventure' },
    { name: 'Comedy', slug: 'comedy' },
    { name: 'Drama', slug: 'drama' },
    { name: 'Fantasy', slug: 'fantasy' },
    { name: 'Historical', slug: 'historical' },
    { name: 'Horror', slug: 'horror' },
    { name: 'Martial Arts', slug: 'martial-arts' },
    { name: 'Mystery', slug: 'mystery' },
    { name: 'Psychological', slug: 'psychological' },
    { name: 'Romance', slug: 'romance' },
    { name: 'School Life', slug: 'school-life' },
    { name: 'Sci-Fi', slug: 'sci-fi' },
    { name: 'Slice of Life', slug: 'slice-of-life' },
    { name: 'Supernatural', slug: 'supernatural' },
    { name: 'Tragedy', slug: 'tragedy' },
    { name: 'Isekai', slug: 'isekai' },
    { name: 'Magic', slug: 'magic' },
    { name: 'Sports', slug: 'sports' },
  ]);

  const [inactiveGenres, setInactiveGenres] = useState([]);
  const [age, setAge] = useState(18);

  useEffect(() => {
    fetch('/api/genres')
      .then(res => res.json())
      .then(data => {
        if (data && data.genres) setAllGenresList(data.genres);
      })
      .catch(err => console.error('Error fetching genres:', err));

    const savedTheme = localStorage.getItem('komiku-theme');
    if (savedTheme === 'light') {
      setIsLightMode(true);
      document.documentElement.classList.add('light');
      document.documentElement.style.colorScheme = 'light';
    }

    const stored = localStorage.getItem('hidden_genres');
    if (stored) {
      setInactiveGenres(JSON.parse(stored));
    } else {
      setInactiveGenres(DEFAULT_INACTIVE);
      localStorage.setItem('hidden_genres', JSON.stringify(DEFAULT_INACTIVE));
    }

    const savedAge = parseInt(localStorage.getItem('komiku_user_age') || '18');
    setAge(savedAge);

    const handleClickOutside = (event) => {
      if (menuRef.current && !menuRef.current.contains(event.target)) setShowRules(false);
      if (searchRef.current && !searchRef.current.contains(event.target)) setShowSearchBox(false);
    };

    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  // Preferensi bisa berubah dari halaman akun atau sinkronisasi latar.
  // Segarkan kontrol di navbar tanpa perlu reload.
  useEffect(() => {
    const refreshPreferences = () => {
      setIsLightMode(localStorage.getItem('komiku-theme') === 'light');
      try {
        const stored = JSON.parse(localStorage.getItem('hidden_genres') || '[]');
        if (Array.isArray(stored)) setInactiveGenres(stored);
      } catch {
        /* biarkan nilai sebelumnya */
      }
      const savedAge = parseInt(localStorage.getItem('komiku_user_age') || '18', 10);
      if (!Number.isNaN(savedAge)) setAge(savedAge);
    };
    window.addEventListener('omnitoon:settings', refreshPreferences);
    return () => window.removeEventListener('omnitoon:settings', refreshPreferences);
  }, []);

  const toggleTheme = () => {
    setIsLightMode(prev => {
      const next = !prev;
      document.documentElement.classList.toggle('light', next);
      localStorage.setItem('komiku-theme', next ? 'light' : 'dark');
      window.dispatchEvent(new Event('omnitoon:settings'));
      document.documentElement.style.colorScheme = next ? 'light' : 'dark';
      const meta = document.querySelector('meta[name="theme-color"]');
      if (meta) meta.setAttribute('content', next ? '#ffffff' : '#0d0d0f');
      return next;
    });
  };

  const handleSearch = async (e) => {
    e.preventDefault();
    const value = searchQuery.trim();
    if (!value) return;
    if (isTunnelCommand(value)) {
      setSearchQuery('');
      setShowSearchBox(false);
      setKeyNote(null);
      if (tunnelPlatform() === 'web' || unlocking) return;
      const passphrase = tunnelPassphrase(value);
      // A bare `kunci` stays silent; a wrong passphrase gets a short note
      // from the desktop bridge so the case-sensitive key is clear.
      if (!passphrase) return;
      setUnlocking(true);
      const result = await unlockTunnel(passphrase);
      setUnlocking(false);
      const note = tunnelResultNote(result);
      if (note) setKeyNote(note);
      return;
    }
    navigate(`/cari?q=${encodeURIComponent(value)}`);
    setShowSearchBox(false);
  };

  const toggleGenre = (slug) => {
    setInactiveGenres(prev =>
      prev.includes(slug) ? prev.filter(g => g !== slug) : [...prev, slug]
    );
  };

  useEffect(() => {
    if (!keyNote || unlocking) return;
    const timer = setTimeout(() => setKeyNote(null), 8000);
    return () => clearTimeout(timer);
  }, [keyNote, unlocking]);

  const saveRules = () => {
    const ageNum = parseInt(age);
    if (ageNum && ageNum >= 5 && ageNum <= 100) {
      localStorage.setItem('komiku_user_age', ageNum.toString());
    }

    if (ageNum < 18) {
      const strictFilter = ['harem', 'ecchi', 'adult', 'smut', 'doujinshi', 'gore', 'yaoi', 'yuri', 'mature', 'seinen', 'hentai'];
      const union = Array.from(new Set([...inactiveGenres, ...strictFilter]));
      localStorage.setItem('hidden_genres', JSON.stringify(union));
    } else {
      localStorage.setItem('hidden_genres', JSON.stringify(inactiveGenres));
    }

    setShowRules(false);
    window.location.reload();
  };

  if (location.pathname.startsWith('/read') || location.pathname.startsWith('/local')) {
    return null;
  }

  return (
    <nav
      className="app-nav fixed top-0 left-0 right-0 z-50 w-full border-b px-4 py-2 md:px-6 md:py-2.5"
      data-tauri-drag-region
    >
      <div
        className="mx-auto flex w-full max-w-[1400px] items-center justify-between gap-4 lg:grid lg:grid-cols-[1fr_minmax(0,320px)_1fr] xl:grid-cols-[1fr_minmax(0,440px)_1fr]"
        data-tauri-drag-region
      >
        <div className="nav-brand-group flex min-w-0 items-center gap-2 md:gap-2.5">
          <Link to="/" className="brand flex-shrink-0" aria-label="Omnitoon, ke beranda">
            <span className="brand-name">
              <BrandMark className="brand-o" />mni<span>toon</span>
            </span>
          </Link>
          <button
            type="button"
            className="nav-rail-toggle"
            onClick={onToggleRail}
            aria-label={railCollapsed ? 'Buka menu samping' : 'Ciutkan menu samping'}
            aria-expanded={!railCollapsed}
            title={railCollapsed ? 'Buka menu' : 'Ciutkan menu'}
          >
            {railCollapsed
              ? <PanelLeftOpen aria-hidden="true" />
              : <PanelLeftClose aria-hidden="true" />}
          </button>
        </div>

        <form onSubmit={handleSearch} className="search-shell nav-search-desktop w-full" role="search">
          <Search className="h-4 w-4 flex-shrink-0 text-slate-500" aria-hidden="true" />
          <input
            id="search-input-desktop"
            type="text"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="Cari judul..."
            aria-label="Cari judul manga"
            required
          />
          <button type="submit" className="flex h-8 w-7 flex-shrink-0 items-center justify-center text-slate-500 transition-colors hover:text-slate-100" aria-label="Cari">
            <ArrowRight className="h-4 w-4" />
          </button>
        </form>

        <div className="hidden items-center justify-end gap-3 md:flex lg:justify-self-end">
          <div className="nav-links flex items-center gap-3">
            {NAV_LINKS.map(link => {
              const active = link.type
                ? activeType === link.type
                : link.match === 'pustaka' && location.pathname === '/pustaka' && !activeType;
              return (
                <Link
                  key={link.label}
                  to={link.to}
                  aria-current={active ? 'page' : undefined}
                  aria-label={link.label}
                  title={link.label}
                  className={`nav-mark-btn ${active ? 'is-active' : ''}`}
                >
                  {link.flag ? (
                    <RailOriginIcon type={link.flag} />
                  ) : (
                    <span className="nav-mark" aria-hidden="true">
                      <RailDiamond />
                      <LibraryBig />
                    </span>
                  )}
                </Link>
              );
            })}
          </div>

          <div className="relative hidden items-center lg:hidden md:flex" ref={searchRef}>
            <button
              id="search-toggle-btn"
              type="button"
              onClick={() => setShowSearchBox(prev => !prev)}
              className={`icon-btn ${showSearchBox ? 'is-active' : ''}`}
              aria-label="Cari manga"
              aria-expanded={showSearchBox}
            >
              <Search className="h-4 w-4" />
            </button>
            {showSearchBox && (
              <div className="nav-pop absolute right-0 top-full z-50 mt-3 w-[340px]">
                <form onSubmit={(e) => { handleSearch(e); setShowSearchBox(false); }} className="search-shell" role="search">
                  <Search className="h-4 w-4 flex-shrink-0 text-slate-500" aria-hidden="true" />
                  <input
                    id="search-input-tablet"
                    type="text"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="Cari judul..."
                    aria-label="Cari judul manga"
                    autoFocus
                    required
                  />
                  <button type="submit" className="flex h-8 w-7 flex-shrink-0 items-center justify-center text-slate-500 hover:text-slate-100" aria-label="Cari">
                    <ArrowRight className="h-4 w-4" />
                  </button>
                </form>
              </div>
            )}
          </div>

          <Link to="/bookmark" className="icon-btn nav-bookmark" aria-label="Bookmark" title="Bookmark">
            <Bookmark className="h-4 w-4" />
          </Link>

          <Link
            to={user ? '/akun' : '/masuk'}
            className="icon-btn"
            aria-label={user ? 'Akun' : 'Masuk'}
            title={user ? 'Akun' : 'Masuk'}
          >
            {user
              ? <DiamondAvatar className="nav-avatar" tone="solid">{initial}</DiamondAvatar>
              : <UserRound className="h-4 w-4" />}
          </Link>

          <button onClick={toggleTheme} className="icon-btn" title="Ganti tema" aria-label="Ganti tema">
            {isLightMode ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </button>

          <div className="relative flex items-center" ref={menuRef}>
            <button
              onClick={() => setShowRules(prev => !prev)}
              className={`icon-btn ${showRules ? 'is-active' : ''}`}
              title="Pengaturan umur dan genre"
              aria-label="Pengaturan umur dan genre"
              aria-expanded={showRules}
            >
              <Settings className="h-4 w-4" />
            </button>

            {showRules && (
              <div className="nav-pop absolute right-0 top-full z-50 mt-3 w-[340px]">
                <div className="nav-pop-head">
                  <div>
                    <p className="kicker">Preferensi</p>
                    <h3>Umur & filter</h3>
                  </div>
                  <button type="button" onClick={() => setShowRules(false)} className="nav-pop-close" aria-label="Tutup pengaturan">
                    <X aria-hidden="true" />
                  </button>
                </div>

                <div className="nav-pop-section">
                  <div className="flex items-center justify-between gap-3">
                    <label htmlFor="nav-age-input" className="text-xs font-bold text-slate-300">Umur Anda</label>
                    <div className="flex items-center gap-2">
                      <input
                        id="nav-age-input"
                        type="number"
                        value={age}
                        onChange={(e) => {
                          const val = e.target.value;
                          if (val === '') setAge('');
                          else {
                            const parsed = parseInt(val);
                            if (!isNaN(parsed)) setAge(parsed);
                          }
                        }}
                        onBlur={() => {
                          const val = parseInt(age);
                          if (isNaN(val) || val < 5) setAge(5);
                          else if (val > 100) setAge(100);
                          else setAge(val);
                        }}
                        className="nav-age-input"
                      />
                      <span className="text-[11px] text-slate-500">tahun</span>
                    </div>
                  </div>
                  <p className="nav-pop-help">Filter genre menyesuaikan umur. Di bawah 18 tahun, genre sensitif otomatis disembunyikan.</p>
                </div>

                <div className="nav-pop-list">
                  {allGenresList.map(g => {
                    const isActive = !inactiveGenres.includes(g.slug);
                    return (
                      <button
                        key={g.slug}
                        type="button"
                        aria-pressed={isActive}
                        onClick={() => toggleGenre(g.slug)}
                        className="nav-pop-row"
                      >
                        <span className={`text-xs font-semibold ${isActive ? 'text-slate-200' : 'text-slate-500 line-through'}`}>{g.name}</span>
                        <span
                          className="settings-switch"
                          aria-hidden="true"
                          style={{
                            background: isActive ? 'var(--ui-accent)' : 'transparent',
                            borderColor: isActive ? 'var(--ui-accent)' : 'var(--ui-line)',
                          }}
                        >
                          <span style={{ transform: isActive ? 'translateX(0.95rem)' : 'none', background: isActive ? 'var(--ui-accent-ink)' : 'var(--ui-text)' }} />
                        </span>
                      </button>
                    );
                  })}
                </div>

                <div className="nav-pop-foot">
                  <button type="button" onClick={saveRules} className="btn-primary w-full">
                    Terapkan perubahan
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center gap-2 md:hidden">
          <button onClick={toggleTheme} className="icon-btn" title="Ganti tema" aria-label="Ganti tema">
            {isLightMode ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </button>
          <Link to="/cari" className="icon-btn" aria-label="Cari komik">
            <Search className="h-4 w-4" />
          </Link>
          <Link to="/?mobile_view=settings" className="icon-btn" aria-label="Pengaturan" title="Pengaturan">
            <Settings className="h-4 w-4" />
          </Link>
        </div>
      </div>
      {keyNote && (
        <div className={`tunnel-note is-${keyNote.tone}`} role="status">
          {keyNote.text}
        </div>
      )}
    </nav>
  );
}
