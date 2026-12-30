// Released under the zlib License.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2025, by Folkert de Vries.
// Copyright, 2026, by Manish Goregaokar.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

use core::marker::PhantomData;

/// a mutable "slice" (bundle of pointer and length). The main goal of this type is passing MIRI
/// with stacked borrows. In particular, storing a standard slice in data structures violates the
/// stacked borrows rule when that slice is deallocated. By only materializing the slice when
/// needed for data access, hence bounding the lifetime more tightly, this restriction is circumvented.
#[derive(Debug)]
pub(crate) struct WeakSliceMut<'a, T> {
    ptr: *mut T,
    len: usize,
    _marker: PhantomData<&'a mut [T]>,
}

impl<'a, T> WeakSliceMut<'a, T> {
    /// # Safety
    ///
    /// The arguments must satisfy the requirements of [`core::slice::from_raw_parts_mut`]. The
    /// difference versus a slice is that the slice requirements are only enforced when a slice is
    /// needed, so in practice we mostly get the bounds checking and other convenient slice APIs,
    /// without the exact correctness constraints of a rust core/std slice.
    pub(crate) unsafe fn from_raw_parts_mut(ptr: *mut T, len: usize) -> Self {
        Self {
            ptr,
            len,
            _marker: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) fn into_raw_parts(self) -> (*mut T, usize) {
        (self.ptr, self.len)
    }

    // Upstream returns `&'a [T]`, which lets the shared slice outlive a later mutable borrow:
    // https://github.com/trifectatechfoundation/zlib-rs/issues/661.
    pub(crate) fn as_slice(&self) -> &[T] {
        // SAFETY: the constructor's caller guarantees that `ptr` and `len` satisfy the
        // requirements of `core::slice::from_raw_parts_mut`, which include those of
        // `from_raw_parts`, for `'a`, and the result borrows `self`, so `as_mut_slice` can't run
        // while it lives.
        unsafe { core::slice::from_raw_parts(self.ptr, self.len) }
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: the constructor's caller guarantees that `ptr` and `len` satisfy the
        // requirements of `core::slice::from_raw_parts_mut` for `'a`, and `&mut self` makes this
        // the only access through this value.
        unsafe { core::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    pub(crate) fn as_ptr(&self) -> *const T {
        self.ptr
    }

    pub(crate) fn as_mut_ptr(&mut self) -> *mut T {
        self.ptr
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn empty() -> Self {
        let buf = &mut [];
        Self {
            ptr: buf.as_mut_ptr(),
            len: buf.len(),
            _marker: PhantomData,
        }
    }
}

/// The deflate hash table: a pointer to `1 << bits` entries, with `bits` from 8 to 16. Like
/// [`WeakSliceMut`], it materializes a slice only for each access.
#[derive(Debug)]
pub(crate) struct WeakHead<'a> {
    ptr: *mut u16,
    bits: u8,
    _marker: PhantomData<&'a mut [u16]>,
}

impl<'a> WeakHead<'a> {
    /// # Safety
    ///
    /// `ptr` and `1 << bits` must satisfy the requirements of [`core::slice::from_raw_parts_mut`]
    /// for as long as the table is used.
    pub(crate) unsafe fn from_raw_parts(ptr: *mut u16, bits: u8) -> Self {
        debug_assert!((8..=16).contains(&bits));
        Self {
            ptr,
            bits,
            _marker: PhantomData,
        }
    }

    /// The table's size in bits: it has `1 << bits()` entries.
    #[inline(always)]
    pub(crate) fn bits(&self) -> u8 {
        self.bits
    }

    pub(crate) fn len(&self) -> usize {
        1 << self.bits
    }

    pub(crate) fn as_slice(&self) -> &[u16] {
        // SAFETY: the constructor's caller guarantees the table is valid for `1 << bits` entries.
        unsafe { core::slice::from_raw_parts(self.ptr, self.len()) }
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [u16] {
        // SAFETY: the constructor's caller guarantees the table is valid for `1 << bits` entries,
        // and `&mut self` makes this the only access.
        unsafe { core::slice::from_raw_parts_mut(self.ptr, self.len()) }
    }

    /// The table, for a hash instance compiled for `B` bits, or for the table's own bits when `B`
    /// is 0. Panics when `B` is neither 0 nor the table's bits; with the length a constant, the
    /// compiler can drop the bounds checks of indices below `1 << B`.
    #[inline(always)]
    pub(crate) fn as_mut_slice_for<const B: u32>(&mut self) -> &mut [u16] {
        if B == 0 {
            self.as_mut_slice()
        } else {
            assert_eq!(
                B,
                u32::from(self.bits),
                "hash instance for another table size"
            );
            // SAFETY: the constructor's caller guarantees the table is valid for `1 << bits`
            // entries, which is `1 << B`, and `&mut self` makes this the only access.
            unsafe { core::slice::from_raw_parts_mut(self.ptr, 1 << B) }
        }
    }
}

/// A mutable reference to a value the stream owns and frees itself, held as a pointer.
///
/// A `&mut` field would be protected while the stream is passed by value, which makes freeing
/// the value in the stream's `Drop` undefined behavior under Stacked and Tree Borrows. A pointer
/// carries no protector, and the reference is materialized only for each access.
pub(crate) struct WeakRefMut<'a, T> {
    ptr: core::ptr::NonNull<T>,
    _marker: PhantomData<&'a mut T>,
}

impl<'a, T> WeakRefMut<'a, T> {
    /// # Safety
    ///
    /// `ptr` must be [convertible to a mutable reference] for as long as this value is used, with
    /// no other access to the value meanwhile.
    ///
    /// [convertible to a mutable reference]: https://doc.rust-lang.org/core/ptr/index.html#pointer-to-reference-conversion
    pub(crate) unsafe fn from_ptr(ptr: core::ptr::NonNull<T>) -> Self {
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<T> core::ops::Deref for WeakRefMut<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the constructor's caller guarantees the pointer is valid and unaliased.
        unsafe { self.ptr.as_ref() }
    }
}

impl<T> core::ops::DerefMut for WeakRefMut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the constructor's caller guarantees the pointer is valid and unaliased, and
        // `&mut self` makes this the only access.
        unsafe { self.ptr.as_mut() }
    }
}
