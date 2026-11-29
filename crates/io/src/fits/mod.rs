//! FITS reader (uncompressed images; tile compression follows in a later ticket).

mod header;
mod read;

// The XISF reader types its FITSKeyword values with the same parser.
pub(crate) use header::parse_value;
pub(crate) use read::{bayer_from_cards, open, read_image};
