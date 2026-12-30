// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Why a compressor could not do what it was asked.

use core::fmt;

/// Why a [`Compressor`](crate::Compressor) or [`MessageCompressor`](crate::MessageCompressor) could
/// not do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompressError {
    /// The stream has finished; only [`Flush::Finish`](crate::Flush::Finish) with no input is
    /// accepted until a reset.
    Finished,
    /// A dictionary can't be set now: in the gzip format, once a zlib stream has begun, or in a raw
    /// stream between a block's start and its flush.
    Dictionary,
    /// The output has less room than the message may need, `needed_size` bytes, which is
    /// [`MessageCompressor::bound`](crate::MessageCompressor::bound) of its size. Nothing was read.
    OutputTooSmall {
        /// The room the message may need.
        needed_size: usize,
    },
}

impl fmt::Display for CompressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompressError::Finished => formatter.write_str("the stream has finished"),
            CompressError::Dictionary => formatter.write_str("a dictionary can't be set now"),
            CompressError::OutputTooSmall { needed_size } => {
                write!(
                    formatter,
                    "the message may need {needed_size} bytes of output"
                )
            }
        }
    }
}

impl core::error::Error for CompressError {}
