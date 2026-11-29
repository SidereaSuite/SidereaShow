//! Open file, folder list, prefetch, cache and settings of Siderea Show (GUI-free).

// Declared now, used by the session from SIDSHOW-10 on.
use show_core as _;
use show_io as _;

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
