// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Compression, compared with zlib-ng byte for byte.
//!
//! Derived from zlib-rs's `test-libz-rs-sys/src/deflate.rs` and `lib.rs`; see `design/tests.md`
//! for what was ported and what was left out.

mod support;

use base_deflate::{
    CompressError, Compressor, CompressorOptions, Flush, Format, OptionsError, Strategy,
};
use support::{
    Code, Compress, NgCompressor, NgGzipHeader, ZLIB_NG_RUNS, compress, compress_with, decompress,
    decompress_with, ng_compress, ng_compress_bound, ng_decompress, ng_hash, patch_gzip_header,
    same_compression, same_decompression,
};

const PAPER_100K: &[u8] = include_bytes!("../src/deflate/test-data/paper-100k.pdf");
const FIREWORKS: &[u8] = include_bytes!("data/fireworks.jpg");
const LCET10: &str = include_str!("data/lcet10.txt");

fn options(
    format: Format,
    level: u8,
    window_bits: u8,
    memory_level: u8,
    strategy: Strategy,
) -> CompressorOptions {
    CompressorOptions {
        format,
        level,
        window_bits,
        memory_level,
        hash_bits: None,
        strategy,
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Checks that base-deflate's and zlib-ng's output round-trip through both decompressors.
#[track_caller]
fn assert_round_trips(input: &[u8], options: CompressorOptions) {
    let compressed = compress(input, options);
    let window_bits = options.window_bits;
    assert_eq!(
        decompress(&compressed, options.format, window_bits).unwrap(),
        input
    );
    if ZLIB_NG_RUNS {
        assert_eq!(
            ng_decompress(&compressed, options.format, window_bits).unwrap(),
            input
        );
    }
}

/// A sanity check that the comparisons are with zlib-ng.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn comparing_with_zlib_ng() {
    // SAFETY: `zlibVersion` returns a static, nul-terminated string.
    let version = unsafe { core::ffi::CStr::from_ptr(libz_sys::zlibVersion()) };
    assert!(version.to_str().unwrap().contains("zlib-ng"), "{version:?}");
}

mod quick {
    use super::*;

    #[rustfmt::skip]
    const BI_VALID_INPUT: [u8; 554] = [
        0x8d, 0xff, 0xff, 0xff, 0xa2, 0x00, 0x00, 0xff, 0x00, 0x15, 0x1b, 0x1b, 0xa2, 0xa2, 0xaf, 0xa2,
        0xa2, 0x00, 0x00, 0x00, 0x02, 0x00, 0x1b, 0x3f, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x0b,
        0x00, 0xab, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x2b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x01, 0x1e, 0x00, 0x00, 0x01, 0x40, 0x00, 0x00, 0x00, 0x07, 0x01, 0x18, 0x00, 0x22, 0x00,
        0x00, 0x00, 0xfd, 0x39, 0xff, 0x00, 0x00, 0x00, 0x1b, 0xfd, 0x3b, 0x00, 0x68, 0x00, 0x00, 0x01,
        0xff, 0xff, 0xff, 0x57, 0xf8, 0x1e, 0x00, 0x00, 0xf2, 0xf2, 0xf2, 0xf2, 0xfa, 0xff, 0xff, 0xff,
        0xff, 0x7e, 0x00, 0x00, 0x4a, 0x00, 0xc5, 0x00, 0x41, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x00, 0x02, 0x01, 0x01, 0x00, 0xa2, 0x08, 0x00, 0x00, 0x00, 0x00, 0x27, 0x4a, 0x4a, 0x4a, 0x32,
        0x00, 0xf9, 0xff, 0x00, 0x02, 0x9a, 0xff, 0x00, 0x00, 0x3f, 0x50, 0x00, 0x03, 0x00, 0x00, 0x00,
        0x3d, 0x00, 0x08, 0x2f, 0x20, 0x00, 0x23, 0x00, 0x00, 0x00, 0x00, 0x23, 0x00, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0x7a, 0x7a, 0x9e, 0xff, 0xff, 0x00, 0x1b, 0x1b, 0x04, 0x00, 0x1b, 0x1b,
        0x1b, 0x1b, 0x00, 0x00, 0x00, 0xaf, 0xad, 0xaf, 0x00, 0x00, 0xa8, 0x00, 0x00, 0x00, 0x2e, 0xff,
        0xff, 0x2e, 0xc1, 0x00, 0x10, 0x00, 0x00, 0x00, 0x06, 0x70, 0x00, 0x00, 0x00, 0xda, 0x67, 0x01,
        0x47, 0x00, 0x00, 0x00, 0x0c, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x01, 0x00, 0x3f,
        0x54, 0x00, 0x00, 0x00, 0x1b, 0x00, 0x00, 0x00, 0x5c, 0x00, 0x00, 0x34, 0x3e, 0xc5, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x7a, 0x00, 0x00, 0x00, 0x0a, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x7a, 0x7a, 0x7a, 0x7a, 0x7a, 0x00, 0x00, 0x00, 0x40, 0x1b, 0x1b, 0x88, 0x1b, 0x1b,
        0x1b, 0x1b, 0x1b, 0x1b, 0x1b, 0x1f, 0x1b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00,
        0x00, 0x04, 0x00, 0x00, 0x50, 0x3e, 0x7a, 0x7a, 0x00, 0x00, 0x40, 0x00, 0x40, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x08, 0x87, 0x00, 0x00, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01, 0x00, 0xff, 0x3d, 0x00, 0x11, 0x4d, 0x00, 0x00, 0x01, 0xd4, 0xd4, 0xd4, 0xd4, 0x2d, 0xd4,
        0xd4, 0xff, 0xff, 0xff, 0xfa, 0x01, 0xd4, 0x00, 0xd4, 0x00, 0x00, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4,
        0xd4, 0x1e, 0x1e, 0x1e, 0x1e, 0x00, 0x00, 0xfe, 0xf9, 0x1e, 0x1e, 0x1e, 0x1e, 0x1e, 0x1e, 0x00,
        0x16, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4, 0xd4, 0x00, 0x00, 0x80, 0x20, 0x00, 0x00,
        0xff, 0x2b, 0x2b, 0x2b, 0x2b, 0x35, 0xd4, 0xd4, 0x47, 0x3f, 0xd4, 0xd4, 0xd6, 0xd4, 0xd4, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x32, 0x4a, 0x4a, 0x4a, 0x4a, 0x71, 0x00, 0x1b, 0x1b, 0x1b, 0x1b, 0x1b,
        0x1f, 0x1b, 0x1b, 0x1b, 0x57, 0x57, 0x57, 0x57, 0x00, 0x00, 0x1b, 0x08, 0x2b, 0x16, 0xc3, 0x00,
        0x00, 0x00, 0x29, 0x30, 0x03, 0xff, 0x03, 0x03, 0x03, 0x03, 0x07, 0x00, 0x00, 0x01, 0x0b, 0xff,
        0xff, 0xf5, 0xf5, 0xf5, 0x00, 0x00, 0xfe, 0xfa, 0x0f, 0x0f, 0x08, 0x00, 0xff, 0x00, 0x53, 0x3f,
        0x00, 0x04, 0x5d, 0xa8, 0x2e, 0xff, 0xff, 0x00, 0x2f, 0x2f, 0x05, 0xff, 0xff, 0xff, 0x2f, 0x2f,
        0x2f, 0x0a, 0x0a, 0x0a, 0x0a, 0x30, 0xff, 0xff, 0xff, 0xf0, 0x0a, 0x0a, 0x0a, 0x00, 0xff, 0x3f,
        0x4f, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x71, 0x00, 0x2e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x71, 0x71, 0x00, 0x71, 0x71, 0x71, 0xf5, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0xff,
        0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0xdb, 0x3f, 0x00, 0xfa, 0x71, 0x71, 0x71, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x71, 0x71, 0x71, 0x71, 0x71
    ];

    #[test]
    fn bi_valid() {
        // Only the first call's output size is too small.
        let options = options(Format::Gzip, 1, 15, 1, Strategy::Filtered);
        let compressed = same_compression(options, |compressor| {
            let mut output = [0u8; 1236];
            let first = compressor.compress(&BI_VALID_INPUT, &mut output[..31], Flush::Finish);
            assert_eq!(first.written_size, 31);
            assert!(!first.finished);
            let rest = &BI_VALID_INPUT[first.read_size..];
            let second = compressor.compress(rest, &mut output[31..31 + 498], Flush::Finish);
            assert!(second.finished);
            output[..31 + second.written_size].to_vec()
        });
        assert_eq!(
            decompress(&compressed, Format::Gzip, 15).unwrap(),
            BI_VALID_INPUT
        );
    }

    #[rustfmt::skip]
    const BLOCK_OPEN_INPUT: [u8; 495] = [
        0x1d, 0x1d, 0x00, 0x00, 0x00, 0x4a, 0x4a, 0x4a, 0xaf, 0xaf, 0xaf, 0xaf, 0x4a, 0x4a, 0x4a, 0x4a,
        0x3f, 0x3e, 0xaf, 0xff, 0xff, 0xff, 0x11, 0xff, 0xff, 0xff, 0xff, 0xdf, 0x00, 0x00, 0x00, 0x01,
        0x3f, 0x7d, 0x00, 0x50, 0x00, 0x00, 0xc8, 0x01, 0x2b, 0x60, 0xc8, 0x00, 0x24, 0x06, 0xff, 0xff,
        0x4a, 0x4e, 0x4a, 0x7d, 0xc8, 0x01, 0xf1, 0x2b, 0x28, 0xb2, 0xb2, 0x60, 0x25, 0xc8, 0x06, 0x00,
        0x00, 0x00, 0x31, 0x00, 0x01, 0xb2, 0xb2, 0xb2, 0xff, 0xff, 0xfd, 0xb2, 0xb2, 0x40, 0xff, 0x7d,
        0x3b, 0x34, 0x3e, 0xff, 0xff, 0x4a, 0x4a, 0x01, 0xf1, 0xff, 0x02, 0xff, 0x3f, 0xff, 0x02, 0xff,
        0xff, 0xff, 0xbf, 0x0a, 0xff, 0x00, 0x01, 0x3f, 0xb3, 0xff, 0x26, 0x00, 0x00, 0x13, 0x00, 0xc8,
        0x3e, 0x3e, 0x3e, 0x4a, 0x76, 0x4a, 0x4a, 0x2e, 0x7d, 0x3e, 0x3e, 0x3e, 0x3e, 0x1d, 0x1d, 0x1d,
        0xfe, 0xea, 0xef, 0x80, 0x01, 0x00, 0x00, 0x40, 0x00, 0x00, 0xba, 0x00, 0x06, 0xfa, 0xb9, 0x11,
        0xbf, 0x98, 0xee, 0x45, 0x7e, 0x04, 0x00, 0xff, 0xff, 0xff, 0x67, 0xc3, 0xc3, 0xc3, 0xc3, 0x00,
        0x1d, 0x1d, 0xe1, 0xe3, 0x00, 0xc3, 0x1d, 0x98, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x00, 0x00, 0x00,
        0x02, 0x00, 0x00, 0x00, 0xe8, 0x00, 0x00, 0x1d, 0x1d, 0x1d, 0xfa, 0x1e, 0x12, 0xff, 0xff, 0xff,
        0x00, 0x01, 0xa7, 0xff, 0xff, 0xff, 0x1d, 0x1d, 0x1d, 0x63, 0xff, 0xff, 0xff, 0x1f, 0x00, 0x00,
        0x10, 0x40, 0x00, 0x00, 0xad, 0xff, 0xff, 0x3f, 0x51, 0x00, 0xf8, 0xff, 0xff, 0x8a, 0x01, 0x05,
        0x00, 0x00, 0x03, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0x05, 0x40, 0x1f, 0x08, 0x0a, 0x00, 0xff,
        0xff, 0x01, 0x00, 0x12, 0x00, 0x00, 0x01, 0x00, 0x3f, 0x40, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d,
        0x21, 0x00, 0x1d, 0x00, 0x00, 0x00, 0xe4, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0xe6, 0xe6, 0x34,
        0xe6, 0xe6, 0xe6, 0xe6, 0xff, 0x2b, 0xee, 0x1d, 0x1d, 0x1d, 0x93, 0x1d, 0x1d, 0x1d, 0xee, 0x2b,
        0xee, 0x01, 0x81, 0x1d, 0x00, 0x00, 0x58, 0x00, 0x00, 0x01, 0x14, 0x00, 0x1b, 0x00, 0x00, 0x2c,
        0x00, 0x00, 0x00, 0xdb, 0x00, 0x45, 0x7e, 0x00, 0x00, 0x00, 0xfb, 0xbd, 0x00, 0x06, 0x21, 0xd3,
        0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00, 0x49, 0x49, 0xc9, 0x49, 0x3d, 0x00, 0x34, 0x01, 0x00,
        0x00, 0x6a, 0x2b, 0x00, 0x00, 0x50, 0x40, 0xf0, 0xf0, 0xf0, 0xf0, 0xa3, 0xa3, 0xa3, 0xa3, 0xf0,
        0xf0, 0x06, 0xfa, 0xa9, 0x01, 0x10, 0xbf, 0x98, 0x9d, 0x2b, 0xee, 0x2d, 0x21, 0x01, 0xdb, 0x00,
        0x45, 0x10, 0x00, 0x00, 0x7e, 0x00, 0x00, 0xe7, 0x00, 0xff, 0xff, 0x00, 0xf6, 0x00, 0x00, 0x00,
        0xf9, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00, 0xe2, 0x00, 0x00, 0x00, 0x2d, 0x00, 0x00, 0x00,
        0x2f, 0x00, 0x3f, 0x54, 0x1d, 0x1d, 0x1d, 0x4c, 0x4c, 0x4c, 0x4c, 0x2a, 0x4c, 0x4c, 0x10, 0xff,
        0xff, 0x1a, 0x00, 0x00, 0x01, 0xff, 0x00, 0xff, 0xf9, 0x00, 0x3f, 0x53, 0xcc, 0xcc, 0xcc, 0xcc,
        0x6e, 0x00, 0x00, 0x01, 0xf8, 0xff, 0xff, 0xff, 0x49, 0x04, 0x2c, 0x01, 0x00, 0x1d, 0x00, 0x07,
        0x01, 0xff, 0x00, 0x00, 0x00, 0xf8, 0xff, 0x09, 0x00, 0x27, 0x00, 0x08, 0x21, 0x1c, 0x00, 0x00,
        0x00, 0x00, 0x1d, 0x05, 0x00, 0x00, 0x00, 0x2c, 0x53, 0x3f, 0x00, 0x01, 0x00, 0x00, 0xe6, 0xff,
        0xff, 0xff, 0x6a, 0x2b, 0xee, 0xe6, 0x6a, 0x2b, 0xee, 0x2b, 0xee, 0xee, 0x2b, 0xee, 0x00
    ];

    /// Compresses with at most 38 bytes of output per call.
    fn block_open(level: u8) {
        let options = options(Format::Raw, level, 15, 1, Strategy::Filtered);
        let compressed = same_compression(options, |compressor| {
            let mut output = vec![0u8; 1116];
            let mut input = &BLOCK_OPEN_INPUT[..];
            let mut written_size = 0;
            loop {
                let end = Ord::min(written_size + 38, output.len());
                let progress =
                    compressor.compress(input, &mut output[written_size..end], Flush::Finish);
                input = &input[progress.read_size..];
                written_size += progress.written_size;
                if progress.finished {
                    break;
                }
            }
            output.truncate(written_size);
            output
        });
        assert_eq!(
            decompress(&compressed, Format::Raw, 15).unwrap(),
            BLOCK_OPEN_INPUT
        );
    }

    #[test]
    fn block_open_quick() {
        block_open(1);
    }

    #[test]
    fn block_open_fast() {
        block_open(2);
    }

    #[test]
    fn block_open_slow() {
        block_open(9);
    }
}

/// Upstream's `test_deflate_tune` and `test_deflate_pending`, without `deflateTune` and
/// `deflatePending`: compresses with one byte of input and output per call.
#[test]
fn one_byte_buffers() {
    for (level, input) in [(9, &b"Hello, World!\n"[..]), (6, b"hello, hello!\0")] {
        let options = CompressorOptions {
            level,
            ..CompressorOptions::default()
        };
        let compressed = same_compression(options, |compressor| {
            let mut output = vec![0u8; 128];
            let (mut read_size, mut written_size) = (0, 0);
            while read_size < input.len() && written_size < output.len() {
                let progress = compressor.compress(
                    &input[read_size..read_size + 1],
                    &mut output[written_size..written_size + 1],
                    Flush::None,
                );
                read_size += progress.read_size;
                written_size += progress.written_size;
            }
            loop {
                let progress = compressor.compress(
                    &[],
                    &mut output[written_size..written_size + 1],
                    Flush::Finish,
                );
                written_size += progress.written_size;
                if progress.finished {
                    break;
                }
            }
            output.truncate(written_size);
            output
        });
        assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
    }
}

#[test]
fn deflate_medium_fizzle_bug() {
    const EXPECTED: &[u8] = &[
        120, 156, 99, 96, 128, 3, 73, 6, 26, 3, 71, 218, 2, 28, 182, 214, 17, 225, 50, 85, 100, 14,
        0, 132, 7, 24, 220,
    ];

    const INPUT: &str = "\0\0\0\0\0\0\0\0\0\0\0\u{19}\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0~\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0%\0\0\0\0\0\0\0\0\0\0\0\0";

    let options = CompressorOptions::default();
    assert_eq!(compress(INPUT.as_bytes(), ng_hash(options)), EXPECTED);
    assert_round_trips(INPUT.as_bytes(), options);
}

/// `bound` is zlib-ng's `deflateBound` plus the five bytes of a sync flush's empty stored block.
/// Not where either can't say: above half of `usize::MAX` `bound` saturates, as `bound_saturates`
/// checks, and zlib-ng's can wrap in a 32-bit `c_ulong`.
#[track_caller]
fn assert_bound_correct(options: CompressorOptions, input_size: usize) {
    if !ZLIB_NG_RUNS {
        return;
    }
    let bound = Compressor::new(options).unwrap().bound(input_size);
    let ng_bound = NgCompressor::new(&options).unwrap().bound(input_size);
    if let Some(ng_bound) = ng_bound.filter(|_| bound != usize::MAX) {
        assert_eq!(bound, ng_bound + 5, "{options:?}, {input_size}");
    }
}

/// zlib-ng's `deflateBound` is too small for a 15-bit window with a memory level below 8, whose
/// shorter blocks cost more headers, so the engine takes stock zlib's conservative bound there.
/// This checks that `bound` is zlib-ng's plus 5 elsewhere, and never smaller above level 0; at
/// level 0 it is stock zlib's bound for stored blocks. `bound_holds_for_incompressible_input`
/// checks that it is enough.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn deflate_bound_correct() {
    fn test(options: support::AnyOptions, input_size: u32) -> bool {
        let options = options.0;
        if options.memory_level >= 8 || options.window_bits != 15 {
            assert_bound_correct(options, input_size as usize);
        } else if ZLIB_NG_RUNS && options.level != 0 {
            let input_size = input_size as usize;
            let bound = Compressor::new(options).unwrap().bound(input_size);
            let ng_bound = NgCompressor::new(&options).unwrap().bound(input_size);
            if let Some(ng_bound) = ng_bound.filter(|_| bound != usize::MAX) {
                assert!(bound >= ng_bound + 5, "{options:?}, {input_size}");
            }
        }
        true
    }
    quickcheck::quickcheck(test as fn(_, _) -> _);
}

/// Output sized from `bound` holds a stream of incompressible input, in one call, for every
/// format, level, window, memory level and strategy. zlib-ng's `deflateBound` fails this for a
/// 15-bit window and memory levels 1 to 7.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn bound_holds_for_incompressible_input() {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let input: Vec<u8> = (0..1 << 16)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    let strategies = [
        Strategy::Default,
        Strategy::Filtered,
        Strategy::HuffmanOnly,
        Strategy::Rle,
        Strategy::Fixed,
    ];
    let mut output = vec![0; 1 << 17];
    let mut largest_slack = 0;
    for format in [Format::Raw, Format::Zlib, Format::Gzip] {
        for level in 0..=9 {
            for window_bits in 9..=15 {
                for memory_level in 1..=9 {
                    for strategy in strategies {
                        let options = options(format, level, window_bits, memory_level, strategy);
                        for size in [0, 1, 300, input.len()] {
                            let mut compressor = Compressor::new(options).unwrap();
                            let bound = compressor.bound(size);
                            let progress = compressor
                                .compress(&input[..size], &mut output[..bound], Flush::Finish)
                                .unwrap();
                            assert!(progress.finished, "{options:?}, {size}");
                            if size == input.len() {
                                largest_slack = largest_slack.max(bound - progress.written_size);
                            }
                        }
                    }
                }
            }
        }
    }
    // The bound is conservative, but not absurdly so.
    assert!(largest_slack < input.len() / 4, "{largest_slack}");
}

/// `deflate_bound_correct` for the memory levels where the engine and zlib-ng agree.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn deflate_bound_correct_memory_level_8_or_9() {
    fn test(options: support::AnyOptions, memory_level_9: bool, input_size: u32) -> bool {
        let options = CompressorOptions {
            memory_level: 8 + u8::from(memory_level_9),
            ..options.0
        };
        assert_bound_correct(options, input_size as usize);
        true
    }
    quickcheck::quickcheck(test as fn(_, _, _) -> _);
}

#[test]
fn deflate_bound_correct_basic() {
    let options = CompressorOptions::default();
    assert_bound_correct(options, 42);
    assert_bound_correct(options, 123456);
    assert_bound_correct(options, 1 << 24);
}

/// After a `Finish`, the trailer is written, and zlib-ng counts what is left of the wrapper as
/// zlib's in either format: the bound of a new zlib stream.
#[test]
fn bound_after_finish_counts_a_zlib_wrapper() {
    let zlib = CompressorOptions {
        format: Format::Zlib,
        ..CompressorOptions::default()
    };
    let new_zlib = Compressor::new(zlib).unwrap();
    for format in [Format::Zlib, Format::Gzip] {
        let options = CompressorOptions {
            format,
            ..CompressorOptions::default()
        };
        let mut compressor = Compressor::new(options).unwrap();
        let mut output = vec![0; 100];
        let progress = compressor
            .compress(b"Hello, hello.", &mut output, Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        for size in [0, 1000] {
            assert_eq!(compressor.bound(size), new_zlib.bound(size), "{format:?}");
            if ZLIB_NG_RUNS {
                let mut ng = NgCompressor::new(&options).unwrap();
                assert!(
                    Compress::compress(&mut ng, b"Hello, hello.", &mut output, Flush::Finish)
                        .finished
                );
                assert_eq!(
                    compressor.bound(size),
                    ng.bound(size).unwrap() + 5,
                    "{format:?}"
                );
            }
        }
    }
}

/// Sizes close to `u32::MAX`, where zlib-ng's bound, computed in a `c_ulong`, wraps on Windows;
/// base-deflate's is in `usize` and doesn't.
#[test]
#[cfg(target_pointer_width = "64")]
fn deflate_bound_correct_windows() {
    let filtered = options(Format::Raw, 9, 13, 5, Strategy::Filtered);
    if cfg!(windows) {
        let bound = Compressor::new(filtered).unwrap().bound(4294967233);
        assert_eq!(
            bound,
            4294967233 + (4294967240 >> 3) + (4294967296 >> 6) + 5 + 5
        );
    } else {
        assert_bound_correct(filtered, 4294967233);
    }

    // Memory level 5, so stock zlib's stored-block bound rather than zlib-ng's.
    let huffman = options(Format::Zlib, 0, 15, 5, Strategy::HuffmanOnly);
    let compressor = Compressor::new(huffman).unwrap();
    assert_eq!(compressor.bound(4294967289), 4464836616);
}

/// No input is too large for a bound: above half of `usize::MAX`, where a bound could overflow,
/// it is `usize::MAX`, which no output can have.
#[test]
fn bound_saturates() {
    for level in [0, 1, 6] {
        let compressor = Compressor::new(CompressorOptions {
            level,
            ..CompressorOptions::default()
        })
        .unwrap();
        assert_eq!(compressor.bound(usize::MAX), usize::MAX);
        assert_eq!(compressor.bound(usize::MAX / 2 + 1), usize::MAX);
        let bound = compressor.bound(usize::MAX / 2);
        assert!(bound > usize::MAX / 2 && bound < usize::MAX, "{bound}");
    }
}

/// Upstream's `test_compress_bound` and `test_compress_bound_windows`, for the one-shot
/// `compressBound`, which is `deflateBound` with the default options.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(target_arch = "s390x", ignore = "zlib-ng's DFLTCC changes its bounds")]
fn test_compress_bound() {
    fn test(input_size: u32) -> bool {
        let input_size = input_size as usize;
        let bound = Compressor::new(CompressorOptions::default())
            .unwrap()
            .bound(input_size);
        // Where either can say, as in `assert_bound_correct`.
        if let Some(ng_bound) = ng_compress_bound(input_size).filter(|_| bound != usize::MAX) {
            assert_eq!(bound, ng_bound + 5, "{input_size}");
        }
        true
    }
    quickcheck::quickcheck(test as fn(_) -> _);
    assert!(test(u32::MAX - 6));
}

#[test]
fn test_dict_deflate() {
    const DICTIONARY: &[u8] = b"hello";
    const HELLO: &[u8] = b"hello, hello!\0";

    let options = CompressorOptions {
        level: 9,
        ..CompressorOptions::default()
    };
    let compressed = same_compression(options, |compressor| {
        assert!(compressor.set_dictionary(DICTIONARY));
        let mut output = vec![0; 32];
        let progress = compressor.compress(HELLO, &mut output, Flush::Finish);
        assert!(progress.finished);
        output.truncate(progress.written_size);
        output
    });

    // The header names the dictionary by its Adler-32.
    assert_eq!(compressed[2..6], adler32(DICTIONARY).to_be_bytes());
    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        let mut output = [0u8; 32];
        let error = decompressor
            .decompress(&compressed, &mut output)
            .unwrap_err();
        assert_eq!(
            error,
            support::Failure::DictionaryNeeded(adler32(DICTIONARY))
        );
        assert!(decompressor.set_dictionary(DICTIONARY));
        decompress_with(decompressor, &compressed[6..], 64)
    });
    assert_eq!(output.unwrap(), HELLO);
}

/// Two dictionaries, together larger than the window.
#[test]
fn small_window() {
    let options = options(Format::Raw, 9, 9, 8, Strategy::Default);
    let plain: [u8; 128] = core::array::from_fn(|i| i as u8);
    let dictionary1 = vec![b'a'; (1 << 9) - plain.len() / 2];

    let compressed = same_compression(options, |compressor| {
        assert!(compressor.set_dictionary(&dictionary1));
        assert!(compressor.set_dictionary(&plain));
        let mut output = vec![0; 32];
        let progress = compressor.compress(&plain, &mut output, Flush::Finish);
        assert!(progress.finished);
        output.truncate(progress.written_size);
        output
    });

    let output = same_decompression(Format::Raw, 9, |decompressor| {
        assert!(decompressor.set_dictionary(&dictionary1));
        assert!(decompressor.set_dictionary(&plain));
        let mut output = vec![0; plain.len()];
        let progress = decompressor.decompress(&compressed, &mut output).unwrap();
        assert!(progress.finished);
        output
    });
    assert_eq!(output, plain);
}

/// Upstream's `test_flush`, without `inflateSync`: decompression starts again after a full flush
/// with no history.
#[test]
fn test_flush() {
    const HELLO: &[u8] = b"hello, hello!\0";

    let compressed = same_compression(CompressorOptions::default(), |compressor| {
        let mut output = vec![0; 64];
        let first = compressor.compress(&HELLO[..3], &mut output, Flush::Full);
        assert!(first.finished);
        let second = compressor.compress(
            &HELLO[3..],
            &mut output[first.written_size..],
            Flush::Finish,
        );
        assert!(second.finished);
        output.truncate(first.written_size + second.written_size);
        output
    });
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), HELLO);

    // The full flush ends with an empty stored block; the rest is raw DEFLATE that refers to
    // nothing before it.
    let restart = compressed
        .windows(4)
        .position(|window| window == [0x00, 0x00, 0xff, 0xff])
        .unwrap()
        + 4;
    let mut damaged = compressed.clone();
    damaged[3] = damaged[3].wrapping_add(1);
    let rest = same_decompression(Format::Raw, 15, |decompressor| {
        decompress_with(decompressor, &damaged[restart..], 64)
    });
    assert!(rest.finished);
    assert_eq!(rest.output, &HELLO[3..]);
    // What follows the raw stream is the zlib trailer.
    assert_eq!(rest.read_size, damaged.len() - restart - 4);
}

/// Upstream's `test_deflate_copy_*`, without the copy: compresses half the input, flushes, then
/// the rest.
fn sync_flush_between_halves(input: &[u8]) {
    let compressed = same_compression(CompressorOptions::default(), |compressor| {
        let mut output = vec![0u8; input.len() * 2 + 64];
        let mut written_size = 0;
        let half = input.len() / 2;
        for (part, flush) in [
            (&input[..half], Flush::None),
            (&[][..], Flush::Sync),
            (&input[half..], Flush::None),
            (&[][..], Flush::Sync),
            (&[][..], Flush::Finish),
        ] {
            let progress = compressor.compress(part, &mut output[written_size..], flush);
            assert!(progress.finished);
            assert_ne!(written_size + progress.written_size, output.len());
            written_size += progress.written_size;
        }
        output.truncate(written_size);
        output
    });
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
}

#[test]
fn test_deflate_copy_small() {
    sync_flush_between_halves(b"hello, hello!\0");
}

#[test]
#[cfg_attr(miri, ignore = "too slow")]
fn test_deflate_copy_large() {
    sync_flush_between_halves(LCET10.as_bytes());
}

/// Upstream's `gzip_with_header`, for decompression only: base-deflate's compressor writes no
/// header fields, so zlib-ng writes them, and the decompressor must skip them.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn gzip_with_header() {
    let options = CompressorOptions {
        format: Format::Gzip,
        ..CompressorOptions::default()
    };
    let mut header = NgGzipHeader::new(
        b"some extra stuff\0",
        b"nomen est omen",
        b"such comment",
        true,
    );
    let mut compressor = NgCompressor::new(&options).unwrap();
    assert_eq!(compressor.set_gzip_header(&mut header), Code::Ok);
    let compressed = compress_with(&mut compressor, b"Hello World\n", Flush::Finish, 256);
    drop(compressor);
    assert_eq!(compressed.len(), 81);

    let output = same_decompression(Format::Gzip, 15, |decompressor| {
        decompress_with(decompressor, &compressed, 12)
    });
    assert_eq!(output.unwrap(), b"Hello World\n");
}

mod fuzz_based_tests {
    use super::*;

    /// Compresses `input`, compares with zlib-ng and, when given, the expected bytes, and checks
    /// that the output with the default hash table round-trips.
    fn fuzz_based_test(input: &[u8], options: CompressorOptions, expected: &[u8]) {
        let rs = compress(input, ng_hash(options));
        if ZLIB_NG_RUNS {
            assert_eq!(rs, ng_compress(input, ng_hash(options)));
        }
        if !expected.is_empty() {
            let mut expected = expected.to_vec();
            patch_gzip_header(options.format, &mut expected);
            assert_eq!(rs, expected);
        }
        assert_round_trips(input, options);
    }

    #[cfg(not(miri))]
    quickcheck::quickcheck! {
        fn rs_is_ng(bytes: Vec<u8>) -> bool {
            fuzz_based_test(&bytes, CompressorOptions::default(), &[]);
            true
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "too slow")]
    fn compress_lcet10() {
        fuzz_based_test(LCET10.as_bytes(), CompressorOptions::default(), &[])
    }

    #[test]
    #[cfg_attr(miri, ignore = "too slow")]
    fn compress_paper_100k() {
        for level in 0..=9 {
            let options = CompressorOptions {
                level,
                ..CompressorOptions::default()
            };
            fuzz_based_test(PAPER_100K, options, &[])
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "too slow")]
    fn compress_fireworks() {
        for level in 0..=9 {
            let options = CompressorOptions {
                level,
                ..CompressorOptions::default()
            };
            fuzz_based_test(FIREWORKS, options, &[])
        }
    }

    #[test]
    fn simple_rle() {
        fuzz_based_test(
            "\0\0\0\0\u{6}".as_bytes(),
            options(Format::Zlib, 6, 11, 4, Strategy::Rle),
            &[56, 17, 99, 0, 2, 54, 0, 0, 11, 0, 7],
        )
    }

    #[test]
    #[cfg_attr(miri, ignore = "slow")]
    fn fill_window_out_of_bounds() {
        const INPUT: &[u8] = &[
            0x71, 0x71, 0x71, 0x71, 0x71, 0x6a, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1d, 0x1d, 0x1d, 0x1d, 0x63,
            0x63, 0x63, 0x63, 0x63, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d, 0x1d,
            0x1d, 0x27, 0x0, 0x0, 0x0, 0x1d, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71,
            0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x31, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x1d, 0x1d, 0x0, 0x0, 0x0, 0x0, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50,
            0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x48, 0x50,
            0x50, 0x50, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x2c, 0x0, 0x0, 0x0, 0x0, 0x4a,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x70, 0x71, 0x71, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71, 0x6a, 0x0, 0x0, 0x0, 0x0,
            0x71, 0x0, 0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x31, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x0, 0x4a, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x70, 0x71, 0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71,
            0x6a, 0x0, 0x0, 0x0, 0x0, 0x71, 0x0, 0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x31, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1d, 0x1d, 0x0, 0x0, 0x0, 0x0,
            0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50, 0x50,
            0x50, 0x50, 0x50, 0x50, 0x48, 0x50, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71, 0x3b, 0x3f, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x50, 0x50, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x2c, 0x0, 0x0, 0x0, 0x0, 0x4a, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x70, 0x71, 0x71, 0x0, 0x0, 0x0, 0x6, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x70, 0x71, 0x71, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x71, 0x71, 0x71, 0x71, 0x3b, 0x3f, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x3b, 0x3f, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x20, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x71, 0x75, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x10, 0x0, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x3b, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x76, 0x71, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x71, 0x71, 0x10, 0x0, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71,
            0x71, 0x3b, 0x71, 0x71, 0x71, 0x71, 0x71, 0x71, 0x76, 0x71, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x0, 0x0, 0x0, 0x0, 0x0, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34,
            0x34, 0x34, 0x30, 0x34, 0x34, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x71, 0x0, 0x0, 0x0, 0x0, 0x6,
        ];

        const EXPECTED: &[u8] = &[
            0x18, 0x19, 0x4, 0xc1, 0x21, 0x1, 0xc4, 0x0, 0x10, 0x3, 0xb0, 0x18, 0x29, 0x1e, 0x7e,
            0x17, 0x83, 0xf5, 0x70, 0x6c, 0xac, 0xfe, 0xc9, 0x27, 0xdb, 0xb6, 0x6f, 0xdb, 0xb6,
            0x6d, 0xdb, 0x80, 0x24, 0xb9, 0xbb, 0xbb, 0x24, 0x49, 0x92, 0x24, 0xf, 0x2, 0xd8, 0x36,
            0x0, 0xf0, 0x3, 0x0, 0x0, 0x24, 0xd0, 0xb6, 0x6d, 0xdb, 0xb6, 0x6d, 0xdb, 0xbe, 0x6d,
            0xf9, 0x13, 0x4, 0xc7, 0x4, 0x0, 0x80, 0x30, 0x0, 0xc3, 0x22, 0x68, 0xf, 0x36, 0x90,
            0xc2, 0xb5, 0xfa, 0x7f, 0x48, 0x80, 0x81, 0xb, 0x40, 0x55, 0x55, 0x55, 0xd5, 0x16,
            0x80, 0xaa, 0x7, 0x9, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0xe, 0x7c, 0x82, 0xe0, 0x98,
            0x0, 0x0, 0x0, 0x4, 0x60, 0x10, 0xf9, 0x8c, 0xe2, 0xe5, 0xfa, 0x3f, 0x2, 0x54, 0x55,
            0x55, 0x65, 0x0, 0xa8, 0xaa, 0xaa, 0xaa, 0xba, 0x2, 0x50, 0xb5, 0x90, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x78, 0x82, 0xe0, 0xd0, 0x8a, 0x41, 0x0, 0x0, 0xa2, 0x58, 0x54,
            0xb7, 0x60, 0x83, 0x9a, 0x6a, 0x4, 0x96, 0x87, 0xba, 0x51, 0xf8, 0xfb, 0x9b, 0x26,
            0xfc, 0x0, 0x1c, 0x7, 0x6c, 0xdb, 0xb6, 0x6d, 0xdb, 0xb6, 0x6d, 0xf7, 0xa8, 0x3a, 0xaf,
            0xaa, 0x6a, 0x3, 0xf8, 0xc2, 0x3, 0x40, 0x55, 0x55, 0x55, 0xd5, 0x5b, 0xf8, 0x80, 0xaa,
            0x7a, 0xb, 0x0, 0x7f, 0x82, 0xe0, 0x98, 0x0, 0x40, 0x18, 0x0, 0x82, 0xd8, 0x49, 0x40,
            0x2, 0x22, 0x7e, 0xeb, 0x80, 0xa6, 0xc, 0xa0, 0x9f, 0xa4, 0x2a, 0x38, 0xf, 0x0, 0x0,
            0xe7, 0x1, 0xdc, 0x55, 0x95, 0x17, 0x0, 0x0, 0xae, 0x0, 0x38, 0xc0, 0x67, 0xdb, 0x36,
            0x80, 0x2b, 0x0, 0xe, 0xf0, 0xd9, 0xf6, 0x13, 0x4, 0xc7, 0x4, 0x0, 0x0, 0x30, 0xc,
            0x83, 0x22, 0x69, 0x7, 0xc6, 0xea, 0xff, 0x19, 0x0, 0x0, 0x80, 0xaa, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x8e, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa, 0xaa,
            0x6a, 0xf5, 0x63, 0x60, 0x60, 0x3, 0x0, 0xee, 0x8a, 0x88, 0x67,
        ];

        fuzz_based_test(
            INPUT,
            options(Format::Zlib, 6, 9, 1, Strategy::HuffmanOnly),
            EXPECTED,
        )
    }

    #[test]
    fn read_buf_window_uninitialized() {
        // Copies more in `read_buf_window` than is initialized at that point.
        const INPUT: &str = include_str!("data/read_buf_window_uninitialized.txt");

        fuzz_based_test(
            INPUT.as_bytes(),
            options(Format::Zlib, 0, 10, 6, Strategy::Default),
            &[],
        )
    }

    #[test]
    fn gzip_no_header() {
        let options = CompressorOptions {
            format: Format::Gzip,
            level: 9,
            ..CompressorOptions::default()
        };
        // zlib-ng's operating system, which the comparison patches to base-deflate's 255.
        let os = 3;

        fuzz_based_test(
            b"Hello World!",
            options,
            &[
                31, 139, 8, 0, 0, 0, 0, 0, 2, os, 243, 72, 205, 201, 201, 87, 8, 207, 47, 202, 73,
                81, 4, 0, 163, 28, 41, 28, 12, 0, 0, 0,
            ],
        )
    }

    #[test]
    #[rustfmt::skip]
    fn gzip_stored_block_checksum() {
        let os = 3;
        fuzz_based_test(
            &[
                27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 27, 9, 0,
            ],
            options(Format::Gzip, 0, 10, 6, Strategy::Default),
            &[
                31, 139, 8, 0, 0, 0, 0, 0, 4, os, 1, 18, 0, 237, 255, 27, 27, 27, 27, 27, 27, 27,
                27, 27, 27, 27, 27, 27, 27, 27, 27, 9, 0, 60, 101, 156, 55, 18, 0, 0, 0,
            ],
        )
    }

    #[test]
    fn hash_calc_difference() {
        // Exposed an issue in the CRC-32 ACLE hash, where the wrong instruction was used.
        let output = &[
            24, 149, 99, 96, 102, 24, 104, 160, 7, 38, 57, 96, 92, 117, 6, 14, 6, 38, 60, 202, 65,
            14, 86, 99, 208, 3, 3, 6, 67, 6, 38, 22, 58, 56, 17, 10, 40, 119, 41, 84, 175, 26, 0,
            172, 56, 3, 232,
        ];

        fuzz_based_test(
            &[
                0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 46, 0, 0, 0, 0, 0, 8, 0,
                0, 0, 0, 0, 0, 0, 0, 39, 0, 8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 38, 0, 46, 46, 46, 46, 46, 46, 0,
                49, 0, 2, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                46, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 39, 0, 8, 0, 2, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 38, 0, 46,
                46, 46, 46, 46, 46, 0, 49, 0, 2, 4, 0, 0, 8, 0, 0, 0, 0, 0, 0, 38,
            ],
            options(Format::Zlib, 6, 8, 2, Strategy::Default),
            output,
        )
    }

    #[test]
    fn longest_match_difference() {
        let output = &[
            24, 87, 83, 81, 97, 100, 96, 96, 228, 98, 0, 3, 123, 6, 6, 77, 21, 16, 67, 5, 36, 10,
            102, 73, 139, 67, 164, 24, 194, 64, 32, 144, 75, 55, 16, 5, 248, 65, 65, 52, 152, 116,
            99, 100, 96, 96, 16, 98, 96, 151, 241, 243, 243, 11, 12, 52, 128, 41, 2, 153, 206, 6,
            50, 21, 106, 20, 20, 56, 66, 40, 5, 48, 169, 98, 13, 166, 4, 24, 98, 25, 20, 192, 138,
            173, 37, 24, 184, 32, 64, 65, 26, 68, 50, 112, 128, 57, 26, 32, 83, 224, 134, 73, 162,
            154, 8, 7, 14, 40, 60, 78, 12, 121, 38, 12, 17, 6, 6, 176, 15, 144, 248, 0, 125, 74,
            22, 82,
        ];

        fuzz_based_test(
            &[
                36, 36, 1, 0, 0, 1, 10, 0, 0, 0, 0, 0, 0, 63, 0, 0, 41, 36, 0, 0, 0, 0, 36, 36, 1,
                0, 0, 36, 0, 0, 0, 0, 27, 23, 0, 0, 0, 0, 0, 0, 0, 86, 86, 86, 86, 86, 81, 10, 45,
                81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 81, 78, 78, 78, 78, 78, 78, 78,
                78, 91, 78, 78, 78, 78, 78, 70, 1, 0, 0, 0, 18, 0, 7, 28, 78, 78, 78, 81, 81, 48,
                81, 81, 81, 81, 81, 81, 81, 81, 10, 0, 0, 0, 6, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 65, 0, 0, 0, 0, 0, 0, 32, 0, 0, 0, 0, 0, 36, 59, 0, 0, 0, 0,
                0, 16, 0, 93, 0, 32, 0, 6, 0, 0, 0, 59, 24, 0, 10, 10, 10, 10, 10, 10, 10, 32, 27,
                10, 10, 10, 10, 0, 8, 10, 10, 10, 10, 10, 40, 0, 36, 0, 0, 6, 0, 0, 0, 36, 0, 0, 0,
                0, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 78, 78, 78, 78,
                78, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            options(Format::Zlib, 4, 8, 6, Strategy::Default),
            output,
        )
    }

    // A change introduced in zlib-ng's commit 322753f36e833343ae030e499564691da15eef32; fails
    // against older versions.
    #[test]
    fn deflate_medium_bypass() {
        let mut input = [0u8; 268];
        input[0] = 0x16;
        input[263] = 0x5;

        fuzz_based_test(
            &input,
            CompressorOptions::default(),
            &[
                120, 156, 19, 99, 24, 5, 12, 12, 12, 172, 32, 2, 0, 24, 45, 0, 28,
            ],
        )
    }

    // Found an arithmetic bug in `fill_window` with small windows.
    #[test]
    #[cfg_attr(miri, ignore = "slow")]
    fn fill_window_bug() {
        let input = &[
            10, 1, 16, 0, 0, 0, 0, 0, 0, 0, 0, 4, 58, 5, 0, 0, 0, 8, 0, 8, 0, 0, 0, 5, 0, 0, 0, 0,
            0, 0, 0, 5, 4, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 8, 0,
            8, 0, 0, 0, 1, 0, 0, 0, 0, 90, 90, 77, 77, 109, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 0, 0, 0, 0, 0, 0, 4, 58, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 52, 5, 0, 0, 0, 0, 0, 0, 77, 77, 77, 77, 77,
            77, 77, 90, 113, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 0, 0, 0, 0, 0,
            0, 8, 0, 0, 0, 0, 0, 0, 35, 0, 0, 0, 1, 24, 2, 0, 0, 56, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0,
            0, 8, 0, 0, 0, 1, 0, 0, 0, 0, 56, 0, 0, 0, 93, 0, 0, 0, 0, 0, 97, 97, 97, 97, 97, 12,
            12, 12, 12, 12, 12, 12, 12, 12, 12, 0, 0, 0, 0, 0, 0, 55, 55, 55, 55, 55, 55, 55, 55,
            55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 12, 12, 12, 12, 12, 12,
            12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
            12, 12, 12, 12, 12, 12, 12, 12, 12, 44, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
            12, 12, 12, 12, 12, 12, 12, 12, 12, 1, 0, 110, 110, 110, 110, 110, 1, 0, 110, 110, 110,
            110, 110, 110, 30, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 110, 0, 91, 110, 110, 1, 0, 0, 0, 0, 44, 110, 110, 0, 0, 110, 110, 110,
            110, 110, 110, 110, 110, 110, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            91, 0, 0, 0, 0, 0, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 3, 0, 0, 0, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 43, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 90, 113, 90, 90, 90, 90,
            90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 39, 0, 0, 0, 0, 0, 8, 0, 8, 0, 12, 12, 12, 65,
            12, 1, 0, 110, 110, 110, 110, 110, 1, 0, 110, 110, 110, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 0, 91, 110, 110,
            1, 0, 0, 0, 0, 0, 0, 44, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 0, 0,
            0, 16, 10, 0, 2, 0, 74, 0, 0, 0, 56, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 91, 0, 0, 0, 0, 0, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 3, 0, 0, 0, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 90, 113, 90,
            90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 0, 5,
            0, 0, 0, 0, 0, 0, 0, 0, 5, 4, 0, 0, 0, 0, 1, 46, 46, 46, 46, 46, 46, 46, 46, 46, 46,
            46, 46, 55, 55, 55, 55, 55, 55, 91, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55,
            55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 55, 12, 12, 0, 0, 0, 0, 0,
            60, 0, 0, 0, 8, 0, 0, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 44, 12, 12, 12, 12, 12,
            12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 1, 0, 110, 110, 110,
            110, 110, 1, 0, 110, 110, 110, 110, 110, 110, 30, 110, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 0, 91, 110, 110, 1, 0, 0, 0, 0, 44,
            110, 110, 0, 0, 110, 110, 110, 110, 110, 110, 110, 110, 110, 0, 0, 0, 16, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 91, 0, 0, 0, 0, 0, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 3, 0, 0, 0, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 43, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 90, 113, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 39, 0, 0, 0, 0, 0,
            8, 0, 8, 0, 12, 12, 12, 65, 12, 1, 0, 110, 110, 110, 110, 110, 1, 0, 110, 110, 110,
            110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 0, 91, 110, 110, 1, 0, 0, 0, 0, 0, 0, 44, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 110, 110, 0, 0, 0, 16, 10, 0, 2, 0, 74, 0, 0, 0, 56, 0, 0, 0, 9, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 91, 0, 0, 0, 0, 0, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 3, 0, 0, 0, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77,
            77, 77, 77, 77, 90, 113, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 0, 0,
            0, 0, 0, 0, 8, 0, 8, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 5, 4, 0, 77, 77, 77, 3, 0, 0, 0,
            77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 77, 43, 77, 77, 77,
            77, 77, 77, 77, 77, 77, 77, 90, 113, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90, 90,
            90, 90, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 12, 12, 12, 65, 12, 1, 0, 110, 110, 110, 110,
            110, 1, 0, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 110,
            110, 110, 110, 110, 110, 110, 110, 110, 0, 91, 110, 110, 1, 0, 0, 0, 0, 0, 0, 44, 110,
            110, 110, 110, 110, 110, 110, 110, 110, 110, 110, 0, 0, 0, 16, 10, 0, 2, 0, 74, 0, 0,
            0, 56, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 74, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 74, 0, 0, 0, 0, 0, 0, 35, 0, 0, 0, 1, 24, 2, 0, 0, 56, 0, 0, 0,
        ];

        let options = CompressorOptions {
            level: 9,
            window_bits: 8,
            ..CompressorOptions::default()
        };
        fuzz_based_test(input, options, &[]);
    }
}

#[test]
fn issue_169() {
    const INPUT: &[u8] = include_bytes!("data/issue-169.js");

    let options = options(Format::Raw, 1, 15, 8, Strategy::Default);
    let compressed = same_compression(options, |compressor| {
        let mut output = vec![0u8; 4096];

        let progress = compressor.compress(&INPUT[..2048], &mut output[..1053], Flush::None);
        assert_eq!((progress.read_size, progress.written_size), (2048, 0));
        assert!(progress.finished);

        // The output fills with what was held back before the rest of the input is read.
        let progress = compressor.compress(&INPUT[2048..], &mut output[..1053], Flush::Finish);
        assert_eq!((progress.read_size, progress.written_size), (0, 1053));
        assert!(!progress.finished);

        let progress = compressor.compress(&INPUT[2048..], &mut output[1053..], Flush::Finish);
        assert_eq!((progress.read_size, progress.written_size), (67, 189));
        assert!(progress.finished);
        assert_eq!(compressor.total_read_size(), 2115);
        assert_eq!(compressor.total_written_size(), 1242);

        output.truncate(1242);
        output
    });
    assert_eq!(decompress(&compressed, Format::Raw, 15).unwrap(), INPUT);
}

/// Compresses `input` in pieces of `chunk_size`, each ended with `flush`, then finishes, into
/// output that starts with `initial_size` bytes and grows by `grow_size` whenever it fills.
fn chunked(
    compressor: &mut dyn Compress,
    input: &[u8],
    chunk_size: usize,
    flush: Flush,
    initial_size: usize,
    grow_size: usize,
) -> Vec<u8> {
    let mut output = vec![0u8; initial_size];
    let mut written_size = 0;
    let pieces = input.chunks(chunk_size).map(|piece| (piece, flush));
    for (mut piece, flush) in pieces.chain([(&[][..], Flush::Finish)]) {
        loop {
            let progress = compressor.compress(piece, &mut output[written_size..], flush);
            piece = &piece[progress.read_size..];
            written_size += progress.written_size;
            if progress.finished {
                break;
            }
            if written_size == output.len() {
                output.resize(output.len() + grow_size, 0);
            }
        }
    }
    output.truncate(written_size);
    output
}

/// The output size zlib-ng's callers start with: `deflateBound`, which is `bound` less a sync
/// flush's empty stored block. Level 0 sizes its stored blocks by the room in the output, so both
/// libraries are given the same.
fn ng_bound(options: CompressorOptions, input_size: usize) -> usize {
    Compressor::new(options).unwrap().bound(input_size) - 5
}

/// Upstream's test, without a gzip header set: partial flushes after every 47 bytes, into output
/// that grows when it fills.
#[test]
fn copy_uninitialized_window_section() {
    const INPUT: [u8; 2067] = [
        0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 45, 0, 1, 1, 0, 0, 0, 9, 0, 0, 0, 39, 39, 39, 39, 39,
        45, 45, 54, 0, 54, 38, 39, 39, 0, 0, 0, 0, 0, 78, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 98, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 97, 97, 39,
        97, 97, 97, 15, 0, 0, 0, 0, 0, 5, 0, 0, 113, 0, 0, 0, 0, 25, 26, 26, 0, 0, 0, 0, 5, 0, 0,
        40, 0, 0, 0, 3, 0, 0, 0, 32, 59, 0, 0, 0, 0, 0, 0, 31, 0, 0, 0, 2, 0, 0, 39, 39, 39, 39,
        39, 39, 39, 61, 64, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 39, 39, 39, 97,
        113, 24, 113, 113, 113, 113, 113, 121, 113, 97, 97, 97, 97, 39, 97, 97, 97, 113, 113, 113,
        113, 113, 113, 113, 113, 121, 113, 44, 44, 44, 0, 0, 0, 10, 0, 0, 1, 4, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 25, 26, 65, 0, 0, 0, 0, 5, 0, 0, 40, 0, 0, 0, 3, 0, 0, 0, 32, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 40, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 39, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 58, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 108, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 0, 0, 39, 121, 31, 2, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 121, 0, 0, 0, 0, 123, 121, 0, 121, 121, 121, 0, 0, 0, 0, 0, 0, 110, 1, 8, 0,
        0, 1, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 2, 16, 122, 0, 0, 0, 0, 8, 8, 0, 31, 0, 2, 16, 9,
        0, 0, 0, 0, 0, 8, 0, 31, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 43, 0, 0, 0, 0, 0, 0, 0,
        58, 0, 0, 0, 0, 31, 39, 97, 97, 97, 97, 39, 97, 97, 97, 15, 0, 0, 0, 0, 0, 5, 0, 0, 113, 0,
        1, 39, 26, 26, 25, 48, 0, 0, 0, 0, 5, 0, 0, 40, 0, 0, 0, 3, 0, 0, 0, 32, 59, 0, 0, 0, 0, 0,
        91, 31, 0, 0, 0, 2, 0, 0, 39, 39, 39, 39, 39, 39, 39, 61, 64, 61, 61, 61, 61, 61, 61, 61,
        61, 61, 61, 61, 61, 41, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 97, 39, 97, 97, 97, 15, 0,
        0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 37, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121,
        31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61, 61,
        61, 39, 39, 39, 97, 113, 24, 113, 113, 113, 113, 113, 121, 113, 97, 97, 97, 97, 39, 97, 97,
        97, 113, 113, 113, 113, 113, 113, 113, 113, 121, 113, 44, 44, 44, 0, 0, 0, 10, 0, 0, 1, 4,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 25, 26, 65, 0, 0, 0, 0, 5, 0, 0, 40, 0, 0, 0, 3, 0, 0, 0, 32,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 39, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        58, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 108, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 39, 121, 31, 2, 0, 0, 0, 0, 39, 49, 39, 49, 39, 39, 39, 0,
        0, 0, 0, 0, 48, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        7, 0, 46, 6, 0, 0, 0, 0, 0, 0, 31, 0, 0, 0, 0, 0, 64, 0, 0, 0, 4, 0, 0, 9, 0, 0, 0, 0, 3,
        0, 2, 61, 0, 0, 0, 0, 0, 1, 0, 0, 52, 56, 53, 53, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0,
        40, 0, 10, 4, 0, 0, 0, 0, 0, 0, 46, 121, 121, 121, 121, 121, 121, 121, 121, 0, 40, 0, 0, 0,
        0, 16, 0, 0, 0, 0,
    ];

    let options = options(Format::Gzip, 0, 9, 3, Strategy::Default);
    let bound = ng_bound(options, INPUT.len());
    let compressed = same_compression(options, |compressor| {
        chunked(
            compressor,
            &INPUT,
            47,
            Flush::Partial,
            bound,
            Ord::min(47, bound),
        )
    });
    assert_eq!(decompress(&compressed, Format::Gzip, 9).unwrap(), INPUT);
}

/// Upstream's test, without `deflateParams`: it compressed two bytes at level 0, then the rest at
/// level 4; here each level compresses all of it, in pieces of two bytes.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn crc32_hash_calc_uninitialized_memory() {
    let source = [
        96, 48, 113, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 71, 0, 0, 0, 0, 0, 0, 7,
        0, 0, 0, 64, 0, 0, 0, 38, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 86, 86, 86, 86, 86, 86, 86, 86,
        86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86,
        86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86,
        86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86,
        86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86, 86,
        86, 86, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 1, 0, 0, 0, 121, 31, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 121, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];

    for level in [0, 4] {
        let options = options(Format::Gzip, level, 15, 3, Strategy::Default);
        let bound = ng_bound(options, source.len());
        let compressed = same_compression(options, |compressor| {
            chunked(compressor, &source, 2, Flush::None, bound, 2)
        });
        assert_eq!(decompress(&compressed, Format::Gzip, 15).unwrap(), source);
    }
}

/// Upstream's `deflate_stored_window_out_of_bounds`, without `deflateParams`: it compressed 305
/// bytes with Huffman coding only, then the rest with the default strategy, both at level 0; here
/// each strategy compresses all of it.
#[test]
fn deflate_stored_window_out_of_bounds() {
    let source = [
        161, 161, 161, 161, 179, 179, 179, 179, 179, 179, 133, 133, 133, 133, 13, 13, 13, 13, 13,
        13, 13, 13, 13, 13, 13, 13, 13, 13, 95, 95, 95, 255, 179, 179, 179, 179, 179, 179, 179,
        179, 179, 43, 179, 8, 179, 133, 133, 133, 133, 13, 13, 122, 13, 13, 13, 13, 13, 13, 13, 13,
        13, 3, 13, 13, 95, 95, 95, 13, 13, 255, 255, 255, 189, 189, 189, 189, 189, 189, 189, 0,
        189, 189, 189, 189, 189, 189, 189, 189, 189, 173, 189, 189, 189, 189, 189, 189, 189, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 95, 95, 95, 255, 255, 255, 255, 255, 255, 255, 255, 255, 95, 95,
        95, 95, 255, 255, 189, 189, 189, 189, 189, 173, 189, 189, 189, 189, 189, 189, 189, 255,
        255, 245, 255, 255, 255, 255, 255, 189, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189,
        189, 189, 189, 255, 255, 255, 255, 189, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13,
        13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 125, 125, 125, 125, 125, 39, 39, 39, 39,
        39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 125, 125, 125, 125, 125, 125,
        125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 255, 18, 125, 125,
        125, 69, 125, 125, 125, 125, 255, 255, 255, 255, 125, 125, 125, 125, 125, 63, 125, 125,
        125, 125, 125, 125, 125, 125, 125, 223, 223, 223, 223, 223, 223, 223, 223, 39, 39, 39, 39,
        39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 255, 255, 255,
        255, 255, 255, 13, 13, 13, 13, 13, 13, 13, 95, 95, 95, 255, 179, 179, 179, 179, 179, 179,
        179, 179, 179, 43, 179, 8, 179, 133, 133, 133, 133, 13, 13, 122, 13, 13, 13, 13, 13, 13,
        13, 13, 13, 3, 13, 13, 95, 95, 95, 13, 13, 255, 255, 255, 189, 189, 189, 189, 189, 189,
        189, 0, 189, 189, 189, 189, 189, 189, 189, 189, 189, 173, 189, 189, 189, 189, 189, 189,
        189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 255,
        255, 255, 255, 189, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13, 13,
        13, 13, 13, 13, 13, 13, 13, 125, 125, 125, 125, 125, 39, 39, 39, 39, 39, 39, 39, 39, 39,
        39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 125, 125, 125, 125, 125, 125, 125, 125, 125, 125,
        125, 125, 125, 125, 125, 125, 125, 125, 125, 125, 255, 18, 125, 125, 125, 69, 125, 125,
        125, 125, 255, 255, 255, 255, 125, 125, 125, 125, 125, 63, 125, 125, 125, 125, 125, 125,
        125, 125, 125, 223, 223, 223, 223, 223, 223, 223, 223, 39, 39, 39, 39, 39, 39, 39, 39, 39,
        39, 39, 39, 39, 39, 39, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 255, 255, 255, 255, 255, 255, 189,
        189, 189, 189, 189, 189, 183, 183, 183, 183, 183, 189, 189, 189, 189, 189, 189, 189, 189,
        189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 189, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 189, 189, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 189, 189, 189, 189, 189, 66, 189, 65, 65, 65,
        65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 65, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        158, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 95, 95, 95,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 95, 95, 95, 95, 255, 255, 189, 189, 189, 189,
        189, 173, 189, 189, 189, 189, 189, 189, 189, 255, 255, 245, 255, 255, 255, 255, 255, 189,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        189, 189, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 5, 5,
        5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 39,
        39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39, 39,
        39, 39, 39, 39, 39, 255, 255, 255, 189, 189, 189, 189, 189, 255, 255, 255, 255, 255, 248,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 141,
        141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141,
        141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 141, 255, 255, 255, 81, 126, 81, 81, 81,
        81, 81, 81, 81, 85, 5, 5, 5, 5, 5, 5, 5, 5, 49, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
        5, 5, 5, 5, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 189,
        189, 189, 189, 189, 189, 189, 255, 255, 189, 189, 189, 189, 189, 189, 19, 189, 189, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 95, 95, 95, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 95, 95, 95, 95, 255, 255, 189, 189, 189, 189, 189, 173, 189, 189,
        189, 189, 189, 189, 189, 255, 255, 245, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 189, 189, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 189, 171, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 199, 199, 199, 199, 199, 199,
        199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199,
        199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199, 199,
        199, 199, 199, 199, 199, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 191, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 7, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 189, 189, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 81, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 36, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 40, 255, 255, 255,
        255, 255, 255, 81, 81, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 255, 255,
    ]
    .to_vec();

    for strategy in [Strategy::HuffmanOnly, Strategy::Default] {
        let options = options(Format::Zlib, 0, 8, 3, strategy);
        let bound = ng_bound(options, source.len());
        let compressed = same_compression(options, |compressor| {
            chunked(
                compressor,
                &source,
                305,
                Flush::None,
                bound,
                Ord::min(305, bound),
            )
        });
        assert_eq!(decompress(&compressed, Format::Zlib, 8).unwrap(), source);
    }
}

/// Upstream's `test_gzip_deflate_config`, without the gzip header fields. Upstream's loop gives
/// all the input at once, so its block flush is never used: one `Finish` into twice the bound.
#[test]
fn test_gzip_deflate_config() {
    let source: &str = "\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0~\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0_\0\0\0\0%\0\0\0\0\0\0\0\0\0\u{13}\0\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}i\\\\\\\\\\\\\\\\\\\\\\\\\\b\\\\\\\\\\\\\\\\\\\\\\\\\0\0\0\0\0\0\\\\\0\0\0\0\0\0\0\0\0\0\0\0\0\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{1a}\u{1b}\u{1b}&\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\0\u{3}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\\\\\\\0\0\0\0\0\0\0_\0\0\0\0%\0\0\0\0\0\0\0\0\0\u{13}\0\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}i\\\\\\\\\\\\\\\\\\\\\\\\\\b\\\\\\\\\\\\\\\\\\\\\\\\\0\0\0\0\0\0\\\\\0\0\0\0\0\0\0\0\0\0\0\0\0\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{1a}\u{1b}\u{1b}&\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\0\u{3}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\\\\\\\\\\\\L\\\\L\\\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\0\u{3}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\u{7f}\\\\\\\\\\\\L\\\\L\\*";
    let source = source.as_bytes();

    let options = options(Format::Gzip, 6, 15, 1, Strategy::Fixed);
    let bound = ng_bound(options, source.len());
    let compressed = same_compression(options, |compressor| {
        compress_with(compressor, source, Flush::Finish, bound * 2)
    });
    assert_eq!(decompress(&compressed, Format::Gzip, 15).unwrap(), source);
}

/// Upstream's test of the one-shot `compress` into too small an output: the compressed data is 33
/// bytes, and 32 don't suffice.
#[test]
fn test_issue_455() {
    let data = &[
        0, 0, 0, 0, 252, 0, 0, 62, 255, 255, 255, 42, 255, 255, 247, 255, 247, 255, 255, 255, 156,
        70, 255, 255,
    ];

    let compressed = same_compression(CompressorOptions::default(), |compressor| {
        let mut output = vec![0u8; 64];
        let progress = compressor.compress(data, &mut output[..32], Flush::Finish);
        assert!(!progress.finished);
        assert_eq!(progress.written_size, 32);
        let rest = &data[progress.read_size..];
        let last = compressor.compress(rest, &mut output[32..], Flush::Finish);
        assert!(last.finished);
        output.truncate(32 + last.written_size);
        output
    });
    assert_eq!(compressed.len(), 33);
    assert!(
        Compressor::new(CompressorOptions::default())
            .unwrap()
            .bound(data.len())
            >= 33
    );
}

/// See https://github.com/trifectatechfoundation/zlib-rs/issues/459.
#[test]
fn reset_deterministic() {
    const DATA_A: &[u8] = b"\0AAAA\0AAAAAAAA";
    const DATA_B: &[u8] = &[1u8; DATA_A.len() + 1];

    let options = CompressorOptions::default();
    let fresh = same_compression(options, |compressor| {
        compress_with(compressor, DATA_A, Flush::Finish, 1024)
    });
    let after_reset = same_compression(options, |compressor| {
        compress_with(compressor, DATA_B, Flush::Finish, 1024);
        compressor.reset();
        assert_eq!(compressor.total_read_size(), 0);
        assert_eq!(compressor.total_written_size(), 0);
        compress_with(compressor, DATA_A, Flush::Finish, 1024)
    });
    assert_eq!(fresh, after_reset);
}

/// Upstream's `reset_reclaims_pending_capacity_after_partial_gzip_header`, without the header: a
/// reset while output is held back discards it.
#[test]
fn reset_after_partial_output() {
    let options = options(Format::Gzip, 6, 15, 1, Strategy::Default);
    let noise: Vec<u8> = (0..4096u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
        .collect();

    let fresh = same_compression(options, |compressor| {
        compress_with(compressor, b"ABCABC", Flush::Finish, 2048)
    });
    let after_reset = same_compression(options, |compressor| {
        let mut partial = [0u8; 511];
        let progress = compressor.compress(&noise, &mut partial, Flush::Finish);
        assert!(!progress.finished);
        compressor.reset();
        compress_with(compressor, b"ABCABC", Flush::Finish, 2048)
    });
    assert_eq!(fresh, after_reset);
    assert_eq!(decompress(&fresh, Format::Gzip, 15).unwrap(), b"ABCABC");
}

#[test]
fn deflate_initializes_symbol_storage() {
    let options = options(Format::Raw, 6, 15, 1, Strategy::Default);
    let compressed = compress(&[], options);
    assert_eq!(decompress(&compressed, Format::Raw, 15).unwrap(), b"");
}

/// Upstream's tests of invalid parameters, as the options the safe interface can express.
#[test]
fn invalid_options() {
    let invalid = |options| Compressor::new(options).unwrap_err();
    let default = CompressorOptions::default();

    for level in [10, 123, u8::MAX] {
        assert_eq!(
            invalid(CompressorOptions { level, ..default }),
            OptionsError::Level
        );
    }
    for memory_level in [0, 10] {
        assert_eq!(
            invalid(CompressorOptions {
                memory_level,
                ..default
            }),
            OptionsError::MemoryLevel
        );
    }
    for hash_bits in [0, 7, 17] {
        assert_eq!(
            invalid(CompressorOptions {
                hash_bits: Some(hash_bits),
                ..default
            }),
            OptionsError::HashBits
        );
    }
    for format in support::FORMATS {
        for window_bits in [0, 7, 16, 31, 47] {
            assert_eq!(
                invalid(CompressorOptions {
                    format,
                    window_bits,
                    ..default
                }),
                OptionsError::WindowBits
            );
        }
    }
    // zlib takes 8 only with a zlib header.
    for format in [Format::Raw, Format::Gzip] {
        assert_eq!(
            invalid(CompressorOptions {
                format,
                window_bits: 8,
                ..default
            }),
            OptionsError::WindowBits
        );
        if ZLIB_NG_RUNS {
            let ng_options = CompressorOptions {
                format,
                window_bits: 8,
                ..default
            };
            assert_eq!(
                NgCompressor::new(&ng_options).err(),
                Some(Code::StreamError)
            );
        }
    }
}

/// zlib's `ferris_bytes`, and `compress2` at level 6.
#[test]
fn ferris_bytes() {
    const FERRIS_BYTES: [u8; 14] = [120, 156, 115, 75, 45, 42, 202, 44, 6, 0, 8, 6, 2, 108];

    let options = CompressorOptions::default();
    assert_eq!(compress(b"Ferris", options), FERRIS_BYTES);
    let compressed = same_compression(options, |compressor| {
        compress_with(compressor, b"Ferris", Flush::Finish, 64)
    });
    assert_eq!(compressed, FERRIS_BYTES);
}

#[test]
fn deflate_reset_after_deflate() {
    const FERRIS_BYTES: [u8; 14] = [120, 156, 115, 75, 45, 42, 202, 44, 6, 0, 8, 6, 2, 108];

    same_compression(CompressorOptions::default(), |compressor| {
        let first = compress_with(compressor, b"Ferris", Flush::Finish, 64);
        assert_eq!(first, FERRIS_BYTES);
        compressor.reset();
        let second = compress_with(compressor, b"Ferris", Flush::Finish, 64);
        assert_eq!(second, FERRIS_BYTES);
        second
    });
}

/// Upstream's `deflate_set_dictionary`, without the null pointers: a level 0 compressor takes a
/// dictionary before its first call.
#[test]
fn deflate_set_dictionary() {
    let options = CompressorOptions {
        level: 0,
        ..CompressorOptions::default()
    };
    let compressed = same_compression(options, |compressor| {
        assert!(compressor.set_dictionary(b"foobarbaz"));
        compress_with(compressor, b"foo", Flush::Finish, 64)
    });
    assert_eq!(compressed[2..6], adler32(b"foobarbaz").to_be_bytes());
}

/// A dictionary can be set only before the first call in the zlib format, never in the gzip
/// format, and between flushes in the raw format.
#[test]
fn set_dictionary_errors() {
    let zlib = CompressorOptions::default();
    let mut compressor = Compressor::new(zlib).unwrap();
    let mut output = [0u8; 64];
    compressor
        .compress(b"abc", &mut output, Flush::None)
        .unwrap();
    assert_eq!(
        compressor.set_dictionary(b"abc"),
        Err(CompressError::Dictionary)
    );

    let gzip = CompressorOptions {
        format: Format::Gzip,
        ..zlib
    };
    let mut compressor = Compressor::new(gzip).unwrap();
    assert_eq!(
        compressor.set_dictionary(b"abc"),
        Err(CompressError::Dictionary)
    );

    let raw = CompressorOptions {
        format: Format::Raw,
        ..zlib
    };
    let compressed = same_compression(raw, |compressor| {
        let mut output = vec![0u8; 256];
        let first = compressor.compress(b"hello hello", &mut output, Flush::Sync);
        assert!(first.finished);
        assert!(compressor.set_dictionary(b"world world"));
        let rest = &mut output[first.written_size..];
        let second = compressor.compress(b"world world hello", rest, Flush::Finish);
        assert!(second.finished);
        output.truncate(first.written_size + second.written_size);
        output
    });
    assert!(!compressed.is_empty());
}

/// zpipe's loop: input and output in pieces of the same size.
fn zpipe(compressor: &mut dyn Compress, input: &[u8], chunk_size: usize) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer = vec![0u8; chunk_size];
    let mut pieces = input.chunks(chunk_size);
    loop {
        let piece = pieces.next();
        let flush = if piece.is_none() {
            Flush::Finish
        } else {
            Flush::None
        };
        let mut piece = piece.unwrap_or(&[]);
        loop {
            let progress = compressor.compress(piece, &mut buffer, flush);
            piece = &piece[progress.read_size..];
            output.extend_from_slice(&buffer[..progress.written_size]);
            if progress.finished {
                break;
            }
        }
        if flush == Flush::Finish {
            return output;
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn deflate_chunked_input_all_levels() {
    let input: Vec<u8> = (0..4096).map(|x| x as u8).collect();

    for level in 0..=9 {
        let options = CompressorOptions {
            level,
            ..CompressorOptions::default()
        };
        for chunk_size in [4, 1 << 10, 1 << 12, 1 << 14] {
            let compressed =
                same_compression(options, |compressor| zpipe(compressor, &input, chunk_size));
            assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
        }
    }
}

mod stable_interface {
    use super::*;

    #[test]
    fn invalid_config() {
        let options = CompressorOptions {
            level: 200,
            ..CompressorOptions::default()
        };
        assert_eq!(Compressor::new(options).unwrap_err(), OptionsError::Level);
    }

    fn with_format(format: Format) {
        let input = b"Hello World!";
        let options = CompressorOptions {
            format,
            level: 9,
            ..CompressorOptions::default()
        };
        let mut compressor = Compressor::new(options).unwrap();
        let mut compressed = [0u8; 64];
        let progress = compressor
            .compress(input, &mut compressed, Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        assert_eq!(compressor.total_read_size(), input.len() as u64);
        assert_eq!(
            compressor.total_written_size(),
            progress.written_size as u64
        );

        let compressed = &compressed[..progress.written_size];
        assert_eq!(decompress(compressed, format, 15).unwrap(), input);
    }

    #[test]
    fn raw() {
        with_format(Format::Raw);
    }

    #[test]
    fn zlib_header() {
        with_format(Format::Zlib);
    }

    #[test]
    fn gz_header() {
        with_format(Format::Gzip);
    }

    #[test]
    fn reset_reuse_stream() {
        let input1 = b"Hello World!";
        let input2 = b"Goodbye World!";

        let options = CompressorOptions {
            level: 9,
            ..CompressorOptions::default()
        };
        let mut compressor = Compressor::new(options).unwrap();

        let mut compressed1 = [0u8; 64];
        let progress = compressor
            .compress(input1, &mut compressed1, Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        assert_eq!(compressor.total_read_size(), input1.len() as u64);
        let compressed1 = &compressed1[..progress.written_size];

        compressor.reset();

        let mut compressed2 = [0u8; 64];
        let progress = compressor
            .compress(input2, &mut compressed2, Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        // After the reset, the total is of the second input only.
        assert_eq!(compressor.total_read_size(), input2.len() as u64);
        let compressed2 = &compressed2[..progress.written_size];

        assert_eq!(decompress(compressed1, Format::Zlib, 15).unwrap(), input1);
        assert_eq!(decompress(compressed2, Format::Zlib, 15).unwrap(), input2);
    }

    /// The compressor does not keep a reference to the dictionary.
    #[test]
    fn set_dictionary_drop_dictionary() {
        let options = CompressorOptions {
            level: 1,
            ..CompressorOptions::default()
        };
        let mut compressor = Compressor::new(options).unwrap();
        {
            let dictionary = vec![b'a'; 128];
            compressor.set_dictionary(&dictionary).unwrap();
        }
        let input = vec![b'a'; 128];
        let mut output = vec![core::mem::MaybeUninit::<u8>::uninit(); 512];
        let progress = compressor
            .compress_uninit(&input, &mut output, Flush::None)
            .unwrap();
        assert!(progress.finished);
    }

    /// After `Finish` has finished, only `Finish` with no input is taken, until a reset.
    #[test]
    fn finished_stream() {
        let mut compressor = Compressor::new(CompressorOptions::default()).unwrap();
        let mut output = [0u8; 64];
        let progress = compressor
            .compress(b"abc", &mut output, Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        let again = compressor
            .compress(&[], &mut output, Flush::Finish)
            .unwrap();
        assert_eq!((again.read_size, again.written_size), (0, 0));
        assert!(again.finished);
        assert_eq!(
            compressor.compress(b"x", &mut output, Flush::Finish),
            Err(CompressError::Finished)
        );
        assert_eq!(
            compressor.compress(&[], &mut output, Flush::Sync),
            Err(CompressError::Finished)
        );
        compressor.reset();
        assert!(
            compressor
                .compress(b"x", &mut output, Flush::Finish)
                .unwrap()
                .finished
        );
    }
}
