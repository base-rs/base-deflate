//! Options and chunking chosen by the fuzzer.

use arbitrary::Arbitrary;
use base_deflate::{CompressorOptions, DecompressorOptions, Flush, Format, Strategy};

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzFormat {
    Raw,
    Zlib,
    Gzip,
}

impl From<FuzzFormat> for Format {
    fn from(format: FuzzFormat) -> Self {
        match format {
            FuzzFormat::Raw => Format::Raw,
            FuzzFormat::Zlib => Format::Zlib,
            FuzzFormat::Gzip => Format::Gzip,
        }
    }
}

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzStrategy {
    Default,
    Filtered,
    HuffmanOnly,
    Rle,
    Fixed,
}

impl From<FuzzStrategy> for Strategy {
    fn from(strategy: FuzzStrategy) -> Self {
        match strategy {
            FuzzStrategy::Default => Strategy::Default,
            FuzzStrategy::Filtered => Strategy::Filtered,
            FuzzStrategy::HuffmanOnly => Strategy::HuffmanOnly,
            FuzzStrategy::Rle => Strategy::Rle,
            FuzzStrategy::Fixed => Strategy::Fixed,
        }
    }
}

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzFlush {
    None,
    Partial,
    Sync,
    Full,
    Block,
}

impl From<FuzzFlush> for Flush {
    fn from(flush: FuzzFlush) -> Self {
        match flush {
            FuzzFlush::None => Flush::None,
            FuzzFlush::Partial => Flush::Partial,
            FuzzFlush::Sync => Flush::Sync,
            FuzzFlush::Full => Flush::Full,
            FuzzFlush::Block => Flush::Block,
        }
    }
}

/// Options in range, chosen from arbitrary bytes.
#[derive(Debug, Clone, Copy, Arbitrary)]
pub struct Options {
    pub format: FuzzFormat,
    pub level: u8,
    pub window_bits: u8,
    pub memory_level: u8,
    pub hash_bits: Option<u8>,
    pub strategy: FuzzStrategy,
}

impl Options {
    pub fn compressor(&self) -> CompressorOptions {
        CompressorOptions {
            format: self.format.into(),
            level: self.level % 10,
            window_bits: 9 + self.window_bits % 7,
            memory_level: 1 + self.memory_level % 9,
            hash_bits: self.hash_bits.map(|bits| 8 + bits % 9),
            strategy: self.strategy.into(),
        }
    }

    pub fn decompressor(&self) -> DecompressorOptions {
        DecompressorOptions {
            format: self.format.into(),
            window_bits: 9 + self.window_bits % 7,
        }
    }
}

/// Splits `size` bytes into pieces of the given sizes, each at least 1, cycling.
pub fn pieces(sizes: &[u16], size: usize) -> impl Iterator<Item = core::ops::Range<usize>> + '_ {
    let mut start = 0;
    let mut index = 0;
    core::iter::from_fn(move || {
        if start >= size {
            return None;
        }
        let piece = sizes.get(index % sizes.len().max(1)).map_or(size, |&piece| usize::from(piece).max(1));
        index += 1;
        let end = (start + piece).min(size);
        let range = start..end;
        start = end;
        Some(range)
    })
}
