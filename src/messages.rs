// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How a message compressor or decompressor frames its messages.

use crate::{Format, MessageEnd, OptionsError, Tail};

/// How a [`MessageCompressor`](crate::MessageCompressor) or
/// [`MessageDecompressor`](crate::MessageDecompressor) frames its messages.
///
/// RFC 7692's `permessage-deflate` is [`Format::Raw`] with `end:
/// MessageEnd::SyncFlush(Tail::Omit)`, and `context_takeover` as negotiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Messages {
    /// How each message ends.
    pub end: MessageEnd,
    /// Whether a message may refer to the ones before it. Without it, each message after the first
    /// starts from a reset stream, so that it is decodable alone.
    pub context_takeover: bool,
}

impl Messages {
    /// Checks that these messages can be framed in `format`.
    pub(crate) fn check(&self, format: Format) -> Result<(), OptionsError> {
        match self.end {
            // Only a raw stream is framed by something else, which can stand for the tail.
            MessageEnd::SyncFlush(Tail::Omit) if format != Format::Raw => {
                Err(OptionsError::Messages)
            }
            // A finished stream has no context to keep.
            MessageEnd::Finish if self.context_takeover => Err(OptionsError::Messages),
            _ => Ok(()),
        }
    }

    /// Whether each message after the first starts from a reset stream.
    pub(crate) fn resets(&self) -> bool {
        !self.context_takeover || self.end == MessageEnd::Finish
    }
}
