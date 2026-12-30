// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Invalid options.

use core::fmt;

/// The first invalid option given to `new` or `reset_with` of a [`Compressor`](crate::Compressor),
/// [`Decompressor`](crate::Decompressor), [`MessageCompressor`](crate::MessageCompressor) or
/// [`MessageDecompressor`](crate::MessageDecompressor).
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
    /// The messages can't be framed so: [`Tail::Omit`](crate::Tail::Omit) with a format other than
    /// [`Format::Raw`](crate::Format::Raw), or [`MessageEnd::Finish`](crate::MessageEnd::Finish)
    /// with context takeover.
    Messages,
    /// `reset_with` was given options that need a larger allocation than `new` made.
    Allocation,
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
            OptionsError::Messages => {
                "an omitted tail needs raw DEFLATE, and finished messages can't take over context"
            }
            OptionsError::Allocation => "the options need a larger allocation",
        })
    }
}

impl core::error::Error for OptionsError {}
