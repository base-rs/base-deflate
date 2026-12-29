// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How the compressor searches for matches.

use crate::deflate;

/// How the compressor searches for matches, with zlib's meanings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Strategy {
    /// Searches as the level says.
    #[default]
    Default,
    /// Prefers literals over short matches, for data such as filtered images.
    Filtered,
    /// Uses no matches, only Huffman coding.
    HuffmanOnly,
    /// Uses only matches at a distance of one, which suits run-length encoded data.
    Rle,
    /// Uses only the fixed Huffman codes.
    Fixed,
}

impl From<Strategy> for deflate::Strategy {
    fn from(strategy: Strategy) -> Self {
        match strategy {
            Strategy::Default => deflate::Strategy::Default,
            Strategy::Filtered => deflate::Strategy::Filtered,
            Strategy::HuffmanOnly => deflate::Strategy::HuffmanOnly,
            Strategy::Rle => deflate::Strategy::Rle,
            Strategy::Fixed => deflate::Strategy::Fixed,
        }
    }
}
