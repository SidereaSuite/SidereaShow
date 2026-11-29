//! FITS header parsing: 80-character cards in 2880-byte blocks.

use crate::{CardSource, Error, HeaderCard, Value};
use std::io::{ErrorKind, Read};

pub(crate) const BLOCK: usize = 2880;
pub(crate) const CARD: usize = 80;
/// Upper bound for one header; real headers stay far below (a few hundred KiB at most).
const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;

/// A parsed header and the number of bytes it occupies in the file (a multiple of 2880).
pub(crate) struct RawHeader {
    pub cards: Vec<HeaderCard>,
    pub len: u64,
}

fn comment_of(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Parses a quoted string at the start of `f` (which begins with `'`). Returns the text with trailing blanks
/// removed and the index just behind the closing quote.
fn parse_string(f: &str) -> (String, usize) {
    let mut out = String::new();
    let mut chars = f.char_indices().skip(1).peekable();
    let mut end = f.len();
    while let Some((i, c)) = chars.next() {
        if c == '\'' {
            if matches!(chars.peek(), Some((_, '\''))) {
                out.push('\'');
                chars.next();
            } else {
                end = i + 1;
                break;
            }
        } else {
            out.push(c);
        }
    }
    out.truncate(out.trim_end_matches(' ').len());
    (out, end)
}

/// Parses a value field (card columns 10 and up) into a typed value and its comment.
pub(crate) fn parse_value(field: &str) -> (Value, Option<String>) {
    let f = field.trim_start();
    if f.is_empty() {
        return (Value::Empty, None);
    }
    if let Some(rest) = f.strip_prefix('/') {
        return (Value::Empty, comment_of(rest));
    }
    if f.starts_with('\'') {
        let (text, end) = parse_string(f);
        let comment = f[end..].trim_start().strip_prefix('/').and_then(comment_of);
        return (Value::Text(text), comment);
    }
    let (token, comment) = match f.split_once('/') {
        Some((t, c)) => (t.trim(), comment_of(c)),
        None => (f.trim(), None),
    };
    (parse_token(token), comment)
}

fn parse_token(token: &str) -> Value {
    match token {
        "T" => return Value::Bool(true),
        "F" => return Value::Bool(false),
        _ => {}
    }
    if token.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) {
        if let Ok(i) = token.parse::<i64>() {
            return Value::Int(i);
        }
        // FITS allows 'D' as the exponent letter.
        if let Ok(f) = token.replace(['D', 'd'], "E").parse::<f64>()
            && f.is_finite()
        {
            return Value::Float(f);
        }
    }
    Value::Text(token.to_string())
}

fn is_end(card: &[u8]) -> bool {
    card.starts_with(b"END") && card[3..8].iter().all(|&b| b == b' ')
}

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

/// Appends the continuation of a long string (`CONTINUE` card) to `prev` if `prev` ends with `&`.
fn merge_continue(prev: &mut HeaderCard, card: &[u8]) -> bool {
    let Value::Text(text) = &mut prev.value else {
        return false;
    };
    if !text.ends_with('&') {
        return false;
    }
    let field = String::from_utf8_lossy(&card[8..]).into_owned();
    match parse_value(&field) {
        (Value::Text(more), comment) => {
            text.pop();
            text.push_str(&more);
            prev.comment = match (prev.comment.take(), comment) {
                (Some(a), Some(b)) => Some(format!("{a} {b}")),
                (a, b) => a.or(b),
            };
            true
        }
        _ => false,
    }
}

/// Parses the cards of a header held in memory (up to and excluding `END`), merging CONTINUE cards.
pub(crate) fn parse_cards(bytes: &[u8]) -> Vec<HeaderCard> {
    let mut cards: Vec<HeaderCard> = Vec::new();
    // True while the last card is a value card that a CONTINUE card may extend.
    let mut extendable = false;
    for card in bytes.as_chunks::<CARD>().0 {
        if is_end(card) {
            break;
        }
        let key = text_of(&card[..8]);
        if key == "CONTINUE"
            && extendable
            && let Some(prev) = cards.last_mut()
            && merge_continue(prev, card)
        {
            continue;
        }
        let mut value_field: Option<(String, usize)> = None;
        if key == "HIERARCH" && card[8] == b' ' {
            if let Some(eq) = card[9..].iter().position(|&b| b == b'=') {
                let name = String::from_utf8_lossy(&card[9..9 + eq]);
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                value_field = Some((name, 9 + eq + 1));
            }
        } else if card[8] == b'=' && !key.is_empty() && key != "COMMENT" && key != "HISTORY" {
            value_field = Some((key.clone(), 9));
        }
        let parsed = match value_field {
            Some((name, from)) => {
                let (value, comment) = parse_value(&String::from_utf8_lossy(&card[from..]));
                extendable = matches!(&value, Value::Text(t) if t.ends_with('&'));
                HeaderCard {
                    key: name,
                    value,
                    comment,
                    source: CardSource::Fits,
                }
            }
            None => {
                extendable = false;
                HeaderCard {
                    key,
                    value: Value::Text(String::from_utf8_lossy(&card[8..]).trim_end().to_string()),
                    comment: None,
                    source: CardSource::Fits,
                }
            }
        };
        cards.push(parsed);
    }
    cards
}

/// Reads header blocks from `r` until the `END` card. `what` names the HDU in error messages; `remaining` is the
/// number of file bytes left from the start of the header.
pub(crate) fn read_header<R: Read>(
    r: &mut R,
    what: &str,
    remaining: u64,
) -> Result<RawHeader, Error> {
    let cut_off = || {
        Error::Malformed(format!(
            "The header of {what} is cut off: the file ends before the END card."
        ))
    };
    let mut bytes = Vec::new();
    let mut block = [0u8; BLOCK];
    let mut len = 0u64;
    loop {
        if len + BLOCK as u64 > remaining {
            return Err(cut_off());
        }
        r.read_exact(&mut block).map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => cut_off(),
            _ => Error::Io(e),
        })?;
        len += BLOCK as u64;
        if len > MAX_HEADER_BYTES {
            return Err(Error::Malformed(format!(
                "The header of {what} is larger than {} MiB and has no END card.",
                MAX_HEADER_BYTES / (1024 * 1024)
            )));
        }
        match block.as_chunks::<CARD>().0.iter().position(|c| is_end(c)) {
            Some(i) => {
                bytes.extend_from_slice(&block[..(i + 1) * CARD]);
                break;
            }
            None => bytes.extend_from_slice(&block),
        }
    }
    Ok(RawHeader {
        cards: parse_cards(&bytes),
        len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(cards: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in cards {
            let mut b = c.as_bytes().to_vec();
            assert!(b.len() <= CARD, "test card too long: {c}");
            b.resize(CARD, b' ');
            out.extend(b);
        }
        out
    }

    fn one(card: &str) -> HeaderCard {
        let mut cards = parse_cards(&pad(&[card]));
        assert_eq!(cards.len(), 1, "expected exactly one card for {card:?}");
        cards.remove(0)
    }

    #[test]
    fn integer_float_and_logical_values_are_typed() {
        let c = one("NAXIS1  =                 6248 / width of the image");
        assert_eq!(c.key, "NAXIS1");
        assert_eq!(c.value, Value::Int(6248));
        assert_eq!(c.comment.as_deref(), Some("width of the image"));
        assert_eq!(c.source, CardSource::Fits);

        assert_eq!(
            one("EXPTIME =                300.5").value,
            Value::Float(300.5)
        );
        assert_eq!(
            one("BZERO   =              32768.0").value,
            Value::Float(32768.0)
        );
        assert_eq!(
            one("GAIN    =               1.5E-1").value,
            Value::Float(0.15)
        );
        assert_eq!(
            one("GAIN    =               2.0D+2").value,
            Value::Float(200.0)
        );
        assert_eq!(one("OFFSET  =                  -12").value, Value::Int(-12));
        assert_eq!(
            one("SIMPLE  =                    T").value,
            Value::Bool(true)
        );
        assert_eq!(
            one("EXTEND  =                    F").value,
            Value::Bool(false)
        );
        assert_eq!(
            one("BIG     =  99999999999999999999").value,
            Value::Float(1e20)
        );
    }

    #[test]
    fn strings_unescape_quotes_and_trim_trailing_blanks() {
        let c = one("OBJECT  = 'M 31   '           / target name");
        assert_eq!(c.value, Value::Text("M 31".into()));
        assert_eq!(c.comment.as_deref(), Some("target name"));
        assert_eq!(
            one("NOTE    = 'It''s a / slash'").value,
            Value::Text("It's a / slash".into())
        );
        assert_eq!(one("EMPTYSTR= ''").value, Value::Text(String::new()));
        assert_eq!(one("LEAD    = '  x'").value, Value::Text("  x".into()));
    }

    #[test]
    fn empty_values_complex_numbers_and_unknown_tokens_survive_as_text() {
        let c = one("UNDEF   =                      / no value");
        assert_eq!(c.value, Value::Empty);
        assert_eq!(c.comment.as_deref(), Some("no value"));
        assert_eq!(
            one("CPLX    =           (1.0, 2.0)").value,
            Value::Text("(1.0, 2.0)".into())
        );
        assert_eq!(
            one("ODD     =              hello").value,
            Value::Text("hello".into())
        );
    }

    #[test]
    fn commentary_cards_keep_their_text_without_a_comment() {
        let cards = parse_cards(&pad(&[
            "COMMENT   First line / of text",
            "HISTORY   stacked with = something",
            "         =  not a value",
            "COMMENT",
        ]));
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].key, "COMMENT");
        assert_eq!(cards[0].value, Value::Text("  First line / of text".into()));
        assert_eq!(cards[0].comment, None);
        assert_eq!(cards[1].key, "HISTORY");
        assert_eq!(
            cards[1].value,
            Value::Text("  stacked with = something".into())
        );
        assert_eq!(cards[2].key, "");
        assert_eq!(cards[2].value, Value::Text(" =  not a value".into()));
        assert_eq!(cards[3].value, Value::Text(String::new()));
    }

    #[test]
    fn hierarch_key_becomes_space_separated_words() {
        let c = one("HIERARCH ESO DET   CHIP = 42 / chip id");
        assert_eq!(c.key, "ESO DET CHIP");
        assert_eq!(c.value, Value::Int(42));
        assert_eq!(c.comment.as_deref(), Some("chip id"));
        let c = one("HIERARCH Long Name = 'text value'");
        assert_eq!(c.key, "Long Name");
        assert_eq!(c.value, Value::Text("text value".into()));
    }

    #[test]
    fn continue_cards_are_merged_into_one_text_card() {
        let cards = parse_cards(&pad(&[
            "LONGSTR = 'This is a long &'",
            "CONTINUE  'string that spans &'",
            "CONTINUE  'three cards.' / the comment",
            "AFTER   =                    1",
        ]));
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].key, "LONGSTR");
        assert_eq!(
            cards[0].value,
            Value::Text("This is a long string that spans three cards.".into())
        );
        assert_eq!(cards[0].comment.as_deref(), Some("the comment"));
        assert_eq!(cards[1].key, "AFTER");
    }

    #[test]
    fn commentary_keeps_its_indentation_and_continue_comments_are_joined() {
        let c = one("COMMENT     indented table row   ");
        assert_eq!(c.value, Value::Text("    indented table row".into()));
        let cards = parse_cards(&pad(&[
            "LONGSTR = 'a &' / first",
            "CONTINUE  'b &' / second",
            "CONTINUE  'c'",
        ]));
        assert_eq!(cards[0].value, Value::Text("a b c".into()));
        assert_eq!(cards[0].comment.as_deref(), Some("first second"));
    }

    #[test]
    fn a_stray_continue_card_is_kept_as_text() {
        let cards = parse_cards(&pad(&["SHORT   = 'x'", "CONTINUE  'orphan'"]));
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].value, Value::Text("x".into()));
        assert_eq!(cards[1].key, "CONTINUE");
    }

    #[test]
    fn parsing_stops_at_the_end_card_and_keeps_file_order() {
        let cards = parse_cards(&pad(&[
            "B       =                    2",
            "A       =                    1",
            "END",
            "C       =                    3",
        ]));
        let keys: Vec<_> = cards.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["B", "A"]);
    }

    #[test]
    fn read_header_consumes_whole_blocks_and_reports_their_length() {
        let mut bytes = pad(&[
            "SIMPLE  =                    T",
            "BITPIX  =                   16",
            "END",
        ]);
        bytes.resize(BLOCK, b' ');
        bytes.extend([7u8; 100]);
        let total = bytes.len() as u64;
        let h = read_header(&mut bytes.as_slice(), "the primary HDU", total).unwrap();
        assert_eq!(h.len, BLOCK as u64);
        assert_eq!(h.cards.len(), 2);
    }

    #[test]
    fn read_header_without_end_card_is_truncated() {
        let mut bytes = pad(&[
            "SIMPLE  =                    T",
            "BITPIX  =                   16",
        ]);
        bytes.resize(BLOCK, b' ');
        let err = read_header(&mut bytes.as_slice(), "the primary HDU", BLOCK as u64)
            .err()
            .expect("must fail");
        assert!(
            matches!(err, Error::Malformed(ref m) if m.contains("primary HDU") && m.contains("ends")),
            "{err}"
        );
    }

    #[test]
    fn read_header_of_a_partial_block_is_truncated() {
        let bytes = pad(&["SIMPLE  =                    T"]);
        let err = read_header(&mut bytes.as_slice(), "the primary HDU", bytes.len() as u64)
            .err()
            .expect("must fail");
        assert!(matches!(err, Error::Malformed(_)), "{err}");
    }
}
