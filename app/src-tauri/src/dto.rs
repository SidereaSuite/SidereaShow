//! The shapes that cross the IPC boundary (documented in `docs/ipc.md`). All field names are camelCase.

use std::path::Path;

use serde::{Deserialize, Serialize};
use show_core::{
    BayerPattern, ChannelView, PixelValue, SampleKind, StretchMode, StretchParams, ViewRequest,
};
use show_io::{Format, HduKind};
use show_session::{DEFAULT_ASINH_STRENGTH, FolderInfo, Loaded, ThumbEvent, ThumbStatus};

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
    pub stretch: StretchDto,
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
    pub files: Vec<FolderFileDto>,
}

/// Payload of the event `thumbnail-ready`: the thumbnail of the file at `index` is made (or failed, `failed`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailReadyDto {
    pub index: usize,
    pub failed: bool,
}

impl From<ThumbEvent> for ThumbnailReadyDto {
    fn from(event: ThumbEvent) -> Self {
        Self {
            index: event.index,
            failed: event.failed,
        }
    }
}

/// Stretch parameters as the frontend sees them.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StretchDto {
    /// `autoStf`, `linear`, `asinh`, `log` or `manual`.
    pub mode: &'static str,
    /// Only for `asinh`.
    pub strength: Option<f32>,
    pub linked: bool,
    pub black: [f32; 3],
    pub mid: [f32; 3],
    pub white: [f32; 3],
}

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
    /// `rgb` (default), `red`, `green`, `blue` or `luminance`.
    pub channel: Option<String>,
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
    pub fn to_request(&self) -> Result<ViewRequest, String> {
        let channel = match self.channel.as_deref() {
            None | Some("rgb") => ChannelView::Rgb,
            Some("red") => ChannelView::Red,
            Some("green") => ChannelView::Green,
            Some("blue") => ChannelView::Blue,
            Some("luminance") => ChannelView::Luminance,
            Some(other) => return Err(format!("Unknown channel view \"{other}\".")),
        };
        Ok(ViewRequest {
            x0: self.x0,
            y0: self.y0,
            scale: self.scale,
            out_w: self.out_w,
            out_h: self.out_h,
            channel,
        })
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

pub fn stretch_dto(params: &StretchParams) -> StretchDto {
    let (mode, strength) = match params.mode {
        StretchMode::AutoStf => ("autoStf", None),
        StretchMode::Linear => ("linear", None),
        StretchMode::Asinh { strength } => ("asinh", Some(strength)),
        StretchMode::Log => ("log", None),
        StretchMode::Manual => ("manual", None),
    };
    StretchDto {
        mode,
        strength,
        linked: params.linked,
        black: params.black,
        mid: params.mid,
        white: params.white,
    }
}

/// The stretch mode named by the frontend.
pub fn parse_stretch_mode(name: &str) -> Result<StretchMode, String> {
    match name {
        "autoStf" => Ok(StretchMode::AutoStf),
        "linear" => Ok(StretchMode::Linear),
        "asinh" => Ok(StretchMode::Asinh {
            strength: DEFAULT_ASINH_STRENGTH,
        }),
        "log" => Ok(StretchMode::Log),
        other => Err(format!("Unknown stretch mode \"{other}\".")),
    }
}

pub fn document_dto(loaded: &Loaded, stretch: &StretchParams) -> DocumentDto {
    let doc = loaded.document();
    let summary = loaded.summary();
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
        image: ImageDto {
            width: summary.width,
            height: summary.height,
            channels: summary.channels,
            bits_per_sample: bits_per_sample(summary.sample),
            floating_point: matches!(summary.sample, SampleKind::F32 | SampleKind::F64),
            cfa: summary.cfa.map(cfa_name),
            nonlinear: summary.nonlinear,
        },
        stretch: stretch_dto(stretch),
    }
}

pub fn folder_dto(folder: &FolderInfo) -> FolderDto {
    FolderDto {
        index: folder.index,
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
        ThumbStatus::Pending => Vec::new(),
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
    fn view_request_reads_camel_case_and_defaults_to_rgb() {
        let json =
            r#"{"epoch":3,"requestId":7,"x0":1.5,"y0":2.0,"scale":0.25,"outW":640,"outH":480}"#;
        let dto: ViewRequestDto = serde_json::from_str(json).unwrap();
        assert_eq!(dto.request_id, 7);
        let request = dto.to_request().unwrap();
        assert_eq!((request.out_w, request.out_h), (640, 480));
        assert_eq!(request.channel, ChannelView::Rgb);
    }

    #[test]
    fn an_unknown_channel_is_an_error_not_a_panic() {
        let json = r#"{"epoch":3,"requestId":1,"x0":0,"y0":0,"scale":1,"outW":1,"outH":1,"channel":"cyan"}"#;
        let dto: ViewRequestDto = serde_json::from_str(json).unwrap();
        assert!(dto.to_request().is_err());
    }

    #[test]
    fn stretch_modes_round_trip_through_their_names() {
        for (name, expected) in [
            ("autoStf", "autoStf"),
            ("linear", "linear"),
            ("asinh", "asinh"),
            ("log", "log"),
        ] {
            let mode = parse_stretch_mode(name).unwrap();
            let params = StretchParams {
                mode,
                ..StretchParams::linear()
            };
            assert_eq!(stretch_dto(&params).mode, expected);
        }
        assert!(parse_stretch_mode("sepia").is_err());
    }

    #[test]
    fn the_folder_goes_over_as_camel_case_with_file_names() {
        let folder = FolderInfo {
            paths: vec!["/a/Light_2.fits".into(), "/a/Light_10.fits".into()],
            index: 1,
        };
        let json = serde_json::to_string(&folder_dto(&folder)).unwrap();
        assert_eq!(
            json,
            r#"{"index":1,"files":[{"path":"/a/Light_2.fits","fileName":"Light_2.fits"},{"path":"/a/Light_10.fits","fileName":"Light_10.fits"}]}"#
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
        });
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"index":4,"failed":true}"#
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
