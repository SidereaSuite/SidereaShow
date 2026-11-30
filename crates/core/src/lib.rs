//! Image model, statistics, stretch and rendering of Siderea Show (GUI-free).

pub mod alloc;
pub mod debayer;
pub mod histogram;
pub mod image;
pub mod render;
pub mod stats;
pub mod stretch;

pub use alloc::{AllocError, MAX_SAMPLES};
pub use debayer::{DebayerError, colour_fits, debayer, debayer_bilinear};
pub use histogram::{
    HISTOGRAM_BINS, Histogram, histogram, histogram_display, histogram_display_with, histogram_with,
};
pub use image::{BayerPattern, Image, RawScale, SampleKind};
pub use render::{
    ChannelView, MAX_OUTPUT_EDGE, MAX_OUTPUT_PIXELS, PixelValue, Pyramid, RenderError, ViewRequest,
    build_luts, level_sizes, pixel_at, pixel_at_with, render_rgba, render_rgba_with,
};
pub use stats::{ChannelStats, Normaliser, channel_stats, channel_stats_with};
pub use stretch::{StretchLut, StretchMode, StretchParams, apply, auto_stf, default_params, mtf};

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
