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
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
            <rect fill="currentColor" width="10" height="1" x="1" y="6" />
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
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
            {maximized ? (
              <>
                <path d="M1.5 3.5H8.5V10.5H1.5V3.5Z" stroke="currentColor" fill="none" />
                <path d="M4 2H10V8H9V9H11V1H3V3H4V2Z" fill="currentColor" />
              </>
            ) : (
              <rect width="9" height="9" x="1.5" y="1.5" fill="none" stroke="currentColor" />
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
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
            <path fill="currentColor" fillRule="evenodd" d="M10.052 10.968 1.03 1.93l.849-.848 9.023 9.037-.849.848Z" />
            <path fill="currentColor" fillRule="evenodd" d="M1.023 10.112 10.06 1.09l.848.85-9.037 9.023-.848-.85Z" />
          </svg>
        </button>
      </div>
    </>
  );
}
