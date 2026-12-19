//! Keep the app out of root-owned sessions.
//!
//! Running the desktop app or server through `sudo` creates files in `/root`
//! or under root-owned paths, which then cannot be read by the real user. When
//! the process was started by `sudo`, `doas`, or `pkexec`, drop to the invoking
//! user and re-execute. A plain root login has no safe user to switch to, so it
//! stops with an explanation instead.

#[cfg(all(unix, not(target_os = "android")))]
pub fn relaunch_without_root() -> Result<(), String> {
    use std::ffi::{CStr, CString};
    use std::os::unix::process::CommandExt;
    use std::path::Path;

    if unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }

    let user = invoking_user().ok_or_else(|| {
        "ToonAmora tidak boleh dijalankan sebagai root/sudo. Jalankan sebagai user biasa tanpa sudo."
            .to_string()
    })?;
    if user == "root" {
        return Err(
            "ToonAmora tidak boleh dijalankan sebagai root/sudo. Jalankan sebagai user biasa tanpa sudo."
                .to_string(),
        );
    }

    let c_user =
        CString::new(user.as_str()).map_err(|_| format!("nama user tidak valid: {user}"))?;
    let passwd = unsafe { libc::getpwnam(c_user.as_ptr()) };
    if passwd.is_null() {
        return Err(format!("user asal '{user}' tidak ditemukan"));
    }
    let (uid, gid, home, shell) = unsafe {
        (
            (*passwd).pw_uid,
            (*passwd).pw_gid,
            CStr::from_ptr((*passwd).pw_dir)
                .to_string_lossy()
                .into_owned(),
            CStr::from_ptr((*passwd).pw_shell)
                .to_string_lossy()
                .into_owned(),
        )
    };
    if uid == 0 {
        return Err(
            "ToonAmora tidak boleh dijalankan sebagai root/sudo. Jalankan sebagai user biasa tanpa sudo."
                .to_string(),
        );
    }

    let exe =
        std::env::current_exe().map_err(|err| format!("gagal menemukan binary ToonAmora: {err}"))?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();

    // Build the replacement command's environment without mutating the
    // process environment while other runtime threads may still exist.
    let mut command = std::process::Command::new(&exe);
    command.args(&args);
    command.env("HOME", &home);
    command.env("USER", &user);
    command.env("LOGNAME", &user);
    if !shell.is_empty() {
        command.env("SHELL", &shell);
    }

    for key in [
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        if let Some(value) = std::env::var_os(key) {
            let text = value.to_string_lossy();
            if text == "/root" || text.starts_with("/root/") {
                command.env_remove(key);
            }
        }
    }

    let runtime = format!("/run/user/{uid}");
    let runtime_exists = Path::new(&runtime).is_dir();
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(value) if value.to_string_lossy().contains("/run/user/0") => {
            if runtime_exists {
                command.env("XDG_RUNTIME_DIR", &runtime);
            } else {
                command.env_remove("XDG_RUNTIME_DIR");
            }
        }
        None if runtime_exists => {
            command.env("XDG_RUNTIME_DIR", &runtime);
        }
        _ => {}
    }

    let bus = Path::new(&runtime).join("bus");
    let root_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS")
        .map(|value| value.to_string_lossy().contains("/run/user/0/"))
        .unwrap_or(false);
    if root_bus {
        if bus.exists() {
            command.env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}", bus.display()),
            );
        } else {
            command.env_remove("DBUS_SESSION_BUS_ADDRESS");
        }
    } else if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() && bus.exists() {
        command.env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", bus.display()),
        );
    }

    if let Some(value) = std::env::var_os("XAUTHORITY") {
        if value.to_string_lossy().starts_with("/root/") {
            command.env_remove("XAUTHORITY");
        }
    }
    if std::env::var_os("XAUTHORITY").is_none() {
        let xauth = Path::new(&home).join(".Xauthority");
        if xauth.exists() {
            command.env("XAUTHORITY", xauth);
        }
    }

    for key in [
        "SUDO_USER",
        "SUDO_UID",
        "SUDO_GID",
        "SUDO_COMMAND",
        "SUDO_ASKPASS",
        "DOAS_USER",
        "PKEXEC_UID",
    ] {
        command.env_remove(key);
    }

    // Linux declares the group as gid_t while macOS uses c_int; `as _` takes
    // whichever type the platform's signature expects.
    if unsafe { libc::initgroups(c_user.as_ptr(), gid as _) } != 0 {
        return Err(format!(
            "gagal menyiapkan grup user '{user}': {}",
            std::io::Error::last_os_error()
        ));
    }
    if unsafe { libc::setgid(gid) } != 0 {
        return Err(format!(
            "gagal menurunkan group id ke '{user}': {}",
            std::io::Error::last_os_error()
        ));
    }
    if unsafe { libc::setuid(uid) } != 0 {
        return Err(format!(
            "gagal menurunkan user id ke '{user}': {}",
            std::io::Error::last_os_error()
        ));
    }

    eprintln!(
        "[TOONAMORA] Dijalankan sebagai root/sudo; mengalihkan ke user '{user}' tanpa sudo..."
    );
    let err = command.exec();
    Err(format!("gagal menjalankan ulang sebagai '{user}': {err}"))
}

#[cfg(all(unix, not(target_os = "android")))]
fn invoking_user() -> Option<String> {
    use std::ffi::CStr;

    fn env_nonempty(key: &str) -> Option<String> {
        std::env::var(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn user_for_uid(uid: u32) -> Option<String> {
        let passwd = unsafe { libc::getpwuid(uid) };
        if passwd.is_null() {
            return None;
        }
        let name = unsafe { CStr::from_ptr((*passwd).pw_name) }
            .to_string_lossy()
            .into_owned();
        (!name.is_empty()).then_some(name)
    }

    if let Some(user) = env_nonempty("SUDO_USER") {
        return Some(user);
    }
    if let Some(user) = env_nonempty("DOAS_USER") {
        return Some(user);
    }
    for key in ["PKEXEC_UID", "SUDO_UID"] {
        if let Some(raw) = env_nonempty(key) {
            if let Ok(uid) = raw.parse::<u32>() {
                if let Some(user) = user_for_uid(uid) {
                    return Some(user);
                }
            }
        }
    }
    for key in ["USER", "LOGNAME"] {
        if let Some(user) = env_nonempty(key) {
            if let Some(uid) = uid_for_name(&user) {
                if uid != 0 {
                    return Some(user);
                }
            }
        }
    }
    None
}

#[cfg(all(unix, not(target_os = "android")))]
fn uid_for_name(user: &str) -> Option<u32> {
    use std::ffi::CString;

    let user = CString::new(user).ok()?;
    let passwd = unsafe { libc::getpwnam(user.as_ptr()) };
    if passwd.is_null() {
        None
    } else {
        Some(unsafe { (*passwd).pw_uid })
    }
}

#[cfg(not(all(unix, not(target_os = "android"))))]
pub fn relaunch_without_root() -> Result<(), String> {
    Ok(())
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn regular_user_is_left_alone() {
        if unsafe { libc::geteuid() } != 0 {
            assert!(relaunch_without_root().is_ok());
        }
    }
}
