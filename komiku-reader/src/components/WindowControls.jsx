import { useEffect, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isDesktopShell } from '../lib/mobileApp';

const RESIZE_EDGES = [
  { direction: 'North', edge: 'n' },
  { direction: 'South', edge: 's' },
  { direction: 'East', edge: 'e' },
  { direction: 'West', edge: 'w' },
  { direction: 'NorthEast', edge: 'ne' },
  { direction: 'NorthWest', edge: 'nw' },
  { direction: 'SouthEast', edge: 'se' },
  { direction: 'SouthWest', edge: 'sw' },
];

/**
 * Caption buttons for the frameless Windows/Linux window. The native title
 * bar is removed in the Tauri setup hook, so these buttons are the only way
 * to minimize, maximize, or close the app. macOS keeps its native traffic
 * lights and never mounts this component.
 */
export default function WindowControls() {
  const [active, setActive] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const windowRef = useRef(null);
  const syncTimer = useRef(0);

  useEffect(() => {
    if (!isDesktopShell()) return undefined;

    let alive = true;
    let unlisten = null;
    const appWindow = getCurrentWindow();
    windowRef.current = appWindow;

    const syncMaximized = async () => {
      try {
        const value = await appWindow.isMaximized();
        if (alive) setMaximized(value);
      } catch {
        /* A build without the window capability keeps the native chrome. */
      }
    };

    const boot = async () => {
      try {
        if (await appWindow.isDecorated()) return;
        if (!alive) return;
        document.documentElement.classList.add('window-frameless');
        setActive(true);
        await syncMaximized();
      } catch {
        /* Not a Tauri window, or the command is not allowed. */
      }
    };
    boot();

    appWindow.onResized(() => {
      if (!alive) return;
      window.clearTimeout(syncTimer.current);
      syncTimer.current = window.setTimeout(syncMaximized, 90);
    }).then((fn) => {
      if (alive) unlisten = fn;
      else fn();
    }).catch(() => {});

    return () => {
      alive = false;
      window.clearTimeout(syncTimer.current);
      if (unlisten) unlisten();
      document.documentElement.classList.remove('window-frameless');
      windowRef.current = null;
    };
  }, []);

  if (!active) return null;

  const run = async (action) => {
    const appWindow = windowRef.current;
    if (!appWindow) return;
    try {
      if (action === 'minimize') {
        await appWindow.minimize();
      } else if (action === 'close') {
        await appWindow.close();
      } else {
        await appWindow.toggleMaximize();
        setMaximized(await appWindow.isMaximized());
      }
    } catch (error) {
      console.error('Kontrol jendela gagal:', error);
    }
  };

  return (
    <>
      <div className="window-drag-strip" data-tauri-drag-region aria-hidden="true" />
      {!maximized && RESIZE_EDGES.map(({ direction, edge }) => (
        <div
          key={direction}
          className={`window-resize window-resize-${edge}`}
          onPointerDown={(event) => {
            if (event.button !== 0) return;
            event.preventDefault();
            windowRef.current?.startResizeDragging(direction).catch(() => {});
          }}
          aria-hidden="true"
        />
      ))}
      <div className="window-controls" role="group" aria-label="Kontrol jendela">
        <button
          type="button"
          className="window-control"
          onClick={() => run('minimize')}
          aria-label="Minimalkan jendela"
          title="Minimalkan"
        >
          <svg viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            <path d="M0 5.5h10" />
          </svg>
        </button>
        <button
          type="button"
          className="window-control"
          onClick={() => run('maximize')}
          aria-label={maximized ? 'Pulihkan jendela' : 'Maksimalkan jendela'}
          aria-pressed={maximized}
          title={maximized ? 'Pulihkan' : 'Maksimalkan'}
        >
          <svg viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            {maximized ? (
              <>
                <path d="M2.5 2.5V0.5h7v7h-2" />
                <rect x="0.5" y="2.5" width="7" height="7" rx="0.6" />
              </>
            ) : (
              <rect x="0.5" y="0.5" width="9" height="9" rx="0.6" />
            )}
          </svg>
        </button>
        <button
          type="button"
          className="window-control is-close"
          onClick={() => run('close')}
          aria-label="Tutup jendela"
          title="Tutup"
        >
          <svg viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" />
          </svg>
        </button>
      </div>
    </>
  );
}
