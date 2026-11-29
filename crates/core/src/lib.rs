//! Image model, statistics, stretch and rendering of Siderea Show (GUI-free).

pub mod image;

pub use image::{BayerPattern, Image, RawScale, SampleKind};

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
