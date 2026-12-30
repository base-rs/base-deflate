// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! What a call to `Compressor::compress` ends with.

use crate::DeflateFlush;

/// What a call to [`Compressor::compress`](crate::Compressor::compress) ends with, with zlib's
/// meanings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Flush {
    /// Nothing: the compressor may hold input back to compress it better.
    #[default]
    None,
    /// Makes everything read so far decodable, ending the block with an empty fixed block, which
    /// is not aligned to a byte.
    Partial,
    /// Makes everything read so far decodable, ending the block with an empty stored block, which
    /// is aligned to a byte and ends with `00 00 ff ff`.
    Sync,
    /// As [`Flush::Sync`], and forgets the history, so that decompression can start here.
    Full,
    /// Ends the block, without aligning it to a byte.
    Block,
    /// Ends the stream, with the format's trailer.
    Finish,
}

impl From<Flush> for DeflateFlush {
    fn from(flush: Flush) -> Self {
        match flush {
            Flush::None => DeflateFlush::NoFlush,
            Flush::Partial => DeflateFlush::PartialFlush,
            Flush::Sync => DeflateFlush::SyncFlush,
            Flush::Full => DeflateFlush::FullFlush,
            Flush::Block => DeflateFlush::Block,
            Flush::Finish => DeflateFlush::Finish,
        }
    }
}
