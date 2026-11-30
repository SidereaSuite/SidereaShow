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
    /// The crate shares the workspace version, and a release carries the same number in the app's package.json and
    /// tauri.conf.json (the release run refuses a tag that does not match all of them).
    #[test]
    fn crate_version_matches_the_app_version() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app");
        let needle = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        for file in ["package.json", "src-tauri/tauri.conf.json"] {
            let text =
                std::fs::read_to_string(format!("{root}/{file}")).expect("app file is readable");
            assert!(
                text.contains(&needle),
                "{file} does not carry version {}",
                env!("CARGO_PKG_VERSION")
            );
        }
    }
}
