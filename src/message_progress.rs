// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! What a call to decompress a message did.

/// What a call to [`MessageDecompressor::decompress_message`](crate::MessageDecompressor::decompress_message)
/// did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct MessageProgress {
    /// The bytes of the output written, from its start.
    pub written_size: usize,
    /// Whether the message is complete. When it isn't, the output filled first: call again with
    /// the same fragments and more room.
    pub finished: bool,
}
