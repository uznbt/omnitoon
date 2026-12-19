import { useEffect, useMemo, useState } from 'react';
import { useAuth } from './authContext';
import {
  getLocalSummary,
  getSyncStatus,
  startSync,
  stopSync,
  subscribeSync,
  syncNow,
} from './sync';

// Modul ini diunduh setelah paint pertama. Ia membaca sesi dari AuthContext,
// menjalankan sinkronisasi, lalu mendorong nilainya ke shell SyncContext.
export default function SyncBridge({ onChange }) {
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

  useEffect(() => {
    onChange(value);
  }, [onChange, value]);

  return null;
}
