//! Export of the view (SIDSHOW-21): the whole image at full resolution, drawn with the view state on screen (Auto, Linked, channel view,
//! Debayer), as an 8-bit sRGB PNG or JPEG file or on the system clipboard. The window shows a part of the image at some zoom; the export
//! is always the full image at 100 %, so the file has the size of the image. Only the render and the encoding live here; the commands
//! of `lib.rs` pick the target.
//!
//! Where the file goes: the user picks it in the save dialog. Nothing is written without that pick, the opened file is never a target
//! and a failed write leaves no half file behind (it is written next to the target under a temporary name and renamed).
//!
//! The info line comes from the window as a small picture of its own (the plate with the text, drawn by the web view, which has the
//! fonts and the text shaping): it is blended into the bottom left corner. That works for an image of any size, unlike drawing the whole
//! image in the web view, and needs no font in Rust.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use serde::Deserialize;
use show_core::render::{ChannelView, RenderError, ViewRequest};
use show_session::{SessionError, Shown};

/// The JPEG quality when the window sends none.
pub const DEFAULT_JPEG_QUALITY: u8 = 90;
/// The largest info line picture accepted (width, height): a plate on a 60 MP image is about 4000 x 130.
const MAX_OVERLAY_WIDTH: u32 = 16_384;
const MAX_OVERLAY_HEIGHT: u32 = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

impl Format {
    pub fn parse(name: &str) -> Result<Format, String> {
        match name {
            "png" => Ok(Format::Png),
            "jpeg" => Ok(Format::Jpeg),
            other => Err(format!("The export format \"{other}\" is not known.")),
        }
    }

    /// The extension a file of this format gets.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
        }
    }

    fn accepts(self, extension: &str) -> bool {
        let extension = extension.to_ascii_lowercase();
        match self {
            Format::Png => extension == "png",
            Format::Jpeg => extension == "jpg" || extension == "jpeg",
        }
    }
}

/// The picture of the info line: straight (not premultiplied) RGBA, row-major, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlay {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OverlayHeader {
    width: u32,
    height: u32,
}

/// What the window sends with `export_view` and `copy_view`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestHeader {
    path: Option<String>,
    format: Option<String>,
    quality: Option<u8>,
    overlay: Option<OverlayHeader>,
    image_id: Option<u64>,
}

/// A request of the window, read from its body.
#[derive(Debug)]
pub struct ExportRequest {
    pub path: Option<PathBuf>,
    pub format: Format,
    pub quality: u8,
    pub overlay: Option<Overlay>,
    /// The image the window meant (`ViewStateDto.imageId` when it started the export). `None` when the window did not say.
    pub image_id: Option<u64>,
}

/// The export is of the image the window asked for: while the save dialog was open an Open With or a key press can have put another
/// image on screen, and the file would then hold that one under the name of the first.
pub fn ensure_same_image(shown: &Shown, request: &ExportRequest) -> Result<(), String> {
    match request.image_id {
        Some(id) if id != shown.view_info().image_id => {
            Err("The image changed while the dialog was open. Export again.".to_owned())
        }
        _ => Ok(()),
    }
}

/// The body of an export command is raw bytes: a little endian `u32` with the length of a JSON header (`path`, `format`, `quality`,
/// `overlay: { width, height }`), the header, and the RGBA bytes of the info line picture when the header names one. Raw bytes keep the
/// picture out of JSON; the window builds the same layout in `app/src/logic/export.ts`.
pub fn parse_body(body: &[u8]) -> Result<ExportRequest, String> {
    let bad = || "The export request is malformed.".to_owned();
    let length = body.get(..4).ok_or_else(bad)?;
    let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]) as usize;
    let json = body.get(4..4 + length).ok_or_else(bad)?;
    let rest = &body[4 + length..];
    let header: RequestHeader = serde_json::from_slice(json).map_err(|_| bad())?;
    let overlay = match header.overlay {
        None => None,
        Some(o) => {
            // The size is checked before it is multiplied: the header is the window's word, not a size to trust.
            if o.width == 0
                || o.height == 0
                || o.width > MAX_OVERLAY_WIDTH
                || o.height > MAX_OVERLAY_HEIGHT
                || u64::from(o.width) * u64::from(o.height) * 4 != rest.len() as u64
            {
                return Err(bad());
            }
            Some(Overlay {
                width: o.width,
                height: o.height,
                rgba: rest.to_vec(),
            })
        }
    };
    Ok(ExportRequest {
        path: header.path.map(PathBuf::from),
        format: match header.format.as_deref() {
            Some(name) => Format::parse(name)?,
            None => Format::Png,
        },
        quality: header
            .quality
            .map_or(DEFAULT_JPEG_QUALITY, |q| q.clamp(1, 100)),
        overlay,
        image_id: header.image_id,
    })
}

/// The image as drawn: 8-bit RGBA, fully opaque, `width * height * 4` bytes.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Draws the whole image of the view at 100 % with the stretch, channel view and debayer of the view state. The renderer takes at most
/// 64 million pixels; a larger image answers with its sentence.
pub fn render_frame(shown: &Shown) -> Result<Frame, String> {
    let image = shown.image();
    let too_big = || "The image is too large to export.".to_owned();
    let width = u32::try_from(image.width).map_err(|_| too_big())?;
    let height = u32::try_from(image.height).map_err(|_| too_big())?;
    let rgba = shown
        .render(&ViewRequest {
            x0: 0.0,
            y0: 0.0,
            scale: 1.0,
            out_w: width,
            out_h: height,
            // Replaced by the channel of the view state.
            channel: ChannelView::Rgb,
        })
        .map_err(|e| render_error(&e))?;
    Ok(Frame {
        width,
        height,
        rgba,
    })
}

/// The sentence for a render that failed. The renderer's own size sentence talks about a view, which the user did not ask for.
fn render_error(error: &SessionError) -> String {
    match error {
        SessionError::Render(RenderError::TooLarge) => {
            "The image is too large to export (more than 64 megapixels, or wider or taller than 32768 pixels).".to_owned()
        }
        other => other.to_string(),
    }
}

/// Why the encoder gave up: the target could not take the bytes, or the picture could not be encoded.
#[derive(Debug)]
pub enum EncodeError {
    /// The target could not take the bytes. The PNG encoder of the `image` crate reports every PNG error as an I/O error, so a fault of
    /// the picture itself (which our fixed 8-bit RGB input cannot cause) would also read as "could not be written" for PNG.
    Write(String),
    Encode(String),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::Write(e) => write!(f, "The image could not be written: {e}"),
            EncodeError::Encode(e) => write!(f, "The image could not be encoded: {e}"),
        }
    }
}

impl Frame {
    /// Blends the info line picture into the bottom left corner, a margin of half its height from the edges. A picture larger than the
    /// image is cut at the edges.
    pub fn burn(&mut self, overlay: &Overlay) {
        let margin = overlay.height / 2;
        let x0 = margin.min(self.width.saturating_sub(1));
        let y0 = self.height.saturating_sub(overlay.height + margin);
        let columns = overlay.width.min(self.width - x0) as usize;
        for row in 0..overlay.height.min(self.height - y0) {
            let from = row as usize * overlay.width as usize * 4;
            let to = ((y0 + row) as usize * self.width as usize + x0 as usize) * 4;
            let source = &overlay.rgba[from..from + columns * 4];
            let target = &mut self.rgba[to..to + columns * 4];
            let (source, _) = source.as_chunks::<4>();
            let (target, _) = target.as_chunks_mut::<4>();
            for (s, t) in source.iter().zip(target.iter_mut()) {
                let alpha = u32::from(s[3]);
                for c in 0..3 {
                    // Rounded integer blend of the straight alpha source over the opaque image.
                    t[c] = ((u32::from(s[c]) * alpha + u32::from(t[c]) * (255 - alpha) + 127) / 255)
                        as u8;
                }
            }
        }
    }

    /// The pixels as RGB, packed in place in the memory of the RGBA copy (the image is opaque, so nothing is lost): a 60 MP image does
    /// not need a second 180 MB buffer next to its 240 MB one.
    fn into_rgb(mut self) -> Vec<u8> {
        let pixels = self.rgba.len() / 4;
        for i in 0..pixels {
            let (from, to) = (i * 4, i * 3);
            self.rgba[to] = self.rgba[from];
            self.rgba[to + 1] = self.rgba[from + 1];
            self.rgba[to + 2] = self.rgba[from + 2];
        }
        self.rgba.truncate(pixels * 3);
        self.rgba
    }

    /// Encodes the frame (taking it, see `into_rgb`) as `format` into `out`.
    pub fn encode(self, format: Format, quality: u8, out: impl Write) -> Result<(), EncodeError> {
        let (width, height) = (self.width, self.height);
        let rgb = self.into_rgb();
        let failed = |e: image::ImageError| match e {
            // The encoder writes as it goes, so a full disk surfaces here; it is no fault of the picture.
            image::ImageError::IoError(e) => EncodeError::Write(e.to_string()),
            other => EncodeError::Encode(other.to_string()),
        };
        match format {
            Format::Png => {
                PngEncoder::new_with_quality(out, CompressionType::Fast, FilterType::Adaptive)
                    .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                    .map_err(failed)
            }
            Format::Jpeg => JpegEncoder::new_with_quality(out, quality)
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(failed),
        }
    }
}

/// The name of a file without its extension, and without a `.fits` left in front of `.fz`: `M31.fits.fz` gives `M31`.
fn stem_of(image_path: &Path) -> String {
    let name = image_path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_owned(),
        _ => name,
    };
    if image_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("fz"))
    {
        let lower = stem.to_ascii_lowercase();
        for inner in [".fits", ".fit", ".fts"] {
            if lower.ends_with(inner) {
                stem.truncate(stem.len() - inner.len());
                break;
            }
        }
    }
    stem
}

/// The first of `candidates` that exists and is not the folder of the image, or `None`. A save dialog that opens in the folder of the opened
/// file would invite the user to write there; the folder stays reachable, only the default is somewhere else.
pub fn default_folder(candidates: &[PathBuf], image_path: &Path) -> Option<PathBuf> {
    let image_folder = image_path.parent().map(canonical_or_same);
    candidates
        .iter()
        // A folder the system names but the disk lacks (a home without Pictures) would send the dialog nowhere useful.
        .filter(|c| c.is_dir())
        .find(|c| image_folder.as_ref() != Some(&canonical_or_same(c)))
        .cloned()
}

fn canonical_or_same(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The path the save dialog starts with: `<stem>-view.<ext>` in the first of `candidates` that is not the image's folder; the bare name
/// when there is none (the dialog then uses its own last folder).
pub fn suggested_path(image_path: &Path, format: Format, candidates: &[PathBuf]) -> PathBuf {
    let name = format!("{}-view.{}", stem_of(image_path), format.extension());
    match default_folder(candidates, image_path) {
        Some(folder) => folder.join(name),
        None => PathBuf::from(name),
    }
}

/// `path` with the extension of `format` when it has none of its kind (a dialog that does not add it by itself).
pub fn with_extension(path: PathBuf, format: Format) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| format.accepts(&e.to_string_lossy()))
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(format.extension());
    PathBuf::from(name)
}

/// Whether `target` is one of the files that are open (the first image and the second image of a comparison), whatever name it is
/// reached by.
fn is_open(target: &Path, open: &[&Path]) -> bool {
    let target = canonical_or_same(target);
    open.iter().any(|path| canonical_or_same(path) == target)
}

const REPLACES_OPEN_FILE: &str =
    "The export cannot replace the file that is open. Pick another name.";

/// Writes the encoded frame to `target`: to a temporary name in the same folder first, then renamed over the target. The files that
/// are open (`open`) are refused as a target, whatever name they are reached by.
pub fn write_frame(
    frame: Frame,
    format: Format,
    quality: u8,
    target: &Path,
    open: &[&Path],
) -> Result<(), String> {
    if is_open(target, open) {
        return Err(REPLACES_OPEN_FILE.to_owned());
    }
    let name = target
        .file_name()
        .ok_or_else(|| "The export needs a file name.".to_owned())?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(".siderea-show-export");
    let temporary = target.with_file_name(temporary_name);
    let written = (|| -> Result<(), String> {
        let file = File::create(&temporary).map_err(|e| write_error(target, &e))?;
        let mut out = BufWriter::new(file);
        frame
            .encode(format, quality, &mut out)
            .map_err(|e| match e {
                EncodeError::Write(e) => format!("{} could not be written: {e}", target.display()),
                other => other.to_string(),
            })?;
        out.flush().map_err(|e| write_error(target, &e))?;
        out.into_inner()
            .map_err(|e| write_error(target, e.error()))?
            .sync_all()
            .map_err(|e| write_error(target, &e))?;
        fs::rename(&temporary, target).map_err(|e| write_error(target, &e))
    })();
    if written.is_err() {
        // The half file is ours; the target was never touched.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_error(target: &Path, error: &std::io::Error) -> String {
    format!("{} could not be written: {error}", target.display())
}

/// Renders the view, burns the info line in and writes the file; returns the path it was written to. `second` is the second image of a
/// comparison: it is open too and never a target.
pub fn export_to_file(
    shown: &Shown,
    request: &ExportRequest,
    second: Option<&Path>,
) -> Result<PathBuf, String> {
    ensure_same_image(shown, request)?;
    let path = request
        .path
        .clone()
        .ok_or_else(|| "The export has no target file.".to_owned())?;
    let with_ending = with_extension(path.clone(), request.format);
    let first = shown.document().path.as_path();
    let open: Vec<&Path> = std::iter::once(first).chain(second).collect();
    // Before the "exists" hint below: telling the user to type the full name of a file that is open would lead them to a second refusal.
    if is_open(&with_ending, &open) {
        return Err(REPLACES_OPEN_FILE.to_owned());
    }
    // The dialog confirmed the name the user typed. An ending added here makes another file, which the dialog never asked about.
    // `symlink_metadata` also sees a dangling link, which a rename would replace.
    if with_ending != path && fs::symlink_metadata(&with_ending).is_ok() {
        return Err(format!(
            "{} already exists. Type a name that ends in .{} to replace it, or pick another name.",
            with_ending.display(),
            request.format.extension()
        ));
    }
    let path = with_ending;
    let mut frame = render_frame(shown)?;
    if let Some(overlay) = &request.overlay {
        frame.burn(overlay);
    }
    write_frame(frame, request.format, request.quality, &path, &open)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use show_session::Session;

    /// A temporary folder that goes away with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(tag: &str) -> Folder {
            let path = std::env::temp_dir().join(format!(
                "show-app-export-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn card(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(80, b' ');
        bytes
    }

    /// A 16-bit mono FITS file (BZERO 32768, so the stored values are unsigned ADU) of `width` x `height` with the pixel values of
    /// `value(x, y)`.
    fn write_fits(path: &Path, width: usize, height: usize, value: impl Fn(usize, usize) -> u16) {
        let mut bytes = Vec::new();
        for text in [
            "SIMPLE  =                    T",
            "BITPIX  =                   16",
            "NAXIS   =                    2",
            &format!("NAXIS1  = {width:>20}"),
            &format!("NAXIS2  = {height:>20}"),
            "BZERO   =                32768",
            "BSCALE  =                    1",
            "END",
        ] {
            bytes.extend(card(text));
        }
        bytes.resize(2880, b' ');
        // FITS rows run bottom to top; the first stored row is the bottom of the picture.
        for y in (0..height).rev() {
            for x in 0..width {
                let stored = (i32::from(value(x, y)) - 32768) as i16;
                bytes.extend(stored.to_be_bytes());
            }
        }
        bytes.resize(bytes.len().div_ceil(2880) * 2880, 0);
        fs::write(path, bytes).unwrap();
    }

    /// A session showing a FITS file of a ramp: pixel `(x, y)` holds `(x + y * width) * 1000`.
    fn shown_ramp(folder: &Folder, auto: bool) -> (Session, PathBuf) {
        let path = folder.0.join("ramp.fits");
        write_fits(&path, 8, 6, |x, y| ((x + y * 8) * 1000) as u16);
        let session = Session::with_auto(auto);
        session.open(&path).unwrap();
        (session, path)
    }

    fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes)).unwrap();
        let image = image::DynamicImage::from_decoder(decoder)
            .unwrap()
            .to_rgb8();
        (image.width(), image.height(), image.into_raw())
    }

    fn encode_to_vec(frame: &Frame, format: Format, quality: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        let copy = Frame {
            width: frame.width,
            height: frame.height,
            rgba: frame.rgba.clone(),
        };
        copy.encode(format, quality, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_png_has_the_size_of_the_image_and_the_pixels_of_the_render() {
        let folder = Folder::new("png");
        // Auto off: a linear stretch over the display range, so a pixel is its ADU over 65535 (the range of a 16-bit file).
        let (session, _) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        let frame = render_frame(&shown).unwrap();
        let (width, height, pixels) = decode_png(&encode_to_vec(&frame, Format::Png, 90));
        assert_eq!((width, height), (8, 6));
        for y in 0..6usize {
            for x in 0..8usize {
                let expected = ((x + y * 8) * 1000) as f32 / 65535.0 * 255.0;
                let at = (y * 8 + x) * 3;
                for channel in 0..3 {
                    assert!(
                        (f32::from(pixels[at + channel]) - expected).abs() <= 1.0,
                        "pixel ({x}, {y}) channel {channel}: {} against {expected}",
                        pixels[at + channel]
                    );
                }
            }
        }
    }

    #[test]
    fn an_auto_stretched_view_exports_what_the_window_would_draw_at_100_percent() {
        let folder = Folder::new("auto");
        // A dark frame: about 500 to 1000 ADU of 65535. Linear it is nearly black, the auto stretch lifts it.
        let path = folder.0.join("dark.fits");
        write_fits(&path, 8, 6, |x, y| (500 + (x + y * 8) * 10) as u16);
        let open = |auto: bool| {
            let session = Session::with_auto(auto);
            session.open(&path).unwrap();
            session
        };
        let (auto, linear) = (open(true), open(false));
        let shown = auto.snapshot().unwrap();
        let frame = render_frame(&shown).unwrap();
        let drawn = shown
            .render(&ViewRequest {
                x0: 0.0,
                y0: 0.0,
                scale: 1.0,
                out_w: 8,
                out_h: 6,
                channel: ChannelView::Rgb,
            })
            .unwrap();
        assert_eq!(frame.rgba, drawn);
        let middle = (3 * 8 + 4) * 4;
        let lifted = frame.rgba[middle];
        let flat = render_frame(&linear.snapshot().unwrap()).unwrap().rgba[middle];
        assert!(flat < 10, "linear {flat}");
        assert!(lifted > 30, "auto {lifted}");
    }

    #[test]
    fn a_jpeg_has_the_size_of_the_image_and_keeps_the_brightness_within_the_loss() {
        let folder = Folder::new("jpeg");
        let path = folder.0.join("flat.fits");
        // A flat grey half-way up the range: JPEG keeps a flat colour nearly exact.
        write_fits(&path, 16, 16, |_, _| 32768);
        let session = Session::with_auto(false);
        session.open(&path).unwrap();
        let frame = render_frame(&session.snapshot().unwrap()).unwrap();
        let bytes = encode_to_vec(&frame, Format::Jpeg, 90);
        assert_eq!(
            &bytes[..2],
            &[0xFF, 0xD8],
            "a JPEG starts with the SOI marker"
        );
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert_eq!((decoded.width(), decoded.height()), (16, 16));
        let expected = 32768.0_f32 / 65535.0 * 255.0;
        let middle = decoded.get_pixel(8, 8);
        for channel in 0..3 {
            assert!(
                (f32::from(middle[channel]) - expected).abs() <= 3.0,
                "channel {channel}: {} against {expected}",
                middle[channel]
            );
        }
    }

    #[test]
    fn a_lower_jpeg_quality_makes_a_smaller_file() {
        let folder = Folder::new("quality");
        let path = folder.0.join("noise.fits");
        write_fits(&path, 64, 64, |x, y| {
            ((x * 7919 + y * 104_729) % 65_536) as u16
        });
        let session = Session::with_auto(false);
        session.open(&path).unwrap();
        let frame = render_frame(&session.snapshot().unwrap()).unwrap();
        let high = encode_to_vec(&frame, Format::Jpeg, 95).len();
        let low = encode_to_vec(&frame, Format::Jpeg, 20).len();
        assert!(low < high, "{low} against {high}");
    }

    #[test]
    fn the_export_writes_the_chosen_file_and_leaves_no_temporary_file() {
        let folder = Folder::new("write");
        let (session, opened) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        let target = folder.0.join("out").join("ramp-view.png");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let request = ExportRequest {
            path: Some(target.clone()),
            format: Format::Png,
            quality: 90,
            overlay: None,
            image_id: None,
        };
        let written = export_to_file(&shown, &request, None).unwrap();
        assert_eq!(written, target);
        let (width, height, _) = decode_png(&fs::read(&target).unwrap());
        assert_eq!((width, height), (8, 6));
        let names: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("ramp-view.png")]);
        // The opened file is untouched.
        assert!(opened.exists());
    }

    #[test]
    fn the_opened_file_is_never_a_target() {
        let folder = Folder::new("protect");
        // A PNG that is open can be exported as a PNG to its own name: that must not replace the original.
        let opened = folder.0.join("sky.png");
        image::RgbImage::from_pixel(5, 4, image::Rgb([10, 20, 30]))
            .save(&opened)
            .unwrap();
        let session = Session::with_auto(false);
        session.open(&opened).unwrap();
        let shown = session.snapshot().unwrap();
        let before = fs::read(&opened).unwrap();
        for target in [opened.clone(), folder.0.join(".").join("sky.png")] {
            let request = ExportRequest {
                path: Some(target),
                format: Format::Png,
                quality: 90,
                overlay: None,
                image_id: None,
            };
            let error = export_to_file(&shown, &request, None).unwrap_err();
            assert!(
                error.contains("cannot replace the file that is open"),
                "{error}"
            );
        }
        assert_eq!(
            fs::read(&opened).unwrap(),
            before,
            "the opened file changed"
        );
    }

    #[test]
    fn a_failed_write_leaves_neither_the_target_nor_a_temporary_file() {
        let folder = Folder::new("failed");
        let (session, opened) = shown_ramp(&folder, false);
        let frame = render_frame(&session.snapshot().unwrap()).unwrap();
        // A folder of that name makes the final rename fail after the encode.
        let target = folder.0.join("taken.png");
        fs::create_dir_all(target.join("inside")).unwrap();
        let result = write_frame(frame, Format::Png, 90, &target, &[&opened]);
        assert!(result.is_err());
        assert!(target.is_dir());
        let leftovers: Vec<_> = fs::read_dir(&folder.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("siderea-show-export"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn the_suggested_path_is_not_in_the_folder_of_the_image() {
        let folder = Folder::new("suggest");
        let pictures = folder.0.join("Pictures");
        let desktop = folder.0.join("Desktop");
        fs::create_dir_all(&pictures).unwrap();
        fs::create_dir_all(&desktop).unwrap();
        let candidates = vec![pictures.clone(), desktop.clone()];
        // The image lives elsewhere: the first candidate.
        let image = folder.0.join("Lights").join("M31.fits");
        assert_eq!(
            suggested_path(&image, Format::Png, &candidates),
            pictures.join("M31-view.png")
        );
        // The image lives in the Pictures folder: the dialog starts at the Desktop instead.
        let image = pictures.join("M31.fits");
        assert_eq!(
            suggested_path(&image, Format::Jpeg, &candidates),
            desktop.join("M31-view.jpg")
        );
        // The same folder reached through a different spelling counts as the same folder.
        let image = pictures.join("..").join("Pictures").join("M31.fits");
        assert_eq!(
            suggested_path(&image, Format::Png, &candidates),
            desktop.join("M31-view.png")
        );
        // Every candidate is the image folder, or there is none: only the name, so no folder is suggested.
        let image = pictures.join("M31.fits");
        assert_eq!(
            suggested_path(&image, Format::Png, std::slice::from_ref(&pictures)),
            PathBuf::from("M31-view.png")
        );
        assert_eq!(
            suggested_path(&image, Format::Png, &[]),
            PathBuf::from("M31-view.png")
        );
    }

    #[test]
    fn the_name_drops_the_extension_and_the_fits_in_front_of_fz() {
        let none: [PathBuf; 0] = [];
        let name = |p: &str| suggested_path(Path::new(p), Format::Png, &none);
        assert_eq!(name("/a/M31.fits"), PathBuf::from("M31-view.png"));
        assert_eq!(name("/a/M31.fits.fz"), PathBuf::from("M31-view.png"));
        assert_eq!(name("/a/M31.FIT.FZ"), PathBuf::from("M31-view.png"));
        assert_eq!(name("/a/Light_01.xisf"), PathBuf::from("Light_01-view.png"));
        assert_eq!(name("/a/M.31.tif"), PathBuf::from("M.31-view.png"));
    }

    #[test]
    fn a_target_gets_the_extension_of_its_format_when_it_lacks_one() {
        let png = |p: &str| with_extension(PathBuf::from(p), Format::Png);
        assert_eq!(png("/a/b"), PathBuf::from("/a/b.png"));
        assert_eq!(png("/a/b.PNG"), PathBuf::from("/a/b.PNG"));
        assert_eq!(png("/a/b.jpg"), PathBuf::from("/a/b.jpg.png"));
        let jpeg = |p: &str| with_extension(PathBuf::from(p), Format::Jpeg);
        assert_eq!(jpeg("/a/b.jpeg"), PathBuf::from("/a/b.jpeg"));
        assert_eq!(jpeg("/a/b.jpg"), PathBuf::from("/a/b.jpg"));
        assert_eq!(jpeg("/a/b"), PathBuf::from("/a/b.jpg"));
    }

    fn body(json: &str, rgba: &[u8]) -> Vec<u8> {
        let mut bytes = (json.len() as u32).to_le_bytes().to_vec();
        bytes.extend(json.as_bytes());
        bytes.extend(rgba);
        bytes
    }

    #[test]
    fn a_request_body_is_read_with_its_info_line_picture() {
        let rgba = vec![9u8; 3 * 2 * 4];
        let json =
            r#"{"path":"/x/y.png","format":"jpeg","quality":70,"overlay":{"width":3,"height":2}}"#;
        let request = parse_body(&body(json, &rgba)).unwrap();
        assert_eq!(request.path, Some(PathBuf::from("/x/y.png")));
        assert_eq!(request.format, Format::Jpeg);
        assert_eq!(request.quality, 70);
        assert_eq!(
            request.overlay,
            Some(Overlay {
                width: 3,
                height: 2,
                rgba
            })
        );
        // Without a quality, a format or a picture: PNG, the default quality, no overlay.
        let request = parse_body(&body(r#"{}"#, &[])).unwrap();
        assert_eq!(request.format, Format::Png);
        assert_eq!(request.quality, DEFAULT_JPEG_QUALITY);
        assert!(request.path.is_none() && request.overlay.is_none());
    }

    #[test]
    fn a_malformed_request_body_is_an_error_not_a_panic() {
        let json = r#"{"overlay":{"width":3,"height":2}}"#;
        assert!(parse_body(&[]).is_err());
        assert!(parse_body(&[200, 0, 0, 0, 1]).is_err());
        assert!(parse_body(&body("not json", &[])).is_err());
        // The picture is shorter or longer than its header says.
        assert!(parse_body(&body(json, &[0; 23])).is_err());
        assert!(parse_body(&body(json, &[0; 25])).is_err());
        // Absurd sizes are refused before anything is allocated for them.
        assert!(
            parse_body(&body(
                r#"{"overlay":{"width":4000000000,"height":4000000000}}"#,
                &[]
            ))
            .is_err()
        );
        assert!(parse_body(&body(r#"{"format":"gif"}"#, &[])).is_err());
        // A quality outside 1..=100 is brought into it.
        assert_eq!(
            parse_body(&body(r#"{"quality":0}"#, &[])).unwrap().quality,
            1
        );
        assert_eq!(
            parse_body(&body(r#"{"quality":250}"#, &[]))
                .unwrap()
                .quality,
            100
        );
    }

    #[test]
    fn the_info_line_is_blended_into_the_bottom_left_corner() {
        let mut frame = Frame {
            width: 20,
            height: 20,
            rgba: [100, 100, 100, 255].repeat(400),
        };
        // A 4 x 2 picture: the left half opaque white, the right half half-transparent black.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            rgba.extend([255, 255, 255, 255].repeat(2));
            rgba.extend([0, 0, 0, 128].repeat(2));
        }
        frame.burn(&Overlay {
            width: 4,
            height: 2,
            rgba,
        });
        // Margin = height / 2 = 1: the picture covers x 1..5 and y 17..19.
        let at = |x: usize, y: usize| frame.rgba[(y * 20 + x) * 4..(y * 20 + x) * 4 + 4].to_vec();
        assert_eq!(at(1, 17), vec![255, 255, 255, 255]);
        assert_eq!(at(2, 18), vec![255, 255, 255, 255]);
        assert_eq!(at(3, 17), vec![50, 50, 50, 255]);
        assert_eq!(at(5, 17), vec![100, 100, 100, 255], "outside on the right");
        assert_eq!(at(1, 16), vec![100, 100, 100, 255], "above");
        assert_eq!(at(1, 19), vec![100, 100, 100, 255], "below, the margin");
        assert_eq!(at(0, 17), vec![100, 100, 100, 255], "left of the margin");
    }

    #[test]
    fn an_info_line_picture_wider_or_taller_than_the_image_is_cut() {
        let mut frame = Frame {
            width: 4,
            height: 3,
            rgba: [0, 0, 0, 255].repeat(12),
        };
        frame.burn(&Overlay {
            width: 40,
            height: 30,
            rgba: [255, 255, 255, 255].repeat(1200),
        });
        assert_eq!(frame.rgba.len(), 48);
        // The margin is kept at most up to the last column, so the cut picture covers that column in every row and nothing else.
        let white: Vec<(usize, usize)> = (0..3)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.rgba[(y * 4 + x) * 4] == 255)
            .collect();
        assert_eq!(white, vec![(3, 0), (3, 1), (3, 2)]);
    }

    #[test]
    fn a_folder_that_does_not_exist_is_no_default() {
        let folder = Folder::new("missing");
        let desktop = folder.0.join("Desktop");
        fs::create_dir_all(&desktop).unwrap();
        // Pictures is not there (a Linux home without one): the dialog must not be sent to it.
        let candidates = vec![folder.0.join("Pictures"), desktop.clone()];
        let image = folder.0.join("Lights").join("M31.fits");
        assert_eq!(
            suggested_path(&image, Format::Png, &candidates),
            desktop.join("M31-view.png")
        );
        assert_eq!(
            suggested_path(&image, Format::Png, &candidates[..1]),
            PathBuf::from("M31-view.png")
        );
    }

    #[test]
    fn an_extension_added_after_the_dialog_does_not_replace_a_file_it_never_asked_about() {
        let folder = Folder::new("extension");
        let (session, _) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        let existing = folder.0.join("foo.png");
        fs::write(&existing, b"precious").unwrap();
        // The user typed "foo"; the dialog confirmed nothing about foo.png.
        let request = ExportRequest {
            path: Some(folder.0.join("foo")),
            format: Format::Png,
            quality: 90,
            overlay: None,
            image_id: None,
        };
        let error = export_to_file(&shown, &request, None).unwrap_err();
        assert!(error.contains("already exists"), "{error}");
        assert_eq!(fs::read(&existing).unwrap(), b"precious");
        // A free name gets its extension.
        let request = ExportRequest {
            path: Some(folder.0.join("bar")),
            ..request
        };
        assert_eq!(
            export_to_file(&shown, &request, None).unwrap(),
            folder.0.join("bar.png")
        );
    }

    #[test]
    fn a_write_error_is_not_reported_as_an_encode_error() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("No space left on device"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let frame = Frame {
            width: 2,
            height: 2,
            rgba: [1, 2, 3, 255].repeat(4),
        };
        let message = frame.encode(Format::Png, 90, Full).unwrap_err().to_string();
        assert!(message.contains("could not be written"), "{message}");
        assert!(message.contains("No space left"), "{message}");
    }

    fn request_for(path: PathBuf, image_id: Option<u64>) -> ExportRequest {
        ExportRequest {
            path: Some(path),
            format: Format::Png,
            quality: 90,
            overlay: None,
            image_id,
        }
    }

    #[test]
    fn the_second_image_of_a_comparison_is_never_a_target() {
        let folder = Folder::new("second");
        let (session, _) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        let second = folder.0.join("other.png");
        image::RgbImage::from_pixel(3, 3, image::Rgb([1, 2, 3]))
            .save(&second)
            .unwrap();
        let before = fs::read(&second).unwrap();
        let error =
            export_to_file(&shown, &request_for(second.clone(), None), Some(&second)).unwrap_err();
        assert!(
            error.contains("cannot replace the file that is open"),
            "{error}"
        );
        assert_eq!(fs::read(&second).unwrap(), before);
        // Without a comparison the same name is an ordinary target.
        assert!(export_to_file(&shown, &request_for(second.clone(), None), None).is_ok());
    }

    #[test]
    fn an_export_of_another_image_than_the_one_asked_for_is_refused() {
        let folder = Folder::new("changed");
        let (session, _) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        let id = shown.view_info().image_id;
        let target = folder.0.join("out.png");
        let error =
            export_to_file(&shown, &request_for(target.clone(), Some(id + 1)), None).unwrap_err();
        assert!(
            error.contains("image changed while the dialog was open"),
            "{error}"
        );
        assert!(!target.exists(), "a file was written for the wrong image");
        // The image the window meant, or none named: exported.
        assert!(export_to_file(&shown, &request_for(target.clone(), Some(id)), None).is_ok());
        assert!(export_to_file(&shown, &request_for(folder.0.join("b.png"), None), None).is_ok());
    }

    #[test]
    fn the_image_id_travels_in_the_request_body() {
        let request = parse_body(&body(r#"{"imageId":7}"#, &[])).unwrap();
        assert_eq!(request.image_id, Some(7));
        assert_eq!(parse_body(&body(r#"{}"#, &[])).unwrap().image_id, None);
    }

    #[test]
    fn a_render_that_is_too_large_says_so_in_terms_of_the_image() {
        assert_eq!(
            render_error(&SessionError::Render(RenderError::TooLarge)),
            "The image is too large to export (more than 64 megapixels, or wider or taller than 32768 pixels)."
        );
        assert_eq!(render_error(&SessionError::NotOpen), "No file is open.");
    }

    #[test]
    fn a_typed_name_that_ends_up_as_the_open_file_is_refused_without_the_hint_to_type_it_in_full() {
        let folder = Folder::new("ending-open");
        let opened = folder.0.join("sky.png");
        image::RgbImage::from_pixel(5, 4, image::Rgb([10, 20, 30]))
            .save(&opened)
            .unwrap();
        let session = Session::with_auto(false);
        session.open(&opened).unwrap();
        let shown = session.snapshot().unwrap();
        // "sky" gets ".png", which is the file that is open.
        let error =
            export_to_file(&shown, &request_for(folder.0.join("sky"), None), None).unwrap_err();
        assert!(
            error.contains("cannot replace the file that is open"),
            "{error}"
        );
        assert!(!error.contains("already exists"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_link_with_the_added_ending_counts_as_a_file_that_exists() {
        let folder = Folder::new("dangling");
        let (session, _) = shown_ramp(&folder, false);
        let shown = session.snapshot().unwrap();
        std::os::unix::fs::symlink(folder.0.join("nowhere"), folder.0.join("foo.png")).unwrap();
        let error =
            export_to_file(&shown, &request_for(folder.0.join("foo"), None), None).unwrap_err();
        assert!(error.contains("already exists"), "{error}");
        assert!(
            fs::symlink_metadata(folder.0.join("foo.png"))
                .unwrap()
                .is_symlink()
        );
    }
}
