//! Test-only FITS writer and temp folder. Real files are never written: every test builds its own bytes.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp dir that is removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("show-io-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    /// Writes `bytes` to `name` inside the folder and returns the path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("write test file");
        path
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A card of exactly 80 bytes.
fn pad80(text: &str) -> Vec<u8> {
    let mut b = text.as_bytes().to_vec();
    assert!(b.len() <= 80, "card too long: {text}");
    b.resize(80, b' ');
    b
}

pub fn int_card(key: &str, v: i64) -> Vec<u8> {
    pad80(&format!("{key:<8}= {v:>20}"))
}

pub fn float_card(key: &str, v: f64) -> Vec<u8> {
    pad80(&format!("{key:<8}= {v:>20?}"))
}

pub fn str_card(key: &str, v: &str) -> Vec<u8> {
    pad80(&format!("{key:<8}= '{v}'"))
}

pub fn bool_card(key: &str, v: bool) -> Vec<u8> {
    pad80(&format!("{key:<8}= {:>20}", if v { "T" } else { "F" }))
}

/// Any text as one card, e.g. `HISTORY foo` or a hand-made value card.
pub fn raw_card(text: &str) -> Vec<u8> {
    pad80(text)
}

fn pad_block(mut bytes: Vec<u8>, fill: u8) -> Vec<u8> {
    let rem = bytes.len() % 2880;
    if rem != 0 {
        bytes.resize(bytes.len() + 2880 - rem, fill);
    }
    bytes
}

/// One HDU: the structural cards, `extra` cards, END, padding, then the data padded to a block.
fn hdu(
    first: Vec<u8>,
    bitpix: i64,
    dims: &[usize],
    extra: &[Vec<u8>],
    data: &[u8],
    ext: bool,
) -> Vec<u8> {
    let mut header = first;
    header.extend(int_card("BITPIX", bitpix));
    header.extend(int_card("NAXIS", dims.len() as i64));
    for (i, d) in dims.iter().enumerate() {
        header.extend(int_card(&format!("NAXIS{}", i + 1), *d as i64));
    }
    if ext {
        header.extend(int_card("PCOUNT", 0));
        header.extend(int_card("GCOUNT", 1));
    }
    for c in extra {
        header.extend(c);
    }
    header.extend(pad80("END"));
    let mut out = pad_block(header, b' ');
    out.extend(pad_block(data.to_vec(), 0));
    out
}

pub fn primary(bitpix: i64, dims: &[usize], extra: &[Vec<u8>], data: &[u8]) -> Vec<u8> {
    hdu(bool_card("SIMPLE", true), bitpix, dims, extra, data, false)
}

pub fn image_ext(bitpix: i64, dims: &[usize], extra: &[Vec<u8>], data: &[u8]) -> Vec<u8> {
    hdu(
        str_card("XTENSION", "IMAGE   "),
        bitpix,
        dims,
        extra,
        data,
        true,
    )
}

pub fn table_ext(kind: &str, row_bytes: usize, rows: usize, extra: &[Vec<u8>]) -> Vec<u8> {
    let data = vec![0u8; row_bytes * rows];
    hdu(
        str_card("XTENSION", kind),
        8,
        &[row_bytes, rows],
        extra,
        &data,
        true,
    )
}

pub fn be16(v: &[i16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub fn be32(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub fn be64(v: &[i64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub fn bef32(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub fn bef64(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub fn concat(hdus: &[Vec<u8>]) -> Vec<u8> {
    hdus.concat()
}
