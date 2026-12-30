// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Whether a sync flush's `00 00 ff ff` is part of a message.

/// Whether the `00 00 ff ff` that ends a sync flush is part of each message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tail {
    /// Each message ends with the whole sync flush.
    Keep,
    /// Each message ends with the sync flush's empty stored block, its header bits and their
    /// padding, without its lengths, `00 00 ff ff`, as RFC 7692 has it. The compressor never
    /// writes the four bytes, so no split of its output can leave part of them behind, and the
    /// decompressor reads them itself after each message. Raw DEFLATE only.
    Omit,
}
