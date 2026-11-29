//! The `get_header` answer: the cards of the image on screen and the values worked out from them (`docs/ipc.md`).

use std::path::Path;

use serde::Serialize;
use show_io::{CardSource, Derived, Hdu, HeaderCard, Value, derive};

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

/// The header of one image HDU: every card in file order, and what `show_io::derive` works out from them.
pub fn header_dto(path: &Path, hdu: &Hdu) -> HeaderDto {
    let (width, height) = hdu.info.as_ref().map_or((0, 0), |i| (i.width, i.height));
    HeaderDto {
        path: path.to_string_lossy().into_owned(),
        hdu: HeaderHduDto {
            index: hdu.index,
            name: hdu.name.clone(),
        },
        cards: hdu.header.iter().map(card_dto).collect(),
        derived: derive(&hdu.header, width, height)
            .into_iter()
            .map(derived_dto)
            .collect(),
    }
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

    fn card(key: &str, value: Value, comment: Option<&str>, source: CardSource) -> HeaderCard {
        HeaderCard {
            key: key.to_owned(),
            value,
            comment: comment.map(str::to_owned),
            source,
        }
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
}
