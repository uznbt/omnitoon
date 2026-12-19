// The tunnel passphrase is entered as `kunci <passphrase>` in the app search
// box. Web builds have no native bridge, so the same command is refused there.
// Android exposes window.ToonAmoraNative; desktop exposes Tauri IPC because
// tauri.conf.json enables withGlobalTauri.

const COMMAND = /^kunci(?:\s+|$)/i;

function androidBridge() {
  const bridge = window.ToonAmoraNative;
  if (!bridge || typeof bridge.nodeStatus !== 'function') return null;
  return bridge;
}

function tauriInvoke() {
  const globalInvoke = window.__TAURI__?.core?.invoke;
  if (typeof globalInvoke === 'function') return globalInvoke;
  // The loopback window is a remote origin, so Tauri may skip the friendly
  // global API while still injecting the IPC internals. Both call the same
  // command dispatcher; the capability decides whether it is allowed.
  const internalInvoke = window.__TAURI_INTERNALS__?.invoke;
  return typeof internalInvoke === 'function' ? internalInvoke : null;
}

function parseJson(value) {
  if (typeof value !== 'string') return value || {};
  try {
    return JSON.parse(value);
  } catch {
    return {};
  }
}

export function tunnelPlatform() {
  if (androidBridge()) return 'android';
  if (tauriInvoke()) return 'desktop';
  return 'web';
}

export function isTunnelCommand(value) {
  return COMMAND.test(value.trim());
}

export function tunnelPassphrase(value) {
  return value.trim().replace(COMMAND, '').trim();
}

export async function tunnelStatus() {
  const bridge = androidBridge();
  if (bridge) {
    try {
      const status = parseJson(bridge.nodeStatus());
      return {
        supported: Boolean(status.supported),
        installed: Boolean(status.installed),
        helperVersion: String(status.helperVersion || ''),
        unlocked: Boolean(status.unlocked),
        running: Boolean(status.running),
        platform: 'android',
      };
    } catch {
      return {
        supported: false,
        installed: false,
        helperVersion: '',
        unlocked: false,
        running: false,
        platform: 'android',
      };
    }
  }

  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const status = await invoke('tunnel_status');
      return {
        supported: Boolean(status?.supported),
        installed: Boolean(status?.supported),
        helperVersion: '',
        unlocked: Boolean(status?.unlocked),
        running: Boolean(status?.running),
        platform: 'desktop',
      };
    } catch {
      return {
        supported: false,
        installed: false,
        helperVersion: '',
        unlocked: false,
        running: false,
        platform: 'desktop',
      };
    }
  }

  return {
    supported: false,
    installed: false,
    helperVersion: '',
    unlocked: false,
    running: false,
    platform: 'web',
  };
}

// The connector lives in its own signed package without a launcher icon. The
// reader never downloads an executable; it only hands this helper APK to the
// system installer through the same DownloadManager path as an app update.
function installNodeSupport() {
  const bridge = androidBridge();
  if (
    !bridge
    || typeof bridge.nodeSupport !== 'function'
    || typeof bridge.installUpdate !== 'function'
  ) {
    return { ok: false, error: 'build ini belum bisa memasang dukungan tunnel' };
  }
  const support = parseJson(bridge.nodeSupport());
  if (!support.ok || !support.url) {
    return { ok: false, error: support.error || 'APK dukungan tunnel tidak tersedia' };
  }
  if (
    support.installed
    && support.versionName
    && String(support.versionName) === String(support.helperVersion || '')
  ) {
    return { ok: true, upToDate: true, versionName: String(support.versionName) };
  }
  bridge.installUpdate(support.url, JSON.stringify({
    kind: 'node',
    size: Number(support.size) || 0,
    digest: support.digest || '',
  }));
  return { ok: true, install: true, versionName: String(support.versionName || '') };
}

export async function installTunnelSupport() {
  return installNodeSupport();
}

// The settings screen uses this to avoid labelling an installed helper as
// "Perbarui" when the public node-data manifest already matches it.
export function tunnelNodeUpdate() {
  const bridge = androidBridge();
  if (!bridge || typeof bridge.nodeUpdate !== 'function') return null;
  try {
    const info = parseJson(bridge.nodeUpdate());
    if (!info.ok) return null;
    return {
      updateAvailable: Boolean(info.update_available),
      current: String(info.current || ''),
      version: String(info.version || ''),
    };
  } catch {
    return null;
  }
}

export async function unlockTunnel(passphrase) {
  const secret = String(passphrase || '');
  if (!secret) return { ok: false, error: 'kunci kosong' };

  const bridge = androidBridge();
  if (bridge) {
    if (typeof bridge.unlockNode !== 'function') {
      return { ok: false, error: 'build ini tidak mendukung tunnel' };
    }
    const result = parseJson(bridge.unlockNode(secret));
    if (!result.ok) return { ok: false, error: result.error || 'kunci salah' };
    if (result.install) {
      const support = installNodeSupport();
      if (!support.ok) return support;
      return { ok: true, install: true, upToDate: Boolean(support.upToDate) };
    }
    const started = parseJson(bridge.setNodeEnabled(true));
    if (!started.ok) return { ok: false, error: started.error || 'gagal menyalakan tunnel' };
    return { ok: true };
  }

  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const result = await invoke('unlock_tunnel', { passphrase: secret });
      if (!result?.ok) return { ok: false, error: result?.error || 'kunci salah' };
      const started = await invoke('set_tunnel_enabled', { enabled: true });
      if (!started?.ok) return { ok: false, error: started?.error || 'gagal menyalakan tunnel' };
      return { ok: true };
    } catch (error) {
      return { ok: false, error: String(error) };
    }
  }

  return { ok: false, error: 'kunci hanya berlaku di aplikasi Android atau desktop' };
}

export async function lockTunnel() {
  const bridge = androidBridge();
  if (bridge) {
    if (typeof bridge.lockNode === 'function') parseJson(bridge.lockNode());
    return { ok: true };
  }
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      await invoke('lock_tunnel');
      return { ok: true };
    } catch (error) {
      return { ok: false, error: String(error) };
    }
  }
  return { ok: false, error: 'tidak didukung' };
}

// A wrong passphrase used to fail silently, which made the desktop app look
// broken. Now the note tells the user the passphrase is case-sensitive without
// exposing anything to web builds, where the bridge is simply unavailable.
export function tunnelFailureNote(error) {
  const message = String(error || '').trim();
  if (!message || /kunci kosong/i.test(message)) return null;
  if (/kunci salah/i.test(message)) {
    return 'Kunci tidak cocok. Kata sandi peka huruf besar-kecil.';
  }
  if (/vault belum bisa diunduh|vault belum pernah diunduh/i.test(message)) {
    return 'Vault belum bisa diunduh. Periksa koneksi lalu coba lagi.';
  }
  if (/vault rusak|format vault|salt vault|nonce vault|bagian vault/i.test(message)) {
    return 'Vault tunnel dari CDN rusak atau tidak cocok.';
  }
  if (/manifest node|checksum|ukuran berkas|server node|mengunduh node|unduhan node/i.test(message)) {
    return 'Data node gagal diambil atau tidak cocok. Coba lagi.';
  }
  if (/platform .* belum didukung/i.test(message)) {
    return 'Platform ini belum didukung untuk Cloudflare Tunnel.';
  }
  if (/not allowed by acl|not allowed/i.test(message)) {
    return 'Build ini belum mengizinkan kunci tunnel.';
  }
  if (/belum bisa memasang dukungan|APK dukungan|aplikasi dukungan/i.test(message)) {
    return 'Aplikasi dukungan tunnel tidak tersedia untuk perangkat ini.';
  }
  return 'Tunnel belum bisa dinyalakan.';
}

export function tunnelResultNote(result) {
  if (result?.install) {
    return {
      tone: 'ok',
      text: 'Kunci benar. Memasang aplikasi dukungan tunnel; setelah terpasang tunnel menyala otomatis.',
    };
  }
  if (result?.ok) {
    return { tone: 'ok', text: 'Kunci benar. Cloudflare Tunnel menyala.' };
  }
  const text = tunnelFailureNote(result?.error);
  return text ? { tone: 'error', text } : null;
}

export async function setTunnelEnabled(enabled) {
  const bridge = androidBridge();
  if (bridge) {
    if (typeof bridge.setNodeEnabled !== 'function') {
      return { ok: false, error: 'build ini tidak mendukung tunnel' };
    }
    const result = parseJson(bridge.setNodeEnabled(Boolean(enabled)));
    return result.ok ? { ok: true } : { ok: false, error: result.error || 'gagal' };
  }

  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const result = await invoke('set_tunnel_enabled', { enabled: Boolean(enabled) });
      return result?.ok ? { ok: true } : { ok: false, error: result?.error || 'gagal' };
    } catch (error) {
      return { ok: false, error: String(error) };
    }
  }
  return { ok: false, error: 'tidak didukung' };
}
