//! The shapes that cross the IPC boundary (documented in `docs/ipc.md`). All field names are camelCase.

use std::path::Path;

use serde::{Deserialize, Serialize};
use show_core::{
    BayerPattern, ChannelView, HISTOGRAM_BINS, Histogram, PixelValue, SampleKind, ViewRequest,
};
use show_io::{Format, HduKind};
use show_session::{
    FolderInfo, HistogramKind, ImageSummary, Shown, ThumbEvent, ThumbStatus, ViewInfo,
};

/// One image HDU for the HDU menu of the toolbar.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HduDto {
    pub index: usize,
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub depth: usize,
}

/// The image on screen: what the status bar shows.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImageDto {
    pub width: usize,
    pub height: usize,
    /// 1 (mono) or 3 (RGB).
    pub channels: usize,
    pub bits_per_sample: u32,
    pub floating_point: bool,
    /// Bayer pattern of a raw colour frame, e.g. `RGGB`.
    pub cfa: Option<&'static str>,
    /// Already stretched (8-bit JPEG/PNG, ...).
    pub nonlinear: bool,
}

/// An opened file with its current image.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DocumentDto {
    pub path: String,
    pub file_name: String,
    pub format: &'static str,
    /// The image HDUs of the file, in file order.
    pub hdus: Vec<HduDto>,
    pub hdu: usize,
    pub plane: usize,
    /// Number of cube planes of the current HDU; 1 for everything that is not a cube.
    pub plane_count: usize,
    pub image: ImageDto,
    pub view: ViewStateDto,
}

/// The second image of a comparison (`compare_open`): what the window needs to place it next to the image on screen.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompareDto {
    pub path: String,
    pub file_name: String,
    /// Size and format of the image as it is shown (3 channels once debayered).
    pub image: ImageDto,
    /// Identifies the image in the second slot; changes with every `compare_open` that is installed.
    pub image_id: u64,
}

/// One file of the folder.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderFileDto {
    pub path: String,
    pub file_name: String,
}

/// The folder of the open file: its files in natural order and the position of the current one.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderDto {
    pub index: usize,
    /// Changes whenever the list changes; `thumbnail` and `request_thumbnails` take it, and `thumbnail-ready` carries it.
    pub folder_gen: u64,
    pub files: Vec<FolderFileDto>,
}

/// Payload of the event `thumbnail-ready`: the thumbnail of the file at `index` is made (or failed, `failed`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailReadyDto {
    pub index: usize,
    pub failed: bool,
    /// The folder generation `index` belongs to; an event of another generation than the window's is ignored.
    pub folder_gen: u64,
}

impl From<ThumbEvent> for ThumbnailReadyDto {
    fn from(event: ThumbEvent) -> Self {
        Self {
            index: event.index,
            failed: event.failed,
            folder_gen: event.generation,
        }
    }
}

/// How the image is shown: the state of the Auto, Linked, channel and Debayer controls.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewStateDto {
    /// Identifies the image on screen: changes with every file, HDU or plane that is installed and stays through view changes. The
    /// window drops the answer of a change whose image is no longer the one on screen.
    pub image_id: u64,
    /// Auto-stretch is on for this image (off: linear over the display range).
    pub auto: bool,
    pub linked: bool,
    /// `rgb`, `red`, `green`, `blue` or `luminance`; a mono image always shows `rgb`.
    pub channel: &'static str,
    /// Planes of the image on screen: 1 (mono) or 3 (colour, also a debayered frame).
    pub channels: usize,
    pub debayer: DebayerDto,
    /// Planes of the second image of a comparison with this view state (3 once debayered), `null` without a comparison: the status
    /// bar tells the colour of the image under the pointer, and a change of Debayer changes the second image too.
    pub compare_channels: Option<usize>,
    /// Black and white point of the stretch on the display range (0..1), one per channel. 0 and 1 when Auto is off.
    pub black: [f32; 3],
    pub white: [f32; 3],
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DebayerDto {
    /// The header calls the frame a colour-camera mosaic (or a pattern was picked): the window shows the Debayer controls.
    pub available: bool,
    /// Shown debayered right now.
    pub enabled: bool,
    /// `RGGB`, `BGGR`, `GRBG`, `GBRG` from the header or picked, otherwise `null`.
    pub pattern: Option<&'static str>,
    pub from_header: bool,
    /// Debayer is on, but the colour image of this frame is too large or does not fit in memory: the mosaic is shown.
    pub failed: bool,
}

/// A histogram for the plot: the 4096 bins of the core summed to [`PLOT_BINS`], which is about as many as the panel has pixels.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistogramDto {
    /// `input` or `display`.
    pub kind: &'static str,
    /// Colour image: `bins` holds R, G, B and luminance. Mono: luminance only.
    pub colour: bool,
    pub bins: Vec<Vec<u32>>,
}

/// Bins of the histogram that crosses the IPC boundary.
pub const PLOT_BINS: usize = 256;

/// The part of the image the window wants, in device pixels.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewRequestDto {
    /// Unique per page load (a reload starts a new one), so the counter of a reloaded page is not mistaken for an old one.
    pub epoch: u64,
    /// Counts up with every request within the epoch; a request that is no longer the newest is dropped.
    pub request_id: u64,
    pub x0: f64,
    pub y0: f64,
    pub scale: f64,
    pub out_w: u32,
    pub out_h: u32,
}

/// The values of one pixel; non-finite samples arrive as `null`.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PixelDto {
    pub x: usize,
    pub y: usize,
    /// Physical values (camera ADU for integer data), one per channel.
    pub raw: Vec<f32>,
    /// The same on the 0..1 display range.
    pub norm: Vec<f32>,
}

impl From<PixelValue> for PixelDto {
    fn from(p: PixelValue) -> Self {
        Self {
            x: p.x,
            y: p.y,
            raw: p.raw,
            norm: p.norm,
        }
    }
}

impl ViewRequestDto {
    /// The request for the renderer. Which channels it draws is part of the view state, not of the request.
    pub fn to_request(&self) -> ViewRequest {
        ViewRequest {
            x0: self.x0,
            y0: self.y0,
            scale: self.scale,
            out_w: self.out_w,
            out_h: self.out_h,
            channel: ChannelView::Rgb,
        }
    }
}

pub fn bits_per_sample(kind: SampleKind) -> u32 {
    match kind {
        SampleKind::U8 => 8,
        SampleKind::I16 | SampleKind::U16 => 16,
        SampleKind::I32 | SampleKind::U32 | SampleKind::F32 => 32,
        SampleKind::I64 | SampleKind::F64 => 64,
    }
}

fn cfa_name(cfa: BayerPattern) -> &'static str {
    match cfa {
        BayerPattern::Rggb => "RGGB",
        BayerPattern::Bggr => "BGGR",
        BayerPattern::Grbg => "GRBG",
        BayerPattern::Gbrg => "GBRG",
    }
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Fits => "FITS",
        Format::Xisf => "XISF",
        Format::Tiff => "TIFF",
        Format::Png => "PNG",
        Format::Jpeg => "JPEG",
    }
}

fn channel_name(channel: ChannelView) -> &'static str {
    match channel {
        ChannelView::Rgb => "rgb",
        ChannelView::Red => "red",
        ChannelView::Green => "green",
        ChannelView::Blue => "blue",
        ChannelView::Luminance => "luminance",
    }
}

/// The channel view named by the frontend.
pub fn parse_channel(name: &str) -> Result<ChannelView, String> {
    match name {
        "rgb" => Ok(ChannelView::Rgb),
        "red" => Ok(ChannelView::Red),
        "green" => Ok(ChannelView::Green),
        "blue" => Ok(ChannelView::Blue),
        "luminance" => Ok(ChannelView::Luminance),
        other => Err(format!("Unknown channel view \"{other}\".")),
    }
}

/// The Bayer pattern named by the frontend.
pub fn parse_pattern(name: &str) -> Result<BayerPattern, String> {
    match name {
        "RGGB" => Ok(BayerPattern::Rggb),
        "BGGR" => Ok(BayerPattern::Bggr),
        "GRBG" => Ok(BayerPattern::Grbg),
        "GBRG" => Ok(BayerPattern::Gbrg),
        other => Err(format!("Unknown Bayer pattern \"{other}\".")),
    }
}

/// The histogram kind named by the frontend.
pub fn parse_histogram_kind(name: &str) -> Result<HistogramKind, String> {
    match name {
        "input" => Ok(HistogramKind::Input),
        "display" => Ok(HistogramKind::Display),
        other => Err(format!("Unknown histogram kind \"{other}\".")),
    }
}

pub fn view_dto(view: &ViewInfo, compare_channels: Option<usize>) -> ViewStateDto {
    ViewStateDto {
        image_id: view.image_id,
        auto: view.auto,
        linked: view.linked,
        channel: channel_name(view.channel),
        channels: view.channels,
        debayer: DebayerDto {
            available: view.debayer.available,
            enabled: view.debayer.enabled,
            pattern: view.debayer.pattern.map(cfa_name),
            from_header: view.debayer.from_header,
            failed: view.debayer.failed,
        },
        compare_channels,
        black: view.black,
        white: view.white,
    }
}

pub fn histogram_dto(kind: HistogramKind, histogram: &Histogram) -> HistogramDto {
    // The core gives R, G, B, luminance for a colour image and the channel plus a copy of it as luminance for a mono one.
    let colour = histogram.bins.len() == 4;
    let wanted = if colour { 0..4 } else { 1..2 };
    let group = HISTOGRAM_BINS / PLOT_BINS;
    let bins = histogram
        .bins
        .get(wanted)
        .unwrap_or_default()
        .iter()
        .map(|channel| {
            channel
                .chunks(group)
                .map(|chunk| chunk.iter().sum())
                .collect()
        })
        .collect();
    HistogramDto {
        kind: match kind {
            HistogramKind::Input => "input",
            HistogramKind::Display => "display",
        },
        colour,
        bins,
    }
}

pub fn document_dto(shown: &Shown) -> DocumentDto {
    let doc = shown.document();
    let summary = shown.summary();
    let hdus = doc
        .hdus
        .iter()
        .filter(|h| h.kind == HduKind::Image)
        .filter_map(|h| {
            h.info.as_ref().map(|info| HduDto {
                index: h.index,
                name: h.name.clone(),
                width: info.width,
                height: info.height,
                depth: info.depth,
            })
        })
        .collect::<Vec<_>>();
    let plane_count = hdus.iter().find(|h| h.index == summary.hdu).map_or(1, |h| {
        if matches!(h.depth, 0..=1 | 3) {
            1
        } else {
            h.depth
        }
    });
    DocumentDto {
        path: doc.path.to_string_lossy().into_owned(),
        file_name: file_name(&doc.path),
        format: format_name(doc.format),
        hdus,
        hdu: summary.hdu,
        plane: summary.plane,
        plane_count,
        image: image_dto(&summary),
        view: view_dto(&shown.view_info(), None),
    }
}

fn image_dto(summary: &ImageSummary) -> ImageDto {
    ImageDto {
        width: summary.width,
        height: summary.height,
        channels: summary.channels,
        bits_per_sample: bits_per_sample(summary.sample),
        floating_point: matches!(summary.sample, SampleKind::F32 | SampleKind::F64),
        cfa: summary.cfa.map(cfa_name),
        nonlinear: summary.nonlinear,
    }
}

/// The second image of a comparison as `compare_open` answers.
pub fn compare_dto(shown: &Shown) -> CompareDto {
    CompareDto {
        path: shown.document().path.to_string_lossy().into_owned(),
        file_name: file_name(&shown.document().path),
        image: image_dto(&shown.summary()),
        image_id: shown.view_info().image_id,
    }
}

pub fn folder_dto(folder: &FolderInfo) -> FolderDto {
    FolderDto {
        index: folder.index,
        folder_gen: folder.generation,
        files: folder
            .paths
            .iter()
            .map(|p| FolderFileDto {
                path: p.to_string_lossy().into_owned(),
                file_name: file_name(p),
            })
            .collect(),
    }
}

/// The body of the `thumbnail` command: nothing while pending, eight zero bytes for a failure, otherwise width and height as
/// little-endian u32 followed by the RGBA pixels.
pub fn thumbnail_bytes(status: &ThumbStatus) -> Vec<u8> {
    match status {
        ThumbStatus::Pending | ThumbStatus::Stale => Vec::new(),
        ThumbStatus::Failed(_) => vec![0; 8],
        ThumbStatus::Ready(thumb) => {
            let mut bytes = Vec::with_capacity(8 + thumb.rgba.len());
            bytes.extend(thumb.width.to_le_bytes());
            bytes.extend(thumb.height.to_le_bytes());
            bytes.extend(&thumb.rgba);
            bytes
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_request_reads_camel_case_and_leaves_the_channel_to_the_view_state() {
        let json =
            r#"{"epoch":3,"requestId":7,"x0":1.5,"y0":2.0,"scale":0.25,"outW":640,"outH":480}"#;
        let dto: ViewRequestDto = serde_json::from_str(json).unwrap();
        assert_eq!(dto.request_id, 7);
        let request = dto.to_request();
        assert_eq!((request.out_w, request.out_h), (640, 480));
    }

    /// A 4 x 2 unsigned 16-bit FITS file (BZERO 32768), every sample 1000.
    fn tiny_fits() -> Vec<u8> {
        let mut bytes = Vec::new();
        for card in [
            "SIMPLE  =                    T",
            "BITPIX  =                   16",
            "NAXIS   =                    2",
            "NAXIS1  =                    4",
            "NAXIS2  =                    2",
            "BZERO   =                32768",
            "END",
        ] {
            bytes.extend(format!("{card:<80}").bytes());
        }
        bytes.resize(2880, b' ');
        for _ in 0..8 {
            bytes.extend((1000_i32 - 32768).to_be_bytes().iter().skip(2));
        }
        bytes.resize(5760, 0);
        bytes
    }

    #[test]
    fn the_second_image_of_a_comparison_is_described_for_the_window() {
        let dir = std::env::temp_dir().join(format!("show-dto-compare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("second.fits");
        std::fs::write(&path, tiny_fits()).unwrap();
        let session = show_session::Session::new();
        session.open(&path).unwrap();
        let shown = session.snapshot().unwrap();
        let dto = compare_dto(&shown);
        std::fs::remove_dir_all(&dir).unwrap();
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["fileName"], "second.fits");
        assert_eq!(json["image"]["width"], 4);
        assert_eq!(json["image"]["height"], 2);
        assert_eq!(json["image"]["bitsPerSample"], 16);
        assert!(json["imageId"].is_u64());
        assert!(json["path"].as_str().unwrap().ends_with("second.fits"));
    }

    #[test]
    fn channels_patterns_and_histogram_kinds_round_trip_through_their_names() {
        for name in ["rgb", "red", "green", "blue", "luminance"] {
            assert_eq!(channel_name(parse_channel(name).unwrap()), name);
        }
        for name in ["RGGB", "BGGR", "GRBG", "GBRG"] {
            assert_eq!(cfa_name(parse_pattern(name).unwrap()), name);
        }
        assert_eq!(parse_histogram_kind("input"), Ok(HistogramKind::Input));
        assert_eq!(parse_histogram_kind("display"), Ok(HistogramKind::Display));
        // An unknown name is an error the window shows, not a panic.
        assert!(parse_channel("cyan").is_err());
        assert!(parse_pattern("rggb").is_err());
        assert!(parse_histogram_kind("raw").is_err());
    }

    fn histogram_of(channels: usize, fill: impl Fn(usize, usize) -> u32) -> Histogram {
        Histogram {
            bins: (0..channels)
                .map(|c| (0..HISTOGRAM_BINS).map(|b| fill(c, b)).collect())
                .collect(),
        }
    }

    #[test]
    fn a_colour_histogram_goes_over_as_four_arrays_of_256_summed_bins() {
        // Every bin of channel c holds c + 1: a plot bin sums 16 of them.
        let dto = histogram_dto(HistogramKind::Input, &histogram_of(4, |c, _| c as u32 + 1));
        assert!(dto.colour);
        assert_eq!(dto.kind, "input");
        assert_eq!(dto.bins.len(), 4);
        for (c, bins) in dto.bins.iter().enumerate() {
            assert_eq!(bins.len(), PLOT_BINS);
            assert!(bins.iter().all(|&n| n == 16 * (c as u32 + 1)));
        }
    }

    #[test]
    fn a_mono_histogram_goes_over_as_the_luminance_alone_and_keeps_every_count() {
        // The core holds the channel and a copy of it as luminance; one count in the last bin must survive the summing.
        let dto = histogram_dto(
            HistogramKind::Display,
            &histogram_of(2, |_, b| u32::from(b == HISTOGRAM_BINS - 1) * 7),
        );
        assert!(!dto.colour);
        assert_eq!(dto.kind, "display");
        assert_eq!(dto.bins.len(), 1);
        assert_eq!(dto.bins[0].len(), PLOT_BINS);
        assert_eq!(dto.bins[0].iter().sum::<u32>(), 7);
        assert_eq!(dto.bins[0][PLOT_BINS - 1], 7);
    }

    #[test]
    fn an_empty_histogram_does_not_panic() {
        let dto = histogram_dto(HistogramKind::Input, &Histogram { bins: Vec::new() });
        assert!(dto.bins.is_empty());
    }

    #[test]
    fn the_view_state_goes_over_as_camel_case() {
        let view = ViewInfo {
            image_id: 7,
            auto: true,
            linked: false,
            channel: ChannelView::Green,
            channels: 3,
            debayer: show_session::DebayerInfo {
                available: true,
                enabled: true,
                pattern: Some(BayerPattern::Gbrg),
                from_header: true,
                failed: false,
            },
            black: [0.25, 0.5, 0.5],
            white: [1.0; 3],
        };
        let json = serde_json::to_string(&view_dto(&view, Some(3))).unwrap();
        assert_eq!(
            json,
            r#"{"imageId":7,"auto":true,"linked":false,"channel":"green","channels":3,"debayer":{"available":true,"enabled":true,"pattern":"GBRG","fromHeader":true,"failed":false},"compareChannels":3,"black":[0.25,0.5,0.5],"white":[1.0,1.0,1.0]}"#
        );
    }

    #[test]
    fn the_folder_goes_over_as_camel_case_with_file_names() {
        let folder = FolderInfo {
            paths: vec!["/a/Light_2.fits".into(), "/a/Light_10.fits".into()],
            index: 1,
            generation: 7,
        };
        let json = serde_json::to_string(&folder_dto(&folder)).unwrap();
        assert_eq!(
            json,
            r#"{"index":1,"folderGen":7,"files":[{"path":"/a/Light_2.fits","fileName":"Light_2.fits"},{"path":"/a/Light_10.fits","fileName":"Light_10.fits"}]}"#
        );
    }

    #[test]
    fn a_thumbnail_is_empty_while_pending_zeros_when_failed_and_sized_pixels_when_ready() {
        assert!(thumbnail_bytes(&ThumbStatus::Pending).is_empty());
        assert_eq!(
            thumbnail_bytes(&ThumbStatus::Failed("x".into())),
            vec![0; 8]
        );
        let thumb = show_session::Thumb {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let bytes = thumbnail_bytes(&ThumbStatus::Ready(std::sync::Arc::new(thumb)));
        assert_eq!(&bytes[..8], &[2, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&bytes[8..], &[1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn the_thumbnail_event_payload_is_camel_case() {
        let dto = ThumbnailReadyDto::from(ThumbEvent {
            index: 4,
            failed: true,
            generation: 9,
        });
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"index":4,"failed":true,"folderGen":9}"#
        );
    }

    #[test]
    fn bit_depth_of_every_sample_kind() {
        assert_eq!(bits_per_sample(SampleKind::U16), 16);
        assert_eq!(bits_per_sample(SampleKind::F32), 32);
        assert_eq!(bits_per_sample(SampleKind::U8), 8);
    }

    #[test]
    fn non_finite_pixel_values_serialize_as_null() {
        let dto = PixelDto {
            x: 0,
            y: 0,
            raw: vec![f32::NAN],
            norm: vec![f32::NAN],
        };
        let json = serde_json::to_string(&dto).unwrap();
        assert_eq!(json, r#"{"x":0,"y":0,"raw":[null],"norm":[null]}"#);
    }
}
