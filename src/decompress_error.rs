// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Why a decompressor could not go on.

use core::fmt;

/// Why a [`Decompressor`](crate::Decompressor) could not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecompressError {
    /// The input is not valid in the format; `reason` says how.
    InvalidData {
        /// What was wrong, such as "invalid distance too far back".
        reason: &'static str,
    },
    /// A zlib stream needs a dictionary: call
    /// [`Decompressor::set_dictionary`](crate::Decompressor::set_dictionary) with the one whose
    /// Adler-32 is `dictionary_id`, then decompress the rest.
    DictionaryNeeded {
        /// The Adler-32 of the dictionary the stream needs.
        dictionary_id: u32,
    },
    /// The dictionary is not the one the stream needs, or the format has no dictionaries.
    Dictionary,
}

impl fmt::Display for DecompressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecompressError::InvalidData { reason } => write!(formatter, "invalid data: {reason}"),
            DecompressError::DictionaryNeeded { dictionary_id } => {
                write!(
                    formatter,
                    "the stream needs the dictionary {dictionary_id:#010x}"
                )
            }
            DecompressError::Dictionary => formatter.write_str("the dictionary can't be used"),
        }
    }
}

impl core::error::Error for DecompressError {}
