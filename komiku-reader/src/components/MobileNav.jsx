import { Link, useLocation } from 'react-router-dom';
import { Bookmark, Download, House, Search } from 'lucide-react';

const NAV_ITEMS = [
  { to: '/', label: 'Beranda', icon: House, match: 'home' },
  { to: '/cari', label: 'Cari', icon: Search, match: 'cari' },
  { to: '/?mobile_view=bookmark', label: 'Koleksi', icon: Bookmark, match: 'koleksi' },
  { to: '/unduhan', label: 'Unduhan', icon: Download, match: 'unduhan' },
];

export default function MobileNav() {
  const location = useLocation();

  if (location.pathname.startsWith('/read') || location.pathname.startsWith('/local')) {
    return null;
  }

  const mobileView = new URLSearchParams(location.search).get('mobile_view');
  const activeMatch = location.pathname === '/unduhan'
    ? 'unduhan'
    : location.pathname === '/bookmark' || mobileView === 'bookmark' || mobileView === 'history'
      ? 'koleksi'
      : location.pathname === '/cari'
        ? 'cari'
        : (location.pathname === '/' || location.pathname === '/pustaka') && mobileView !== 'settings'
          ? 'home'
          : '';

  return (
    <nav className="mobile-nav md:hidden" aria-label="Navigasi utama">
      {NAV_ITEMS.map(({ to, label, icon: Icon, match }) => {
        const active = activeMatch === match;
        return (
          <Link
            key={label}
            to={to}
            aria-current={active ? 'page' : undefined}
            aria-label={label}
            className={`mobile-nav-link ${active ? 'is-active' : ''}`}
          >
            <span className="mobile-nav-icon">
              <Icon strokeWidth={active ? 2.3 : 1.7} aria-hidden="true" />
            </span>
            <span className="mobile-nav-label">{label}</span>
          </Link>
        );
      })}
    </nav>
  );
}
