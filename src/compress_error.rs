// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Why a compressor could not do what it was asked.

use core::fmt;

/// Why a [`Compressor`](crate::Compressor) could not do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompressError {
    /// The stream has finished; only [`Flush::Finish`](crate::Flush::Finish) with no input is
    /// accepted until a reset.
    Finished,
    /// A dictionary can't be set now: in the gzip format, once a zlib stream has begun, or in a raw
    /// stream between a block's start and its flush.
    Dictionary,
}

impl fmt::Display for CompressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            CompressError::Finished => "the stream has finished",
            CompressError::Dictionary => "a dictionary can't be set now",
        })
    }
}

impl core::error::Error for CompressError {}
