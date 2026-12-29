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
    /// The output would pass the options' `size_limit`; nothing past it was written. The stream
    /// or message can't go on, and the decompressor returns this until it is reset.
    SizeLimit,
    /// An earlier call panicked partway through a message, such as in the fragments' iterator or a
    /// fragment's `as_ref`, and left
    /// the stream at an unknown point in it, as a panic poisons a `std::sync::Mutex`: the
    /// [`MessageDecompressor`](crate::MessageDecompressor) returns this until it is reset. The
    /// input is not at fault.
    Poisoned,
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
            DecompressError::SizeLimit => formatter.write_str("the output passes the size limit"),
            DecompressError::Poisoned => {
                formatter.write_str("an earlier call panicked, and the decompressor needs a reset")
            }
        }
    }
}

impl core::error::Error for DecompressError {}
