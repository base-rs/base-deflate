// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Invalid options.

use core::fmt;

/// The first invalid option given to [`Compressor::new`](crate::Compressor::new) or
/// [`Decompressor::new`](crate::Decompressor::new).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OptionsError {
    /// The level is above 9.
    Level,
    /// The window bits are outside 8 to 15, or 8 for a raw or gzip compressor.
    WindowBits,
    /// The memory level is outside 1 to 9.
    MemoryLevel,
    /// The hash bits are outside 8 to 16.
    HashBits,
}

impl fmt::Display for OptionsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            OptionsError::Level => "the level must be 0 to 9",
            OptionsError::WindowBits => {
                "the window bits must be 8 to 15, and a raw or gzip compressor's 9 to 15"
            }
            OptionsError::MemoryLevel => "the memory level must be 1 to 9",
            OptionsError::HashBits => "the hash bits must be 8 to 16",
        })
    }
}

impl core::error::Error for OptionsError {}
