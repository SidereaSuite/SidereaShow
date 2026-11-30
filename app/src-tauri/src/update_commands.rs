//! Support for the auto-updater (SIDSHOW-19). The plugin itself does the check, download and install; the one thing the window
//! needs to ask is whether this installation can replace itself.

use std::path::Path;

/// Whether "Install and Restart" can work for this installation. On Linux only an AppImage replaces itself; a `.deb` is owned
/// by the package manager, so the window offers the download page instead. On Windows only the installed app can: the updater
/// runs the installer, which the portable EXE from the ZIP does not come from. macOS (app bundle) always can.
#[tauri::command]
pub fn update_install_supported() -> bool {
    install_supported(
        cfg!(target_os = "linux"),
        std::env::var_os("APPIMAGE").is_some(),
        cfg!(target_os = "windows") && portable_run(),
    )
}

fn install_supported(linux: bool, appimage: bool, portable: bool) -> bool {
    (!linux || appimage) && !portable
}

/// Whether the running EXE is a portable one: the NSIS installer puts `uninstall.exe` next to the program, the ZIP does not.
fn portable_run() -> bool {
    std::env::current_exe().is_ok_and(|exe| is_portable(&exe))
}

fn is_portable(exe: &Path) -> bool {
    exe.parent()
        .is_none_or(|dir| !dir.join("uninstall.exe").is_file())
}

#[cfg(test)]
mod tests {
    use super::{install_supported, is_portable};
    use std::fs;

    #[test]
    fn only_a_linux_install_outside_an_appimage_cannot_update_itself() {
        assert!(install_supported(false, false, false));
        assert!(install_supported(true, true, false));
        assert!(!install_supported(true, false, false));
    }

    #[test]
    fn a_portable_run_cannot_update_itself() {
        assert!(!install_supported(false, false, true));
    }

    #[test]
    fn an_exe_without_uninstall_exe_beside_it_is_portable() {
        let dir = std::env::temp_dir().join(format!("show-portable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("show-app.exe");
        fs::write(&exe, b"").unwrap();
        assert!(is_portable(&exe));
        fs::write(dir.join("uninstall.exe"), b"").unwrap();
        assert!(!is_portable(&exe));
        fs::remove_dir_all(&dir).unwrap();
    }
}
