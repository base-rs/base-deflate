// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! What a decompressor accepts.

use crate::Format;
use crate::OptionsError;

/// What a [`Decompressor`](crate::Decompressor) accepts, checked by
/// [`Decompressor::new`](crate::Decompressor::new).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecompressorOptions {
    /// The container. Default: [`Format::Zlib`].
    pub format: Format,
    /// The window, `1 << window_bits` bytes, the furthest back a stream may refer: a distance
    /// beyond it is refused, whatever the room. 8 to 15, where 8 runs as 9, since zlib before
    /// 1.2.9 compressed a raw stream asked for 8 with 9. Default: 15.
    pub window_bits: u8,
    /// The most output a stream may have, from `new` or the last reset, or with a
    /// [`MessageDecompressor`](crate::MessageDecompressor) a message: past it, decompressing returns
    /// [`DecompressError::SizeLimit`](crate::DecompressError::SizeLimit), having written nothing
    /// beyond it. Default: `None`, no limit.
    pub size_limit: Option<u64>,
}

impl Default for DecompressorOptions {
    fn default() -> Self {
        Self {
            format: Format::Zlib,
            window_bits: 15,
            size_limit: None,
        }
    }
}

impl DecompressorOptions {
    /// Checks the options and gives the engine's `wrap`, checking checksums, and window bits.
    pub(crate) fn config(&self) -> Result<(u8, u8), OptionsError> {
        let window_bits = match self.window_bits {
            8 => 9,
            9..=15 => self.window_bits,
            _ => return Err(OptionsError::WindowBits),
        };
        let wrap = match self.format {
            Format::Raw => 0,
            format => format.wrap() | 4,
        };
        Ok((wrap, window_bits))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// The default is the zlib format, checking its checksum, with the largest window.
    #[test]
    fn the_default_is_zlib_with_the_largest_window() {
        assert_eq!(
            DecompressorOptions::default().config(),
            Ok((Format::Zlib.wrap() | 4, 15))
        );
    }
}
