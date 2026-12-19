import { createContext, useContext } from 'react';
import { isSupabaseConfigured } from './supabase';

export const AuthContext = createContext(null);

function unavailable() {
  return Promise.reject(new Error(
    isSupabaseConfigured
      ? 'Akun masih disiapkan. Coba lagi sebentar.'
      : 'Login belum dikonfigurasi pada build ini.',
  ));
}

// Nilai awal sebelum modul auth selesai dimuat setelah paint pertama. Bentuknya
// sama dengan context asli supaya komponen tidak perlu tahu provider dimuat.
export const AUTH_DEFAULT = {
  session: null,
  user: null,
  loading: isSupabaseConfigured,
  configured: isSupabaseConfigured,
  username: '',
  displayName: 'Pembaca',
  initial: 'P',
  signIn: unavailable,
  signUp: unavailable,
  updatePassword: unavailable,
  signOut: unavailable,
};

export function useAuth() {
  const context = useContext(AuthContext);
  if (!context) throw new Error('useAuth must be used inside AccountProviders');
  return context;
}
