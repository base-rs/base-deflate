// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024, by bjorn3.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2025, by Brian Pane.
// Copyright, 2026, by Alexander Kjäll.
// Copyright, 2026, by Alexandr Yusuk.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! The streams' allocations, from the global allocator, aligned for SIMD access.

use alloc::boxed::Box;
use core::{mem::MaybeUninit, ptr::NonNull};

/// The unit of every allocation: 64 bytes, aligned to 64, enough for any SIMD access the crate makes.
#[repr(C, align(64))]
struct Block([u8; 64]);

/// The global allocator, with every allocation aligned to 64 bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Allocator;

impl Allocator {
    /// The number of blocks that hold `len` values of `T`.
    fn blocks<T>(len: usize) -> usize {
        let size = core::mem::size_of::<T>()
            .checked_mul(len)
            .expect("allocation size overflows");
        assert_ne!(size, 0, "allocation of zero bytes");
        size.div_ceil(core::mem::size_of::<Block>())
    }

    /// Allocates `len` uninitialized values of `T`, aligned to 64 bytes. Failure is handled as
    /// the global allocator's failures are.
    pub(crate) fn allocate_slice_raw<T>(&self, len: usize) -> NonNull<T> {
        const { assert!(core::mem::align_of::<T>() <= core::mem::align_of::<Block>()) };
        let blocks = Box::<[Block]>::new_uninit_slice(Self::blocks::<T>(len));
        // SAFETY: `Box::into_raw` never returns null.
        unsafe { NonNull::new_unchecked(Box::into_raw(blocks).cast::<T>()) }
    }

    /// Allocates `len` zeroed bytes, aligned to 64 bytes.
    #[cfg(test)]
    pub(crate) fn allocate_zeroed_buffer(&self, len: usize) -> NonNull<u8> {
        let pointer = self.allocate_slice_raw::<u8>(len);
        // SAFETY: the allocation holds `len` bytes.
        unsafe { pointer.as_ptr().write_bytes(0, len) };
        pointer
    }

    /// # Safety
    ///
    /// `ptr` must come from this allocator's `allocate_slice_raw::<T>(len)`, or from
    /// `allocate_zeroed_buffer(len)` when `T` is `u8`, and not have been deallocated.
    pub(crate) unsafe fn deallocate<T>(&self, ptr: *mut T, len: usize) {
        let blocks = core::ptr::slice_from_raw_parts_mut(
            ptr.cast::<MaybeUninit<Block>>(),
            Self::blocks::<T>(len),
        );
        // SAFETY: the caller guarantees that `ptr` is a live allocation of `allocate_slice_raw`
        // for `len` values of `T`, which is a boxed slice of this many blocks.
        drop(unsafe { Box::from_raw(blocks) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocations_are_aligned() {
        let pointer = Allocator.allocate_slice_raw::<u16>(3);
        assert_eq!(pointer.as_ptr() as usize % 64, 0);
        // SAFETY: the pointer was allocated above, for three `u16`s.
        unsafe { Allocator.deallocate(pointer.as_ptr(), 3) };

        let pointer = Allocator.allocate_zeroed_buffer(65);
        // SAFETY: the buffer was allocated above, for 65 zeroed bytes.
        let bytes = unsafe { core::slice::from_raw_parts(pointer.as_ptr(), 65) };
        assert_eq!(bytes, [0; 65]);
        // SAFETY: the buffer was allocated above, for 65 bytes.
        unsafe { Allocator.deallocate(pointer.as_ptr(), 65) };
    }

    #[test]
    #[cfg_attr(panic = "abort", ignore = "a panic aborts the tests")]
    #[should_panic(expected = "allocation of zero bytes")]
    fn refuses_empty_allocations() {
        Allocator.allocate_slice_raw::<u8>(0);
    }

    #[test]
    #[cfg_attr(panic = "abort", ignore = "a panic aborts the tests")]
    #[should_panic(expected = "allocation size overflows")]
    fn refuses_overflowing_allocations() {
        Allocator.allocate_slice_raw::<u64>(usize::MAX);
    }
}
