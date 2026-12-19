//! Detect how this Linux build was installed.
//!
//! Self-updating a binary owned by dpkg, rpm or pacman makes the package
//! database lie, so the updater first asks the system who owns the executable.
//! The shell then downloads the matching GitHub asset or points at the package
//! manager/AUR helper that installed it.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::env;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    AppImage,
    Portable,
    DebRepo,
    DebFile,
    RpmRepo,
    RpmFile,
    PacmanRepo,
    PacmanForeign,
    Flatpak,
    Snap,
}

pub struct InstallInfo {
    kind: Kind,
    package: Option<String>,
    label: &'static str,
    detail: &'static str,
    managed: bool,
    command: Option<String>,
}

/// Detection runs at most once per process. The package manager commands are
/// local and cheap, but there is no reason to repeat them on every check.
pub fn info() -> Option<&'static InstallInfo> {
    static INFO: OnceLock<Option<InstallInfo>> = OnceLock::new();
    INFO.get_or_init(detect).as_ref()
}

impl InstallInfo {
    pub(crate) fn asset_suffix(&self) -> Option<&'static str> {
        match self.kind {
            Kind::AppImage => Some(".appimage"),
            Kind::Portable => Some("portable.tar.gz"),
            Kind::DebFile => Some(".deb"),
            Kind::RpmFile => Some(".rpm"),
            Kind::PacmanForeign => Some(".pkg.tar.zst"),
            _ => None,
        }
    }

    /// Command that installs a package downloaded from GitHub. Repository,
    /// AUR, Flatpak and Snap installs keep their own command instead.
    pub(crate) fn command_for(&self, file: &str) -> Option<String> {
        match self.kind {
            Kind::DebFile => Some(format!("cd ~/Downloads && sudo apt install ./{file}")),
            Kind::RpmFile => Some(rpm_file_command(file)),
            Kind::PacmanForeign => {
                Some(format!("cd ~/Downloads && sudo pacman -U ./{file}"))
            }
            _ => None,
        }
    }

    fn channel(&self) -> &'static str {
        match self.kind {
            Kind::AppImage => "appimage",
            Kind::Portable => "portable",
            Kind::DebRepo => "deb-repo",
            Kind::DebFile => "deb-file",
            Kind::RpmRepo => "rpm-repo",
            Kind::RpmFile => "rpm-file",
            Kind::PacmanRepo => "pacman-repo",
            Kind::PacmanForeign => "pacman-foreign",
            Kind::Flatpak => "flatpak",
            Kind::Snap => "snap",
        }
    }
}

pub fn to_json(info: &InstallInfo) -> Value {
    json!({
        "channel": info.channel(),
        "package": info.package.as_deref(),
        "label": info.label,
        "detail": info.detail,
        "managed": info.managed,
        "command": info.command.as_deref(),
    })
}

#[cfg(target_os = "linux")]
fn detect() -> Option<InstallInfo> {
    if Path::new("/.flatpak-info").exists() {
        let id = non_empty_env("FLATPAK_ID").unwrap_or_else(|| "com.toonamora.reader".to_string());
        return Some(InstallInfo {
            kind: Kind::Flatpak,
            package: Some(id.clone()),
            label: "Flatpak",
            detail: "Terpasang sebagai Flatpak. Perbarui lewat Flatpak atau toko aplikasi.",
            managed: true,
            command: Some(format!("flatpak update {id}")),
        });
    }

    if env::var_os("SNAP").is_some() {
        let name = non_empty_env("SNAP_INSTANCE_NAME")
            .or_else(|| non_empty_env("SNAP_NAME"))
            .unwrap_or_else(|| "toonamora".to_string());
        return Some(InstallInfo {
            kind: Kind::Snap,
            package: Some(name.clone()),
            label: "Snap",
            detail: "Terpasang sebagai Snap. Perbarui lewat Snap Store.",
            managed: true,
            command: Some(format!("sudo snap refresh {name}")),
        });
    }

    if non_empty_env("APPIMAGE").is_some() {
        return Some(InstallInfo {
            kind: Kind::AppImage,
            package: None,
            label: "AppImage",
            detail: "Pembaruan diunduh dari GitHub. Ganti berkas AppImage lama dengan yang baru.",
            managed: false,
            command: None,
        });
    }

    let exe = current_exe()?;

    if let Some(pkg) = dpkg_owner(&exe) {
        return Some(if has_apt_repo(&pkg) {
            InstallInfo {
                kind: Kind::DebRepo,
                package: Some(pkg.clone()),
                label: "Debian/Ubuntu (repositori)",
                detail: "Terpasang dari repositori Debian/Ubuntu. Perbarui lewat APT atau toko aplikasi.",
                managed: true,
                command: Some(format!(
                    "sudo apt update && sudo apt install --only-upgrade {pkg}"
                )),
            }
        } else {
            InstallInfo {
                kind: Kind::DebFile,
                package: Some(pkg),
                label: "Debian/Ubuntu (berkas GitHub)",
                detail: "Terpasang dari berkas .deb. Unduh paket terbaru dari GitHub, lalu pasang dengan APT.",
                managed: false,
                command: None,
            }
        });
    }

    if let Some(pkg) = pacman_owner(&exe) {
        return Some(if pacman_foreign(&pkg) {
            let helper = ["yay", "paru", "pikaur", "trizen", "aurman"]
                .into_iter()
                .find(|name| command_exists(name));
            InstallInfo {
                kind: Kind::PacmanForeign,
                package: Some(pkg.clone()),
                label: "Arch (AUR/GitHub)",
                detail: "Paket Arch dari AUR atau berkas GitHub. Perbarui lewat AUR helper atau pasang paket .pkg.tar.zst terbaru.",
                managed: true,
                command: helper.map(|name| format!("{name} -Syu {pkg}")),
            }
        } else {
            InstallInfo {
                kind: Kind::PacmanRepo,
                package: Some(pkg.clone()),
                label: "Arch (repositori)",
                detail: "Terpasang dari repositori Arch. Perbarui lewat pacman.",
                managed: true,
                command: Some(format!("sudo pacman -Syu {pkg}")),
            }
        });
    }

    if let Some(pkg) = rpm_owner(&exe) {
        return Some(if has_dnf_repo(&pkg) {
            InstallInfo {
                kind: Kind::RpmRepo,
                package: Some(pkg.clone()),
                label: "RPM (repositori)",
                detail: "Terpasang dari repositori RPM. Perbarui lewat DNF atau toko aplikasi.",
                managed: true,
                command: Some(format!("sudo dnf upgrade {pkg}")),
            }
        } else {
            InstallInfo {
                kind: Kind::RpmFile,
                package: Some(pkg),
                label: "RPM (berkas GitHub)",
                detail: "Terpasang dari berkas .rpm. Unduh paket terbaru dari GitHub, lalu pasang dengan DNF atau Zypper.",
                managed: false,
                command: None,
            }
        });
    }

    Some(portable())
}

#[cfg(not(target_os = "linux"))]
fn detect() -> Option<InstallInfo> {
    None
}

fn portable() -> InstallInfo {
    InstallInfo {
        kind: Kind::Portable,
        package: None,
        label: "Portable (tar.gz)",
        detail: "Unduh arsip terbaru dari GitHub, lalu ekstrak menimpa folder lama.",
        managed: false,
        command: None,
    }
}

fn current_exe() -> Option<String> {
    let path = env::current_exe().ok()?;
    let path = path.canonicalize().unwrap_or(path);
    Some(path.to_string_lossy().into_owned())
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn dpkg_owner(exe: &str) -> Option<String> {
    dpkg_package(&output_of("dpkg-query", &["-S", exe])?)
}

fn dpkg_package(output: &str) -> Option<String> {
    let line = output.lines().find(|line| line.contains(": /"))?;
    let package = line.split(':').next()?.trim();
    if package.is_empty() || package.contains(' ') {
        return None;
    }
    Some(package.to_string())
}

fn has_apt_repo(package: &str) -> bool {
    output_of("apt-cache", &["madison", package])
        .is_some_and(|output| !output.trim().is_empty())
}

fn pacman_owner(exe: &str) -> Option<String> {
    pacman_package(&output_of("pacman", &["-Qo", exe])?)
}

fn pacman_package(output: &str) -> Option<String> {
    let rest = output.split(" is owned by ").nth(1)?;
    let package = rest.split_whitespace().next()?;
    if package.is_empty() {
        return None;
    }
    Some(package.to_string())
}

fn pacman_foreign(package: &str) -> bool {
    Command::new("pacman")
        .args(["-Qm", package])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn rpm_owner(exe: &str) -> Option<String> {
    let output = output_of("rpm", &["-qf", exe, "--qf", "%{NAME}"])?;
    let package = output.trim();
    if package.is_empty() {
        return None;
    }
    Some(package.to_string())
}

/// Only a package that DNF can also see is safe to send to `dnf upgrade`.
/// Local RPMs are not in any repository, so they take the GitHub asset path.
fn has_dnf_repo(package: &str) -> bool {
    if !command_exists("dnf") {
        return false;
    }
    output_with_timeout(
        "dnf",
        &["-C", "-q", "list", "--available", package],
        10,
    )
    .is_some_and(|output| {
        output.lines().any(|line| {
            line.split_whitespace().next().is_some_and(|name| {
                name == package
                    || name
                        .strip_prefix(package)
                        .is_some_and(|rest| rest.starts_with('.'))
            })
        })
    })
}

fn rpm_file_command(file: &str) -> String {
    if command_exists("dnf") {
        format!("cd ~/Downloads && sudo dnf install ./{file}")
    } else if command_exists("zypper") {
        format!("cd ~/Downloads && sudo zypper install --allow-unsigned-rpm ./{file}")
    } else {
        format!("cd ~/Downloads && sudo rpm -U ./{file}")
    }
}

fn command_exists(name: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| {
            env::split_paths(&paths).any(|directory| directory.join(name).is_file())
        })
        .unwrap_or(false)
}

fn output_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// `dnf` can block on a repository lock. A missing `timeout` binary simply
/// means the caller treats the RPM as a GitHub file, which still works.
fn output_with_timeout(program: &str, args: &[&str], seconds: u64) -> Option<String> {
    let output = Command::new("timeout")
        .arg(seconds.to_string())
        .arg(program)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dpkg_owner() {
        assert_eq!(
            dpkg_package("toon-amora: /usr/bin/toonamora-desktop"),
            Some("toon-amora".to_string())
        );
        assert_eq!(
            dpkg_package("toon-amora: /usr/bin/toonamora-desktop\nother: /usr/bin/other"),
            Some("toon-amora".to_string())
        );
        assert_eq!(dpkg_package("dpkg-query: no path found"), None);
    }

    #[test]
    fn reads_pacman_owner() {
        assert_eq!(
            pacman_package("/usr/lib/toonamora/toonamora is owned by toonamora-bin 1.0.17-1"),
            Some("toonamora-bin".to_string())
        );
        assert_eq!(pacman_package("error: No package owns /tmp/app"), None);
    }

    #[test]
    fn file_channels_carry_their_package_suffix() {
        let deb = InstallInfo {
            kind: Kind::DebFile,
            package: Some("toon-amora".to_string()),
            label: "",
            detail: "",
            managed: false,
            command: None,
        };
        let rpm = InstallInfo {
            kind: Kind::RpmFile,
            package: Some("toon-amora".to_string()),
            label: "",
            detail: "",
            managed: false,
            command: None,
        };
        let arch = InstallInfo {
            kind: Kind::PacmanForeign,
            package: Some("toonamora-bin".to_string()),
            label: "",
            detail: "",
            managed: true,
            command: Some("yay -Syu toonamora-bin".to_string()),
        };

        assert_eq!(deb.asset_suffix(), Some(".deb"));
        assert_eq!(rpm.asset_suffix(), Some(".rpm"));
        assert_eq!(arch.asset_suffix(), Some(".pkg.tar.zst"));
        assert!(deb
            .command_for("ToonAmora_1.0.18_amd64.deb")
            .unwrap()
            .contains("apt install"));
        assert!(arch
            .command_for("toonamora-bin-1.0.18-1-x86_64.pkg.tar.zst")
            .unwrap()
            .contains("pacman -U"));
    }
}
