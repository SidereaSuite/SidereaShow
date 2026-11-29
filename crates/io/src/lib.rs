//! Image readers of Siderea Show: FITS, XISF, TIFF, PNG and JPEG.

// Declared now, used by the readers from SIDSHOW-3 on.
use show_core as _;

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
