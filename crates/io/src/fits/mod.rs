//! FITS reader (uncompressed images; tile compression follows in a later ticket).

mod header;
mod read;

pub(crate) use read::{open, read_image};
