//! Allocations that report a failure instead of aborting the app, and the one size limit every image buffer obeys.

/// Most samples (width x height x channels) of one image any reader opens, and of any image made from one (the debayered colour
/// image has three planes of the mosaic's size and counts three times); the decoded planes need 4 bytes each.
pub const MAX_SAMPLES: usize = 1 << 29;

/// A buffer of the requested size could not be allocated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocError;

/// An empty vector with room for exactly `n` items.
pub fn reserved<T>(n: usize) -> Result<Vec<T>, AllocError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| AllocError)?;
    Ok(v)
}

/// A vector of `n` default (zero) items. Unlike `vec![0; n]` this writes every item, so the pages are committed at once and not when
/// they are first used (a full memset of a large buffer): the price of an allocation that can fail without aborting.
pub fn zeroed<T: Clone + Default>(n: usize) -> Result<Vec<T>, AllocError> {
    let mut v = reserved(n)?;
    v.resize(n, T::default());
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_that_cannot_be_allocated_is_an_error_not_an_abort() {
        assert_eq!(zeroed::<f32>(usize::MAX / 8), Err(AllocError));
        assert_eq!(reserved::<u8>(usize::MAX), Err(AllocError));
        assert_eq!(zeroed::<u16>(3).unwrap(), vec![0, 0, 0]);
        assert!(reserved::<u8>(5).unwrap().capacity() >= 5);
    }
}
