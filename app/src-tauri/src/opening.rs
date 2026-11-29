//! Files that the system asks the app to open (SIDSHOW-16): a double click or "Open with" in Finder (`RunEvent::Opened`), the
//! command line of a start on Windows and Linux (`%1` of the registry entry, `%F` of the desktop entry), and a second start while
//! the app runs (single-instance plugin). All of them end in one queue that the window empties with `take_opened_files`; the
//! `files-opened` event tells a window that is already listening. The window may not exist yet when the first request comes (the
//! app was started by it), which is why the queue exists at all.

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

/// The files among the arguments of a start, without the program name: a path as it is, a `file://` address as a path, a relative
/// path made absolute against `cwd` (the folder the start was made in). Options (`-x`, `--x`, the `-psn_…` of old macOS launches)
/// are skipped, and so is everything that is not an existing file of a supported extension: the window would only show an error
/// for it, and a stray argument must not replace the image on screen.
pub fn paths_from_args<I>(args: I, cwd: Option<&Path>) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .filter(|arg| !arg.is_empty() && !arg.starts_with('-'))
        .filter_map(|arg| {
            let path = if arg.starts_with("file://") {
                tauri::Url::parse(&arg).ok()?.to_file_path().ok()?
            } else {
                PathBuf::from(arg)
            };
            let path = match cwd {
                Some(cwd) if path.is_relative() => cwd.join(path),
                _ => path,
            };
            openable(&path).then(|| path.to_string_lossy().into_owned())
        })
        .collect()
}

/// An existing file that the viewer can read by its extension (the content is checked when it opens).
fn openable(path: &Path) -> bool {
    show_io::supported_extension(path) && path.is_file()
}

/// The files among the addresses of a macOS open request (only `file://` addresses are files).
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub fn paths_from_urls(urls: &[tauri::Url]) -> Vec<String> {
    urls.iter()
        .filter_map(|url| url.to_file_path().ok())
        .filter(|path| openable(path))
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// The start of this process: its own arguments, relative to the working folder.
pub fn startup_paths() -> Vec<String> {
    let cwd: Option<PathBuf> = std::env::current_dir().ok();
    paths_from_args(std::env::args().skip(1), cwd.as_deref())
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
    fn a_file_of_another_type_or_a_folder_is_dropped() {
        let dir = Scratch::new("unsupported");
        let text = dir.file("notes.txt");
        let folder = dir.0.to_string_lossy().into_owned();
        assert!(paths_from_args([text, folder], None).is_empty());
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
}
