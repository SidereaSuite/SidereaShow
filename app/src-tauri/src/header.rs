//! The `get_header` answer: the cards of the image on screen and the values worked out from them (`docs/ipc.md`).

use std::path::Path;

use serde::Serialize;
use show_io::{CardSource, Derived, Document, Format, Hdu, HeaderCard, Value, derive};

/// The HDU the header belongs to.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeaderHduDto {
    pub index: usize,
    pub name: String,
}

/// One card, with the value as text; `kind` tells the window how to draw and copy it.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardDto {
    pub key: String,
    pub value: String,
    /// `text`, `int`, `float`, `bool` or `empty`.
    pub kind: &'static str,
    pub comment: Option<String>,
    /// `fits`, `fitsCompression`, `xisfProperty`, `exif` or `file`.
    pub source: &'static str,
}

/// A value worked out from the cards (`show_io::derive`).
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DerivedDto {
    pub key: &'static str,
    /// For `kind` `utc` an ISO 8601 UTC time that the window shows in the local time zone.
    pub value: String,
    /// `text` or `utc`.
    pub kind: &'static str,
    pub formula: String,
    pub sources: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeaderDto {
    /// The file this header is of, with the HDU: the window drops an answer that is not for the image on its screen.
    pub path: String,
    pub hdu: HeaderHduDto,
    pub cards: Vec<CardDto>,
    pub derived: Vec<DerivedDto>,
}

/// The header of one image HDU: every card in file order, and what `show_io::derive` works out from them. An extension that says
/// `INHERIT = T` also has the keywords of the `primary` HDU (multi-extension files of mosaic cameras and some pipelines keep `OBJECT`,
/// `EXPTIME` or `DATE-OBS` only there): they follow its own cards, with the comment saying where they come from, and the derived
/// values use them too.
pub fn header_dto(path: &Path, hdu: &Hdu, primary: Option<&Hdu>) -> HeaderDto {
    let (width, height) = hdu.info.as_ref().map_or((0, 0), |i| (i.width, i.height));
    let mut cards = hdu.header.clone();
    cards.extend(inherited_cards(hdu, primary));
    HeaderDto {
        path: path.to_string_lossy().into_owned(),
        hdu: HeaderHduDto {
            index: hdu.index,
            name: hdu.name.clone(),
        },
        cards: cards.iter().map(card_dto).collect(),
        derived: derive(&cards, width, height)
            .into_iter()
            .map(derived_dto)
            .collect(),
    }
}

/// Keywords that describe one HDU's own data or structure: never inherited.
const OWN_KEYWORDS: [&str; 19] = [
    "SIMPLE", "XTENSION", "BITPIX", "NAXIS", "EXTEND", "END", "GROUPS", "PCOUNT", "GCOUNT",
    "BSCALE", "BZERO", "BLANK", "INHERIT", "THEAP", "CHECKSUM", "DATASUM", "EXTNAME", "EXTVER",
    "EXTLEVEL",
];

/// The HDU whose keywords an extension of `doc` can inherit: the primary HDU of a FITS file. XISF and the raster formats have no such
/// thing (their first image is an image like the others).
pub fn primary_hdu(doc: &Document) -> Option<&Hdu> {
    (doc.format == Format::Fits)
        .then(|| doc.hdus.first())
        .flatten()
}

/// The cards of the primary HDU that `hdu` inherits (`INHERIT = T`): the ones whose key `hdu` does not have itself, without the
/// structural, scaling and checksum cards, the commentary cards and anything that is not a plain FITS card (compression cards have their
/// own source).
fn inherited_cards(hdu: &Hdu, primary: Option<&Hdu>) -> Vec<HeaderCard> {
    let inherits = hdu
        .header
        .iter()
        .any(|c| c.key.eq_ignore_ascii_case("INHERIT") && c.value == Value::Bool(true));
    let Some(primary) = primary.filter(|p| inherits && hdu.index > 0 && p.index == 0) else {
        return Vec::new();
    };
    let own = |key: &str| {
        OWN_KEYWORDS.iter().any(|k| key.eq_ignore_ascii_case(k))
            // NAXISn, compared on bytes: a key is free text (lossy UTF-8, HIERARCH names) and may have a wide character across byte 5.
            || key.as_bytes().split_at_checked(5).is_some_and(|(head, digits)| {
                head.eq_ignore_ascii_case(b"NAXIS")
                    && !digits.is_empty()
                    && digits.iter().all(u8::is_ascii_digit)
            })
    };
    primary
        .header
        .iter()
        .filter(|c| {
            c.source == CardSource::Fits
                && !own(&c.key)
                && !matches!(c.key.as_str(), "COMMENT" | "HISTORY" | "")
                && !hdu
                    .header
                    .iter()
                    .any(|h| h.key.eq_ignore_ascii_case(&c.key))
        })
        .map(|c| HeaderCard {
            comment: Some(match &c.comment {
                Some(comment) => format!("{comment} (inherited from the primary header)"),
                None => "inherited from the primary header".to_owned(),
            }),
            ..c.clone()
        })
        .collect()
}

fn card_dto(card: &HeaderCard) -> CardDto {
    let (value, kind) = match &card.value {
        Value::Text(t) => (t.clone(), "text"),
        Value::Int(i) => (i.to_string(), "int"),
        Value::Float(f) => (float_text(*f), "float"),
        Value::Bool(b) => ((if *b { "T" } else { "F" }).to_owned(), "bool"),
        Value::Empty => (String::new(), "empty"),
    };
    CardDto {
        key: card.key.clone(),
        value,
        kind,
        comment: card.comment.clone(),
        source: match card.source {
            CardSource::Fits => "fits",
            CardSource::FitsCompression => "fitsCompression",
            CardSource::XisfProperty => "xisfProperty",
            CardSource::Exif => "exif",
            CardSource::File => "file",
        },
    }
}

fn derived_dto(d: Derived) -> DerivedDto {
    DerivedDto {
        key: d.key,
        value: d.value,
        kind: if d.utc { "utc" } else { "text" },
        formula: d.formula,
        sources: d.sources,
    }
}

/// A float as a header shows it: `300.0` stays `300.0` (Rust would print `300`), very large and very small numbers use an exponent.
fn float_text(f: f64) -> String {
    if !f.is_finite() {
        return if f.is_nan() {
            "NaN".to_owned()
        } else {
            f.to_string()
        };
    }
    let magnitude = f.abs();
    if magnitude >= 1e15 || (magnitude != 0.0 && magnitude < 1e-4) {
        format!("{f:e}")
    } else if f.fract() == 0.0 {
        format!("{f:.1}")
    } else {
        f.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use show_io::{HduKind, ImageInfo, SampleKind};
    use std::path::PathBuf;

    fn card(key: &str, value: Value, comment: Option<&str>, source: CardSource) -> HeaderCard {
        HeaderCard {
            key: key.to_owned(),
            value,
            comment: comment.map(str::to_owned),
            source,
        }
    }

    /// A header of an HDU that has no primary HDU to inherit from.
    fn header_dto(path: &Path, hdu: &Hdu) -> HeaderDto {
        super::header_dto(path, hdu, None)
    }

    fn hdu(header: Vec<HeaderCard>) -> Hdu {
        Hdu {
            index: 0,
            name: "PRIMARY".to_owned(),
            kind: HduKind::Image,
            header,
            info: Some(ImageInfo {
                width: 6248,
                height: 4176,
                depth: 1,
                sample: SampleKind::U16,
                compression: None,
            }),
        }
    }

    #[test]
    fn cards_keep_their_order_and_come_as_text_with_a_kind() {
        let dto = header_dto(
            Path::new("/data/m31.fits"),
            &hdu(vec![
                card(
                    "SIMPLE",
                    Value::Bool(true),
                    Some("conforms"),
                    CardSource::Fits,
                ),
                card("NAXIS1", Value::Int(6248), None, CardSource::Fits),
                card(
                    "EXPTIME",
                    Value::Float(300.0),
                    Some("[s]"),
                    CardSource::Fits,
                ),
                card("OBJECT", Value::Text("M 31".into()), None, CardSource::Fits),
                card("PEDESTAL", Value::Empty, None, CardSource::Fits),
                card(
                    "ZCMPTYPE",
                    Value::Text("RICE_1".into()),
                    None,
                    CardSource::FitsCompression,
                ),
                card(
                    "Instrument:Camera:Name",
                    Value::Text("ASI".into()),
                    None,
                    CardSource::XisfProperty,
                ),
            ]),
        );
        let shape: Vec<_> = dto
            .cards
            .iter()
            .map(|c| (c.key.as_str(), c.value.as_str(), c.kind, c.source))
            .collect();
        assert_eq!(
            shape,
            [
                ("SIMPLE", "T", "bool", "fits"),
                ("NAXIS1", "6248", "int", "fits"),
                ("EXPTIME", "300.0", "float", "fits"),
                ("OBJECT", "M 31", "text", "fits"),
                ("PEDESTAL", "", "empty", "fits"),
                ("ZCMPTYPE", "RICE_1", "text", "fitsCompression"),
                ("Instrument:Camera:Name", "ASI", "text", "xisfProperty"),
            ]
        );
        assert_eq!(dto.cards[0].comment.as_deref(), Some("conforms"));
        assert_eq!(dto.cards[1].comment, None);
        assert_eq!((dto.hdu.index, dto.hdu.name.as_str()), (0, "PRIMARY"));
        // The window checks these two against the image it shows before it takes the header.
        assert_eq!(dto.path, "/data/m31.fits");
    }

    #[test]
    fn floats_read_like_a_fits_header_not_like_rust() {
        let value = |f: f64| {
            header_dto(
                Path::new("/data/m31.fits"),
                &hdu(vec![card("K", Value::Float(f), None, CardSource::Fits)]),
            )
            .cards[0]
                .value
                .clone()
        };
        assert_eq!(value(-10.0), "-10.0");
        assert_eq!(value(3.76), "3.76");
        assert_eq!(value(1e-7), "1e-7");
        assert_eq!(value(1.5e20), "1.5e20");
        assert_eq!(value(f64::NAN), "NaN");
        assert_eq!(value(f64::INFINITY), "inf");
    }

    #[test]
    fn the_derived_values_follow_the_cards_and_the_image_size() {
        let dto = header_dto(
            Path::new("/data/m31.fits"),
            &hdu(vec![
                card("XPIXSZ", Value::Float(3.76), None, CardSource::Fits),
                card("XBINNING", Value::Int(1), None, CardSource::Fits),
                card("FOCALLEN", Value::Float(550.0), None, CardSource::Fits),
                card(
                    "DATE-OBS",
                    Value::Text("2026-11-21T22:41:07.512".into()),
                    None,
                    CardSource::Fits,
                ),
            ]),
        );
        let keys: Vec<_> = dto.derived.iter().map(|d| (d.key, d.kind)).collect();
        assert_eq!(
            keys,
            [
                ("Pixel scale", "text"),
                ("Field of view", "text"),
                ("Local time", "utc")
            ]
        );
        assert_eq!(dto.derived[0].value, "1.41\u{2033}/px");
        assert_eq!(dto.derived[0].sources, ["XPIXSZ", "FOCALLEN"]);
        assert_eq!(dto.derived[1].value, "146.8\u{2032} \u{00d7} 98.1\u{2032}");
        assert_eq!(dto.derived[2].value, "2026-11-21T22:41:07.512Z");
    }

    #[test]
    fn the_json_is_camel_case() {
        let dto = header_dto(
            Path::new("/data/m31.fits"),
            &hdu(vec![card(
                "OBJECT",
                Value::Text("M 31".into()),
                None,
                CardSource::XisfProperty,
            )]),
        );
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"path":"/data/m31.fits","hdu":{"index":0,"name":"PRIMARY"},"cards":[{"key":"OBJECT","value":"M 31","kind":"text","comment":null,"source":"xisfProperty"}],"derived":[]}"#
        );
    }

    fn extension(header: Vec<HeaderCard>) -> Hdu {
        Hdu {
            index: 1,
            name: "SCI".to_owned(),
            ..hdu(header)
        }
    }

    fn fits(key: &str, value: Value) -> HeaderCard {
        card(key, value, None, CardSource::Fits)
    }

    fn primary_of_a_mosaic() -> Hdu {
        hdu(vec![
            fits("SIMPLE", Value::Bool(true)),
            fits("NAXIS", Value::Int(0)),
            fits("OBJECT", Value::Text("M 31".into())),
            card(
                "EXPTIME",
                Value::Float(300.0),
                Some("[s]"),
                CardSource::Fits,
            ),
            fits("XPIXSZ", Value::Float(3.76)),
            fits("FOCALLEN", Value::Float(550.0)),
            fits("BZERO", Value::Int(32768)),
            fits("COMMENT", Value::Text("made by a pipeline".into())),
        ])
    }

    #[test]
    fn an_extension_that_inherits_has_the_keywords_of_the_primary_header_and_says_so() {
        let primary = primary_of_a_mosaic();
        let sci = extension(vec![
            fits("XTENSION", Value::Text("IMAGE".into())),
            fits("NAXIS1", Value::Int(6248)),
            fits("EXPTIME", Value::Float(60.0)),
            fits("INHERIT", Value::Bool(true)),
        ]);
        let dto = super::header_dto(Path::new("/data/m.fits"), &sci, Some(&primary));
        let keys: Vec<_> = dto.cards.iter().map(|c| c.key.as_str()).collect();
        // Its own cards first, then what it inherits: not what it has itself, nothing structural, no scaling, no commentary.
        assert_eq!(
            keys,
            [
                "XTENSION", "NAXIS1", "EXPTIME", "INHERIT", "OBJECT", "XPIXSZ", "FOCALLEN"
            ]
        );
        let exptime = dto.cards.iter().find(|c| c.key == "EXPTIME").unwrap();
        assert_eq!(exptime.value, "60.0", "the extension's own value wins");
        let object = dto.cards.iter().find(|c| c.key == "OBJECT").unwrap();
        assert_eq!(
            object.comment.as_deref(),
            Some("inherited from the primary header")
        );
        // The derived values use the inherited pixel size and focal length.
        assert_eq!(dto.derived[0].key, "Pixel scale");
        assert_eq!(dto.derived[0].value, "1.41\u{2033}/px");
    }

    #[test]
    fn an_inherited_comment_keeps_the_original_one() {
        let primary = hdu(vec![card(
            "XPIXSZ",
            Value::Float(3.76),
            Some("[um]"),
            CardSource::Fits,
        )]);
        let sci = extension(vec![fits("INHERIT", Value::Bool(true))]);
        let dto = super::header_dto(Path::new("/data/m.fits"), &sci, Some(&primary));
        assert_eq!(
            dto.cards[1].comment.as_deref(),
            Some("[um] (inherited from the primary header)")
        );
    }

    #[test]
    fn without_inherit_true_or_for_the_primary_itself_nothing_is_added() {
        let primary = primary_of_a_mosaic();
        for header in [
            vec![fits("NAXIS1", Value::Int(1))],
            vec![fits("INHERIT", Value::Bool(false))],
        ] {
            let sci = extension(header.clone());
            let dto = super::header_dto(Path::new("/data/m.fits"), &sci, Some(&primary));
            assert_eq!(dto.cards.len(), header.len());
        }
        let primary_again = primary_of_a_mosaic();
        let dto = super::header_dto(Path::new("/data/m.fits"), &primary, Some(&primary_again));
        assert_eq!(dto.cards.len(), primary.header.len());
    }

    /// Keys come from `from_utf8_lossy` and `HIERARCH` names are free text: a character that is wider than one byte can sit across the
    /// fifth byte, where slicing the key would panic (and the release build aborts).
    #[test]
    fn a_key_with_a_wide_character_across_the_fifth_byte_does_not_panic_the_header() {
        let primary = hdu(vec![
            fits("ABCD\u{e9}", Value::Int(1)),
            fits("ABCD\u{fffd}", Value::Int(2)),
            fits("HIERARCH \u{e9}\u{e9}\u{e9}", Value::Int(3)),
            fits("NAXIS12", Value::Int(4)),
            fits("OBJECT", Value::Text("M 31".into())),
        ]);
        let sci = extension(vec![fits("INHERIT", Value::Bool(true))]);
        let dto = super::header_dto(Path::new("/data/m.fits"), &sci, Some(&primary));
        let keys: Vec<_> = dto.cards.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "INHERIT",
                "ABCD\u{e9}",
                "ABCD\u{fffd}",
                "HIERARCH \u{e9}\u{e9}\u{e9}",
                "OBJECT"
            ],
            "NAXISn is structural and not inherited, the odd keys are"
        );
    }

    #[test]
    fn the_checksums_and_the_name_of_the_primary_are_not_inherited() {
        let primary = hdu(vec![
            fits("CHECKSUM", Value::Text("abc".into())),
            fits("DATASUM", Value::Text("0".into())),
            fits("EXTNAME", Value::Text("PRIMARY".into())),
            fits("EXTVER", Value::Int(1)),
            fits("OBJECT", Value::Text("M 31".into())),
        ]);
        let sci = extension(vec![fits("INHERIT", Value::Bool(true))]);
        let dto = super::header_dto(Path::new("/data/m.fits"), &sci, Some(&primary));
        let keys: Vec<_> = dto.cards.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["INHERIT", "OBJECT"]);
    }

    #[test]
    fn only_a_fits_file_has_a_primary_header_to_inherit_from() {
        let document = |format| Document {
            path: PathBuf::from("/data/m"),
            format,
            hdus: vec![hdu(vec![fits("OBJECT", Value::Text("M 31".into()))])],
        };
        assert!(primary_hdu(&document(Format::Fits)).is_some());
        // The first image of an XISF file is an image like the others; its FITS keywords may say INHERIT without a primary behind them.
        assert!(primary_hdu(&document(Format::Xisf)).is_none());
        assert!(primary_hdu(&document(Format::Png)).is_none());
    }
}
