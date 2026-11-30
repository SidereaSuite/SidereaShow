//! The folder of the open file: the supported files next to it in natural order.

use std::io;
use std::path::{Path, PathBuf};

/// The files of the folder and the position of the current one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderInfo {
    pub paths: Vec<PathBuf>,
    /// Index of the current file in `paths` (0 while nothing is open).
    pub index: usize,
    /// Counts up whenever the list is replaced or reshuffled: an index (and a thumbnail) is only meaningful together with the
    /// generation of the list it was taken from.
    pub generation: u64,
}

/// One piece of a file name: a run of digits or a run of anything else.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    /// Digits without leading zeros: a longer run is the larger number, equal lengths compare digit by digit. Needs no
    /// integer type, so a number of any length cannot overflow.
    Number(usize, String),
    /// Lower-cased text.
    Text(String),
}

/// Sort key of a file name: digit runs compare by value, everything else case-insensitively. Names that still compare equal
/// ("x01" and "x1", "X1" and "x1") fall back to the plain name, so the order never depends on the order of the folder listing.
fn natural_key(name: &str) -> (Vec<Piece>, String) {
    let mut pieces = Vec::new();
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let digits = first.is_ascii_digit();
        let end = rest
            .find(|c: char| c.is_ascii_digit() != digits)
            .unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        pieces.push(if digits {
            let trimmed = run.trim_start_matches('0');
            Piece::Number(trimmed.len(), trimmed.to_owned())
        } else {
            Piece::Text(run.to_lowercase())
        });
        rest = tail;
    }
    (pieces, name.to_owned())
}

pub(crate) fn sort_naturally(paths: &mut [PathBuf]) {
    paths.sort_by_cached_key(|p| natural_key(&file_name(p)));
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The folder a file lives in.
pub(crate) fn folder_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Lists the folder of `path`: supported extensions only, no sub-folders, no hidden files (a leading dot, which includes the
/// `._` companions macOS leaves on foreign volumes), in natural order. Reads names only, never file contents.
pub fn scan(path: &Path) -> io::Result<Vec<PathBuf>> {
    list(&folder_of(path))
}

/// The files of the folder `dir` itself, listed by the rules of [`scan`].
pub(crate) fn list(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        // One entry that cannot be read does not make the rest of the folder disappear.
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let file = entry.path();
        if !show_io::supported_extension(&file) {
            continue;
        }
        // A symlink to a file counts; a folder named like a file does not.
        let is_file = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => file.is_file(),
            Ok(kind) => kind.is_file(),
            Err(_) => false,
        };
        if is_file {
            files.push(file);
        }
    }
    sort_naturally(&mut files);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| file_name(p)).collect()
    }

    fn sorted(list: &[&str]) -> Vec<String> {
        let mut paths: Vec<PathBuf> = list.iter().map(PathBuf::from).collect();
        sort_naturally(&mut paths);
        names(&paths)
    }

    #[test]
    fn digits_compare_by_value() {
        assert_eq!(
            sorted(&["Light_10.fits", "Light_2.fits", "Light_1.fits"]),
            ["Light_1.fits", "Light_2.fits", "Light_10.fits"]
        );
    }

    #[test]
    fn letters_compare_case_insensitively() {
        assert_eq!(
            sorted(&["beta.fits", "Alpha.fits", "Gamma.fits", "delta.fits"]),
            ["Alpha.fits", "beta.fits", "delta.fits", "Gamma.fits"]
        );
    }

    #[test]
    fn several_number_groups_and_leading_zeros() {
        assert_eq!(
            sorted(&[
                "M31_10_Light_002.fits",
                "M31_2_Light_010.fits",
                "M31_2_Light_9.fits",
                "M31_10_Light_001.fits",
            ]),
            [
                "M31_2_Light_9.fits",
                "M31_2_Light_010.fits",
                "M31_10_Light_001.fits",
                "M31_10_Light_002.fits",
            ]
        );
    }

    #[test]
    fn a_huge_number_does_not_overflow() {
        assert_eq!(
            sorted(&[
                "f_99999999999999999999999.fits",
                "f_100000000000000000000000.fits",
                "f_5.fits"
            ]),
            [
                "f_5.fits",
                "f_99999999999999999999999.fits",
                "f_100000000000000000000000.fits"
            ]
        );
    }

    #[test]
    fn names_that_compare_equal_still_have_a_fixed_order() {
        let a = sorted(&["x01.fits", "x1.fits", "X1.fits"]);
        let b = sorted(&["X1.fits", "x1.fits", "x01.fits"]);
        assert_eq!(a, b);
    }

    #[test]
    fn scan_lists_supported_files_only_in_natural_order() {
        let dir = TempDir::new();
        for name in [
            "Light_10.fits",
            "Light_2.FITS",
            "notes.txt",
            "a.png",
            "b.xisf",
        ] {
            dir.write(name, b"x");
        }
        std::fs::create_dir(dir.path("sub.fits")).unwrap();
        let listed = scan(&dir.path("Light_2.FITS")).unwrap();
        assert_eq!(
            names(&listed),
            ["a.png", "b.xisf", "Light_2.FITS", "Light_10.fits"]
        );
    }

    #[test]
    fn scan_skips_hidden_and_macos_companion_files() {
        let dir = TempDir::new();
        for name in ["a.fits", "._a.fits", ".hidden.fits", ".DS_Store"] {
            dir.write(name, b"x");
        }
        let listed = scan(&dir.path("a.fits")).unwrap();
        assert_eq!(names(&listed), ["a.fits"]);
    }

    #[test]
    fn scan_is_not_recursive() {
        let dir = TempDir::new();
        dir.write("top.fits", b"x");
        std::fs::create_dir(dir.path("deep")).unwrap();
        std::fs::write(dir.path("deep").join("inner.fits"), b"x").unwrap();
        let listed = scan(&dir.path("top.fits")).unwrap();
        assert_eq!(names(&listed), ["top.fits"]);
    }
}
