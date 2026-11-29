//! Values worth showing that no header stores directly, worked out from the cards of one image: pixel scale, field of view,
//! total exposure, the pointing in h m s and the start of the exposure. Pure functions on [`HeaderCard`]s; a value whose inputs
//! are missing or implausible is simply absent, never a guess.

use crate::{HeaderCard, Value};

/// One worked-out value for the Header section of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    /// Name shown in the panel; the window pins it as `derived:<key>`.
    pub key: &'static str,
    /// The text to show. For [`Derived::utc`] values it is an ISO 8601 UTC time (`2026-11-21T22:41:07.512Z`) that the window
    /// turns into the local time of the machine (the backend does not know the time zone without a date library).
    pub value: String,
    /// How the value was worked out, in words, for the tooltip.
    pub formula: String,
    /// The keys of the header that went into it.
    pub sources: Vec<String>,
    /// `value` is a UTC time for the window to format in the local time zone.
    pub utc: bool,
}

/// Pixel size keys and whether the value is the size AFTER binning. `XPIXSZ` (MaxIm DL, N.I.N.A.) and `XPIXELSZ` are written with the
/// binning applied; `PIXSIZE1` and the XISF sensor property are the physical pixel, so the binning still has to be applied.
const PIXEL_SIZE_KEYS: [(&str, bool); 4] = [
    ("XPIXSZ", true),
    ("PIXSIZE1", false),
    ("XPIXELSZ", true),
    ("Instrument:Sensor:XPixelSize", false),
];
const BINNING_KEYS: [&str; 2] = ["XBINNING", "Instrument:Sensor:XBinning"];
const FOCAL_LENGTH_KEYS: [&str; 2] = ["FOCALLEN", "FOCAL"];
const XISF_FOCAL_LENGTH: &str = "Instrument:Telescope:FocalLength";
const EXPOSURE_KEYS: [&str; 2] = ["EXPTIME", "EXPOSURE"];
const STACK_KEYS: [&str; 2] = ["NCOMBINE", "STACKCNT"];
const TIME_KEYS: [&str; 2] = ["DATE-OBS", "Observation:Time:Start"];

/// Arc seconds in one radian divided by 1000: pixel size in µm over focal length in mm gives radians times 1000.
const ARCSEC_PER_MICRON_PER_MM: f64 = 206.265;

/// Everything that can be worked out from `cards` of an image `width` x `height` pixels, in the order of the panel.
pub fn derive(cards: &[HeaderCard], width: usize, height: usize) -> Vec<Derived> {
    let scale = pixel_scale(cards);
    [
        scale.as_ref().map(PixelScale::derived),
        scale.as_ref().and_then(|s| field_of_view(s, width, height)),
        total_exposure(cards),
        coordinates(cards),
        start_time(cards),
    ]
    .into_iter()
    .flatten()
    .collect()
}

// ---- lookup ----------------------------------------------------------------------------------------------------------

fn card<'a>(cards: &'a [HeaderCard], key: &str) -> Option<&'a HeaderCard> {
    cards.iter().find(|c| c.key == key)
}

fn number(cards: &[HeaderCard], key: &str) -> Option<f64> {
    let n = match &card(cards, key)?.value {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Text(t) => t.trim().parse::<f64>().ok()?,
        Value::Bool(_) | Value::Empty => return None,
    };
    n.is_finite().then_some(n)
}

fn text<'a>(cards: &'a [HeaderCard], key: &str) -> Option<&'a str> {
    match &card(cards, key)?.value {
        Value::Text(t) if !t.trim().is_empty() => Some(t.trim()),
        _ => None,
    }
}

/// The first of `keys` that holds a positive number, with the key.
fn first_positive<'a>(cards: &[HeaderCard], keys: &[&'a str]) -> Option<(&'a str, f64)> {
    keys.iter()
        .find_map(|k| number(cards, k).filter(|n| *n > 0.0).map(|n| (*k, n)))
}

// ---- pixel scale and field of view -----------------------------------------------------------------------------------

struct PixelScale {
    arcsec: f64,
    formula: String,
    sources: Vec<String>,
}

impl PixelScale {
    fn derived(&self) -> Derived {
        Derived {
            key: "Pixel scale",
            value: format!("{}\u{2033}/px", fixed(self.arcsec, 2)),
            formula: self.formula.clone(),
            sources: self.sources.clone(),
            utc: false,
        }
    }
}

/// 206.265 x pixel size [µm] / focal length [mm], in arc seconds per pixel. The pixel size must be the one after binning: `XPIXSZ`
/// already is, an unbinned size (`PIXSIZE1`, XISF) is multiplied by the binning first.
fn pixel_scale(cards: &[HeaderCard]) -> Option<PixelScale> {
    let (size_key, size, after_binning) = PIXEL_SIZE_KEYS.iter().find_map(|(key, after)| {
        number(cards, key)
            .filter(|n| *n > 0.0)
            .map(|n| (*key, n, *after))
    })?;
    // The focal length of an XISF file is stored in metres.
    let (focal_key, focal_mm) = first_positive(cards, &FOCAL_LENGTH_KEYS).or_else(|| {
        number(cards, XISF_FOCAL_LENGTH)
            .filter(|m| *m > 0.0)
            .map(|m| (XISF_FOCAL_LENGTH, m * 1000.0))
    })?;
    let binning = if after_binning {
        None
    } else {
        first_positive(cards, &BINNING_KEYS).filter(|(_, b)| *b >= 1.0)
    };
    let arcsec = ARCSEC_PER_MICRON_PER_MM * size * binning.map_or(1.0, |(_, b)| b) / focal_mm;
    if !arcsec.is_finite() || arcsec <= 0.0 {
        return None;
    }
    let mut sources = vec![size_key.to_owned()];
    let mut formula = format!("206.265 \u{00d7} {size_key}");
    if let Some((binning_key, _)) = binning {
        sources.push(binning_key.to_owned());
        formula.push_str(&format!(" \u{00d7} {binning_key}"));
    }
    sources.push(focal_key.to_owned());
    formula.push_str(&format!(" / {focal_key}"));
    let mut notes = Vec::new();
    if after_binning {
        notes.push(format!("{size_key} is the pixel size after binning"));
    }
    if focal_key == XISF_FOCAL_LENGTH {
        notes.push("metres \u{2192} mm".to_owned());
    }
    if !notes.is_empty() {
        formula.push_str(&format!(" ({})", notes.join("; ")));
    }
    Some(PixelScale {
        arcsec,
        formula,
        sources,
    })
}

fn field_of_view(scale: &PixelScale, width: usize, height: usize) -> Option<Derived> {
    if width == 0 || height == 0 {
        return None;
    }
    let across = scale.arcsec * width as f64 / 60.0;
    let down = scale.arcsec * height as f64 / 60.0;
    Some(Derived {
        key: "Field of view",
        value: format!(
            "{}\u{2032} \u{00d7} {}\u{2032}",
            fixed(across, 1),
            fixed(down, 1)
        ),
        formula: "pixel scale \u{00d7} image width and height in pixels / 60".to_owned(),
        sources: scale.sources.clone(),
        utc: false,
    })
}

// ---- exposure --------------------------------------------------------------------------------------------------------

/// Exposure time of one frame times the number of frames stacked into it (1 for a single frame).
fn total_exposure(cards: &[HeaderCard]) -> Option<Derived> {
    let (key, each) = first_positive(cards, &EXPOSURE_KEYS)?;
    let frames = first_positive(cards, &STACK_KEYS).filter(|(_, n)| n.fract() == 0.0 && *n < 1e7);
    let total = each * frames.map_or(1.0, |(_, n)| n);
    let mut sources = vec![key.to_owned()];
    let mut formula = key.to_owned();
    if let Some((frames_key, _)) = frames {
        sources.push(frames_key.to_owned());
        formula.push_str(&format!(" \u{00d7} {frames_key}"));
    }
    Some(Derived {
        key: "Total exposure",
        value: duration(total),
        formula,
        sources,
        utc: false,
    })
}

/// `45 s` up to a minute, then `5m 00s` or `1h 40m 00s`.
fn duration(seconds: f64) -> String {
    if seconds <= 60.0 {
        return format!("{} s", trimmed(seconds, 2));
    }
    let whole = seconds.round() as u64;
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else {
        format!("{m}m {s:02}s")
    }
}

// ---- pointing --------------------------------------------------------------------------------------------------------

/// Right ascension and declination in degrees from the first source that has both: `RA`/`DEC`, `OBJCTRA`/`OBJCTDEC`
/// (sexagesimal) or the reference value of an `RA---` / `DEC--` world coordinate system.
fn coordinates(cards: &[HeaderCard]) -> Option<Derived> {
    let pairs: [(&str, &str, bool); 3] = [
        ("RA", "DEC", false),
        ("OBJCTRA", "OBJCTDEC", true),
        ("CRVAL1", "CRVAL2", false),
    ];
    for (ra_key, dec_key, sexagesimal) in pairs {
        if ra_key == "CRVAL1" && !text(cards, "CTYPE1").is_none_or(|t| t.starts_with("RA")) {
            continue;
        }
        let ra = angle(cards, ra_key, true, sexagesimal);
        let dec = angle(cards, dec_key, false, sexagesimal);
        if let (Some(ra), Some(dec)) = (ra, dec)
            && (0.0..360.0).contains(&ra)
            && (-90.0..=90.0).contains(&dec)
        {
            return Some(Derived {
                key: "RA / Dec",
                value: format_coordinates(ra, dec),
                formula: format!("{ra_key} and {dec_key} as h m s and \u{00b0} \u{2032} \u{2033}"),
                sources: vec![ra_key.to_owned(), dec_key.to_owned()],
                utc: false,
            });
        }
    }
    None
}

/// An angle in degrees: a number is degrees already; a text is degrees when it is one plain number, else sexagesimal
/// (hours for the right ascension).
fn angle(cards: &[HeaderCard], key: &str, hours: bool, sexagesimal: bool) -> Option<f64> {
    if !sexagesimal && let Some(n) = number(cards, key) {
        return Some(n);
    }
    let parsed = parse_sexagesimal(text(cards, key)?)?;
    Some(if hours { parsed * 15.0 } else { parsed })
}

/// `00 42 44.3`, `-12:30:00`, `12h30m00s`, `+41 16 07` as a signed number of hours or degrees.
fn parse_sexagesimal(s: &str) -> Option<f64> {
    // Only digits, a decimal point, separators and the unit letters of `12h30m00s` / `+41d16m07s` are an angle; anything else
    // (an exponent, a compass letter) is not squeezed into numbers.
    if !s.chars().all(|c| {
        c.is_ascii_digit()
            || c.is_whitespace()
            || ".:+-\u{2212}\u{2013}hmsdHMSD\u{00b0}\u{2032}\u{2033}'\"".contains(c)
    }) {
        return None;
    }
    // A Unicode minus or an en dash is a minus too: reading it as a plus would flip the declination.
    let negative = s.trim_start().starts_with(['-', '\u{2212}', '\u{2013}']);
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_digit() || c == '.' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let parts: Vec<f64> = cleaned
        .split_whitespace()
        .map(|p| p.parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut value = 0.0;
    let mut unit = 1.0;
    for p in &parts {
        if *p < 0.0 || (unit > 1.0 && *p >= 60.0) {
            return None;
        }
        value += p / unit;
        unit *= 60.0;
    }
    Some(if negative { -value } else { value })
}

fn format_coordinates(ra_deg: f64, dec_deg: f64) -> String {
    let ra_seconds = (ra_deg / 15.0 * 3600.0).round() as u64 % 86_400;
    let (h, m, s) = (ra_seconds / 3600, ra_seconds / 60 % 60, ra_seconds % 60);
    let dec_seconds = (dec_deg.abs() * 3600.0).round() as u64;
    let (d, dm, ds) = (dec_seconds / 3600, dec_seconds / 60 % 60, dec_seconds % 60);
    let sign = if dec_deg < 0.0 && dec_seconds > 0 {
        '\u{2212}'
    } else {
        '+'
    };
    format!("{h:02}h {m:02}m {s:02}s  {sign}{d:02}\u{00b0} {dm:02}\u{2032} {ds:02}\u{2033}")
}

// ---- time ------------------------------------------------------------------------------------------------------------

/// The start of the exposure as a UTC time for the window to show in the local time zone. FITS `DATE-OBS` is UTC unless a
/// time zone is written, in which case the value is left alone (absent) rather than guessed.
fn start_time(cards: &[HeaderCard]) -> Option<Derived> {
    TIME_KEYS.iter().find_map(|key| {
        let stamp = text(cards, key)?;
        let (iso, sources) = match utc_iso(stamp) {
            Some(iso) => (iso, vec![(*key).to_owned()]),
            // Old FITS files keep the date in DATE-OBS and the time of day in TIME-OBS.
            None if *key == "DATE-OBS" && !stamp.contains(['T', ' ']) => {
                let time = text(cards, "TIME-OBS")?;
                (
                    utc_iso(&format!("{stamp}T{time}"))?,
                    vec![(*key).to_owned(), "TIME-OBS".to_owned()],
                )
            }
            None => return None,
        };
        Some(Derived {
            key: "Local time",
            value: iso,
            formula: format!(
                "{} (UTC) in the time zone of this computer",
                sources.join(" + ")
            ),
            sources,
            utc: true,
        })
    })
}

/// Days in a month of the proleptic Gregorian calendar.
fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `2026-11-21T22:41:07.512` (also with a space, or a trailing `Z`) as `2026-11-21T22:41:07.512Z`; `None` without a time of day
/// or when the numbers are not a real date.
fn utc_iso(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(['Z', 'z']);
    let (date, time) = s.split_once(['T', ' '])?;
    let mut d = date.split('-');
    let (y, mo, da) = (d.next()?, d.next()?, d.next()?);
    if d.next().is_some() {
        return None;
    }
    let mut t = time.split(':');
    let (h, mi) = (t.next()?, t.next()?);
    let sec = t.next().unwrap_or("0");
    if t.next().is_some() {
        return None;
    }
    let digits = |v: &str, n: usize| v.len() == n && v.bytes().all(|b| b.is_ascii_digit());
    let (secs, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let fraction_ok = frac.bytes().all(|b| b.is_ascii_digit()) && frac.len() <= 9;
    if !(digits(y, 4) && digits(mo, 2) && digits(da, 2) && digits(h, 2) && digits(mi, 2))
        || !digits(secs, 2)
        || !fraction_ok
    {
        return None;
    }
    let num = |v: &str| v.parse::<u32>().ok();
    let (year, month, day) = (num(y)?, num(mo)?, num(da)?);
    let (hour, minute, second) = (num(h)?, num(mi)?, num(secs)?);
    // A leap second (60) has no JavaScript date; the panel would show the raw text instead of a time.
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let fraction = if frac.is_empty() {
        String::new()
    } else {
        format!(".{frac}")
    };
    Some(format!("{y}-{mo}-{da}T{h}:{mi}:{secs}{fraction}Z"))
}

// ---- number formatting -----------------------------------------------------------------------------------------------

/// `value` with exactly `decimals` decimals.
fn fixed(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}

/// `value` with up to `decimals` decimals, without trailing zeros (`300`, `0.5`).
fn trimmed(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CardSource;

    fn num(key: &str, value: f64) -> HeaderCard {
        HeaderCard {
            key: key.to_owned(),
            value: Value::Float(value),
            comment: None,
            source: CardSource::Fits,
        }
    }
    fn txt(key: &str, value: &str) -> HeaderCard {
        HeaderCard {
            key: key.to_owned(),
            value: Value::Text(value.to_owned()),
            comment: None,
            source: CardSource::Fits,
        }
    }
    fn find<'a>(all: &'a [Derived], key: &str) -> Option<&'a Derived> {
        all.iter().find(|d| d.key == key)
    }
    fn value_of(cards: &[HeaderCard], key: &str) -> Option<String> {
        find(&derive(cards, 6248, 4176), key).map(|d| d.value.clone())
    }

    #[test]
    fn pixel_scale_of_a_3_76_micron_camera_on_550_mm_is_1_41_arcsec() {
        let cards = [
            num("XPIXSZ", 3.76),
            num("XBINNING", 1.0),
            num("FOCALLEN", 550.0),
        ];
        let all = derive(&cards, 6248, 4176);
        let scale = find(&all, "Pixel scale").unwrap();
        assert_eq!(scale.value, "1.41\u{2033}/px");
        // XPIXSZ is the pixel size after binning, so the binning is not applied again.
        assert_eq!(scale.sources, ["XPIXSZ", "FOCALLEN"]);
        assert_eq!(
            scale.formula,
            "206.265 \u{00d7} XPIXSZ / FOCALLEN (XPIXSZ is the pixel size after binning)"
        );
    }

    #[test]
    fn xpixsz_already_includes_the_binning_and_is_not_multiplied_again() {
        // N.I.N.A. and MaxIm DL write the binned pixel size: 3.76 µm at bin 2 is 7.52 µm.
        let binned = [
            num("XPIXSZ", 7.52),
            num("XBINNING", 2.0),
            num("FOCALLEN", 550.0),
        ];
        let all = derive(&binned, 3124, 2088);
        let scale = find(&all, "Pixel scale").unwrap();
        assert_eq!(scale.value, "2.82\u{2033}/px");
        assert_eq!(scale.sources, ["XPIXSZ", "FOCALLEN"]);
        let unbinned = [num("XPIXSZ", 3.76), num("FOCALLEN", 550.0)];
        assert_eq!(
            value_of(&unbinned, "Pixel scale").unwrap(),
            "1.41\u{2033}/px"
        );
    }

    #[test]
    fn an_unbinned_pixel_size_is_multiplied_by_the_binning() {
        // PIXSIZE1 and the XISF sensor property are the physical pixel.
        let fits = [
            num("PIXSIZE1", 3.76),
            num("XBINNING", 2.0),
            num("FOCAL", 550.0),
        ];
        let all = derive(&fits, 10, 10);
        let scale = find(&all, "Pixel scale").unwrap();
        assert_eq!(scale.value, "2.82\u{2033}/px");
        assert_eq!(scale.sources, ["PIXSIZE1", "XBINNING", "FOCAL"]);
        assert_eq!(
            scale.formula,
            "206.265 \u{00d7} PIXSIZE1 \u{00d7} XBINNING / FOCAL"
        );
        let xisf = [
            num("Instrument:Sensor:XPixelSize", 3.76),
            num("Instrument:Sensor:XBinning", 2.0),
            num("Instrument:Telescope:FocalLength", 0.55),
        ];
        let all = derive(&xisf, 10, 10);
        let scale = find(&all, "Pixel scale").unwrap();
        assert_eq!(scale.value, "2.82\u{2033}/px");
        assert_eq!(
            scale.sources,
            [
                "Instrument:Sensor:XPixelSize",
                "Instrument:Sensor:XBinning",
                "Instrument:Telescope:FocalLength"
            ]
        );
        // Without a binning the unbinned pixel counts once.
        let single = [num("PIXSIZE1", 3.76), num("FOCAL", 550.0)];
        assert_eq!(value_of(&single, "Pixel scale").unwrap(), "1.41\u{2033}/px");
    }

    #[test]
    fn pixel_scale_takes_the_other_spellings_and_the_xisf_properties() {
        let other = [num("PIXSIZE1", 3.76), num("FOCAL", 550.0)];
        assert_eq!(value_of(&other, "Pixel scale").unwrap(), "1.41\u{2033}/px");
        // XISF stores the focal length in metres and the pixel size in micrometres.
        let xisf = [
            num("Instrument:Sensor:XPixelSize", 3.76),
            num("Instrument:Telescope:FocalLength", 0.55),
        ];
        let all = derive(&xisf, 100, 100);
        let scale = find(&all, "Pixel scale").unwrap();
        assert_eq!(scale.value, "1.41\u{2033}/px");
        assert_eq!(
            scale.sources,
            [
                "Instrument:Sensor:XPixelSize",
                "Instrument:Telescope:FocalLength"
            ]
        );
    }

    #[test]
    fn pixel_scale_and_field_of_view_are_absent_without_their_inputs() {
        assert!(derive(&[num("XPIXSZ", 3.76)], 100, 100).is_empty());
        assert!(derive(&[num("FOCALLEN", 550.0)], 100, 100).is_empty());
        assert!(derive(&[num("XPIXSZ", 0.0), num("FOCALLEN", 550.0)], 100, 100).is_empty());
        assert!(derive(&[num("XPIXSZ", 3.76), num("FOCALLEN", 0.0)], 100, 100).is_empty());
        assert!(derive(&[txt("XPIXSZ", "n/a"), num("FOCALLEN", 550.0)], 100, 100).is_empty());
    }

    #[test]
    fn field_of_view_follows_the_image_size() {
        let cards = [
            num("XPIXSZ", 3.76),
            num("XBINNING", 1.0),
            num("FOCALLEN", 550.0),
        ];
        assert_eq!(
            value_of(&cards, "Field of view").unwrap(),
            "146.8\u{2032} \u{00d7} 98.1\u{2032}"
        );
        // No image size, no field.
        assert!(find(&derive(&cards, 0, 4176), "Field of view").is_none());
        assert!(find(&derive(&cards, 6248, 0), "Field of view").is_none());
    }

    #[test]
    fn total_exposure_multiplies_the_stack_count_and_reads_h_m_s_above_a_minute() {
        let single = [num("EXPTIME", 300.0)];
        let all = derive(&single, 10, 10);
        let total = find(&all, "Total exposure").unwrap();
        assert_eq!(total.value, "5m 00s");
        assert_eq!(total.sources, ["EXPTIME"]);
        let stacked = [num("EXPOSURE", 300.0), num("NCOMBINE", 20.0)];
        let all = derive(&stacked, 10, 10);
        let total = find(&all, "Total exposure").unwrap();
        assert_eq!(total.value, "1h 40m 00s");
        assert_eq!(total.sources, ["EXPOSURE", "NCOMBINE"]);
        assert_eq!(total.formula, "EXPOSURE \u{00d7} NCOMBINE");
        let counted = [
            num("EXPTIME", 180.0),
            HeaderCard {
                value: Value::Int(7),
                ..txt("STACKCNT", "")
            },
        ];
        assert_eq!(value_of(&counted, "Total exposure").unwrap(), "21m 00s");
        assert_eq!(
            value_of(&[num("EXPTIME", 45.5)], "Total exposure").unwrap(),
            "45.5 s"
        );
        assert_eq!(
            value_of(&[num("EXPTIME", 60.0)], "Total exposure").unwrap(),
            "60 s"
        );
        assert_eq!(
            value_of(&[num("EXPTIME", 3725.0)], "Total exposure").unwrap(),
            "1h 02m 05s"
        );
    }

    #[test]
    fn total_exposure_is_absent_without_an_exposure_and_ignores_a_silly_count() {
        assert!(value_of(&[num("NCOMBINE", 20.0)], "Total exposure").is_none());
        assert!(value_of(&[num("EXPTIME", 0.0)], "Total exposure").is_none());
        assert_eq!(
            value_of(
                &[num("EXPTIME", 300.0), num("NCOMBINE", 0.0)],
                "Total exposure"
            )
            .unwrap(),
            "5m 00s"
        );
    }

    #[test]
    fn coordinates_from_degrees_read_as_h_m_s() {
        let cards = [num("RA", 10.6847), num("DEC", 41.2687)];
        let all = derive(&cards, 10, 10);
        let c = find(&all, "RA / Dec").unwrap();
        assert_eq!(c.value, "00h 42m 44s  +41\u{00b0} 16\u{2032} 07\u{2033}");
        assert_eq!(c.sources, ["RA", "DEC"]);
        let south = [num("RA", 201.365), num("DEC", -43.019)];
        assert_eq!(
            value_of(&south, "RA / Dec").unwrap(),
            "13h 25m 28s  \u{2212}43\u{00b0} 01\u{2032} 08\u{2033}"
        );
    }

    #[test]
    fn coordinates_from_sexagesimal_strings_and_the_world_coordinate_system() {
        let objct = [txt("OBJCTRA", "00 42 44"), txt("OBJCTDEC", "+41 16 07")];
        let all = derive(&objct, 10, 10);
        let c = find(&all, "RA / Dec").unwrap();
        assert_eq!(c.value, "00h 42m 44s  +41\u{00b0} 16\u{2032} 07\u{2033}");
        assert_eq!(c.sources, ["OBJCTRA", "OBJCTDEC"]);
        let colons = [txt("OBJCTRA", "13:25:27.6"), txt("OBJCTDEC", "-43:01:09")];
        assert_eq!(
            value_of(&colons, "RA / Dec").unwrap(),
            "13h 25m 28s  \u{2212}43\u{00b0} 01\u{2032} 09\u{2033}"
        );
        let wcs = [
            txt("CTYPE1", "RA---TAN"),
            num("CRVAL1", 10.6847),
            num("CRVAL2", 41.2687),
        ];
        let all = derive(&wcs, 10, 10);
        assert_eq!(
            find(&all, "RA / Dec").unwrap().sources,
            ["CRVAL1", "CRVAL2"]
        );
        // RA and DEC in degrees win over the others.
        let both = [
            num("CRVAL1", 1.0),
            num("CRVAL2", 1.0),
            num("RA", 10.6847),
            num("DEC", 41.2687),
        ];
        assert_eq!(
            find(&derive(&both, 10, 10), "RA / Dec").unwrap().sources,
            ["RA", "DEC"]
        );
    }

    #[test]
    fn coordinates_are_absent_for_half_a_pair_or_nonsense() {
        assert!(value_of(&[num("RA", 10.0)], "RA / Dec").is_none());
        assert!(value_of(&[num("RA", 400.0), num("DEC", 10.0)], "RA / Dec").is_none());
        assert!(value_of(&[num("RA", 10.0), num("DEC", 95.0)], "RA / Dec").is_none());
        assert!(
            value_of(
                &[txt("OBJCTRA", "soon"), txt("OBJCTDEC", "+41 16 07")],
                "RA / Dec"
            )
            .is_none()
        );
        // CRVAL of a frame that is not on the sky (a galactic or pixel system) is no right ascension.
        let galactic = [
            txt("CTYPE1", "GLON-CAR"),
            num("CRVAL1", 10.0),
            num("CRVAL2", 20.0),
        ];
        assert!(value_of(&galactic, "RA / Dec").is_none());
        // Carries over: 59.6 s rounds up to the next minute instead of showing 60.
        assert_eq!(
            value_of(
                &[num("RA", 15.0 * (59.6 / 3600.0)), num("DEC", 0.0)],
                "RA / Dec"
            )
            .unwrap(),
            "00h 01m 00s  +00\u{00b0} 00\u{2032} 00\u{2033}"
        );
    }

    #[test]
    fn start_time_is_handed_on_as_utc() {
        let all = derive(&[txt("DATE-OBS", "2026-11-21T22:41:07.512")], 10, 10);
        let t = find(&all, "Local time").unwrap();
        assert!(t.utc);
        assert_eq!(t.value, "2026-11-21T22:41:07.512Z");
        assert_eq!(t.sources, ["DATE-OBS"]);
        assert_eq!(
            value_of(&[txt("DATE-OBS", "2026-11-21 22:41:07")], "Local time").unwrap(),
            "2026-11-21T22:41:07Z"
        );
        assert_eq!(
            value_of(&[txt("DATE-OBS", "2026-11-21T22:41:07Z")], "Local time").unwrap(),
            "2026-11-21T22:41:07Z"
        );
    }

    #[test]
    fn start_time_is_absent_without_a_real_date_and_time() {
        for bad in [
            "2026-11-21",
            "",
            "yesterday evening",
            "2026-13-21T22:41:07",
            "2026-11-21T25:00:00",
            "2026-11-21T22:41:07+02:00",
            "21/11/2026T22:41",
        ] {
            assert!(
                value_of(&[txt("DATE-OBS", bad)], "Local time").is_none(),
                "{bad}"
            );
        }
        assert!(value_of(&[], "Local time").is_none());
    }

    #[test]
    fn sexagesimal_declination_keeps_its_sign_even_with_zero_degrees() {
        let dec = |t: &str| {
            value_of(
                &[txt("OBJCTRA", "10 00 00"), txt("OBJCTDEC", t)],
                "RA / Dec",
            )
        };
        assert_eq!(
            dec("-00 30 00").unwrap(),
            "10h 00m 00s  \u{2212}00\u{00b0} 30\u{2032} 00\u{2033}"
        );
        assert_eq!(
            dec("-00:00:30").unwrap(),
            "10h 00m 00s  \u{2212}00\u{00b0} 00\u{2032} 30\u{2033}"
        );
        // A Unicode minus or an en dash is a minus too, never a silent plus.
        assert_eq!(
            dec("\u{2212}12 30 00").unwrap(),
            "10h 00m 00s  \u{2212}12\u{00b0} 30\u{2032} 00\u{2033}"
        );
        assert_eq!(
            dec("\u{2013}12 30 00").unwrap(),
            "10h 00m 00s  \u{2212}12\u{00b0} 30\u{2032} 00\u{2033}"
        );
        // Text that is not an angle at all is absent instead of being squeezed into numbers.
        assert!(dec("1.5e1").is_none());
        assert!(dec("12 30 00 N").is_none());
        // Unit letters are fine.
        assert_eq!(
            dec("+12d30m00s").unwrap(),
            "10h 00m 00s  +12\u{00b0} 30\u{2032} 00\u{2033}"
        );
    }

    #[test]
    fn coordinates_round_and_carry_at_the_edges() {
        // Rounds to zero: no minus sign on zero.
        assert_eq!(
            value_of(&[num("RA", 10.0), num("DEC", -0.0001)], "RA / Dec").unwrap(),
            "00h 40m 00s  +00\u{00b0} 00\u{2032} 00\u{2033}"
        );
        // 41.2833222 deg is 41 deg 16' 59.96": the seconds carry into the minute.
        assert_eq!(
            value_of(&[num("RA", 10.0), num("DEC", 41.2833222)], "RA / Dec").unwrap(),
            "00h 40m 00s  +41\u{00b0} 17\u{2032} 00\u{2033}"
        );
        assert_eq!(
            value_of(&[num("RA", 10.0), num("DEC", 41.999999)], "RA / Dec").unwrap(),
            "00h 40m 00s  +42\u{00b0} 00\u{2032} 00\u{2033}"
        );
        // 359.9999 deg rounds to 24h 00m 00s, which is 00h.
        assert_eq!(
            value_of(&[num("RA", 359.9999), num("DEC", 0.0)], "RA / Dec").unwrap(),
            "00h 00m 00s  +00\u{00b0} 00\u{2032} 00\u{2033}"
        );
    }

    #[test]
    fn right_ascension_text_forms_are_hours_and_a_plain_number_in_ra_is_degrees() {
        let ra = |t: &str| {
            value_of(
                &[txt("OBJCTRA", t), txt("OBJCTDEC", "+10 00 00")],
                "RA / Dec",
            )
        };
        assert!(ra("12h30m00s").unwrap().starts_with("12h 30m 00s"));
        assert!(ra("13:25:27.6").unwrap().starts_with("13h 25m 28s"));
        assert!(ra("00 42 44.3").unwrap().starts_with("00h 42m 44s"));
        // A single number in OBJCTRA is hours (it is a sexagesimal field), a single number in RA is degrees.
        assert!(ra("6.5").unwrap().starts_with("06h 30m 00s"));
        let degrees = [num("RA", 97.5), num("DEC", 10.0)];
        assert!(
            value_of(&degrees, "RA / Dec")
                .unwrap()
                .starts_with("06h 30m 00s")
        );
        let as_text = [txt("RA", "97.5"), txt("DEC", "10.0")];
        assert!(
            value_of(&as_text, "RA / Dec")
                .unwrap()
                .starts_with("06h 30m 00s")
        );
        // Minutes or seconds of 60 and more are no angle.
        assert!(ra("12 61 00").is_none());
    }

    #[test]
    fn start_time_rejects_dates_that_do_not_exist() {
        for bad in [
            "2026-02-31T10:00:00",
            "2026-04-31T10:00:00",
            "2025-02-29T10:00:00",
            "2026-11-21T10:00:60",
        ] {
            assert!(
                value_of(&[txt("DATE-OBS", bad)], "Local time").is_none(),
                "{bad}"
            );
        }
        assert_eq!(
            value_of(&[txt("DATE-OBS", "2024-02-29T10:00:00")], "Local time").unwrap(),
            "2024-02-29T10:00:00Z"
        );
    }

    #[test]
    fn a_date_only_date_obs_is_completed_by_time_obs() {
        let cards = [txt("DATE-OBS", "2026-11-21"), txt("TIME-OBS", "22:41:07")];
        let all = derive(&cards, 10, 10);
        let t = find(&all, "Local time").unwrap();
        assert_eq!(t.value, "2026-11-21T22:41:07Z");
        assert_eq!(t.sources, ["DATE-OBS", "TIME-OBS"]);
        assert!(value_of(&[txt("DATE-OBS", "2026-11-21")], "Local time").is_none());
    }

    #[test]
    fn an_empty_header_derives_nothing() {
        assert!(derive(&[], 6248, 4176).is_empty());
    }
}
