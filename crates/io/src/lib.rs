//! Image readers of Siderea Show: FITS, XISF, TIFF, PNG and JPEG.
//!
//! [`open`] reads the headers of a file into a [`Document`]; [`read_image`] decodes one image of it on demand.
//! Readers never panic on malformed input: sizes taken from a header are checked against the file length before
//! any memory is reserved, and every problem is reported as an [`Error`] with a readable message.

mod derived;
mod fits;
mod raster;
mod xisf;

/// Most samples (width x height x channels) of one image any reader opens; the decoded planes need 4 bytes each. One limit for the
/// whole workspace, defined in `show-core` so that images made from a decoded one (debayer) obey it too.
pub(crate) use show_core::MAX_SAMPLES;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub use derived::{Derived, derive};
pub use show_core::{BayerPattern, Image, RawScale, SampleKind};

/// File format of a [`Document`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Fits,
    Xisf,
    Tiff,
    Png,
    Jpeg,
}

/// Typed value of a header card.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Empty,
}

/// Where a header card comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardSource {
    Fits,
    FitsCompression,
    XisfProperty,
    Exif,
    File,
}

/// One header entry: FITS keyword card, XISF property or a field of a raster file.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderCard {
    pub key: String,
    pub value: Value,
    pub comment: Option<String>,
    pub source: CardSource,
}

/// What an HDU holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HduKind {
    Image,
    Table { rows: u64 },
    Empty,
}

/// Geometry and sample format of an image HDU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub width: usize,
    pub height: usize,
    /// Number of planes: 1 = mono, 3 = RGB, anything else is a cube whose planes are picked one by one.
    pub depth: usize,
    pub sample: SampleKind,
    /// Compression of the pixel data, e.g. the tile algorithm `RICE_1` of a FITS image or the codec of an XISF
    /// block with its shuffling flag (`zlib`, `lz4+sh`); `None` for plain data.
    pub compression: Option<String>,
}

/// One header-data unit of a file (for XISF: one image).
#[derive(Debug, Clone, PartialEq)]
pub struct Hdu {
    pub index: usize,
    pub name: String,
    pub kind: HduKind,
    pub header: Vec<HeaderCard>,
    pub info: Option<ImageInfo>,
}

/// An opened file: headers only, pixel data is decoded by [`read_image`].
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub path: PathBuf,
    pub format: Format,
    pub hdus: Vec<Hdu>,
}

/// Reader error; the messages are readable English sentences meant for the UI.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The file could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Malformed(String),
    #[error("{0}")]
    Unsupported(String),
}

const EXTENSIONS: [&str; 10] = [
    "fit", "fits", "fts", "fz", "xisf", "tif", "tiff", "png", "jpg", "jpeg",
];

/// True for the file extensions the viewer opens (case-insensitive).
pub fn supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Detects the format from the leading bytes, falling back to the extension.
fn detect_format(path: &Path, head: &[u8]) -> Option<Format> {
    if head.starts_with(b"SIMPLE  =") {
        return Some(Format::Fits);
    }
    if head.starts_with(b"XISF0100") {
        return Some(Format::Xisf);
    }
    if head.starts_with(b"II*\0")
        || head.starts_with(b"MM\0*")
        || head.starts_with(b"II+\0")
        || head.starts_with(b"MM\0+")
    {
        return Some(Format::Tiff);
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Format::Png);
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Format::Jpeg);
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "fit" | "fits" | "fts" | "fz" => Some(Format::Fits),
        // `.xish` is the header of a distributed XISF; the XISF reader explains that it is not supported.
        "xisf" | "xish" => Some(Format::Xisf),
        "tif" | "tiff" => Some(Format::Tiff),
        "png" => Some(Format::Png),
        "jpg" | "jpeg" => Some(Format::Jpeg),
        _ => None,
    }
}

/// Reads the headers of a file. Dispatches by magic bytes first, then by extension.
pub fn open(path: &Path) -> Result<Document, Error> {
    let mut head = Vec::with_capacity(16);
    File::open(path)?.take(16).read_to_end(&mut head)?;
    match detect_format(path, &head) {
        Some(Format::Fits) => fits::open(path),
        Some(Format::Xisf) => xisf::open(path),
        Some(format @ (Format::Tiff | Format::Png | Format::Jpeg)) => raster::open(path, format),
        None => Err(Error::Unsupported(
            "This file type is not supported. Siderea Show opens FITS, XISF, TIFF, PNG and JPEG files.".into(),
        )),
    }
}

/// Decodes one image of an opened document. `plane` picks a slice of a cube (or one channel of an RGB image);
/// `None` reads the first plane of a cube, the three planes of an RGB image or the single plane of a mono image.
/// A missing HDU or plane is reported as `Error::Malformed` too (the contract has no separate caller-error variant).
pub fn read_image(doc: &Document, hdu: usize, plane: Option<usize>) -> Result<Image, Error> {
    match doc.format {
        Format::Fits => fits::read_image(doc, hdu, plane),
        Format::Xisf => xisf::read_image(doc, hdu, plane),
        Format::Tiff | Format::Png | Format::Jpeg => raster::read_image(doc, hdu, plane),
    }
}

#[cfg(test)]
mod tests {
    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        let manifest =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
                .expect("workspace manifest is readable");
        let needle = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.contains(&needle),
            "workspace version is not {}",
            env!("CARGO_PKG_VERSION")
        );
    }
}
