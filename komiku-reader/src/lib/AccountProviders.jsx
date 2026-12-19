import { useEffect, useState } from 'react';
import { afterFirstPaint } from './idle';
import { AuthContext, AUTH_DEFAULT } from './authContext';
import { SyncContext, SYNC_DEFAULT } from './syncContext';

// Provider auth dan sync dimuat setelah paint pertama. Shell ini selalu
// merender Context.Provider yang sama supaya App di dalamnya tidak pernah
// di-remount saat modul provider selesai diunduh.
export function AccountProviders({ children }) {
  const [auth, setAuth] = useState(AUTH_DEFAULT);
  const [sync, setSync] = useState(SYNC_DEFAULT);
  const [AuthBridge, setAuthBridge] = useState(null);
  const [SyncBridge, setSyncBridge] = useState(null);

  useEffect(() => {
    let active = true;
    const cancel = afterFirstPaint(() => {
      import('./auth.jsx')
        .then((module) => {
          if (active) setAuthBridge(() => module.default);
        })
        .catch(() => {});
      import('./SyncProvider.jsx')
        .then((module) => {
          if (active) setSyncBridge(() => module.default);
        })
        .catch(() => {});
    });

    return () => {
      active = false;
      cancel();
    };
  }, []);

  return (
    <AuthContext.Provider value={auth}>
      {AuthBridge ? <AuthBridge onChange={setAuth} /> : null}
      <SyncContext.Provider value={sync}>
        {SyncBridge ? <SyncBridge onChange={setSync} /> : null}
        {children}
      </SyncContext.Provider>
    </AuthContext.Provider>
  );
}
