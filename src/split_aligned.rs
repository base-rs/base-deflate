// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Splits bytes at an alignment exactly, which [`slice::align_to`] doesn't promise to do.
//!
//! Upstream's kernels call `align_to` instead
//! ([zlib-rs#662](https://github.com/trifectatechfoundation/zlib-rs/issues/662)).
//!
//! The split comes from the address, which Miri's `-Zmiri-symbolic-alignment-check` doesn't trust:
//! it takes only an allocation's declared alignment as known, so it reports the `&[T]` this makes
//! as unaligned. The Miri jobs run without that flag.

/// Splits `bytes` into the bytes before the first address aligned for `T`, as many `T`s as fit
/// from there, and the bytes after them.
///
/// The prefix reaches the first aligned address, or is all of `bytes` when they end at or before
/// one, so it is shorter than `align_of::<T>()`. The SIMD kernels rely on that: on a short prefix,
/// and on the values after it being aligned. [`slice::align_to`] may split anywhere, its prefix as
/// long as the whole slice, and only performance may depend on where it splits.
///
/// # Safety
///
/// Every bit pattern of `size_of::<T>()` bytes must be a valid `T`, and `T` must have no interior
/// mutability (no `UnsafeCell`), since its values are read through a shared borrow of the bytes.
#[inline(always)]
pub(crate) unsafe fn split_aligned<T>(bytes: &[u8]) -> (&[u8], &[T], &[u8]) {
    const { assert!(size_of::<T>() > 0) };
    // The distance from `bytes` to the next address aligned for `T`, which is a power of two.
    let distance = bytes.as_ptr().addr().wrapping_neg() & (align_of::<T>() - 1);
    let prefix_size = distance.min(bytes.len());
    let (prefix, rest) = bytes.split_at(prefix_size);
    let count = rest.len() / size_of::<T>();
    let (middle, suffix) = rest.split_at(count * size_of::<T>());
    let middle: &[T] = if count == 0 {
        &[]
    } else {
        // SAFETY: `middle` is part of `bytes`, so its pointer is valid for reads of its
        // `count * size_of::<T>()` bytes, which fit in `bytes` and so in `isize::MAX`. With a value
        // after it, `rest` isn't empty, so `distance` is less than `bytes.len()` and the prefix
        // ends at `distance`, an address aligned for `T`. The caller guarantees that any bit
        // pattern is a valid `T` and that `T` has no interior mutability.
        unsafe { core::slice::from_raw_parts(middle.as_ptr().cast::<T>(), count) }
    };
    debug_assert!(prefix.len() < align_of::<T>());
    debug_assert!(middle.as_ptr().is_aligned());
    debug_assert_eq!(
        prefix.len() + size_of_val(middle) + suffix.len(),
        bytes.len()
    );
    (prefix, middle, suffix)
}

#[cfg(test)]
mod test {
    use super::split_aligned;

    /// A value of 32 bytes aligned to 32, as `__m256i` is, without the target's SIMD types.
    #[derive(Clone, Copy)]
    #[repr(C, align(32))]
    struct Vector([u8; 32]);

    /// A value of 16 bytes aligned to 16, as `__m128i`, `uint8x16_t` and `m128i` are.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Lane([u8; 16]);

    #[repr(C, align(64))]
    struct Buffer([u8; 256]);

    /// For every start and size within an aligned buffer: the prefix reaches the first aligned
    /// address, or the end, and no further; the values start there and are as many as fit; and the
    /// three parts are the input, in order.
    fn splits_exactly<T>() {
        let buffer = Buffer(core::array::from_fn(|index| index as u8));
        let align = align_of::<T>();
        let (start_limit, size_limit) = limits(align);
        for start in 0..start_limit {
            for size in 0..=(buffer.0.len() - start).min(size_limit) {
                let bytes = &buffer.0[start..start + size];
                // SAFETY: every test type is plain bytes, valid for any bit pattern.
                let (prefix, middle, suffix) = unsafe { split_aligned::<T>(bytes) };
                let distance = (align - start % align) % align;
                assert_eq!(prefix.len(), distance.min(size), "{start} {size}");
                assert!(middle.as_ptr().is_aligned());
                assert_eq!(middle.len(), (size - prefix.len()) / size_of::<T>());
                assert!(suffix.len() < size_of::<T>());
                let middle_size = size_of_val(middle);
                assert_eq!(prefix.len() + middle_size + suffix.len(), size);
                // SAFETY: `middle` holds plain bytes, `middle_size` of them.
                let middle_bytes = unsafe {
                    core::slice::from_raw_parts(middle.as_ptr().cast::<u8>(), middle_size)
                };
                assert_eq!([prefix, middle_bytes, suffix].concat(), bytes);
                if !middle.is_empty() {
                    assert_eq!(middle_bytes.as_ptr(), bytes[prefix.len()..].as_ptr());
                }
            }
        }
    }

    /// The starts and the sizes to try: up to 64 and 256.
    #[cfg(not(miri))]
    fn limits(_align: usize) -> (usize, usize) {
        (64, 256)
    }

    /// Under Miri, every residue of the alignment and the next aligned start, and sizes past two
    /// of the largest alignment.
    #[cfg(miri)]
    fn limits(align: usize) -> (usize, usize) {
        (align + 1, 70)
    }

    #[test]
    fn splits_at_the_alignment_exactly() {
        splits_exactly::<u64>();
        splits_exactly::<[u64; 2]>();
        splits_exactly::<Lane>();
        splits_exactly::<Vector>();
    }
}
