// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2026, by Mike Hommey.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

// taken from https://docs.rs/tokio/latest/src/tokio/io/read_buf.rs.html#23-27
// based on https://rust-lang.github.io/rfcs/2930-read-buf.html

use crate::weak_slice::WeakSliceMut;

pub(crate) struct SymBuf<'a> {
    buf: WeakSliceMut<'a, u8>,
    filled: usize,
}

impl<'a> SymBuf<'a> {
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        // Symbols are 3 bytes each, so `filled` is a multiple of 3.
        let (symbols, rest) = self.buf.as_slice()[..self.filled].as_chunks::<3>();
        debug_assert!(rest.is_empty());
        symbols
            .iter()
            .map(|&[dist_low, dist_high, lc]| (u16::from_le_bytes([dist_low, dist_high]), lc))
    }

    #[inline]
    pub fn should_flush_block(&self) -> bool {
        self.filled == self.buf.len() - 3
    }

    /// Returns true if there are no bytes in this ReadBuf
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.filled == 0
    }

    /// Clears the buffer, resetting the filled region to empty.
    ///
    /// The number of initialized bytes is not changed, and the contents of the buffer are not modified.
    #[inline]
    pub fn clear(&mut self) {
        self.buf.as_mut_slice().fill(0);
        self.filled = 0;
    }

    #[inline(always)]
    pub fn push_lit(&mut self, byte: u8) {
        // NOTE: we rely on the buffer being zeroed here!
        self.buf.as_mut_slice()[self.filled + 2] = byte;

        self.filled += 3;
    }

    #[inline(always)]
    pub fn push_dist(&mut self, dist: u16, len: u8) {
        let buf = &mut self.buf.as_mut_slice()[self.filled..][..3];

        // Write both dist bytes as a single 2-byte store. This avoids the
        // `movb %ch, [mem]` instruction pattern (store from high-byte register
        // alias) that LLVM otherwise emits when dist arrives as a wide register.
        // That pattern triggers the Intel Raptor Lake CPU errata, causing silent
        // 2-byte stores that corrupt the adjacent `len` byte.
        // SAFETY: buf has at least 3 bytes (guaranteed above), so the unaligned
        // 2-byte write at offset 0 stays within bounds.
        unsafe {
            core::ptr::write_unaligned(buf.as_mut_ptr().cast::<[u8; 2]>(), dist.to_le_bytes())
        };
        buf[2] = len;

        self.filled += 3;
    }

    /// # Safety
    ///
    /// `ptr` and `lit_bufsize` must satisfy the requirements of
    /// [`core::slice::from_raw_parts_mut`] for `'a`.
    pub(crate) unsafe fn from_raw_parts(ptr: *mut [u8; 3], lit_bufsize: usize) -> Self {
        Self {
            // SAFETY: the caller guarantees the requirements for `lit_bufsize` values of
            // `[u8; 3]`, which are `3 * lit_bufsize` bytes.
            buf: unsafe { WeakSliceMut::from_raw_parts_mut(ptr.cast(), 3 * lit_bufsize) },
            filled: 0,
        }
    }
}
