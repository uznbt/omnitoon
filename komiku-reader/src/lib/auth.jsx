import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react';
import { authRedirectUrl, isSupabaseConfigured, supabase } from './supabase';
import { authErrorMessage } from './authErrors';

const AuthContext = createContext(null);

function requireClient() {
  if (!supabase) {
    throw new Error('Login belum dikonfigurasi pada build ini.');
  }
  return supabase;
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

  const signIn = useCallback(async (email, password) => {
    const client = requireClient();
    const { data, error } = await client.auth.signInWithPassword({
      email: String(email || '').trim(),
      password,
    });
    if (error) throw new Error(authErrorMessage(error));
    if (data?.session) setSession(data.session);
    return data;
  }, []);

  const signUp = useCallback(async ({ email, password, username }) => {
    const client = requireClient();
    const { data, error } = await client.auth.signUp({
      email: String(email || '').trim(),
      password,
      options: {
        data: { username: String(username || '').trim() },
        emailRedirectTo: authRedirectUrl('/akun'),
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

  const sendOtp = useCallback(async (email) => {
    const client = requireClient();
    const { error } = await client.auth.signInWithOtp({
      email: String(email || '').trim(),
      options: {
        shouldCreateUser: true,
        emailRedirectTo: authRedirectUrl('/akun'),
      },
    });
    if (error) throw new Error(authErrorMessage(error));
  }, []);

  const verifyOtp = useCallback(async (email, token) => {
    const client = requireClient();
    const { data, error } = await client.auth.verifyOtp({
      email: String(email || '').trim(),
      token: String(token || '').trim(),
      type: 'email',
    });
    if (error) throw new Error(authErrorMessage(error));
    if (data?.session) setSession(data.session);
    return data;
  }, []);

  const resendConfirmation = useCallback(async (email) => {
    const client = requireClient();
    const { error } = await client.auth.resend({
      type: 'signup',
      email: String(email || '').trim(),
      options: { emailRedirectTo: authRedirectUrl('/akun') },
    });
    if (error) throw new Error(authErrorMessage(error));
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
  const displayName = useMemo(() => {
    const metaName = user?.user_metadata?.username;
    if (typeof metaName === 'string' && metaName.trim()) return metaName.trim();
    const email = user?.email || '';
    return email ? email.split('@')[0] : 'Pembaca';
  }, [user]);

  const value = useMemo(() => ({
    session,
    user,
    loading,
    configured: isSupabaseConfigured,
    displayName,
    initial: Array.from(displayName)[0]?.toUpperCase() || 'O',
    signIn,
    signUp,
    sendOtp,
    verifyOtp,
    resendConfirmation,
    updatePassword,
    signOut,
  }), [
    session,
    user,
    loading,
    displayName,
    signIn,
    signUp,
    sendOtp,
    verifyOtp,
    resendConfirmation,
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
