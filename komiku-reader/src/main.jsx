import React from 'react'
import ReactDOM from 'react-dom/client'
import { BrowserRouter } from 'react-router-dom'
import App from './App.jsx'
import { AuthProvider } from './lib/auth.jsx'
import { SyncProvider } from './lib/SyncProvider.jsx'
import { parseDeepLinkRoute } from './lib/deepLink.js'
import { HOME_CACHE_KEY } from './lib/homeCache.js'
import './index.css'
import './HomeMobile.css'
import './Auth.css'
import './Catalog.css'

// Intercept all fetches to inject parental filters (age and blocked genres) to the server
const originalFetch = window.fetch;
window.fetch = async function (resource, options = {}) {
  const urlString = typeof resource === 'string' ? resource : (resource instanceof URL ? resource.toString() : '');
  
  if (urlString.startsWith('/api/') || urlString.includes('/api/')) {
    const age = localStorage.getItem('komiku_user_age') || '99';
    const blocked = localStorage.getItem('hidden_genres') || '["harem","ecchi","adult","smut","doujinshi","gore","yaoi","yuri","hentai","mature"]';
    const retention = localStorage.getItem('toonamora_download_retention_days') || '0';
    
    options.headers = {
      ...options.headers,
      'X-User-Age': age,
      'X-Blocked-Genres': blocked,
      'X-Download-Retention-Days': retention
    };
  }
  return originalFetch(resource, options);
};

// Clear dynamically cached blocked slugs when parental controls (age or blocked genres) are updated
const originalSetItem = localStorage.setItem;
localStorage.setItem = function (key, value) {
  if (key === 'komiku_user_age' || key === 'hidden_genres') {
    try {
      localStorage.removeItem('local_blocked_slugs');
      // Filter berubah: section yang tersimpan mungkin memuat judul yang kini
      // diblokir, jadi mulai dari fetch baru pada pembukaan berikutnya.
      localStorage.removeItem(HOME_CACHE_KEY);
    } catch (e) {}
  }
  originalSetItem.apply(this, arguments);
};

// The upstream genre feed now marks explicit CGBUM tags as sensitive. Hide
// them once for readers who already answered the age gate, then leave the
// choice to the settings page.
const GENRE_FILTER_MIGRATION = 'sensitive-genres-v1';
async function migrateSensitiveGenres() {
  if (localStorage.getItem('genre_filter_migration') === GENRE_FILTER_MIGRATION) return;
  try {
    const response = await fetch('/api/genres');
    if (!response.ok) return;
    const data = await response.json();
    const sensitive = (data.genres || [])
      .filter((genre) => genre.sensitive === true)
      .map((genre) => genre.slug)
      .filter(Boolean);
    if (!sensitive.length) return;
    let blocked = [];
    try {
      const stored = JSON.parse(localStorage.getItem('hidden_genres') || '[]');
      if (Array.isArray(stored)) blocked = stored;
    } catch (e) {}
    localStorage.setItem('hidden_genres', JSON.stringify([...new Set([...blocked, ...sensitive])]));
    localStorage.setItem('genre_filter_migration', GENRE_FILTER_MIGRATION);
    window.dispatchEvent(new Event('toonamora:genres-changed'));
    window.dispatchEvent(new Event('toonamora:settings'));
  } catch (e) {}
}
// The genre endpoint is gated until the catalog is installed, so wait for the
// catalog gate to announce readiness before migrating.
let genreMigrationStarted = false;
function runGenreMigration() {
  if (genreMigrationStarted) return;
  genreMigrationStarted = true;
  migrateSensitiveGenres();
}
window.addEventListener('toonamora:catalog-ready', runGenreMigration);

// Android keeps the WebView clear of the system bars and paints the strip with
// this colour. Follow the in-app theme so dark/paper stay consistent.
const nativeShell = Boolean(window.ToonAmoraNative);
if (nativeShell) document.documentElement.classList.add('native-shell');
const syncNativeChrome = () => {
  const bridge = window.ToonAmoraNative;
  if (!bridge || typeof bridge.setChromeColor !== 'function') return;
  const color = document.documentElement.classList.contains('light') ? '#ffffff' : '#0d0d0f';
  try {
    bridge.setChromeColor(color);
  } catch (e) {}
};
syncNativeChrome();
new MutationObserver(syncNativeChrome).observe(document.documentElement, {
  attributes: true,
  attributeFilter: ['class'],
});

// Links shared from WhatsApp (or any app) arrive through the Android bridge.
// The route handler lives in App; keep the link queued until React is ready so
// a cold start never loses it.
let pendingDeepLinkRoute = null;
window.__toonamoraDeepLink = (raw) => {
  const route = parseDeepLinkRoute(raw);
  if (!route) return false;
  if (window.__toonamoraNavigate) {
    window.__toonamoraNavigate(route);
  } else {
    pendingDeepLinkRoute = route;
  }
  return true;
};
window.__toonamoraTakeDeepLink = () => {
  const route = pendingDeepLinkRoute;
  pendingDeepLinkRoute = null;
  return route;
};
const nativeBridge = window.ToonAmoraNative;
if (nativeBridge && typeof nativeBridge.ready === 'function') {
  try {
    nativeBridge.ready();
  } catch (e) {}
}

ReactDOM.createRoot(document.getElementById('root')).render(
  <React.StrictMode>
    <BrowserRouter>
      <AuthProvider>
        <SyncProvider>
          <App />
        </SyncProvider>
      </AuthProvider>
    </BrowserRouter>
  </React.StrictMode>,
)
