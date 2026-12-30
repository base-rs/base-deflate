// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! What a stream call did.

/// What a call to [`Compressor::compress`](crate::Compressor::compress) or
/// [`Decompressor::decompress`](crate::Decompressor::decompress) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Progress {
    /// The bytes of the input read. Read input is in the stream's own state, so it is never
    /// offered again.
    pub read_size: usize,
    /// The bytes of the output written, from its start.
    pub written_size: usize,
    /// Whether the call did all it was asked.
    ///
    /// For `compress`, it read all of the input and, for any flush but [`Flush::None`](crate::Flush::None),
    /// wrote all of the flush's output; after [`Flush::Finish`](crate::Flush::Finish) that means the
    /// stream has ended. For `decompress`, the stream has ended and all of its output is written.
    pub finished: bool,
}
