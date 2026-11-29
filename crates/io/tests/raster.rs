//! TIFF, PNG and JPEG reader tests. Every file is generated here: PNG and JPEG with the `image` encoders, TIFF with
//! the `tiff` encoder, and anything the encoders cannot write (palette, planar, hostile headers) with the small
//! hand-made writers below.

mod common;

use common::TempDir;
use flate2::Crc;
use flate2::write::ZlibEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use show_io::{
    CardSource, Document, Error, Format, HduKind, HeaderCard, Image, SampleKind, Value, open,
    read_image,
};
use std::io::{Cursor, Write};
use std::path::Path;
use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype};
use tiff::tags::Tag;

// ---- helpers -----------------------------------------------------------------------------------------------------

fn load(path: &Path) -> (Document, Image) {
    let doc = open(path).expect("open");
    let img = read_image(&doc, 0, None).expect("read_image");
    (doc, img)
}

fn card<'a>(doc: &'a Document, key: &str) -> Option<&'a HeaderCard> {
    doc.hdus[0].header.iter().find(|c| c.key == key)
}

fn text(doc: &Document, key: &str) -> String {
    match card(doc, key) {
        Some(HeaderCard {
            value: Value::Text(t),
            ..
        }) => t.clone(),
        other => panic!("no text card {key}: {other:?}"),
    }
}

fn int(doc: &Document, key: &str) -> i64 {
    match card(doc, key) {
        Some(HeaderCard {
            value: Value::Int(v),
            ..
        }) => *v,
        other => panic!("no int card {key}: {other:?}"),
    }
}

fn u16_ne(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

fn png(w: u32, h: u32, data: &[u8], color: ExtendedColorType, exif: Option<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = PngEncoder::new(&mut out);
    if let Some(exif) = exif {
        enc.set_exif_metadata(exif).expect("png exif");
    }
    enc.write_image(data, w, h, color).expect("png encode");
    out
}

fn jpeg(w: u32, h: u32, data: &[u8], color: ExtendedColorType, exif: Option<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, 100);
    if let Some(exif) = exif {
        enc.set_exif_metadata(exif).expect("jpeg exif");
    }
    enc.write_image(data, w, h, color).expect("jpeg encode");
    out
}

#[derive(Clone, Copy, Debug)]
enum Comp {
    None,
    Lzw,
    Deflate,
    PackBits,
}

impl Comp {
    const ALL: [Comp; 4] = [Comp::None, Comp::Lzw, Comp::Deflate, Comp::PackBits];

    fn encoder(self) -> Compression {
        match self {
            Comp::None => Compression::Uncompressed,
            Comp::Lzw => Compression::Lzw,
            Comp::Deflate => Compression::Deflate(DeflateLevel::Balanced),
            Comp::PackBits => Compression::Packbits,
        }
    }

    /// What `ImageInfo.compression` and the "Compression" card are expected to say.
    fn name(self) -> &'static str {
        match self {
            Comp::None => "None",
            Comp::Lzw => "LZW",
            Comp::Deflate => "Deflate",
            Comp::PackBits => "PackBits",
        }
    }
}

macro_rules! tiff_with {
    ($comp:expr, $color:ty, $w:expr, $h:expr, $data:expr) => {{
        let mut cur = Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut cur)
            .expect("tiff encoder")
            .with_compression($comp.encoder());
        enc.write_image::<$color>($w, $h, $data)
            .expect("tiff encode");
        cur.into_inner()
    }};
}

// ---- hand-made TIFF ----------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Entry {
    tag: u16,
    ty: u16,
    count: u32,
    value: Vec<u8>,
}

fn short(tag: u16, v: &[u16]) -> Entry {
    Entry {
        tag,
        ty: 3,
        count: v.len() as u32,
        value: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}

fn long(tag: u16, v: &[u32]) -> Entry {
    Entry {
        tag,
        ty: 4,
        count: v.len() as u32,
        value: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}

fn ascii(tag: u16, s: &str) -> Entry {
    let mut value = s.as_bytes().to_vec();
    value.push(0);
    Entry {
        tag,
        ty: 2,
        count: value.len() as u32,
        value,
    }
}

fn rational(tag: u16, n: u32, d: u32) -> Entry {
    let mut value = n.to_le_bytes().to_vec();
    value.extend(d.to_le_bytes());
    Entry {
        tag,
        ty: 5,
        count: 1,
        value,
    }
}

/// One little-endian IFD placed at `at`, followed by the values that do not fit into the 4-byte field.
fn ifd(mut entries: Vec<Entry>, at: u32) -> Vec<u8> {
    entries.sort_by_key(|e| e.tag);
    let table = 2 + 12 * entries.len() + 4;
    let mut out = (entries.len() as u16).to_le_bytes().to_vec();
    let mut extra = Vec::new();
    for e in &entries {
        out.extend(e.tag.to_le_bytes());
        out.extend(e.ty.to_le_bytes());
        out.extend(e.count.to_le_bytes());
        if e.value.len() <= 4 {
            let mut v = e.value.clone();
            v.resize(4, 0);
            out.extend(v);
        } else {
            let off = at as usize + table + extra.len();
            out.extend((off as u32).to_le_bytes());
            extra.extend(&e.value);
            if extra.len() % 2 == 1 {
                extra.push(0);
            }
        }
    }
    out.extend(0u32.to_le_bytes());
    out.extend(extra);
    out
}

/// A classic TIFF: header, `data` at offset 8, then the IFD.
fn raw_tiff(entries: Vec<Entry>, data: &[u8]) -> Vec<u8> {
    let at = (8 + data.len() + data.len() % 2) as u32;
    let mut out = b"II*\0".to_vec();
    out.extend(at.to_le_bytes());
    out.extend(data);
    out.resize(at as usize, 0);
    out.extend(ifd(entries, at));
    out
}

/// Structural entries of an image whose single strip (or `strips` planar strips) starts at offset 8.
fn image_entries(
    w: u32,
    h: u32,
    bits: u16,
    samples: u16,
    photometric: u16,
    strips: &[(u32, u32)],
) -> Vec<Entry> {
    vec![
        long(256, &[w]),
        long(257, &[h]),
        short(258, &vec![bits; samples as usize]),
        short(259, &[1]),
        short(262, &[photometric]),
        long(273, &strips.iter().map(|s| s.0).collect::<Vec<_>>()),
        short(277, &[samples]),
        long(278, &[h]),
        long(279, &strips.iter().map(|s| s.1).collect::<Vec<_>>()),
    ]
}

/// Little-endian TIFF structure with the Exif tags a camera writes.
fn exif_tiff() -> Vec<u8> {
    let ifd0 = |ptr: u32| {
        vec![
            ascii(0x010F, "TestMake"),
            ascii(0x0110, "TestCam 7"),
            ascii(0x0131, "TestSoft 1.2"),
            long(0x8769, &[ptr]),
        ]
    };
    let ifd0_len = ifd(ifd0(0), 8).len() as u32;
    let exif_at = 8 + ifd0_len;
    let mut out = b"II*\0".to_vec();
    out.extend(8u32.to_le_bytes());
    out.extend(ifd(ifd0(exif_at), 8));
    out.extend(ifd(
        vec![
            rational(0x829A, 1, 60),
            short(0x8827, &[800]),
            ascii(0x9003, "2026:11:29 21:15:00"),
        ],
        exif_at,
    ));
    out
}

fn assert_exif_cards(doc: &Document) {
    let exif = |key: &str| {
        let c = card(doc, key).unwrap_or_else(|| panic!("missing Exif card {key}"));
        assert_eq!(c.source, CardSource::Exif, "{key}");
        c.value.clone()
    };
    assert_eq!(exif("Make"), Value::Text("TestMake".into()));
    assert_eq!(exif("Model"), Value::Text("TestCam 7".into()));
    assert_eq!(
        exif("DateTimeOriginal"),
        Value::Text("2026:11:29 21:15:00".into())
    );
    assert_eq!(exif("ISO"), Value::Int(800));
    match exif("ExposureTime") {
        Value::Float(v) => assert!((v - 1.0 / 60.0).abs() < 1e-9, "{v}"),
        other => panic!("ExposureTime: {other:?}"),
    }
}

// ---- hand-made PNG -----------------------------------------------------------------------------------------------

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend(crc.sum().to_be_bytes());
    out
}

/// PNG with `extra` chunks between IHDR and IDAT; `scanlines` are raw (every row preceded by its filter byte 0).
fn raw_png(
    w: u32,
    h: u32,
    bit_depth: u8,
    color_type: u8,
    extra: &[Vec<u8>],
    scanlines: &[u8],
) -> Vec<u8> {
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([bit_depth, color_type, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    for c in extra {
        out.extend(c);
    }
    let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(scanlines).unwrap();
    out.extend(chunk(b"IDAT", &z.finish().unwrap()));
    out.extend(chunk(b"IEND", &[]));
    out
}

// ---- PNG ---------------------------------------------------------------------------------------------------------

#[test]
fn png_gray8_is_read_top_down_and_marked_nonlinear() {
    let dir = TempDir::new();
    let data = [0u8, 10, 20, 30, 40, 255];
    let path = dir.write("g8.png", &png(3, 2, &data, ExtendedColorType::L8, None));
    let (doc, img) = load(&path);

    assert_eq!(doc.format, Format::Png);
    assert_eq!(doc.hdus.len(), 1);
    assert_eq!(doc.hdus[0].name, "Image");
    assert_eq!(doc.hdus[0].kind, HduKind::Image);
    let info = doc.hdus[0].info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.depth), (3, 2, 1));
    assert_eq!(info.sample, SampleKind::U8);

    assert_eq!((img.width, img.height), (3, 2));
    assert_eq!(img.planes, vec![vec![0.0, 10.0, 20.0, 30.0, 40.0, 255.0]]);
    assert_eq!(img.raw.kind, SampleKind::U8);
    assert_eq!((img.raw.bzero, img.raw.bscale), (0.0, 1.0));
    assert!(img.nonlinear);
    assert!(img.cfa.is_none());
}

#[test]
fn png_gray16_keeps_adu_and_is_not_nonlinear() {
    let dir = TempDir::new();
    let data = [0u16, 1000, 65535, 40000];
    let path = dir.write(
        "g16.png",
        &png(2, 2, &u16_ne(&data), ExtendedColorType::L16, None),
    );
    let (doc, img) = load(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::U16);
    assert_eq!(img.planes, vec![vec![0.0, 1000.0, 65535.0, 40000.0]]);
    assert_eq!(img.raw.kind, SampleKind::U16);
    assert!(!img.nonlinear);
    assert_eq!(img.display_range(), (0.0, 65535.0));
}

#[test]
fn png_rgb8_and_rgb16_split_into_three_planes() {
    let dir = TempDir::new();
    let rgb8 = [1u8, 2, 3, 4, 5, 6];
    let path = dir.write("c8.png", &png(2, 1, &rgb8, ExtendedColorType::Rgb8, None));
    let (doc, img) = load(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 3);
    assert_eq!(
        img.planes,
        vec![vec![1.0, 4.0], vec![2.0, 5.0], vec![3.0, 6.0]]
    );
    assert!(img.nonlinear);

    let rgb16 = [100u16, 200, 300, 40000, 50000, 65535];
    let path = dir.write(
        "c16.png",
        &png(2, 1, &u16_ne(&rgb16), ExtendedColorType::Rgb16, None),
    );
    let (_, img) = load(&path);
    assert_eq!(
        img.planes,
        vec![
            vec![100.0, 40000.0],
            vec![200.0, 50000.0],
            vec![300.0, 65535.0]
        ]
    );
    assert_eq!(img.raw.kind, SampleKind::U16);
    assert!(!img.nonlinear);
}

#[test]
fn png_alpha_is_dropped() {
    let dir = TempDir::new();
    let rgba = [10u8, 20, 30, 0, 40, 50, 60, 255];
    let path = dir.write("a.png", &png(2, 1, &rgba, ExtendedColorType::Rgba8, None));
    let (doc, img) = load(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 3);
    assert_eq!(
        img.planes,
        vec![vec![10.0, 40.0], vec![20.0, 50.0], vec![30.0, 60.0]]
    );

    let la = [7u8, 255, 9, 0];
    let path = dir.write("la.png", &png(2, 1, &la, ExtendedColorType::La8, None));
    let (doc, img) = load(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 1);
    assert_eq!(img.planes, vec![vec![7.0, 9.0]]);
}

#[test]
fn png_palette_becomes_rgb() {
    let dir = TempDir::new();
    let plte = chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
    // Two rows of two pixels, indices 0 1 / 1 0, 8 bits per index.
    let bytes = raw_png(2, 2, 8, 3, &[plte], &[0, 0, 1, 0, 1, 0]);
    let (doc, img) = load(&dir.write("p.png", &bytes));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 3);
    assert_eq!(text(&doc, "Color type"), "Palette");
    assert_eq!(
        img.planes,
        vec![
            vec![255.0, 0.0, 0.0, 255.0],
            vec![0.0, 0.0, 0.0, 0.0],
            vec![0.0, 255.0, 255.0, 0.0],
        ]
    );
}

#[test]
fn png_low_bit_depths_are_expanded_to_8_bit() {
    let dir = TempDir::new();
    // 4 bits per pixel: one row of two pixels, values 0 and 15 packed into one byte.
    let bytes = raw_png(2, 1, 4, 0, &[], &[0, 0x0F]);
    let (doc, img) = load(&dir.write("g4.png", &bytes));
    assert_eq!(int(&doc, "Bit depth"), 4);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::U8);
    assert_eq!(img.planes, vec![vec![0.0, 255.0]]);
    assert!(img.nonlinear);
}

#[test]
fn png_header_cards() {
    let dir = TempDir::new();
    let text_chunk = chunk(b"tEXt", b"Software\0PixInsight 1.9");
    let data = [1u8, 2, 3, 4, 5, 6];
    let bytes = raw_png(
        3,
        2,
        8,
        0,
        &[text_chunk],
        &[&[0u8][..], &data[..3], &[0u8][..], &data[3..]].concat(),
    );
    let (doc, _) = load(&dir.write("c.png", &bytes));
    let file = |key: &str| {
        let c = card(&doc, key).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(c.source, CardSource::File, "{key}");
        c.value.clone()
    };
    assert_eq!(file("Format"), Value::Text("PNG".into()));
    assert_eq!(file("Width"), Value::Int(3));
    assert_eq!(file("Height"), Value::Int(2));
    assert_eq!(file("Bit depth"), Value::Int(8));
    assert_eq!(file("Color type"), Value::Text("Grayscale".into()));
    assert_eq!(file("Compression"), Value::Text("Deflate".into()));
    assert_eq!(file("Software"), Value::Text("PixInsight 1.9".into()));
}

#[test]
fn png_exif_cards_come_from_the_exif_chunk() {
    let dir = TempDir::new();
    let bytes = png(1, 1, &[5], ExtendedColorType::L8, Some(exif_tiff()));
    let (doc, _) = load(&dir.write("e.png", &bytes));
    assert_exif_cards(&doc);
}

#[test]
fn png_16_bit_card_says_16() {
    let dir = TempDir::new();
    let path = dir.write(
        "b.png",
        &png(1, 1, &u16_ne(&[9]), ExtendedColorType::L16, None),
    );
    let doc = open(&path).unwrap();
    assert_eq!(int(&doc, "Bit depth"), 16);
}

// ---- JPEG --------------------------------------------------------------------------------------------------------

#[test]
fn jpeg_rgb_is_read_as_nonlinear_u8() {
    let dir = TempDir::new();
    // 16 x 8: left block red-ish, right block blue-ish; smooth blocks survive the lossy codec closely.
    let mut data = Vec::new();
    for _ in 0..8 {
        for x in 0..16 {
            data.extend(if x < 8 {
                [200u8, 40, 40]
            } else {
                [30, 30, 220]
            });
        }
    }
    let path = dir.write("c.jpg", &jpeg(16, 8, &data, ExtendedColorType::Rgb8, None));
    let (doc, img) = load(&path);

    assert_eq!(doc.format, Format::Jpeg);
    let info = doc.hdus[0].info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.depth), (16, 8, 3));
    assert_eq!(info.sample, SampleKind::U8);
    assert_eq!(img.planes.len(), 3);
    assert_eq!(img.raw.kind, SampleKind::U8);
    assert!(img.nonlinear);
    let near = |v: f32, want: f32| assert!((v - want).abs() <= 6.0, "{v} vs {want}");
    near(img.planes[0][2], 200.0);
    near(img.planes[1][2], 40.0);
    near(img.planes[2][2], 40.0);
    near(img.planes[0][13], 30.0);
    near(img.planes[2][13], 220.0);
    assert_eq!(text(&doc, "Format"), "JPEG");
    assert_eq!(int(&doc, "Bit depth"), 8);
    assert_eq!(text(&doc, "Compression"), "JPEG (DCT)");
}

#[test]
fn jpeg_gray_is_one_plane() {
    let dir = TempDir::new();
    let data = vec![120u8; 8 * 8];
    let path = dir.write("g.jpeg", &jpeg(8, 8, &data, ExtendedColorType::L8, None));
    let (doc, img) = load(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 1);
    assert_eq!(img.planes.len(), 1);
    assert!((img.planes[0][0] - 120.0).abs() <= 3.0);
    assert_eq!(text(&doc, "Color type"), "Grayscale");
}

#[test]
fn jpeg_exif_cards() {
    let dir = TempDir::new();
    let data = vec![100u8; 8 * 8 * 3];
    let bytes = jpeg(8, 8, &data, ExtendedColorType::Rgb8, Some(exif_tiff()));
    let (doc, _) = load(&dir.write("e.jpg", &bytes));
    assert_exif_cards(&doc);
    let software = card(&doc, "Software").expect("Software from Exif");
    assert_eq!(software.value, Value::Text("TestSoft 1.2".into()));
}

// ---- TIFF --------------------------------------------------------------------------------------------------------

#[test]
fn tiff_8_bit_gray_and_rgb_in_every_compression() {
    let dir = TempDir::new();
    for comp in Comp::ALL {
        let gray = [0u8, 1, 2, 3, 4, 250];
        let bytes = tiff_with!(comp, colortype::Gray8, 3, 2, &gray);
        let (doc, img) = load(&dir.write("g.tif", &bytes));
        assert_eq!(doc.format, Format::Tiff, "{comp:?}");
        let info = doc.hdus[0].info.as_ref().unwrap();
        assert_eq!((info.width, info.height, info.depth), (3, 2, 1), "{comp:?}");
        assert_eq!(info.sample, SampleKind::U8, "{comp:?}");
        let want_comp = match comp {
            Comp::None => None,
            other => Some(other.name().to_string()),
        };
        assert_eq!(info.compression, want_comp, "{comp:?}");
        assert_eq!(text(&doc, "Compression"), comp.name(), "{comp:?}");
        assert_eq!(
            img.planes,
            vec![vec![0.0, 1.0, 2.0, 3.0, 4.0, 250.0]],
            "{comp:?}"
        );
        assert!(img.nonlinear, "{comp:?}");

        let rgb = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let bytes = tiff_with!(comp, colortype::RGB8, 2, 2, &rgb);
        let (_, img) = load(&dir.write("c.tif", &bytes));
        assert_eq!(
            img.planes,
            vec![
                vec![1.0, 4.0, 7.0, 10.0],
                vec![2.0, 5.0, 8.0, 11.0],
                vec![3.0, 6.0, 9.0, 12.0]
            ],
            "{comp:?}"
        );
    }
}

#[test]
fn tiff_16_bit_gray_and_rgb_in_every_compression() {
    let dir = TempDir::new();
    for comp in Comp::ALL {
        let gray = [0u16, 500, 40000, 65535];
        let bytes = tiff_with!(comp, colortype::Gray16, 2, 2, &gray);
        let (doc, img) = load(&dir.write("g.tif", &bytes));
        assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::U16);
        assert_eq!(
            img.planes,
            vec![vec![0.0, 500.0, 40000.0, 65535.0]],
            "{comp:?}"
        );
        assert_eq!(img.raw.kind, SampleKind::U16);
        assert!(!img.nonlinear, "{comp:?}");
        assert_eq!(int(&doc, "Bit depth"), 16);

        let rgb = [100u16, 200, 300, 400, 500, 60000];
        let bytes = tiff_with!(comp, colortype::RGB16, 2, 1, &rgb);
        let (doc, img) = load(&dir.write("c.tif", &bytes));
        assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 3);
        assert_eq!(
            img.planes,
            vec![vec![100.0, 400.0], vec![200.0, 500.0], vec![300.0, 60000.0]],
            "{comp:?}"
        );
        assert_eq!(text(&doc, "Color type"), "RGB");
    }
}

#[test]
fn tiff_float_32_keeps_values_above_one() {
    let dir = TempDir::new();
    for comp in [Comp::None, Comp::Lzw, Comp::Deflate] {
        let gray = [0.0f32, 0.5, 1200.5, 48000.0];
        let bytes = tiff_with!(comp, colortype::Gray32Float, 2, 2, &gray);
        let (doc, img) = load(&dir.write("f.tif", &bytes));
        assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::F32);
        assert_eq!(
            img.planes,
            vec![vec![0.0, 0.5, 1200.5, 48000.0]],
            "{comp:?}"
        );
        assert_eq!(img.raw.kind, SampleKind::F32);
        assert!(!img.nonlinear, "{comp:?}");
        assert_eq!(img.display_range(), (0.0, 48000.0));
        assert_eq!(text(&doc, "Sample format"), "Floating point");
    }

    let rgb = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6];
    let bytes = tiff_with!(Comp::None, colortype::RGB32Float, 2, 1, &rgb);
    let (_, img) = load(&dir.write("fc.tif", &bytes));
    assert_eq!(
        img.planes,
        vec![vec![0.1, 0.4], vec![0.2, 0.5], vec![0.3, 0.6]]
    );
}

#[test]
fn tiff_signed_and_32_bit_integers() {
    let dir = TempDir::new();
    let i16s = [-5i16, 0, 300, 32000];
    let bytes = tiff_with!(Comp::None, colortype::GrayI16, 2, 2, &i16s);
    let (doc, img) = load(&dir.write("i16.tif", &bytes));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::I16);
    assert_eq!(img.planes, vec![vec![-5.0, 0.0, 300.0, 32000.0]]);
    assert_eq!(img.raw.kind, SampleKind::I16);

    let u32s = [0u32, 7, 65536, 1_000_000];
    let bytes = tiff_with!(Comp::Lzw, colortype::Gray32, 2, 2, &u32s);
    let (doc, img) = load(&dir.write("u32.tif", &bytes));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::U32);
    assert_eq!(img.planes, vec![vec![0.0, 7.0, 65536.0, 1_000_000.0]]);
    assert!(!img.nonlinear);
}

#[test]
fn bigtiff_is_read() {
    let dir = TempDir::new();
    let mut cur = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new_big(&mut cur).unwrap();
    enc.write_image::<colortype::Gray16>(2, 1, &[7, 65000])
        .unwrap();
    let (doc, img) = load(&dir.write("big.tif", &cur.into_inner()));
    assert_eq!(doc.format, Format::Tiff);
    assert_eq!(img.planes, vec![vec![7.0, 65000.0]]);
}

#[test]
fn tiff_alpha_is_dropped() {
    let dir = TempDir::new();
    let rgba = [1u8, 2, 3, 0, 4, 5, 6, 255];
    let bytes = tiff_with!(Comp::None, colortype::RGBA8, 2, 1, &rgba);
    let (doc, img) = load(&dir.write("a.tif", &bytes));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 3);
    assert_eq!(
        img.planes,
        vec![vec![1.0, 4.0], vec![2.0, 5.0], vec![3.0, 6.0]]
    );
}

#[test]
fn tiff_header_cards_with_software_and_exif() {
    let dir = TempDir::new();
    let mut cur = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut cur).unwrap();
    let exif = {
        let mut extra = enc.extra_directory().unwrap();
        extra
            .write_tag(
                Tag::Unknown(0x829A),
                tiff::encoder::Rational { n: 1, d: 60 },
            )
            .unwrap();
        extra.write_tag(Tag::Unknown(0x8827), 800u16).unwrap();
        extra
            .write_tag(Tag::Unknown(0x9003), "2026:11:29 21:15:00")
            .unwrap();
        extra.finish_with_offsets().unwrap()
    };
    {
        let mut image = enc.new_image::<colortype::Gray16>(2, 1).unwrap();
        image
            .encoder()
            .write_tag(Tag::Software, "Siril 1.4")
            .unwrap();
        image.encoder().write_tag(Tag::Make, "TestMake").unwrap();
        image.encoder().write_tag(Tag::Model, "TestCam 7").unwrap();
        image
            .encoder()
            .write_tag(Tag::ExifDirectory, exif.offset)
            .unwrap();
        image.write_data(&[1u16, 2]).unwrap();
    }
    let (doc, img) = load(&dir.write("m.tif", &cur.into_inner()));
    assert_eq!(img.planes, vec![vec![1.0, 2.0]]);

    let file = |key: &str| {
        let c = card(&doc, key).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(c.source, CardSource::File, "{key}");
        c.value.clone()
    };
    assert_eq!(file("Format"), Value::Text("TIFF".into()));
    assert_eq!(file("Width"), Value::Int(2));
    assert_eq!(file("Height"), Value::Int(1));
    assert_eq!(file("Bit depth"), Value::Int(16));
    assert_eq!(file("Color type"), Value::Text("Grayscale".into()));
    assert_eq!(file("Compression"), Value::Text("None".into()));
    assert_eq!(file("Software"), Value::Text("Siril 1.4".into()));
    assert_exif_cards(&doc);
}

#[test]
fn tiff_big_endian_is_read() {
    // Hand-made big-endian 2 x 1, 16 bit gray: values 0x0102 and 0xFFFE.
    let mut out = b"MM\0*".to_vec();
    out.extend(12u32.to_be_bytes());
    out.extend([0x01, 0x02, 0xFF, 0xFE]);
    let be_short = |tag: u16, v: u16| {
        let mut e = tag.to_be_bytes().to_vec();
        e.extend(3u16.to_be_bytes());
        e.extend(1u32.to_be_bytes());
        e.extend(v.to_be_bytes());
        e.extend([0, 0]);
        e
    };
    let be_long = |tag: u16, v: u32| {
        let mut e = tag.to_be_bytes().to_vec();
        e.extend(4u16.to_be_bytes());
        e.extend(1u32.to_be_bytes());
        e.extend(v.to_be_bytes());
        e
    };
    let entries = [
        be_long(256, 2),
        be_long(257, 1),
        be_short(258, 16),
        be_short(259, 1),
        be_short(262, 1),
        be_long(273, 8),
        be_short(277, 1),
        be_long(278, 1),
        be_long(279, 4),
    ];
    out.extend((entries.len() as u16).to_be_bytes());
    for e in &entries {
        out.extend(e);
    }
    out.extend(0u32.to_be_bytes());
    let dir = TempDir::new();
    let (_, img) = load(&dir.write("be.tif", &out));
    assert_eq!(img.planes, vec![vec![258.0, 65534.0]]);
}

#[test]
fn tiff_palette_is_unsupported_with_a_readable_message() {
    let dir = TempDir::new();
    let mut entries = image_entries(2, 1, 8, 1, 3, &[(8, 2)]);
    entries.push(short(320, &[0u16; 768]));
    let err = load_err(&dir.write("p.tif", &raw_tiff(entries, &[1, 0])));
    assert!(matches!(err, Error::Unsupported(_)), "{err:?}");
    assert!(err.to_string().contains("TIFF"), "{err}");
}

#[test]
fn tiff_planar_rgb_is_read_plane_by_plane() {
    let dir = TempDir::new();
    // 2 x 1 RGB, PlanarConfiguration 2: three strips R R | G G | B B.
    let data = [10u8, 11, 20, 21, 30, 31];
    let mut entries = image_entries(2, 1, 8, 3, 2, &[(8, 2), (10, 2), (12, 2)]);
    entries.push(short(284, &[2]));
    let (_, img) = load(&dir.write("pl.tif", &raw_tiff(entries, &data)));
    assert_eq!(
        img.planes,
        vec![vec![10.0, 11.0], vec![20.0, 21.0], vec![30.0, 31.0]]
    );
}

#[test]
fn tiff_white_is_zero_is_inverted() {
    let dir = TempDir::new();
    let entries = image_entries(2, 1, 8, 1, 0, &[(8, 2)]);
    let (_, img) = load(&dir.write("w.tif", &raw_tiff(entries, &[0, 255])));
    assert_eq!(img.planes, vec![vec![255.0, 0.0]]);
}

#[test]
fn tiff_cmyk_is_unsupported_with_a_readable_message() {
    let dir = TempDir::new();
    let bytes = tiff_with!(Comp::None, colortype::CMYK8, 1, 1, &[1u8, 2, 3, 4]);
    let path = dir.write("k.tif", &bytes);
    let err = open(&path)
        .and_then(|d| read_image(&d, 0, None))
        .unwrap_err();
    assert!(matches!(err, Error::Unsupported(_)), "{err:?}");
    assert!(err.to_string().contains("CMYK"), "{err}");
}

#[test]
fn tiff_reads_only_the_first_image_of_a_multi_page_file() {
    let dir = TempDir::new();
    let mut cur = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut cur).unwrap();
    enc.write_image::<colortype::Gray8>(2, 1, &[1, 2]).unwrap();
    enc.write_image::<colortype::Gray8>(1, 1, &[9]).unwrap();
    let (doc, img) = load(&dir.write("mp.tif", &cur.into_inner()));
    assert_eq!(doc.hdus.len(), 1);
    assert_eq!(img.planes, vec![vec![1.0, 2.0]]);
}

// ---- plane and HDU selection -------------------------------------------------------------------------------------

#[test]
fn plane_selection_follows_the_fits_convention() {
    let dir = TempDir::new();
    let rgb = [1u8, 2, 3, 4, 5, 6];
    let doc = open(&dir.write("c.png", &png(2, 1, &rgb, ExtendedColorType::Rgb8, None))).unwrap();

    let g = read_image(&doc, 0, Some(1)).unwrap();
    assert_eq!(g.planes, vec![vec![2.0, 5.0]]);
    assert!(g.nonlinear);
    assert!(matches!(
        read_image(&doc, 0, Some(3)),
        Err(Error::Malformed(_))
    ));
    assert!(matches!(
        read_image(&doc, 1, None),
        Err(Error::Malformed(_))
    ));

    let gray = open(&dir.write("g.png", &png(1, 1, &[7], ExtendedColorType::L8, None))).unwrap();
    assert!(read_image(&gray, 0, Some(0)).is_ok());
    assert!(read_image(&gray, 0, Some(1)).is_err());
}

// ---- format detection --------------------------------------------------------------------------------------------

#[test]
fn magic_bytes_win_over_the_extension() {
    let dir = TempDir::new();
    let bytes = png(1, 1, &[5], ExtendedColorType::L8, None);
    let doc = open(&dir.write("really-a-png.tif", &bytes)).unwrap();
    assert_eq!(doc.format, Format::Png);
    let doc = open(&dir.write("no-extension", &bytes)).unwrap();
    assert_eq!(doc.format, Format::Png);
}

// ---- hostile and broken files ------------------------------------------------------------------------------------

fn load_err(path: &Path) -> Error {
    match open(path).and_then(|d| read_image(&d, 0, None)) {
        Ok(_) => panic!("{} should not be readable", path.display()),
        Err(e) => e,
    }
}

#[test]
fn truncated_files_are_errors() {
    let dir = TempDir::new();
    let data: Vec<u8> = (0..64u32 * 64).map(|i| (i * 7 % 251) as u8).collect();
    let files = [
        ("t.png", png(64, 64, &data, ExtendedColorType::L8, None)),
        ("t.jpg", jpeg(64, 64, &data, ExtendedColorType::L8, None)),
        (
            "t.tif",
            tiff_with!(Comp::Lzw, colortype::Gray8, 64, 64, &data),
        ),
        (
            "t2.tif",
            tiff_with!(Comp::None, colortype::Gray8, 64, 64, &data),
        ),
    ];
    for (name, bytes) in files {
        // Cut in the middle of the pixel data.
        let path = dir.write(name, &bytes[..bytes.len() / 2]);
        let err = load_err(&path);
        assert!(!err.to_string().is_empty(), "{name}");
        assert!(
            matches!(err, Error::Malformed(_) | Error::Io(_)),
            "{name}: {err:?}"
        );
    }
}

#[test]
fn garbage_after_the_magic_is_an_error() {
    let dir = TempDir::new();
    let mut png_head = b"\x89PNG\r\n\x1a\n".to_vec();
    png_head.extend([0xAB; 40]);
    let mut jpeg_head = vec![0xFF, 0xD8, 0xFF];
    jpeg_head.extend([0x12; 40]);
    let mut tiff_head = b"II*\0".to_vec();
    tiff_head.extend([0xFF; 40]);
    for (name, bytes) in [
        ("g.png", png_head),
        ("g.jpg", jpeg_head),
        ("g.tif", tiff_head),
        ("empty.tif", Vec::new()),
        ("empty.png", Vec::new()),
        ("empty.jpg", Vec::new()),
    ] {
        let err = load_err(&dir.write(name, &bytes));
        assert!(!err.to_string().is_empty(), "{name}");
        assert!(
            matches!(err, Error::Malformed(_) | Error::Io(_)),
            "{name}: {err:?}"
        );
    }
}

#[test]
fn a_gif_named_png_is_unsupported_with_a_readable_message() {
    let dir = TempDir::new();
    let mut gif = b"GIF89a".to_vec();
    gif.extend([1, 0, 1, 0, 0, 0, 0, 0x3B]);
    let err = load_err(&dir.write("not-a.png", &gif));
    assert!(matches!(err, Error::Unsupported(_)), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("GIF"), "{msg}");
    assert!(msg.contains(".png"), "{msg}");
}

#[test]
fn text_named_png_is_malformed() {
    let dir = TempDir::new();
    let err = load_err(&dir.write("notes.png", b"hello, this is not an image at all"));
    assert!(matches!(err, Error::Malformed(_)), "{err:?}");
    assert!(err.to_string().contains("PNG"), "{err}");
}

#[test]
fn absurd_png_dimensions_are_rejected_before_decoding() {
    let dir = TempDir::new();
    // 100000 x 100000 gray: 10 G pixels, but only a handful of bytes of data.
    let bytes = raw_png(100_000, 100_000, 8, 0, &[], &[0, 1, 2, 3]);
    let started = std::time::Instant::now();
    let err = open(&dir.write("big.png", &bytes)).expect_err("open must reject the header");
    assert!(started.elapsed().as_secs() < 5);
    assert!(err.to_string().contains("too large"), "{err}");
}

#[test]
fn absurd_tiff_dimensions_are_rejected_before_decoding() {
    let dir = TempDir::new();
    // 20000 x 20000 uncompressed 8-bit gray = 400 MB claimed, 4 bytes present: inconsistent with the file length.
    let entries = image_entries(20_000, 20_000, 8, 1, 1, &[(8, 4)]);
    let err = open(&dir.write("liar.tif", &raw_tiff(entries, &[1, 2, 3, 4])))
        .expect_err("open must reject the header");
    assert!(matches!(err, Error::Malformed(_)), "{err:?}");

    // 40000 x 40000 = 1.6 G samples: over the size cap whatever the file length.
    let entries = image_entries(40_000, 40_000, 8, 1, 1, &[(8, 4)]);
    let err = open(&dir.write("huge.tif", &raw_tiff(entries, &[1, 2, 3, 4])))
        .expect_err("open must reject the header");
    assert!(err.to_string().contains("too large"), "{err}");
}

#[test]
fn tiff_strip_beyond_the_end_of_the_file_is_an_error() {
    let dir = TempDir::new();
    let entries = image_entries(4, 4, 8, 1, 1, &[(100_000, 16)]);
    let err = load_err(&dir.write("oob.tif", &raw_tiff(entries, &[0; 16])));
    assert!(matches!(err, Error::Malformed(_) | Error::Io(_)), "{err:?}");
}

#[test]
fn the_file_and_its_folder_are_not_modified_by_reading() {
    let dir = TempDir::new();
    let bytes = png(2, 2, &[1, 2, 3, 4], ExtendedColorType::L8, None);
    let path = dir.write("ro.png", &bytes);
    let listing = |p: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = (
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        listing(dir.path()),
    );
    let _ = load(&path);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let after = (
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        listing(dir.path()),
    );
    assert_eq!(before, after);
}

// ---- JPEG completeness -------------------------------------------------------------------------------------------

fn gray_jpeg(exif: Option<Vec<u8>>) -> Vec<u8> {
    let data: Vec<u8> = (0..64u32 * 64).map(|i| (i * 7 % 251) as u8).collect();
    jpeg(64, 64, &data, ExtendedColorType::L8, exif)
}

#[test]
fn a_jpeg_with_a_large_trailer_opens() {
    let dir = TempDir::new();
    let mut bytes = gray_jpeg(None);
    // Motion-photo style data after the end-of-image marker, including a stray FF D8 / FF D9.
    bytes.extend([0xFF, 0xD8, 0xFF, 0xD9]);
    bytes.extend((0..200_000u32).map(|i| (i % 253) as u8));
    let (doc, img) = load(&dir.write("trailer.jpg", &bytes));
    assert_eq!((img.width, img.height), (64, 64));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 1);
}

#[test]
fn a_truncated_jpeg_with_an_exif_thumbnail_marker_is_an_error() {
    let dir = TempDir::new();
    // The Exif block contains FF D9 like an embedded thumbnail does; the cut file has no end of its own.
    let mut exif = exif_tiff();
    exif.extend([0xFF, 0xD8, 0xFF, 0xD9, 0, 0, 0, 0]);
    let bytes = gray_jpeg(Some(exif));
    for cut in [
        bytes.len() / 2,
        bytes.len() - 3,
        bytes.len() - 2,
        bytes.len() - 1,
    ] {
        let err = load_err(&dir.write("cut.jpg", &bytes[..cut]));
        assert!(matches!(err, Error::Malformed(_)), "cut {cut}: {err:?}");
    }
    // The whole file is fine.
    assert!(open(&dir.write("whole.jpg", &bytes)).is_ok());
}

// ---- hostile Exif blocks -----------------------------------------------------------------------------------------

/// Opens a PNG that carries `exif` and returns its document; a bad Exif block must never make `open` fail.
fn open_with_exif(dir: &TempDir, name: &str, exif: &[u8]) -> Document {
    let bytes = png(1, 1, &[5], ExtendedColorType::L8, Some(exif.to_vec()));
    open(&dir.write(name, &bytes)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn entry(tag: u16, ty: u16, count: u32, field: [u8; 4]) -> Entry {
    Entry {
        tag,
        ty,
        count,
        value: field.to_vec(),
    }
}

/// Little-endian Exif block: IFD 0 at offset 8, the Exif sub-IFD directly behind it (when `exif_ifd` is not empty).
fn exif_of(ifd0: Vec<Entry>, exif_ifd: Vec<Entry>) -> Vec<u8> {
    let mut out = b"II*\0".to_vec();
    out.extend(8u32.to_le_bytes());
    if exif_ifd.is_empty() {
        out.extend(ifd(ifd0, 8));
        return out;
    }
    let with_pointer = |ptr: u32| {
        let mut v = ifd0.clone();
        v.push(long(0x8769, &[ptr]));
        v
    };
    let len = ifd(with_pointer(0), 8).len() as u32;
    out.extend(ifd(with_pointer(8 + len), 8));
    out.extend(ifd(exif_ifd, 8 + len));
    out
}

fn has_card(doc: &Document, key: &str) -> bool {
    card(doc, key).is_some()
}

#[test]
fn exif_block_cut_at_any_length_never_fails_the_open() {
    let dir = TempDir::new();
    let exif = exif_tiff();
    for n in 0..exif.len() {
        let doc = open_with_exif(&dir, "cut.png", &exif[..n]);
        assert_eq!(doc.hdus.len(), 1, "cut at {n}");
    }
    assert!(has_card(&open_with_exif(&dir, "whole.png", &exif), "Make"));
}

#[test]
fn exif_offsets_and_counts_outside_the_block_are_ignored() {
    let dir = TempDir::new();
    // IFD 0 offset past the end of the block.
    let mut far = b"II*\0".to_vec();
    far.extend(0xFFFF_FFF0u32.to_le_bytes());
    // Entry count 65535 with only a few bytes behind it.
    let mut many = b"II*\0".to_vec();
    many.extend(8u32.to_le_bytes());
    many.extend(0xFFFFu16.to_le_bytes());
    many.extend([1, 2, 3, 4]);
    // Value offsets past the end, a huge count, and a count whose byte size overflows.
    let bad_values = exif_of(
        vec![
            entry(0x010F, 2, 100, 0x00FF_FFF0u32.to_le_bytes()),
            entry(0x0110, 2, 0xFFFF_FFFF, 0u32.to_le_bytes()),
            entry(0x0131, 5, 0xFFFF_FFFF, 8u32.to_le_bytes()),
        ],
        vec![
            entry(0x9003, 2, 20, 0x7FFF_FFFFu32.to_le_bytes()),
            entry(0x829A, 5, 1, 0xFFFF_FFF8u32.to_le_bytes()),
        ],
    );
    // The Exif pointer itself points outside.
    let bad_pointer = exif_of(
        vec![entry(0x010F, 2, 4, *b"Cam\0"), long(0x8769, &[0xFFFF_FFFF])],
        Vec::new(),
    );
    for (name, block) in [
        ("far.png", far),
        ("many.png", many),
        ("values.png", bad_values),
    ] {
        let doc = open_with_exif(&dir, name, &block);
        for key in [
            "Make",
            "Model",
            "Software",
            "DateTimeOriginal",
            "ExposureTime",
            "ISO",
        ] {
            assert!(!has_card(&doc, key), "{name}: unexpected {key}");
        }
    }
    // What is valid next to the bad pointer is still read.
    let doc = open_with_exif(&dir, "pointer.png", &bad_pointer);
    assert_eq!(text(&doc, "Make"), "Cam");
}

#[test]
fn exif_pointer_to_ifd_0_itself_does_not_loop() {
    let dir = TempDir::new();
    let block = exif_of(
        vec![entry(0x010F, 2, 4, *b"Cam\0"), long(0x8769, &[8])],
        Vec::new(),
    );
    let doc = open_with_exif(&dir, "cycle.png", &block);
    assert_eq!(text(&doc, "Make"), "Cam");
    assert!(!has_card(&doc, "ISO"));
}

#[test]
fn exif_zero_denominator_and_empty_values_give_no_card() {
    let dir = TempDir::new();
    let block = exif_of(
        vec![entry(0x010F, 2, 0, [b'X', b'Y', 0, 0])],
        vec![
            rational(0x829A, 1, 0),
            // ISO with no values: the 4 field bytes belong to nobody and must not be read as a value.
            entry(0x8827, 3, 0, 800u32.to_le_bytes()),
            ascii(0x9003, "2026:11:29 21:15:00"),
        ],
    );
    let doc = open_with_exif(&dir, "zero.png", &block);
    assert!(!has_card(&doc, "ExposureTime"));
    assert!(!has_card(&doc, "ISO"));
    assert!(!has_card(&doc, "Make"));
    assert_eq!(text(&doc, "DateTimeOriginal"), "2026:11:29 21:15:00");
}

#[test]
fn exif_big_endian_and_the_exif_marker_prefix_are_read() {
    let dir = TempDir::new();
    let be = |tag: u16, ty: u16, count: u32, field: [u8; 4]| {
        let mut e = tag.to_be_bytes().to_vec();
        e.extend(ty.to_be_bytes());
        e.extend(count.to_be_bytes());
        e.extend(field);
        e
    };
    let mut block = b"MM\0*".to_vec();
    block.extend(8u32.to_be_bytes());
    block.extend(2u16.to_be_bytes());
    block.extend(be(0x010F, 2, 4, *b"Cam\0"));
    block.extend(be(0x8769, 4, 1, 38u32.to_be_bytes()));
    block.extend(0u32.to_be_bytes());
    block.extend(1u16.to_be_bytes());
    block.extend(be(0x8827, 3, 1, [0x03, 0x20, 0, 0]));
    block.extend(0u32.to_be_bytes());
    let doc = open_with_exif(&dir, "be.png", &block);
    assert_eq!(text(&doc, "Make"), "Cam");
    assert_eq!(int(&doc, "ISO"), 800);

    let mut prefixed = b"Exif\0\0".to_vec();
    prefixed.extend(exif_tiff());
    assert_exif_cards(&open_with_exif(&dir, "prefix.png", &prefixed));
}

// ---- sample types and the size policy ------------------------------------------------------------------------------

#[test]
fn tiff_float_16_is_read() {
    let dir = TempDir::new();
    // IEEE half floats 1.0, 2.0, -2.0, 0.5, stored little endian.
    let data = [0x00, 0x3C, 0x00, 0x40, 0x00, 0xC0, 0x00, 0x38];
    let mut entries = image_entries(4, 1, 16, 1, 1, &[(8, 8)]);
    entries.push(short(339, &[3]));
    let (doc, img) = load(&dir.write("f16.tif", &raw_tiff(entries, &data)));
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().sample, SampleKind::F32);
    assert_eq!(img.planes, vec![vec![1.0, 2.0, -2.0, 0.5]]);
    assert!(!img.nonlinear);
}

#[test]
fn the_sample_cap_is_two_to_the_29th() {
    let dir = TempDir::new();
    // 23171 x 23171 = 536,895,241 samples, just over 2^29 = 536,870,912.
    let over = raw_png(23_171, 23_171, 8, 0, &[], &[0, 1]);
    let err = open(&dir.write("over.png", &over)).expect_err("over the cap");
    assert!(err.to_string().contains("too large"), "{err}");
    // 23170 x 23170 is within the cap; the header alone is accepted.
    let within = raw_png(23_170, 23_170, 8, 0, &[], &[0, 1]);
    assert!(open(&dir.write("within.png", &within)).is_ok());
}
