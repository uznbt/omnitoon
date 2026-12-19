import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react';
import {
  isSupabaseConfigured,
  isValidUsername,
  normalizeUsername,
  supabase,
  usernameToEmail,
  usernameToLegacyEmail,
} from './supabase';
import { authErrorMessage } from './authErrors';

const AuthContext = createContext(null);

function requireClient() {
  if (!supabase) {
    throw new Error('Login belum dikonfigurasi pada build ini.');
  }
  return supabase;
}

function cleanUsername(value) {
  const username = normalizeUsername(value);
  if (!isValidUsername(username)) {
    throw new Error(
      'Username harus 3–24 karakter: huruf, angka, titik, garis bawah, atau tanda hubung.',
    );
  }
  return username;
}

function isInvalidCredentials(error) {
  return error?.code === 'invalid_credentials'
    || /invalid login credentials/i.test(error?.message || '');
}

export function AuthProvider({ children }) {
  const [session, setSession] = useState(null);
  const [loading, setLoading] = useState(isSupabaseConfigured);

  useEffect(() => {
    if (!supabase) {
      setLoading(false);
      return undefined;
    }

    let active = true;
    supabase.auth.getSession()
      .then(({ data }) => {
        if (!active) return;
        setSession(data.session || null);
        setLoading(false);
      })
      .catch(() => {
        if (active) setLoading(false);
      });

    const { data: listener } = supabase.auth.onAuthStateChange((_event, nextSession) => {
      if (!active) return;
      setSession(nextSession || null);
      setLoading(false);
    });

    return () => {
      active = false;
      listener.subscription.unsubscribe();
    };
  }, []);

  const signIn = useCallback(async (username, password) => {
    const client = requireClient();
    const clean = cleanUsername(username);
    let { data, error } = await client.auth.signInWithPassword({
      email: usernameToEmail(clean),
      password,
    });
    if (error && isInvalidCredentials(error)) {
      // Akun sebelum rename terdaftar dengan alamat internal lama. Login UI
      // tetap hanya meminta username; fallback ini transparan bagi pengguna.
      const legacy = await client.auth.signInWithPassword({
        email: usernameToLegacyEmail(clean),
        password,
      });
      data = legacy.data;
      error = legacy.error;
    }
    if (error) throw new Error(authErrorMessage(error));
    if (data?.session) setSession(data.session);
    return data;
  }, []);

  const signUp = useCallback(async ({ username, password }) => {
    const client = requireClient();
    const clean = cleanUsername(username);
    const { data, error } = await client.auth.signUp({
      email: usernameToEmail(clean),
      password,
      options: {
        data: { username: clean, auth_mode: 'username' },
      },
    });
    if (error) throw new Error(authErrorMessage(error));
    if (data?.session) setSession(data.session);

    return {
      data,
      needsConfirmation: !data.session,
      alreadyRegistered:
        Array.isArray(data.user?.identities) && data.user.identities.length === 0,
    };
  }, []);

  const updatePassword = useCallback(async (password) => {
    const client = requireClient();
    const { data, error } = await client.auth.updateUser({ password });
    if (error) throw new Error(authErrorMessage(error));
    return data;
  }, []);

  const signOut = useCallback(async () => {
    const client = requireClient();
    // Hanya perangkat ini yang keluar; sesi di HP lain tetap aktif.
    const { error } = await client.auth.signOut({ scope: 'local' });
    if (error) throw new Error(authErrorMessage(error));
    setSession(null);
  }, []);

  const user = session?.user || null;

  const username = useMemo(() => {
    const metaName = normalizeUsername(user?.user_metadata?.username);
    if (isValidUsername(metaName)) return metaName;

    // Akun lama atau metadata yang diubah manual tetap ditampilkan dengan
    // nama aman. Jangan percaya isi metadata mentah untuk teks UI.
    const emailName = normalizeUsername((user?.email || '').split('@')[0]);
    return isValidUsername(emailName) ? emailName : '';
  }, [user]);

  const displayName = username || 'Pembaca';

  const value = useMemo(() => ({
    session,
    user,
    loading,
    configured: isSupabaseConfigured,
    username,
    displayName,
    initial: Array.from(displayName)[0]?.toUpperCase() || 'O',
    signIn,
    signUp,
    updatePassword,
    signOut,
  }), [
    session,
    user,
    loading,
    username,
    displayName,
    signIn,
    signUp,
    updatePassword,
    signOut,
  ]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth() {
  const context = useContext(AuthContext);
  if (!context) throw new Error('useAuth must be used inside AuthProvider');
  return context;
}
