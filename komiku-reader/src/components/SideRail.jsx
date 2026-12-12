import { Link, useLocation } from 'react-router-dom';
import {
  Bookmark,
  Download,
  House,
  LibraryBig,
  Search,
  Settings,
} from 'lucide-react';
import RailDiamond from './RailDiamond';
import RailOriginIcon from './RailOriginIcon';
import { supportsOfflineDownloads } from '../lib/mobileApp';

const PRIMARY = [
  { to: '/', label: 'Beranda', icon: House, exact: true },
  { to: '/cari', label: 'Cari', icon: Search },
  { to: '/bookmark', label: 'Koleksi', icon: Bookmark },
  { to: '/unduhan', label: 'Unduhan', icon: Download },
  { to: '/?mobile_view=settings', label: 'Pengaturan', icon: Settings, mobileView: 'settings' },
];

const EXPLORE = [
  { to: '/pustaka', label: 'Pustaka', icon: LibraryBig },
  { to: '/pustaka?tipe=manga', label: 'Manga', type: 'manga', flag: 'manga' },
  { to: '/pustaka?tipe=manhwa', label: 'Manhwa', type: 'manhwa', flag: 'manhwa' },
  { to: '/pustaka?tipe=manhua', label: 'Manhua', type: 'manhua', flag: 'manhua' },
];

export default function SideRail() {
  const location = useLocation();
  const params = new URLSearchParams(location.search);
  const activeType = params.get('tipe');
  const mobileView = params.get('mobile_view');
  const primaryItems = PRIMARY.filter(
    (item) => item.to !== '/unduhan' || supportsOfflineDownloads(),
  );

  const isActive = (item) => {
    if (item.mobileView) {
      return location.pathname === '/' && mobileView === item.mobileView;
    }
    if (item.type) {
      return location.pathname === '/pustaka' && activeType === item.type;
    }
    if (item.to === '/pustaka') {
      return location.pathname === '/pustaka' && !activeType;
    }
    if (item.to === '/bookmark') {
      return location.pathname === '/bookmark' || mobileView === 'bookmark' || mobileView === 'history';
    }
    if (item.exact) return location.pathname === item.to && !mobileView;
    return location.pathname.startsWith(item.to);
  };

  return (
    <aside className="side-rail" aria-label="Navigasi utama">
      <p className="rail-label">Menu</p>
      <nav className="rail-group" aria-label="Menu">
        {primaryItems.map((item) => {
          const Icon = item.icon;
          const active = isActive(item);
          return (
            <Link
              key={item.label}
              to={item.to}
              className={`rail-link ${active ? 'is-active' : ''}`}
              aria-current={active ? 'page' : undefined}
              aria-label={item.label}
              data-label={item.label}
            >
              <span className="rail-icon" aria-hidden="true">
                <RailDiamond />
                <Icon />
              </span>
              <span>{item.label}</span>
            </Link>
          );
        })}
      </nav>

      <p className="rail-label">Jelajahi</p>
      <nav className="rail-group" aria-label="Jelajahi">
        {EXPLORE.map((item) => {
          const Icon = item.icon;
          const active = isActive(item);
          return (
            <Link
              key={item.label}
              to={item.to}
              className={`rail-link ${active ? 'is-active' : ''}`}
              aria-current={active ? 'page' : undefined}
              aria-label={item.label}
              data-label={item.label}
            >
              <span className="rail-icon" aria-hidden="true">
                {item.flag ? (
                  <RailOriginIcon type={item.flag} />
                ) : (
                  <>
                    <RailDiamond />
                    <Icon />
                  </>
                )}
              </span>
              <span>{item.label}</span>
            </Link>
          );
        })}
      </nav>

      <div className="rail-foot">
        <p className="rail-foot-label">Katalog</p>
        <p>Komiku, Wurmz, CGBUM</p>
      </div>
    </aside>
  );
}
