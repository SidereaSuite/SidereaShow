//! Helpers shared by the unit tests: a temporary folder and tiny generated FITS files.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("show-session-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn card(text: &str) -> Vec<u8> {
    let mut b = text.as_bytes().to_vec();
    b.resize(80, b' ');
    b
}

fn pad(mut bytes: Vec<u8>, fill: u8) -> Vec<u8> {
    let rem = bytes.len() % 2880;
    if rem != 0 {
        bytes.resize(bytes.len() + 2880 - rem, fill);
    }
    bytes
}

/// One FITS HDU. `first` is the SIMPLE or XTENSION card; `extra` are further cards.
pub fn hdu(first: &str, bitpix: i64, dims: &[usize], extra: &[&str], data: &[u8]) -> Vec<u8> {
    let mut h = card(first);
    h.extend(card(&format!("BITPIX  = {bitpix:>20}")));
    h.extend(card(&format!("NAXIS   = {:>20}", dims.len())));
    for (i, d) in dims.iter().enumerate() {
        h.extend(card(&format!("NAXIS{:<3}= {d:>20}", i + 1)));
    }
    for e in extra {
        h.extend(card(e));
    }
    h.extend(card("END"));
    let mut out = pad(h, b' ');
    out.extend(pad(data.to_vec(), 0));
    out
}

pub const SIMPLE: &str = "SIMPLE  =                    T";

/// A 16-bit unsigned (BZERO 32768) mono FITS where every pixel holds `adu(x, y)`.
pub fn u16_fits(width: usize, height: usize, adu: impl Fn(usize, usize) -> u16) -> Vec<u8> {
    u16_fits_with(width, height, adu, &[])
}

/// [`u16_fits`] with further header cards (`BAYERPAT= 'RGGB'` makes it a colour-camera frame).
pub fn u16_fits_with(
    width: usize,
    height: usize,
    adu: impl Fn(usize, usize) -> u16,
    cards: &[&str],
) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let stored = (i32::from(adu(x, y)) - 32768) as i16;
            data.extend(stored.to_be_bytes());
        }
    }
    let mut extra = vec![
        "BZERO   =                32768",
        "BSCALE  =                    1",
    ];
    extra.extend_from_slice(cards);
    hdu(SIMPLE, 16, &[width, height], &extra, &data)
}

/// A 32-bit float mono FITS where every pixel holds `value(x, y)`.
pub fn f32_fits(width: usize, height: usize, value: impl Fn(usize, usize) -> f32) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.extend(value(x, y).to_be_bytes());
        }
    }
    hdu(SIMPLE, -32, &[width, height], &[], &data)
}

/// A file that has the FITS signature but cannot be read.
pub fn broken_fits() -> Vec<u8> {
    b"SIMPLE  =                    T this is not a fits file".to_vec()
}

/// A file with an empty primary HDU and one IMAGE extension (HDU 1): a cube of `planes` planes of 4 x 2 pixels, the pixels of plane
/// `p` all `base + 1000 * p`.
pub fn cube_fits(planes: usize, base: i16) -> Vec<u8> {
    let mut cube = Vec::new();
    for plane in 0..planes {
        for _ in 0..8 {
            cube.extend((base + 1000 * plane as i16).to_be_bytes());
        }
    }
    let ext = hdu(
        "XTENSION= 'IMAGE   '",
        16,
        &[4, 2, planes],
        &[
            "PCOUNT  =                    0",
            "GCOUNT  =                    1",
        ],
        &cube,
    );
    [hdu(SIMPLE, 16, &[], &[], &[]), ext].concat()
}
