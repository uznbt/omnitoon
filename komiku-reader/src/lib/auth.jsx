import {
  useCallback,
  useEffect,
  useMemo,
  useState,
} from 'react';
import {
  ensureSupabase,
  isSupabaseConfigured,
  isValidUsername,
  normalizeUsername,
  usernameToEmail,
} from './supabase';
import { authErrorMessage } from './authErrors';

async function requireClient() {
  const client = await ensureSupabase();
  if (!client) {
    throw new Error('Login belum dikonfigurasi pada build ini.');
  }
  return client;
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

// Modul ini baru diunduh setelah paint pertama oleh AccountProviders. Ia
// mengurus sesi Supabase lalu mendorong nilai context ke shell; shell tidak
// pernah diganti elemennya sehingga App tidak di-remount.
export default function AuthBridge({ onChange }) {
  const [session, setSession] = useState(null);
  const [loading, setLoading] = useState(isSupabaseConfigured);

  useEffect(() => {
    if (!isSupabaseConfigured) {
      setLoading(false);
      return undefined;
    }

    let active = true;
    let subscription = null;
    ensureSupabase()
      .then((client) => {
        if (!active) return undefined;
        if (!client) {
          setLoading(false);
          return undefined;
        }

        const { data: listener } = client.auth.onAuthStateChange((_event, nextSession) => {
          if (!active) return;
          setSession(nextSession || null);
          setLoading(false);
        });
        subscription = listener.subscription;

        return client.auth.getSession().then(({ data }) => {
          if (!active) return;
          setSession(data.session || null);
          setLoading(false);
        });
      })
      .catch(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
      subscription?.unsubscribe();
    };
  }, []);

  const signIn = useCallback(async (username, password) => {
    const client = await requireClient();
    const clean = cleanUsername(username);
    const { data, error } = await client.auth.signInWithPassword({
      email: usernameToEmail(clean),
      password,
    });
    if (error) throw new Error(authErrorMessage(error));
    if (data?.session) setSession(data.session);
    return data;
  }, []);

  const signUp = useCallback(async ({ username, password }) => {
    const client = await requireClient();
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
    const client = await requireClient();
    const { data, error } = await client.auth.updateUser({ password });
    if (error) throw new Error(authErrorMessage(error));
    return data;
  }, []);

  const signOut = useCallback(async () => {
    const client = await requireClient();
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

  useEffect(() => {
    onChange(value);
  }, [onChange, value]);

  return null;
}
