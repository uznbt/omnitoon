import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react';
import { useAuth } from './auth';
import {
  getLocalSummary,
  getSyncStatus,
  startSync,
  stopSync,
  subscribeSync,
  syncNow,
} from './sync';

const SyncContext = createContext(null);

export function SyncProvider({ children }) {
  const { user, loading, configured } = useAuth();
  const [status, setStatus] = useState(() => getSyncStatus());
  const [summary, setSummary] = useState(() => getLocalSummary());

  useEffect(() => {
    if (!configured || loading || !user?.id) {
      stopSync();
      setStatus(getSyncStatus());
      return undefined;
    }

    const unsubscribe = subscribeSync((next) => {
      setStatus(next);
      setSummary(getLocalSummary());
    });
    startSync(user.id);

    return () => {
      unsubscribe();
      stopSync();
    };
  }, [configured, loading, user?.id]);

  useEffect(() => {
    const refresh = () => setSummary(getLocalSummary());
    window.addEventListener('toonamora:sync-applied', refresh);
    return () => window.removeEventListener('toonamora:sync-applied', refresh);
  }, []);

  const value = useMemo(() => ({
    ...status,
    summary,
    syncNow,
  }), [status, summary]);

  return <SyncContext.Provider value={value}>{children}</SyncContext.Provider>;
}

export function useSync() {
  const context = useContext(SyncContext);
  if (!context) throw new Error('useSync must be used inside SyncProvider');
  return context;
}
