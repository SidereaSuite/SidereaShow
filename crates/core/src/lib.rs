//! Image model, statistics, stretch and rendering of Siderea Show (GUI-free).

pub mod histogram;
pub mod image;
pub mod render;
pub mod stats;
pub mod stretch;

pub use histogram::{HISTOGRAM_BINS, Histogram, histogram, histogram_display};
pub use image::{BayerPattern, Image, RawScale, SampleKind};
pub use render::{
    ChannelView, MAX_OUTPUT_PIXELS, PixelValue, Pyramid, RenderError, ViewRequest, build_luts,
    pixel_at, render_rgba, render_rgba_with,
};
pub use stats::{ChannelStats, Normaliser, channel_stats};
pub use stretch::{StretchLut, StretchMode, StretchParams, apply, auto_stf, default_params, mtf};

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
