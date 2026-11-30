//! FITS reader tests. Every file is generated in the test; real samples are optional (`SIDEREA_SHOW_SAMPLES`).

mod common;

use common::*;
use show_io::{
    BayerPattern, CardSource, Document, Error, Format, HduKind, Image, SampleKind, Value, open,
    read_image, supported_extension,
};
use std::path::Path;

fn open_doc(path: &Path) -> Document {
    let doc = open(path).expect("open");
    assert!(!doc.hdus.is_empty(), "the document has no HDUs");
    doc
}

fn read(path: &Path) -> Image {
    let doc = open_doc(path);
    read_image(&doc, 0, None).expect("read_image")
}

/// Opens a primary-only file made from `extra` cards and data.
fn read_primary(bitpix: i64, dims: &[usize], extra: &[Vec<u8>], data: &[u8]) -> Image {
    let dir = TempDir::new();
    let path = dir.write("t.fits", &primary(bitpix, dims, extra, data));
    read(&path)
}

fn malformed(bytes: &[u8]) -> String {
    let dir = TempDir::new();
    let path = dir.write("bad.fits", bytes);
    match open(&path) {
        Err(Error::Malformed(m)) => m,
        Err(other) => panic!("expected Malformed, got {other:?}"),
        Ok(doc) => panic!("expected an error, got {} HDUs", doc.hdus.len()),
    }
}

// ---- data types --------------------------------------------------------------------------------------------------

/// Review focus 1: the most common camera format (signed 16 bit + BZERO 32768) must read back as ADU 0..65535.
#[test]
fn unsigned_16_bit_via_bzero_32768_reads_back_as_camera_adu() {
    let stored = [-32768i16, -32767, 0, 1, 32767, 12];
    let img = read_primary(
        16,
        &[3, 2],
        &[int_card("BZERO", 32768), int_card("BSCALE", 1)],
        &be16(&stored),
    );
    assert_eq!((img.width, img.height, img.planes.len()), (3, 2, 1));
    // File row 0 is the bottom row, so the displayed rows come in reverse order.
    assert_eq!(
        img.planes[0],
        vec![
            1.0 + 32768.0,
            32767.0 + 32768.0,
            12.0 + 32768.0,
            0.0,
            1.0,
            32768.0
        ]
    );
    assert_eq!(img.raw.kind, SampleKind::U16);
    assert_eq!((img.raw.bzero, img.raw.bscale), (0.0, 1.0));
    assert_eq!(img.display_range(), (0.0, 65535.0));
    assert!(img.planes[0].iter().all(|v| (0.0..=65535.0).contains(v)));
}

#[test]
fn unsigned_16_bit_with_a_float_bzero_card_is_detected_too() {
    let img = read_primary(
        16,
        &[2, 1],
        &[float_card("BZERO", 32768.0)],
        &be16(&[-32768, 32767]),
    );
    assert_eq!(img.planes[0], vec![0.0, 65535.0]);
    assert_eq!(img.raw.kind, SampleKind::U16);
}

#[test]
fn bitpix_8_reads_unsigned_bytes() {
    let img = read_primary(8, &[3, 1], &[], &[0, 128, 255]);
    assert_eq!(img.planes[0], vec![0.0, 128.0, 255.0]);
    assert_eq!(img.raw.kind, SampleKind::U8);
    assert_eq!(img.display_range(), (0.0, 255.0));
}

#[test]
fn bitpix_8_with_bzero_minus_128_reads_signed_bytes() {
    let img = read_primary(8, &[2, 1], &[int_card("BZERO", -128)], &[0, 255]);
    assert_eq!(img.planes[0], vec![-128.0, 127.0]);
    assert_eq!(img.display_range(), (-128.0, 127.0));
}

#[test]
fn bitpix_16_signed_without_bzero_keeps_negative_values() {
    let img = read_primary(16, &[3, 1], &[], &be16(&[-5, 0, 300]));
    assert_eq!(img.planes[0], vec![-5.0, 0.0, 300.0]);
    assert_eq!(img.raw.kind, SampleKind::I16);
    assert_eq!(img.display_range(), (-32768.0, 32767.0));
}

#[test]
fn bitpix_32_reads_signed_integers() {
    let img = read_primary(32, &[3, 1], &[], &be32(&[-70000, 0, 2_000_000]));
    assert_eq!(img.planes[0], vec![-70000.0, 0.0, 2_000_000.0]);
    assert_eq!(img.raw.kind, SampleKind::I32);
}

#[test]
fn bitpix_32_with_bzero_2_pow_31_is_unsigned_32() {
    let img = read_primary(
        32,
        &[2, 1],
        &[float_card("BZERO", 2147483648.0)],
        &be32(&[i32::MIN, i32::MAX]),
    );
    assert_eq!(img.planes[0], vec![0.0, u32::MAX as f32]);
    assert_eq!(img.raw.kind, SampleKind::U32);
    assert_eq!((img.raw.bzero, img.raw.bscale), (0.0, 1.0));
}

#[test]
fn bitpix_64_reads_signed_integers() {
    let img = read_primary(64, &[3, 1], &[], &be64(&[-3, 0, 1 << 40]));
    assert_eq!(img.planes[0], vec![-3.0, 0.0, (1u64 << 40) as f32]);
    assert_eq!(img.raw.kind, SampleKind::I64);
}

#[test]
fn bitpix_minus_32_reads_single_precision_floats_and_keeps_nan() {
    let img = read_primary(-32, &[3, 1], &[], &bef32(&[0.25, -1.5, f32::NAN]));
    assert_eq!(img.planes[0][0], 0.25);
    assert_eq!(img.planes[0][1], -1.5);
    assert!(img.planes[0][2].is_nan());
    assert_eq!(img.raw.kind, SampleKind::F32);
}

#[test]
fn bitpix_minus_64_reads_double_precision_floats() {
    let img = read_primary(-64, &[2, 1], &[], &bef64(&[0.125, 1.0e6]));
    assert_eq!(img.planes[0], vec![0.125, 1.0e6]);
    assert_eq!(img.raw.kind, SampleKind::F64);
}

/// Review focus 2: stacked float data in ADU (values far above 1) must map to 0..max, not clip to white.
#[test]
fn float_data_above_one_gets_a_zero_to_max_display_range() {
    let img = read_primary(-32, &[3, 1], &[], &bef32(&[0.0, 1200.0, 48000.0]));
    assert_eq!(img.display_range(), (0.0, 48000.0));
    let unit = read_primary(-32, &[3, 1], &[], &bef32(&[0.0, 0.5, 1.0]));
    assert_eq!(unit.display_range(), (0.0, 1.0));
}

#[test]
fn bscale_and_bzero_give_physical_values_and_stay_available() {
    let img = read_primary(
        16,
        &[2, 1],
        &[float_card("BSCALE", 0.5), float_card("BZERO", 100.0)],
        &be16(&[10, -4]),
    );
    assert_eq!(img.planes[0], vec![105.0, 98.0]);
    assert_eq!(img.raw.kind, SampleKind::I16);
    assert_eq!((img.raw.bzero, img.raw.bscale), (100.0, 0.5));
}

// ---- row order ---------------------------------------------------------------------------------------------------

fn two_rows() -> Vec<u8> {
    // File order: row 0 = 1 2 3 (bottom), row 1 = 4 5 6 (top).
    be16(&[1, 2, 3, 4, 5, 6])
}

#[test]
fn rows_are_flipped_by_default_so_row_zero_is_the_top() {
    let img = read_primary(16, &[3, 2], &[], &two_rows());
    assert_eq!(img.planes[0], vec![4.0, 5.0, 6.0, 1.0, 2.0, 3.0]);
}

#[test]
fn roworder_bottom_up_flips_like_the_default() {
    let img = read_primary(
        16,
        &[3, 2],
        &[str_card("ROWORDER", "BOTTOM-UP")],
        &two_rows(),
    );
    assert_eq!(img.planes[0], vec![4.0, 5.0, 6.0, 1.0, 2.0, 3.0]);
}

#[test]
fn roworder_top_down_keeps_the_file_order() {
    for value in ["TOP-DOWN", "top-down"] {
        let img = read_primary(16, &[3, 2], &[str_card("ROWORDER", value)], &two_rows());
        assert_eq!(
            img.planes[0],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            "ROWORDER {value}"
        );
    }
}

// ---- planes ------------------------------------------------------------------------------------------------------

/// 2x1 pixels, `n` planes; plane k holds the values 10k+1, 10k+2.
fn cube_data(n: usize) -> Vec<u8> {
    let v: Vec<i16> = (0..n)
        .flat_map(|k| [10 * k as i16 + 1, 10 * k as i16 + 2])
        .collect();
    be16(&v)
}

#[test]
fn three_planes_are_rgb() {
    let dir = TempDir::new();
    let path = dir.write("rgb.fits", &primary(16, &[2, 1, 3], &[], &cube_data(3)));
    let doc = open_doc(&path);
    let info = doc.hdus[0].info.as_ref().expect("info");
    assert_eq!((info.width, info.height, info.depth), (2, 1, 3));
    let img = read_image(&doc, 0, None).unwrap();
    assert_eq!(img.planes.len(), 3);
    assert_eq!(img.planes[0], vec![1.0, 2.0]);
    assert_eq!(img.planes[1], vec![11.0, 12.0]);
    assert_eq!(img.planes[2], vec![21.0, 22.0]);
}

#[test]
fn four_planes_are_a_cube_with_plane_selection() {
    let dir = TempDir::new();
    let path = dir.write("cube.fits", &primary(16, &[2, 1, 4], &[], &cube_data(4)));
    let doc = open_doc(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 4);
    let first = read_image(&doc, 0, None).unwrap();
    assert_eq!(first.planes.len(), 1);
    assert_eq!(first.planes[0], vec![1.0, 2.0]);
    let third = read_image(&doc, 0, Some(2)).unwrap();
    assert_eq!(third.planes.len(), 1);
    assert_eq!(third.planes[0], vec![21.0, 22.0]);
    let last = read_image(&doc, 0, Some(3)).unwrap();
    assert_eq!(last.planes[0], vec![31.0, 32.0]);
}

#[test]
fn two_planes_are_a_cube_not_colour() {
    let dir = TempDir::new();
    let path = dir.write("two.fits", &primary(16, &[2, 1, 2], &[], &cube_data(2)));
    let doc = open_doc(&path);
    assert_eq!(doc.hdus[0].info.as_ref().unwrap().depth, 2);
    assert_eq!(read_image(&doc, 0, None).unwrap().planes.len(), 1);
    assert_eq!(
        read_image(&doc, 0, Some(1)).unwrap().planes[0],
        vec![11.0, 12.0]
    );
}

#[test]
fn naxis3_of_one_is_mono_and_naxis_1_is_a_single_row() {
    let img = read_primary(16, &[2, 1, 1], &[], &cube_data(1));
    assert_eq!((img.width, img.height, img.planes.len()), (2, 1, 1));
    let row = read_primary(16, &[3], &[], &be16(&[7, 8, 9]));
    assert_eq!((row.width, row.height), (3, 1));
    assert_eq!(row.planes[0], vec![7.0, 8.0, 9.0]);
}

#[test]
fn rgb_planes_are_flipped_per_plane() {
    // 1x2 pixels, 3 planes: plane k, file rows (k*10+1, k*10+2).
    let dir = TempDir::new();
    let path = dir.write("rgb.fits", &primary(16, &[1, 2, 3], &[], &cube_data(3)));
    let img = read(&path);
    assert_eq!(img.planes[0], vec![2.0, 1.0]);
    assert_eq!(img.planes[2], vec![22.0, 21.0]);
}

#[test]
fn a_plane_beyond_the_cube_is_an_error() {
    let dir = TempDir::new();
    let path = dir.write("cube.fits", &primary(16, &[2, 1, 4], &[], &cube_data(4)));
    let doc = open_doc(&path);
    assert!(matches!(
        read_image(&doc, 0, Some(4)),
        Err(Error::Malformed(_))
    ));
    let mono = dir.write("mono.fits", &primary(16, &[2, 1], &[], &be16(&[1, 2])));
    let doc = open_doc(&mono);
    assert!(read_image(&doc, 0, Some(0)).is_ok());
    assert!(read_image(&doc, 0, Some(1)).is_err());
}

#[test]
fn more_than_three_axes_with_extra_length_is_unsupported() {
    let dir = TempDir::new();
    let path = dir.write(
        "four.fits",
        &primary(16, &[2, 1, 1, 2], &[], &be16(&[1, 2, 3, 4])),
    );
    let doc = open_doc(&path);
    assert!(matches!(read_image(&doc, 0, None), Err(Error::Unsupported(m)) if m.contains("axes")));
    // Trailing axes of length 1 are harmless.
    let ok = dir.write("ok.fits", &primary(16, &[2, 1, 1, 1], &[], &be16(&[1, 2])));
    assert_eq!(read(&ok).planes[0], vec![1.0, 2.0]);
}

// ---- HDUs --------------------------------------------------------------------------------------------------------

#[test]
fn primary_and_extensions_get_kinds_names_and_info() {
    let dir = TempDir::new();
    let bytes = concat(&[
        primary(8, &[], &[], &[]),
        image_ext(16, &[2, 1], &[str_card("EXTNAME", "SCI")], &be16(&[5, 6])),
        table_ext("BINTABLE", 8, 7, &[str_card("EXTNAME", "CAT")]),
        image_ext(-32, &[1, 1], &[], &bef32(&[2.5])),
        table_ext("TABLE   ", 4, 3, &[]),
    ]);
    let path = dir.write("multi.fits", &bytes);
    let doc = open_doc(&path);
    assert_eq!(doc.format, Format::Fits);
    assert_eq!(doc.path, path);
    let names: Vec<_> = doc.hdus.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["PRIMARY", "SCI", "CAT", "HDU 3", "HDU 4"]);
    let kinds: Vec<_> = doc.hdus.iter().map(|h| h.kind).collect();
    assert_eq!(
        kinds,
        [
            HduKind::Empty,
            HduKind::Image,
            HduKind::Table { rows: 7 },
            HduKind::Image,
            HduKind::Table { rows: 3 }
        ]
    );
    assert!(doc.hdus.iter().enumerate().all(|(i, h)| h.index == i));
    assert!(doc.hdus[0].info.is_none() && doc.hdus[2].info.is_none());
    let info = doc.hdus[1].info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.depth), (2, 1, 1));
    assert_eq!(info.sample, SampleKind::I16);
    assert_eq!(info.compression, None);
    assert_eq!(doc.hdus[3].info.as_ref().unwrap().sample, SampleKind::F32);
}

#[test]
fn every_image_hdu_can_be_read() {
    let dir = TempDir::new();
    let bytes = concat(&[
        primary(16, &[2, 1], &[], &be16(&[1, 2])),
        image_ext(16, &[2, 1], &[], &be16(&[3, 4])),
        table_ext("BINTABLE", 8, 2, &[]),
        image_ext(-32, &[1, 2], &[], &bef32(&[5.0, 6.0])),
    ]);
    let path = dir.write("multi.fits", &bytes);
    let doc = open_doc(&path);
    assert_eq!(doc.hdus.len(), 4);
    assert_eq!(read_image(&doc, 0, None).unwrap().planes[0], vec![1.0, 2.0]);
    assert_eq!(read_image(&doc, 1, None).unwrap().planes[0], vec![3.0, 4.0]);
    assert_eq!(read_image(&doc, 3, None).unwrap().planes[0], vec![6.0, 5.0]);
}

#[test]
fn tables_and_empty_hdus_are_not_images() {
    let dir = TempDir::new();
    let bytes = concat(&[primary(8, &[], &[], &[]), table_ext("BINTABLE", 8, 2, &[])]);
    let path = dir.write("t.fits", &bytes);
    let doc = open_doc(&path);
    assert_eq!(doc.hdus.len(), 2);
    assert!(matches!(read_image(&doc, 1, None), Err(Error::Unsupported(m)) if m.contains("table")));
    assert!(matches!(
        read_image(&doc, 0, None),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(read_image(&doc, 5, None), Err(Error::Malformed(m)) if m.contains("HDU 5")));
}

#[test]
fn a_zimage_bintable_without_its_z_keywords_is_malformed() {
    // Tile compression itself is covered by tests/compressed.rs; here ZIMAGE is claimed without ZBITPIX and friends.
    let bytes = concat(&[
        primary(8, &[], &[], &[]),
        table_ext("BINTABLE", 8, 4, &[bool_card("ZIMAGE", true)]),
    ]);
    assert!(malformed(&bytes).contains("ZBITPIX"));
}

#[test]
fn bintable_heap_data_counts_towards_the_hdu_length() {
    // PCOUNT bytes of heap follow the table rows; the next HDU must still be found.
    let dir = TempDir::new();
    let mut table = table_ext("BINTABLE", 8, 2, &[]);
    // Rebuild with PCOUNT 100: patch the card and append the heap.
    let text = String::from_utf8(table.clone()).unwrap();
    let patched = text.replacen(
        &String::from_utf8(int_card("PCOUNT", 0)).unwrap(),
        &String::from_utf8(int_card("PCOUNT", 100)).unwrap(),
        1,
    );
    table = patched.into_bytes();
    table.truncate(table.len() - 2880);
    let mut data = vec![0u8; 16 + 100];
    data.resize(2880, 0);
    table.extend(data);
    let bytes = concat(&[
        primary(8, &[], &[], &[]),
        table,
        image_ext(16, &[1, 1], &[], &be16(&[9])),
    ]);
    let path = dir.write("heap.fits", &bytes);
    let doc = open_doc(&path);
    assert_eq!(doc.hdus.len(), 3);
    assert_eq!(read_image(&doc, 2, None).unwrap().planes[0], vec![9.0]);
}

#[test]
fn trailing_garbage_and_a_missing_final_pad_are_tolerated() {
    let dir = TempDir::new();
    let mut bytes = primary(16, &[2, 1], &[], &be16(&[1, 2]));
    bytes.truncate(bytes.len() - 2880 + 4); // data without its block padding
    let path = dir.write("nopad.fits", &bytes);
    assert_eq!(read(&path).planes[0], vec![1.0, 2.0]);

    let mut bytes = primary(16, &[2, 1], &[], &be16(&[1, 2]));
    bytes.extend([0xAB; 777]);
    let path = dir.write("garbage.fits", &bytes);
    let doc = open_doc(&path);
    assert_eq!(doc.hdus.len(), 1);
}

// ---- header ------------------------------------------------------------------------------------------------------

#[test]
fn the_header_keeps_all_cards_in_file_order_with_typed_values() {
    let dir = TempDir::new();
    let extra = vec![
        str_card("OBJECT", "M 31"),
        raw_card("EXPTIME =                300.5 / seconds"),
        bool_card("FLAG", true),
        raw_card("COMMENT a free comment"),
        raw_card("HISTORY step 1"),
        raw_card("HIERARCH ESO INS FILT = 'Ha' / filter"),
        raw_card("LONGSTR = 'one &'"),
        raw_card("CONTINUE  'two' / long text"),
        raw_card("UNDEF   ="),
    ];
    let path = dir.write("h.fits", &primary(16, &[2, 1], &extra, &be16(&[1, 2])));
    let doc = open_doc(&path);
    let h = &doc.hdus[0].header;
    let keys: Vec<_> = h.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "SIMPLE",
            "BITPIX",
            "NAXIS",
            "NAXIS1",
            "NAXIS2",
            "OBJECT",
            "EXPTIME",
            "FLAG",
            "COMMENT",
            "HISTORY",
            "ESO INS FILT",
            "LONGSTR",
            "UNDEF"
        ]
    );
    assert_eq!(h[0].value, Value::Bool(true));
    assert_eq!(h[1].value, Value::Int(16));
    assert_eq!(h[5].value, Value::Text("M 31".into()));
    assert_eq!(h[6].value, Value::Float(300.5));
    assert_eq!(h[6].comment.as_deref(), Some("seconds"));
    assert_eq!(h[8].value, Value::Text("a free comment".into()));
    assert_eq!(h[8].comment, None);
    assert_eq!(h[10].value, Value::Text("Ha".into()));
    assert_eq!(h[11].value, Value::Text("one two".into()));
    assert_eq!(h[11].comment.as_deref(), Some("long text"));
    assert_eq!(h[12].value, Value::Empty);
    assert!(h.iter().all(|c| c.source == CardSource::Fits));
}

// ---- Bayer -------------------------------------------------------------------------------------------------------

fn cfa_of(extra: &[Vec<u8>], dims: &[usize]) -> Option<BayerPattern> {
    let n: usize = dims.iter().product();
    read_primary(16, dims, extra, &be16(&vec![1i16; n])).cfa
}

#[test]
fn bayer_pattern_is_made_relative_to_the_displayed_top_left() {
    use BayerPattern::*;
    let top_down = str_card("ROWORDER", "TOP-DOWN");
    let pat = |p: &str| str_card("BAYERPAT", p);
    // Top-down files: the header pattern already refers to the displayed origin.
    assert_eq!(
        cfa_of(&[pat("RGGB"), top_down.clone()], &[4, 4]),
        Some(Rggb)
    );
    assert_eq!(
        cfa_of(&[pat("BGGR"), top_down.clone()], &[4, 4]),
        Some(Bggr)
    );
    // Bottom-up (default) with an even height: the last file row becomes displayed row 0, which is an odd row.
    assert_eq!(cfa_of(&[pat("RGGB")], &[4, 4]), Some(Gbrg));
    assert_eq!(cfa_of(&[pat("GRBG")], &[4, 2]), Some(Bggr));
    // Odd height: the last file row is an even row, the pattern stays.
    assert_eq!(cfa_of(&[pat("RGGB")], &[4, 3]), Some(Rggb));
}

#[test]
fn bayer_offsets_and_lowercase_patterns_are_applied() {
    use BayerPattern::*;
    let top_down = str_card("ROWORDER", "TOP-DOWN");
    let x1 = int_card("XBAYROFF", 1);
    let y1 = int_card("YBAYROFF", 1);
    assert_eq!(
        cfa_of(
            &[str_card("BAYERPAT", "rggb"), top_down.clone(), x1.clone()],
            &[4, 4]
        ),
        Some(Grbg)
    );
    assert_eq!(
        cfa_of(
            &[str_card("BAYERPAT", "RGGB"), top_down.clone(), y1.clone()],
            &[4, 4]
        ),
        Some(Gbrg)
    );
    assert_eq!(
        cfa_of(
            &[str_card("BAYERPAT", "RGGB"), top_down.clone(), x1, y1],
            &[4, 4]
        ),
        Some(Bggr)
    );
    assert_eq!(
        cfa_of(
            &[
                str_card("BAYERPAT", " gbrg "),
                top_down,
                int_card("XBAYROFF", 2)
            ],
            &[4, 4]
        ),
        Some(Gbrg)
    );
}

#[test]
fn no_cfa_without_a_known_pattern_or_for_colour_images() {
    assert_eq!(cfa_of(&[], &[4, 4]), None);
    assert_eq!(cfa_of(&[str_card("BAYERPAT", "MONO")], &[4, 4]), None);
    assert_eq!(cfa_of(&[str_card("BAYERPAT", "RGGB")], &[2, 2, 3]), None);
}

#[test]
fn cube_slices_keep_the_pattern() {
    use BayerPattern::*;
    let dir = TempDir::new();
    let extra = [
        str_card("BAYERPAT", "RGGB"),
        str_card("ROWORDER", "TOP-DOWN"),
    ];
    let path = dir.write("c.fits", &primary(16, &[2, 2, 4], &extra, &be16(&[1; 16])));
    let doc = open_doc(&path);
    assert_eq!(read_image(&doc, 0, Some(1)).unwrap().cfa, Some(Rggb));
}

// ---- malformed files ---------------------------------------------------------------------------------------------

#[test]
fn truncated_pixel_data_is_a_descriptive_error() {
    let mut bytes = primary(16, &[100, 100], &[], &vec![0u8; 100 * 100 * 2]);
    bytes.truncate(2880 + 5000);
    let msg = malformed(&bytes);
    assert!(
        msg.contains("truncated") && msg.contains("primary HDU"),
        "{msg}"
    );
}

#[test]
fn a_header_without_end_is_a_descriptive_error() {
    let bytes = primary(16, &[2, 1], &[], &be16(&[1, 2]));
    let msg = malformed(&bytes[..2880 - 80 * 3]);
    assert!(msg.contains("cut off"), "{msg}");
    // A complete block without END, and nothing after it.
    let mut full = Vec::new();
    for _ in 0..36 {
        full.extend(raw_card("COMMENT filler"));
    }
    full[..80].copy_from_slice(&bool_card("SIMPLE", true));
    let msg = malformed(&full);
    assert!(msg.contains("cut off"), "{msg}");
}

#[test]
fn naxis_larger_than_the_file_is_an_error_before_anything_is_allocated() {
    // 100000 x 100000 x 2 bytes = 20 GB declared, 4 bytes present.
    let msg = malformed(&primary(16, &[100_000, 100_000], &[], &[0, 1, 2, 3]));
    assert!(msg.contains("truncated"), "{msg}");
    // Sizes that overflow 64 bit arithmetic.
    let msg = malformed(&primary(
        -64,
        &[3_000_000_000, 3_000_000_000, 3_000_000_000],
        &[],
        &[],
    ));
    assert!(msg.contains("impossible"), "{msg}");
    let msg = malformed(&primary(64, &[i64::MAX as usize, 4], &[], &[]));
    assert!(msg.contains("impossible"), "{msg}");
}

#[test]
fn invalid_structure_keywords_are_errors() {
    assert!(malformed(&primary(12, &[2, 1], &[], &[0; 4])).contains("BITPIX"));
    let mut bytes = primary(16, &[2, 1], &[], &be16(&[1, 2]));
    // NAXIS1 = -2
    let text = String::from_utf8_lossy(&bytes).replace(
        &String::from_utf8(int_card("NAXIS1", 2)).unwrap(),
        &String::from_utf8(int_card("NAXIS1", -2)).unwrap(),
    );
    bytes = text.into_bytes();
    assert!(malformed(&bytes).contains("NAXIS1"));
    // NAXIS out of range
    let mut header = bool_card("SIMPLE", true);
    header.extend(int_card("BITPIX", 16));
    header.extend(int_card("NAXIS", 1000));
    header.extend(raw_card("END"));
    header.resize(2880, b' ');
    assert!(malformed(&header).contains("NAXIS"));
}

#[test]
fn missing_naxis_n_cards_are_an_error() {
    let mut header = bool_card("SIMPLE", true);
    header.extend(int_card("BITPIX", 16));
    header.extend(int_card("NAXIS", 2));
    header.extend(int_card("NAXIS1", 2));
    header.extend(raw_card("END"));
    header.resize(2880, b' ');
    assert!(malformed(&header).contains("NAXIS2"));
}

#[test]
fn files_that_are_not_fits_are_rejected_with_a_clear_message() {
    assert!(malformed(b"").contains("not a FITS file"));
    assert!(malformed(b"hello world, this is plain text").contains("not a FITS file"));
    let mut junk = vec![0u8; 5000];
    junk[0] = b'S';
    assert!(malformed(&junk).contains("not a FITS file"));
}

#[test]
fn a_damaged_extension_header_is_an_error_naming_the_hdu() {
    let mut bytes = primary(8, &[], &[], &[]);
    let mut ext = image_ext(16, &[2, 1], &[], &be16(&[1, 2]));
    ext.truncate(1000);
    bytes.extend(ext);
    let msg = malformed(&bytes);
    assert!(msg.contains("HDU 1"), "{msg}");
}

#[test]
fn reading_a_file_that_shrank_after_open_is_an_error_not_a_panic() {
    let dir = TempDir::new();
    let path = dir.write("s.fits", &primary(16, &[100, 100], &[], &vec![0u8; 20000]));
    let doc = open_doc(&path);
    dir.write(
        "s.fits",
        &primary(16, &[100, 100], &[], &vec![0u8; 20000])[..4000],
    );
    assert!(matches!(
        read_image(&doc, 0, None),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn a_missing_file_is_an_io_error() {
    let dir = TempDir::new();
    assert!(matches!(
        open(&dir.path().join("nope.fits")),
        Err(Error::Io(_))
    ));
}

// ---- dispatch ----------------------------------------------------------------------------------------------------

#[test]
fn supported_extensions_are_case_insensitive() {
    for name in [
        "a.fit", "a.FITS", "a.fts", "a.fz", "a.xisf", "a.TIF", "a.tiff", "a.png", "a.JPG", "a.jpeg",
    ] {
        assert!(supported_extension(Path::new(name)), "{name}");
    }
    for name in ["a.txt", "a", "a.fits.bak", ".hidden"] {
        assert!(!supported_extension(Path::new(name)), "{name}");
    }
}

#[test]
fn other_formats_are_recognised_by_magic_and_reported_by_their_own_reader() {
    let dir = TempDir::new();
    // XISF is readable since SIDSHOW-5 (tests/xisf.rs), TIFF, PNG and JPEG since SIDSHOW-6 (tests/raster.rs); these
    // stubs only carry the magic bytes, so the raster reader reports a truncated file of that format.
    let cases: [(&str, &[u8], &str); 3] = [
        ("a.png", b"\x89PNG\r\n\x1a\n....", "PNG"),
        ("a.jpg", &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0], "JPEG"),
        ("a.tif", b"II*\0\x08\0\0\0", "TIFF"),
    ];
    for (name, bytes, label) in cases {
        let path = dir.write(name, bytes);
        match open(&path) {
            Err(Error::Malformed(m)) => {
                assert!(m.contains(label) && m.contains("truncated"), "{m}")
            }
            other => panic!("{name}: expected Malformed, got {other:?}"),
        }
    }
}

#[test]
fn magic_bytes_win_over_the_extension() {
    let dir = TempDir::new();
    let path = dir.write("renamed.png", &primary(16, &[2, 1], &[], &be16(&[1, 2])));
    assert_eq!(open_doc(&path).format, Format::Fits);
    let path = dir.write("unknown.dat", &primary(16, &[2, 1], &[], &be16(&[1, 2])));
    assert_eq!(open_doc(&path).format, Format::Fits);
}

#[test]
fn unknown_files_are_unsupported() {
    let dir = TempDir::new();
    let path = dir.write("a.dat", b"nothing known here");
    assert!(matches!(open(&path), Err(Error::Unsupported(_))));
}

// ---- real files --------------------------------------------------------------------------------------------------

fn collect_fits(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_fits(&path, out);
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            ["fits", "fit", "fts"]
                .iter()
                .any(|x| x.eq_ignore_ascii_case(e))
        }) {
            out.push(path);
        }
    }
}

#[test]
fn every_real_sample_opens_and_its_images_decode() {
    let Some(root) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
        eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping the real-sample test");
        return;
    };
    let mut files = Vec::new();
    collect_fits(Path::new(&root), &mut files);
    assert!(
        !files.is_empty(),
        "no FITS files under SIDEREA_SHOW_SAMPLES"
    );
    for path in files {
        let doc = open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!doc.hdus.is_empty(), "{}", path.display());
        for hdu in doc.hdus.iter().filter(|h| h.kind == HduKind::Image) {
            let info = hdu.info.as_ref().expect("image HDU has info");
            let img = read_image(&doc, hdu.index, None)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                (img.width, img.height),
                (info.width, info.height),
                "{}",
                path.display()
            );
            assert!(img.planes.iter().all(|p| p.len() == img.width * img.height));
        }
    }
}

// ---- fix round 1: hostile counts, scale per BITPIX, replaced files ------------------------------------------------

/// The hostile header of the review: GCOUNT 0 makes the declared data length 0 while NAXIS asks for exabytes.
#[test]
fn gcount_zero_on_the_primary_hdu_cannot_hide_a_huge_image() {
    let msg = malformed(&primary(
        8,
        &[3_000_000_000, 3_000_000_000],
        &[int_card("GCOUNT", 0)],
        &[],
    ));
    assert!(msg.contains("truncated"), "{msg}");
    // 20 GB instead of overflow: must also be rejected before anything is allocated.
    let msg = malformed(&primary(
        16,
        &[100_000, 100_000],
        &[int_card("GCOUNT", 0), int_card("PCOUNT", 0)],
        &[],
    ));
    assert!(msg.contains("truncated"), "{msg}");
}

#[test]
fn gcount_zero_on_an_image_extension_cannot_hide_a_huge_image() {
    let bytes = concat(&[
        primary(8, &[], &[], &[]),
        image_ext_counts(8, &[3_000_000_000, 3_000_000_000], 0, 0, &[]),
    ]);
    let msg = malformed(&bytes);
    assert!(msg.contains("HDU 1"), "{msg}");
}

#[test]
fn image_extensions_must_have_pcount_0_and_gcount_1() {
    let ok = concat(&[
        primary(8, &[], &[], &[]),
        image_ext_counts(16, &[2, 1], 0, 1, &be16(&[1, 2])),
    ]);
    let dir = TempDir::new();
    assert_eq!(open_doc(&dir.write("ok.fits", &ok)).hdus.len(), 2);
    for (p, g) in [(0, 2), (7, 1), (0, 0), (-1, 1), (0, -1)] {
        let bytes = concat(&[
            primary(8, &[], &[], &[]),
            image_ext_counts(16, &[2, 1], p, g, &be16(&[1, 2])),
        ]);
        let msg = malformed(&bytes);
        assert!(
            msg.contains("PCOUNT") && msg.contains("GCOUNT"),
            "{p} {g}: {msg}"
        );
    }
}

#[test]
fn negative_or_overflowing_table_counts_are_errors() {
    for (p, g) in [(-1, 1), (0, -1), (i64::MAX, 2), (0, i64::MAX)] {
        let bytes = concat(&[primary(8, &[], &[], &[]), table_ext_counts(2, p, g)]);
        let msg = malformed(&bytes);
        assert!(msg.contains("HDU 1"), "{p} {g}: {msg}");
    }
}

#[test]
fn bzero_and_bscale_apply_to_every_bitpix() {
    // -32: BSCALE 2, BZERO 10
    let img = read_primary(
        -32,
        &[2, 1],
        &[float_card("BSCALE", 2.0), float_card("BZERO", 10.0)],
        &bef32(&[1.5, -4.0]),
    );
    assert_eq!(img.planes[0], vec![13.0, 2.0]);
    assert_eq!(
        (img.raw.kind, img.raw.bzero, img.raw.bscale),
        (SampleKind::F32, 10.0, 2.0)
    );
    // -64
    let img = read_primary(
        -64,
        &[2, 1],
        &[float_card("BSCALE", 0.5), float_card("BZERO", -1.0)],
        &bef64(&[4.0, 10.0]),
    );
    assert_eq!(img.planes[0], vec![1.0, 4.0]);
    assert_eq!(img.raw.kind, SampleKind::F64);
    // 64: BZERO 5
    let img = read_primary(64, &[2, 1], &[int_card("BZERO", 5)], &be64(&[-3, 100]));
    assert_eq!(img.planes[0], vec![2.0, 105.0]);
    assert_eq!((img.raw.kind, img.raw.bzero), (SampleKind::I64, 5.0));
    // 32: a BZERO other than 2^31 stays signed
    let img = read_primary(
        32,
        &[2, 1],
        &[int_card("BZERO", 1000), float_card("BSCALE", 2.0)],
        &be32(&[-10, 7]),
    );
    assert_eq!(img.planes[0], vec![980.0, 1014.0]);
    assert_eq!(img.raw.kind, SampleKind::I32);
    assert_eq!(img.display_range().0, 1000.0 + 2.0 * i32::MIN as f32);
    // 8: BSCALE only
    let img = read_primary(8, &[2, 1], &[float_card("BSCALE", 3.0)], &[1, 2]);
    assert_eq!(img.planes[0], vec![3.0, 6.0]);
}

#[test]
fn a_file_replaced_by_a_different_image_after_open_is_an_error() {
    let dir = TempDir::new();
    let path = dir.write("r.fits", &primary(16, &[2, 1], &[], &be16(&[1, 2])));
    let doc = open_doc(&path);
    dir.write("r.fits", &primary(16, &[3, 1], &[], &be16(&[1, 2, 3])));
    assert!(matches!(
        read_image(&doc, 0, None),
        Err(Error::Malformed(m)) if m.contains("changed")
    ));
}

#[test]
fn one_channel_of_a_colour_image_is_never_a_cfa_mosaic() {
    let dir = TempDir::new();
    let extra = [
        str_card("BAYERPAT", "RGGB"),
        str_card("ROWORDER", "TOP-DOWN"),
    ];
    let path = dir.write(
        "rgb.fits",
        &primary(16, &[2, 2, 3], &extra, &be16(&[1; 12])),
    );
    let doc = open_doc(&path);
    assert_eq!(read_image(&doc, 0, Some(1)).unwrap().cfa, None);
}

#[test]
fn files_with_an_absurd_number_of_hdus_are_rejected() {
    let mut bytes = primary(8, &[], &[], &[]);
    let empty_ext = image_ext(8, &[], &[], &[]);
    for _ in 0..10_000 {
        bytes.extend_from_slice(&empty_ext);
    }
    let msg = malformed(&bytes);
    assert!(msg.contains("10000 HDUs"), "{msg}");
}

// ---- final fix wave: the sample cap of the other readers also holds for plain FITS ---------------------------------------------

/// A primary HDU of `bitpix` and `dims` whose data is a sparse file of exactly the declared length: the file length covers the header,
/// so `open` accepts it, as it does a genuine 25000 x 25000 mosaic of 1.25 GB.
fn sparse_primary(
    dir: &TempDir,
    bitpix: i64,
    dims: &[usize],
    extra: &[Vec<u8>],
) -> std::path::PathBuf {
    let header = primary(bitpix, dims, extra, &[]);
    let path = dir.write("sparse.fits", &header);
    let samples: usize = dims.iter().product();
    let data = samples * (bitpix.unsigned_abs() as usize / 8);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("reopen");
    file.set_len((header.len() + data.div_ceil(2880) * 2880) as u64)
        .expect("extend to a sparse file");
    path
}

/// 23171 x 23171 = 536,895,241 samples, just over 2^29 (the limit of every other reader): refused with the same sentence, before the
/// 2 GiB of planes are reserved.
#[test]
fn a_plain_fits_image_over_the_sample_limit_is_refused_when_read() {
    let dir = TempDir::new();
    let path = sparse_primary(&dir, 8, &[23_171, 23_171], &[]);
    let doc = open_doc(&path);
    match read_image(&doc, 0, None) {
        Err(Error::Malformed(m)) => {
            assert!(
                m.contains("too large to open (23171 x 23171 pixels)"),
                "{m}"
            );
        }
        Err(other) => panic!("expected Malformed, got {other:?}"),
        Ok(img) => panic!("read {} x {} pixels over the limit", img.width, img.height),
    }
}

/// The limit counts the planes that are read: a colour image of 3 planes of 2^28 samples each is over it, one plane of a cube is not.
#[test]
fn the_sample_limit_counts_every_plane_that_is_read() {
    let dir = TempDir::new();
    // 3 x 16385 x 16385 = 805 M samples as one RGB image.
    let path = sparse_primary(&dir, 8, &[16_385, 16_385, 3], &[]);
    let doc = open_doc(&path);
    assert!(
        matches!(read_image(&doc, 0, None), Err(Error::Malformed(m)) if m.contains("too large"))
    );
}
