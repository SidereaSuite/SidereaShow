//! Support for the auto-updater (SIDSHOW-19). The plugin itself does the check, download and install; the one thing the window
//! needs to ask is whether this installation can replace itself.

use std::ffi::OsStr;
use std::path::Path;

/// Whether "Install and Restart" can work for this installation. Never in a debug build (`pnpm tauri dev`): its binary is not inside
/// an app bundle, and the updater would try to replace what is not an installation. On Linux only an AppImage replaces itself; a
/// `.deb` is owned by the package manager, so the window offers the download page instead. On Windows only the installed app can: the
/// updater runs the installer, which the portable EXE from the ZIP does not come from. macOS (app bundle) always can.
#[tauri::command]
pub fn update_install_supported() -> bool {
    install_supported(
        !cfg!(debug_assertions),
        cfg!(target_os = "linux"),
        std::env::current_exe().is_ok_and(|exe| {
            inside_appimage(
                std::env::var_os("APPIMAGE").as_deref(),
                std::env::var_os("APPDIR").as_deref().map(Path::new),
                &exe,
            )
        }),
        cfg!(target_os = "windows") && portable_run(),
    )
}

fn install_supported(release: bool, linux: bool, appimage: bool, portable: bool) -> bool {
    release && (!linux || appimage) && !portable
}

/// Whether the running program is the one an AppImage started: `APPIMAGE` names the image, `APPDIR` its mount, and the executable
/// lies inside that mount. The two variables alone are not enough: they are handed on to every program started from an AppImage, so
/// a `.deb` installation started from one would think it is that AppImage and the updater would replace the other program.
fn inside_appimage(appimage: Option<&OsStr>, appdir: Option<&Path>, exe: &Path) -> bool {
    // Both sides resolved: the mount may lie under a symlink (APPDIR keeps it, the executable path comes resolved from the system).
    let resolved = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    appimage.is_some() && appdir.is_some_and(|dir| resolved(exe).starts_with(resolved(dir)))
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
    use super::{inside_appimage, install_supported, is_portable};
    use std::ffi::OsStr;
    use std::fs;
    use std::path::Path;

    #[test]
    fn only_a_linux_install_outside_an_appimage_cannot_update_itself() {
        assert!(install_supported(true, false, false, false));
        assert!(install_supported(true, true, true, false));
        assert!(!install_supported(true, true, false, false));
    }

    #[test]
    fn a_portable_run_cannot_update_itself() {
        assert!(!install_supported(true, false, false, true));
    }

    #[test]
    fn a_debug_build_never_updates_itself() {
        assert!(!install_supported(false, false, false, false));
        assert!(!install_supported(false, true, true, false));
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

    #[test]
    fn a_program_inside_the_mount_of_the_appimage_is_that_appimage() {
        let image = Some(OsStr::new("/home/me/Siderea-Show.AppImage"));
        let mount = Some(Path::new("/tmp/.mount_Sidereab12"));
        assert!(inside_appimage(
            image,
            mount,
            Path::new("/tmp/.mount_Sidereab12/usr/bin/show-app")
        ));
    }

    // The runtime mounts under $TMPDIR: when that path holds a symlink APPDIR keeps it, while the system reports the executable resolved.
    #[cfg(unix)]
    #[test]
    fn an_appdir_that_reaches_the_mount_through_a_symlink_is_still_the_appimage() {
        let base = std::env::temp_dir().join(format!("show-appdir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let mount = base.join("real").join(".mount_Sidereab12");
        fs::create_dir_all(mount.join("usr/bin")).unwrap();
        let exe = mount.join("usr/bin/show-app");
        fs::write(&exe, b"").unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        let appdir = base.join("link").join(".mount_Sidereab12");
        let image = Some(OsStr::new("/home/me/Siderea-Show.AppImage"));
        // The executable as /proc/self/exe reports it: resolved. APPDIR as the runtime exported it: through the symlink.
        assert!(inside_appimage(
            image,
            Some(appdir.as_path()),
            &exe.canonicalize().unwrap()
        ));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn variables_handed_on_from_another_appimage_do_not_make_a_program_one() {
        let image = Some(OsStr::new("/home/me/Other.AppImage"));
        let mount = Some(Path::new("/tmp/.mount_Otherxyz"));
        // A .deb installation started from a terminal that is itself an AppImage.
        assert!(!inside_appimage(
            image,
            mount,
            Path::new("/usr/bin/show-app")
        ));
        // Without APPDIR or without APPIMAGE there is no AppImage to speak of.
        assert!(!inside_appimage(
            image,
            None,
            Path::new("/usr/bin/show-app")
        ));
        assert!(!inside_appimage(
            None,
            mount,
            Path::new("/tmp/.mount_Otherxyz/usr/bin/show-app")
        ));
    }
}
