import { createContext, useContext } from 'react';
import { isSupabaseConfigured } from './supabase';

export const SyncContext = createContext(null);

const idleStatus = {
  phase: 'idle',
  lastSyncAt: null,
  error: null,
  pending: 0,
  configured: isSupabaseConfigured,
  deviceId: '',
};

// Nilai awal sebelum modul sinkronisasi dimuat setelah paint pertama.
export const SYNC_DEFAULT = {
  ...idleStatus,
  summary: { bookmarks: 0, history: 0, chapters: 0, settings: 0 },
  syncNow: () => Promise.resolve(idleStatus),
};

export function useSync() {
  const context = useContext(SyncContext);
  if (!context) throw new Error('useSync must be used inside AccountProviders');
  return context;
}
