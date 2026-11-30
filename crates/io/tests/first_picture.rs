//! End-to-end release timing of SIDSHOW-9: open a 26 MP 16-bit FITS, statistics, auto-STF, first fit picture.
//!
//! `cargo test --release -p show-io --test first_picture -- --ignored --nocapture`
//!
//! The first test writes a synthetic 6248 x 4176 BITPIX 16 / BZERO 32768 file (the common camera format) to the
//! temp folder; the second runs the same pipeline on the largest FITS in `$SIDEREA_SHOW_SAMPLES` and skips when the
//! variable is unset. The file is read right after writing or from a warm cache, so a cold disk read is not included.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use show_core::{
    ChannelView, Pyramid, StretchParams, ViewRequest, auto_stf, channel_stats, render_rgba,
};

const BUDGET: Duration = Duration::from_millis(1000);
/// The acceptance criterion names a 26 MP image; larger real files are only reported.
const BUDGET_PIXELS: usize = 30_000_000;

fn card(text: &str) -> [u8; 80] {
    let mut c = [b' '; 80];
    c[..text.len()].copy_from_slice(text.as_bytes());
    c
}

/// Writes a mono BITPIX 16 FITS with BZERO 32768: stored = ADU - 32768 as signed big-endian.
fn write_fits(path: &Path, width: usize, height: usize) -> std::io::Result<()> {
    let mut out = BufWriter::new(File::create(path)?);
    let mut header: Vec<u8> = Vec::new();
    for text in [
        "SIMPLE  =                    T".to_string(),
        "BITPIX  =                   16".to_string(),
        "NAXIS   =                    2".to_string(),
        format!("NAXIS1  = {width:>20}"),
        format!("NAXIS2  = {height:>20}"),
        "BZERO   =                32768".to_string(),
        "BSCALE  =                    1".to_string(),
        "END".to_string(),
    ] {
        header.extend_from_slice(&card(&text));
    }
    header.resize(header.len().div_ceil(2880) * 2880, b' ');
    out.write_all(&header)?;
    let mut row = vec![0_u8; width * 2];
    for y in 0..height {
        for (x, px) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            // Faint gradient plus noise from a cheap integer hash, in camera counts.
            let hash = ((y * width + x) as u32).wrapping_mul(2_654_435_761) >> 22;
            let adu = 1500 + (x / 40) as u32 + hash;
            *px = ((adu as i32 - 32768) as i16).to_be_bytes();
        }
        out.write_all(&row)?;
    }
    let data = width * height * 2;
    out.write_all(&vec![0_u8; data.div_ceil(2880) * 2880 - data])?;
    out.flush()
}

struct Timings {
    pixels: usize,
    open: Duration,
    read: Duration,
    pyramid: Duration,
    stats: Duration,
    render: Duration,
    total: Duration,
}

/// The whole path of a first picture: open, read, pyramid, statistics, auto-STF, fit render at 2560 x 1440.
fn first_picture(path: &Path) -> Result<Timings, String> {
    let t0 = Instant::now();
    let doc = show_io::open(path).map_err(|e| e.to_string())?;
    let open = t0.elapsed();
    let t1 = Instant::now();
    let image = Arc::new(show_io::read_image(&doc, 0, None).map_err(|e| e.to_string())?);
    let read = t1.elapsed();
    let t2 = Instant::now();
    let pyramid = Pyramid::new(Arc::clone(&image)).map_err(|e| e.to_string())?;
    let pyramid_time = t2.elapsed();
    let t3 = Instant::now();
    let stats = channel_stats(&image);
    let params: StretchParams = auto_stf(&stats, true);
    let stats_time = t3.elapsed();
    let (w, h) = (image.width as f64, image.height as f64);
    let req = ViewRequest {
        x0: 0.0,
        y0: 0.0,
        scale: (2560.0 / w).min(1440.0 / h),
        out_w: 2560,
        out_h: 1440,
        channel: ChannelView::Rgb,
    };
    let t4 = Instant::now();
    let rgba = render_rgba(&pyramid, &req, &params).map_err(|e| e.to_string())?;
    let render = t4.elapsed();
    let total = t0.elapsed();
    assert_eq!(rgba.len(), 2560 * 1440 * 4);
    assert!(
        rgba.iter().any(|&b| b != 0),
        "the picture must not be empty"
    );
    Ok(Timings {
        pixels: image.width * image.height,
        open,
        read,
        pyramid: pyramid_time,
        stats: stats_time,
        render,
        total,
    })
}

fn report(label: &str, t: &Timings) {
    println!(
        "{label}: {:.1} MP | open {:?} | read {:?} | pyramid {:?} | stats + auto-STF {:?} | fit render {:?} | total {:?}",
        t.pixels as f64 / 1e6,
        t.open,
        t.read,
        t.pyramid,
        t.stats,
        t.render,
        t.total
    );
}

/// Removes the synthetic file even when an assertion fails.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
#[ignore = "timing test, run in release mode"]
fn synthetic_26_megapixel_fits_shows_the_first_picture_in_under_a_second() {
    let path = std::env::temp_dir().join(format!(
        "siderea-show-first-picture-{}.fits",
        std::process::id()
    ));
    let _guard = TempFile(path.clone());
    write_fits(&path, 6248, 4176).expect("write the synthetic FITS");
    let t = first_picture(&path).expect("first picture");
    report("synthetic 6248x4176 BITPIX 16 BZERO 32768", &t);
    if !cfg!(debug_assertions) {
        assert!(t.total < BUDGET, "{:?}", t.total);
    }
}

#[test]
#[ignore = "timing test, run in release mode"]
fn largest_sample_fits_shows_the_first_picture_in_under_a_second() {
    let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
        eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping");
        return;
    };
    let mut files: Vec<(u64, PathBuf)> = fs::read_dir(folder)
        .expect("read the samples folder")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["fit", "fits", "fts"]
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(e))
            })
        })
        .filter_map(|p| fs::metadata(&p).ok().map(|m| (m.len(), p)))
        .collect();
    files.sort();
    // The largest file the reader accepts: a sample may be a format the reader does not know yet.
    for (size, path) in files.into_iter().rev() {
        match first_picture(&path) {
            Ok(t) => {
                report(&format!("{} ({} MB)", path.display(), size / 1_000_000), &t);
                if !cfg!(debug_assertions) && t.pixels <= BUDGET_PIXELS {
                    assert!(t.total < BUDGET, "{:?}", t.total);
                }
                return;
            }
            Err(e) => eprintln!("{}: {e}", path.display()),
        }
    }
    eprintln!("no readable FITS in the samples folder: skipping");
}
