//! Files that the system asks the app to open (SIDSHOW-16): a double click or "Open with" in Finder (`RunEvent::Opened`), the
//! command line of a start on Windows and Linux (`%1` of the registry entry, `%F` of the desktop entry), and a second start while
//! the app runs (single-instance plugin). All of them end in one queue that the window empties with `take_opened_files`; the
//! `files-opened` event tells a window that is already listening. The window may not exist yet when the first request comes (the
//! app was started by it), which is why the queue exists at all.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Emitter, Manager, State};

/// The files waiting for the window, oldest first.
#[derive(Default)]
pub struct OpenedFiles(Mutex<Vec<String>>);

impl OpenedFiles {
    fn files(&self) -> MutexGuard<'_, Vec<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The files waiting to be opened, oldest first; the queue is empty afterwards.
#[tauri::command]
pub fn take_opened_files(opened: State<'_, OpenedFiles>) -> Vec<String> {
    std::mem::take(&mut *opened.files())
}

/// Remembers the files of an open request and tells the window. Nothing happens for an empty list.
pub fn queue(app: &AppHandle, paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    app.state::<OpenedFiles>().files().extend(paths);
    // The window may be gone at shutdown; the queue keeps the files in that case.
    let _ = app.emit("files-opened", ());
}

/// Brings the window back from the Dock or the task bar and to the front: an open request from outside is for this window, also when
/// it is minimised (Launch Services activates the app but leaves a minimised window where it is).
pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// The files among the arguments of a start, without the program name: a path as it is, a `file://` address as a path, a relative
/// path made absolute against `cwd` (the folder the start was made in). Options (`-x`, `--x`, the `-psn_…` of old macOS launches)
/// are skipped until a lone `--`, after which every argument is a file (so `-dark.fits` can be opened from a terminal). Everything
/// that is neither an existing file of a supported extension nor a folder is skipped too: the window would only show an error for it,
/// and a stray argument must not replace the image on screen. A folder goes on as it is: `open_path` opens the first image in it.
///
/// Arguments are `OsString`s, as the system gives them: a Linux file name need not be Unicode. The window takes paths as text, so a
/// path that is not Unicode cannot be opened; it is skipped with a line on stderr instead of being mangled into another path.
pub fn paths_from_args<I>(args: I, cwd: Option<&Path>) -> Vec<String>
where
    I: IntoIterator,
    I::Item: Into<OsString>,
{
    let mut options_ended = false;
    let mut paths = Vec::new();
    for arg in args {
        let arg: OsString = arg.into();
        let text = arg.to_str();
        if !options_ended && text == Some("--") {
            options_ended = true;
            continue;
        }
        if arg.is_empty() || (!options_ended && text.is_some_and(|t| t.starts_with('-'))) {
            continue;
        }
        let path = match text {
            Some(address) if address.starts_with("file://") => {
                match tauri::Url::parse(address)
                    .ok()
                    .and_then(|u| u.to_file_path().ok())
                {
                    Some(path) => path,
                    None => continue,
                }
            }
            _ => PathBuf::from(arg),
        };
        let path = match cwd {
            Some(cwd) if path.is_relative() => cwd.join(path),
            _ => path,
        };
        paths.extend(openable_text(path));
    }
    paths
}

/// The path as text when it is an existing file that the viewer can read by its extension (the content is checked when it opens), or a
/// folder (`open_path` opens the first image in it, or says there is none).
fn openable_text(path: PathBuf) -> Option<String> {
    if !path.is_dir() && !show_io::supported_extension(&path) {
        return None;
    }
    let Some(text) = path.to_str() else {
        eprintln!(
            "Not opening {}: its name is not valid Unicode, which the window cannot take.",
            path.display()
        );
        return None;
    };
    (path.is_file() || path.is_dir()).then(|| text.to_owned())
}

/// The files among the addresses of a macOS open request (only `file://` addresses are files).
// Used by the macOS open handler and by the unix-only tests; a Windows test build has neither.
#[cfg_attr(not(any(target_os = "macos", all(test, unix))), allow(dead_code))]
pub fn paths_from_urls(urls: &[tauri::Url]) -> Vec<String> {
    urls.iter()
        .filter_map(|url| url.to_file_path().ok())
        .filter_map(openable_text)
        .collect()
}

/// The start of this process: its own arguments, relative to the working folder. `args_os`, not `args`: the latter panics on an
/// argument that is not Unicode, which would keep the app from starting at all.
pub fn startup_paths() -> Vec<String> {
    let cwd: Option<PathBuf> = std::env::current_dir().ok();
    paths_from_args(std::env::args_os().skip(1), cwd.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A scratch folder with a few files, removed at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("show-opening-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str) -> String {
            let path = self.0.join(name);
            fs::write(&path, b"x").unwrap();
            path.to_string_lossy().into_owned()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn an_existing_supported_file_is_taken_as_it_is() {
        let dir = Scratch::new("plain");
        let file = dir.file("m31.fits");
        assert_eq!(paths_from_args([file.clone()], None), [file]);
    }

    #[test]
    fn options_are_not_files() {
        let dir = Scratch::new("options");
        let file = dir.file("m31.fits");
        let given = args(&["--flag", "-x", "-psn_0_12345", "", &file]);
        assert_eq!(paths_from_args(given, None), [file]);
    }

    #[test]
    fn a_relative_path_is_made_absolute_against_the_folder_of_the_start() {
        let dir = Scratch::new("relative");
        let file = dir.file("m31.fits");
        let found = paths_from_args(args(&["m31.fits"]), Some(&dir.0));
        assert_eq!(found, [file]);
    }

    #[test]
    fn a_path_that_does_not_exist_is_dropped() {
        let dir = Scratch::new("missing");
        let missing = dir.0.join("gone.fits").to_string_lossy().into_owned();
        assert!(paths_from_args([missing], None).is_empty());
    }

    #[test]
    fn a_file_of_another_type_is_dropped() {
        let dir = Scratch::new("unsupported");
        let text = dir.file("notes.txt");
        assert!(paths_from_args([text], None).is_empty());
    }

    /// A folder is handed on like a folder dropped on the window: `open_path` opens its first image, or says it has none.
    #[test]
    fn a_folder_is_taken_for_the_window_to_open_its_first_image() {
        let dir = Scratch::new("folder");
        let folder = dir.0.to_string_lossy().into_owned();
        assert_eq!(paths_from_args([folder.clone()], None), [folder]);
        let text = dir.file("notes.txt");
        assert_eq!(
            paths_from_args(args(&[&text]), Some(&dir.0)),
            Vec::<String>::new()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_address_of_a_folder_becomes_a_path_too() {
        let dir = Scratch::new("folder-address");
        let folder = dir.0.to_string_lossy().into_owned();
        let address = tauri::Url::from_file_path(&dir.0).unwrap();
        assert_eq!(paths_from_urls(&[address]), [folder]);
    }

    #[test]
    fn the_extension_is_matched_without_regard_to_case() {
        let dir = Scratch::new("case");
        let file = dir.file("M31.FITS");
        assert_eq!(paths_from_args([file.clone()], None), [file]);
    }

    #[test]
    fn several_files_keep_their_order() {
        let dir = Scratch::new("order");
        let second = dir.file("b.xisf");
        let first = dir.file("a.fz");
        let found = paths_from_args([first.clone(), second.clone()], None);
        assert_eq!(found, [first, second]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_address_becomes_a_path() {
        let dir = Scratch::new("address");
        let file = dir.file("my moon.fits");
        let address = tauri::Url::from_file_path(&file).unwrap();
        assert_eq!(paths_from_args([address.to_string()], None), [file]);
    }

    #[cfg(unix)]
    #[test]
    fn the_addresses_of_a_mac_request_become_paths() {
        let dir = Scratch::new("urls");
        let file = dir.file("my moon.fits");
        let urls = [
            tauri::Url::from_file_path(&file).unwrap(),
            tauri::Url::parse("https://example.org/a.fits").unwrap(),
        ];
        assert_eq!(paths_from_urls(&urls), [file]);
    }

    #[test]
    fn after_a_lone_double_dash_every_argument_is_a_file() {
        let dir = Scratch::new("dashes");
        let file = dir.file("-dark.fits");
        let found = paths_from_args(args(&["--flag", "--", "-dark.fits"]), Some(&dir.0));
        assert_eq!(found, [file]);
    }

    /// A name that is not Unicode (Latin-1 file names on Linux) must neither panic nor come out as another path. Only Linux can
    /// create such a file; elsewhere the file system refuses the name and the test has nothing to check.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_unicode_is_skipped() {
        use std::os::unix::ffi::OsStringExt;
        let dir = Scratch::new("latin1");
        let mut name = dir.0.clone().into_os_string().into_vec();
        name.extend_from_slice(b"/caf\xe9.fits");
        let path = OsString::from_vec(name);
        let created = fs::write(&path, b"x").is_ok();
        assert!(paths_from_args([path], None).is_empty());
        if !created {
            eprintln!(
                "note: this file system refuses non-Unicode names, only the no-panic half ran"
            );
        }
    }
}
