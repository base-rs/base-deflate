// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How a compressor compresses.

use crate::deflate::{DeflateConfig, HASH_BITS};
use crate::{Format, OptionsError, Strategy};

/// How a [`Compressor`](crate::Compressor) compresses, checked by
/// [`Compressor::new`](crate::Compressor::new).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompressorOptions {
    /// The container. Default: [`Format::Zlib`].
    pub format: Format,
    /// 0, storing without compressing, to 9, the slowest and smallest. Default: 6.
    pub level: u8,
    /// The window, `1 << window_bits` bytes: 8 to 15, where 8 is only for the zlib format, which
    /// runs it as 9 as zlib does. Default: 15.
    pub window_bits: u8,
    /// 1 to 9; the literal buffers have `1 << (memory_level + 6)` entries. Default: 8.
    pub memory_level: u8,
    /// The hash table, `1 << hash_bits` entries: 8 to 16. Default: `None`, which is
    /// `min(memory_level + 7, 16)`.
    pub hash_bits: Option<u8>,
    /// How matches are searched for. Default: [`Strategy::Default`].
    pub strategy: Strategy,
}

impl Default for CompressorOptions {
    fn default() -> Self {
        Self {
            format: Format::Zlib,
            level: 6,
            window_bits: 15,
            memory_level: 8,
            hash_bits: None,
            strategy: Strategy::Default,
        }
    }
}

impl CompressorOptions {
    /// Checks the options and gives the engine's configuration.
    pub(crate) fn config(&self) -> Result<DeflateConfig, OptionsError> {
        if self.level > 9 {
            return Err(OptionsError::Level);
        }
        let window_bits = match (self.window_bits, self.format) {
            (8, Format::Zlib) => 9,
            (9..=15, _) => self.window_bits,
            _ => return Err(OptionsError::WindowBits),
        };
        if !(1..=9).contains(&self.memory_level) {
            return Err(OptionsError::MemoryLevel);
        }
        let hash_bits = match self.hash_bits {
            None => (self.memory_level + 7).min(HASH_BITS),
            Some(bits @ 8..=16) => bits,
            Some(_) => return Err(OptionsError::HashBits),
        };
        Ok(DeflateConfig {
            level: self.level as i8,
            wrap: self.format.wrap() as i8,
            window_bits: usize::from(window_bits),
            mem_level: usize::from(self.memory_level),
            hash_bits,
            strategy: self.strategy.into(),
            omit_sync_flush_tail: false,
        })
    }
}
