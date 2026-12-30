// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Decompression, compared with zlib-ng call by call.
//!
//! Derived from zlib-rs's `test-libz-rs-sys/src/inflate.rs`, `stable.rs` and `lib.rs`; see
//! `design/tests.md` for what was ported and what was left out.

mod support;

use core::mem::MaybeUninit;

use base_deflate::{
    CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush, Format,
    OptionsError, Progress,
};
use support::{
    Code, Failure, NgCompressor, NgDecompressor, NgGzipHeader, ZLIB_NG_RUNS, compress,
    compress_with, compressed_text, decompress, decompress_with, input_text, same_decompression,
};

const ISSUE_109: &[u8] = include_bytes!("data/issue-109.gz");

/// What a sequence of calls returned, call by call.
type Trace = Vec<Result<Progress, Failure>>;

/// What the first call is expected to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum First {
    /// No error, and the stream has not ended.
    Ok,
    /// The stream ended.
    End,
    /// Invalid data.
    DataError,
    /// A dictionary is needed.
    NeedDict,
}

impl First {
    #[track_caller]
    fn check(self, result: &Result<Progress, Failure>) {
        match (self, result) {
            (First::Ok, Ok(progress)) => assert!(!progress.finished, "{result:?}"),
            (First::End, Ok(progress)) => assert!(progress.finished, "{result:?}"),
            (First::DataError, Err(Failure::InvalidData(_))) => {}
            (First::NeedDict, Err(Failure::DictionaryNeeded(_))) => {}
            _ => panic!("expected {self:?}, got {result:?}"),
        }
    }
}

/// zlib's `inf` from `infcover.c`: feeds `input` `step` bytes at a time (all of it for 0) into
/// output of `output_size` bytes that is reused by every call, until the input runs out, the
/// stream ends or an error. Checks the first call, and that zlib-ng does the same call by call.
#[track_caller]
fn inf(
    input: &[u8],
    step: usize,
    format: Format,
    window_bits: u8,
    output_size: usize,
    first: First,
) {
    let step = if step == 0 { input.len() } else { step };
    let trace = same_decompression(format, window_bits, |decompressor| {
        let mut output = vec![0u8; output_size];
        let mut trace = Trace::new();
        let mut read_size = 0;
        loop {
            let end = Ord::min(read_size + step, input.len());
            let result = decompressor.decompress(&input[read_size..end], &mut output);
            trace.push(result.clone());
            let Ok(progress) = result else { break };
            read_size += progress.read_size;
            let stuck = progress.read_size == 0 && progress.written_size == 0;
            if progress.finished || read_size == input.len() || stuck {
                break;
            }
        }
        trace
    });
    first.check(&trace[0]);
}

/// zlib's `try` from `infcover.c`, for `inflate`: decompresses all of `input` into output of eight
/// times its size, reused by every call, checks whether it is valid, and that zlib-ng does the
/// same. infcover's raw cases run with a 15-bit window, its gzip cases detect the format.
#[track_caller]
fn try_inflate(input: &[u8], format: Format, valid: bool) -> Trace {
    let trace = same_decompression(format, 15, |decompressor| {
        let mut output = vec![0u8; input.len() * 8];
        let mut trace = Trace::new();
        let mut read_size = 0;
        loop {
            let result = decompressor.decompress(&input[read_size..], &mut output);
            trace.push(result.clone());
            let Ok(progress) = result else { break };
            read_size += progress.read_size;
            if progress.finished
                || (read_size == input.len() && progress.written_size < output.len())
            {
                break;
            }
        }
        trace
    });
    let failure = trace.iter().find_map(|result| result.as_ref().err());
    if valid {
        assert_eq!(failure, None);
    } else {
        assert!(
            matches!(failure, Some(Failure::InvalidData(_))),
            "{trace:?}"
        );
    }
    trace
}

#[test]
fn force_window_allocation() {
    inf(&[0x63, 0x00], 0, Format::Raw, 15, 1, First::Ok);
}

#[test]
fn force_window_replacement() {
    inf(&[0x63, 0x18, 0x05], 0, Format::Raw, 8, 259, First::Ok);
}

#[test]
fn force_split_window_update() {
    inf(
        &[0x63, 0x18, 0x68, 0x30, 0xd0, 0x0, 0x0],
        4,
        Format::Raw,
        8,
        259,
        First::Ok,
    );
}

#[test]
fn use_fixed_blocks() {
    inf(&[0x03, 0x00], 0, Format::Raw, 15, 1, First::End);
}

#[test]
fn bad_window_size() {
    for format in support::FORMATS {
        let options = DecompressorOptions {
            format,
            window_bits: 1,
            size_limit: None,
        };
        assert_eq!(
            Decompressor::new(options).unwrap_err(),
            OptionsError::WindowBits
        );
    }
}

#[test]
fn bad_gzip_method() {
    inf(
        &[0x1f, 0x8b, 0x00, 0x00],
        0,
        Format::Gzip,
        15,
        0,
        First::DataError,
    );
}

#[test]
fn bad_gzip_flags() {
    inf(
        &[0x1f, 0x8b, 0x08, 0x80],
        0,
        Format::Gzip,
        15,
        0,
        First::DataError,
    );
}

#[test]
fn bad_zlib_method() {
    inf(&[0x77, 0x85], 0, Format::Zlib, 15, 0, First::DataError);
}

/// Upstream's runs with window bits 0, the window in the header, which the options can't express.
#[test]
fn set_window_size_from_header() {
    inf(&[0x08, 0x99], 0, Format::Zlib, 15, 0, First::Ok);
}

#[test]
fn bad_zlib_window_size() {
    inf(&[0x78, 0x9c], 0, Format::Zlib, 8, 0, First::DataError);
}

#[test]
fn check_adler32() {
    inf(
        &[0x78, 0x9c, 0x63, 0x0, 0x0, 0x0, 0x1, 0x0, 0x1],
        0,
        Format::Zlib,
        15,
        1,
        First::End,
    );
}

#[test]
fn bad_header_crc() {
    inf(
        &[
            0x1f, 0x8b, 0x8, 0x1e, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1, 0x0, 0x0, 0x0, 0x0, 0x0, 0x00,
        ],
        0,
        Format::Gzip,
        15,
        1,
        First::DataError,
    );
}

#[test]
fn check_gzip_length() {
    inf(
        &[
            0x1f, 0x8b, 0x8, 0x2, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1d, 0x26, 0x3, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
        ],
        0,
        Format::Gzip,
        15,
        0,
        First::End,
    );
}

#[test]
fn bad_zlib_header_check() {
    inf(&[0x78, 0x90], 0, Format::Zlib, 15, 0, First::DataError);
}

/// A gzip header with every field, which the decompressor skips.
#[test]
fn good_zlib_header_check() {
    inf(
        &[
            0x1f, 0x8b, 0x08, 0x1f, 0x44, 0x0a, 0x45, 0x65, 0x00, 0x03, 0x0e, 0x00, 0x54, 0x47,
            0x0a, 0x00, 0x45, 0x58, 0x54, 0x52, 0x41, 0x20, 0x44, 0x41, 0x54, 0x41, 0x74, 0x65,
            0x73, 0x74, 0x2e, 0x74, 0x78, 0x74, 0x00, 0x41, 0x20, 0x63, 0x6f, 0x6d, 0x6d, 0x65,
            0x6e, 0x74, 0x00, 0x3b, 0x92,
        ],
        0,
        Format::Gzip,
        15,
        0,
        First::Ok,
    );
}

#[test]
fn need_dictionary() {
    inf(
        &[0x08, 0xb8, 0x0, 0x0, 0x0, 0x1],
        0,
        Format::Zlib,
        8,
        0,
        First::NeedDict,
    );
}

#[test]
fn compute_adler32() {
    inf(&[0x78, 0x9c, 0x63, 0x0], 0, Format::Zlib, 15, 1, First::Ok);
}

#[test]
fn inflate_fast_type_return() {
    inf(
        &[0x2, 0x8, 0x20, 0x80, 0x0, 0x3, 0x0],
        0,
        Format::Raw,
        15,
        258,
        First::End,
    );
}

#[test]
fn window_wrap() {
    inf(
        &[0x63, 0x18, 0x5, 0x40, 0xc, 0x0],
        3,
        Format::Raw,
        8,
        300,
        First::Ok,
    );
}

#[test]
fn fast_length_extra_bits() {
    inf(
        &[
            0xe5, 0xe0, 0x81, 0xad, 0x6d, 0xcb, 0xb2, 0x2c, 0xc9, 0x01, 0x1e, 0x59, 0x63, 0xae,
            0x7d, 0xee, 0xfb, 0x4d, 0xfd, 0xb5, 0x35, 0x41, 0x68, 0xff, 0x7f, 0x0f, 0x0, 0x0, 0x0,
        ],
        0,
        Format::Raw,
        8,
        258,
        First::DataError,
    );
}

#[test]
fn fast_distance_extra_bits() {
    inf(
        &[
            0x25, 0xfd, 0x81, 0xb5, 0x6d, 0x59, 0xb6, 0x6a, 0x49, 0xea, 0xaf, 0x35, 0x6, 0x34,
            0xeb, 0x8c, 0xb9, 0xf6, 0xb9, 0x1e, 0xef, 0x67, 0x49, 0x50, 0xfe, 0xff, 0xff, 0x3f,
            0x0, 0x0,
        ],
        0,
        Format::Raw,
        8,
        258,
        First::DataError,
    );
}

#[test]
fn fast_invalid_distance_code() {
    inf(
        &[0x3, 0x7e, 0x0, 0x0, 0x0, 0x0, 0x0],
        0,
        Format::Raw,
        8,
        258,
        First::DataError,
    );
}

#[test]
fn fast_invalid_literal_length_code() {
    inf(
        &[0x1b, 0x7, 0x0, 0x0, 0x0, 0x0, 0x0],
        0,
        Format::Raw,
        8,
        258,
        First::DataError,
    );
}

#[test]
fn fast_2nd_level_codes_and_too_far_back() {
    inf(
        &[
            0xd, 0xc7, 0x1, 0xae, 0xeb, 0x38, 0xc, 0x4, 0x41, 0xa0, 0x87, 0x72, 0xde, 0xdf, 0xfb,
            0x1f, 0xb8, 0x36, 0xb1, 0x38, 0x5d, 0xff, 0xff, 0x0,
        ],
        0,
        Format::Raw,
        8,
        258,
        First::DataError,
    );
}

#[test]
fn very_common_case() {
    inf(
        &[0x63, 0x18, 0x5, 0x8c, 0x10, 0x8, 0x0, 0x0, 0x0, 0x0],
        0,
        Format::Raw,
        8,
        259,
        First::Ok,
    );
}

#[test]
fn contiguous_and_wrap_around_window() {
    inf(
        &[
            0x63, 0x60, 0x60, 0x18, 0xc9, 0x0, 0x8, 0x18, 0x18, 0x18, 0x26, 0xc0, 0x28, 0x0, 0x29,
            0x0, 0x0, 0x0,
        ],
        6,
        Format::Raw,
        8,
        259,
        First::Ok,
    );
}

#[test]
fn copy_direct_from_output() {
    inf(
        &[0x63, 0x0, 0x3, 0x0, 0x0, 0x0, 0x0, 0x0],
        0,
        Format::Raw,
        8,
        259,
        First::End,
    );
}

/// Extra-field sizes that run past the header buffer of zlib's `inflateGetHeader`.
#[test]
fn cover_cve_2022_37434() {
    inf(
        &[
            0x1f, 0x8b, 0x08, 0x04, 0x61, 0x62, 0x63, 0x64, 0x61, 0x62, 0x52, 0x51, 0x1f, 0x8b,
            0x08, 0x04, 0x61, 0x62, 0x63, 0x64, 0x61, 0x62, 0x52, 0x51, 0x1f, 0x8b, 0x08, 0x04,
            0x61, 0x62, 0x63, 0x64, 0x61, 0x62, 0x52, 0x51, 0x1f, 0x8b, 0x08, 0x04, 0x61, 0x62,
            0x63, 0x64, 0x61, 0x62, 0x52, 0x51,
        ],
        13,
        Format::Gzip,
        15,
        12,
        First::Ok,
    );
}

#[test]
fn invalid_stored_block_length() {
    try_inflate(&[0, 0, 0, 0, 0], Format::Raw, false);
}

#[test]
fn fixed() {
    try_inflate(&[3, 0], Format::Raw, true);
}

#[test]
fn invalid_block_type() {
    try_inflate(&[6], Format::Raw, false);
}

#[test]
fn stored() {
    try_inflate(&[0x1, 0x1, 0x0, 0xfe, 0xff, 0x0], Format::Raw, true);
}

#[test]
fn too_many_length_or_distance_symbols() {
    try_inflate(&[0xfc, 0x0, 0x0], Format::Raw, false);
}

#[test]
fn invalid_code_lengths_set() {
    try_inflate(&[0x4, 0x0, 0xfe, 0xff], Format::Raw, false);
}

#[test]
fn invalid_bit_length_repeat_1() {
    try_inflate(&[0x4, 0x0, 0x24, 0x49, 0x0], Format::Raw, false);
}

#[test]
fn invalid_bit_length_repeat_2() {
    try_inflate(&[0x4, 0x0, 0x24, 0xe9, 0xff, 0xff], Format::Raw, false);
}

#[test]
fn invalid_code_missing_end_of_block() {
    try_inflate(&[0x4, 0x0, 0x24, 0xe9, 0xff, 0x6d], Format::Raw, false);
}

#[test]
fn invalid_literal_lengths_set() {
    try_inflate(
        &[
            0x4, 0x80, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24, 0x71, 0xff, 0xff, 0x93, 0x11, 0x0,
        ],
        Format::Raw,
        false,
    );
}

#[test]
fn invalid_distances_set() {
    try_inflate(
        &[
            0x4, 0x80, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24, 0xf, 0xb4, 0xff, 0xff, 0xc3, 0x84,
        ],
        Format::Raw,
        false,
    );
}

#[test]
fn invalid_literal_length_code() {
    try_inflate(
        &[
            0x4, 0xc0, 0x81, 0x8, 0x0, 0x0, 0x0, 0x0, 0x20, 0x7f, 0xeb, 0xb, 0x0, 0x0,
        ],
        Format::Raw,
        false,
    );
}

#[test]
fn invalid_distance_code() {
    try_inflate(&[0x2, 0x7e, 0xff, 0xff], Format::Raw, false);
}

#[test]
fn invalid_distance_too_far_back() {
    try_inflate(
        &[
            0xc, 0xc0, 0x81, 0x0, 0x0, 0x0, 0x0, 0x0, 0x90, 0xff, 0x6b, 0x4, 0x0,
        ],
        Format::Raw,
        false,
    );
}

#[test]
fn incorrect_data_check() {
    try_inflate(
        &[
            0x1f, 0x8b, 0x8, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x3, 0x0, 0x0, 0x0, 0x0, 0x1,
        ],
        Format::Gzip,
        false,
    );
}

#[test]
fn incorrect_length_check() {
    try_inflate(
        &[
            0x1f, 0x8b, 0x8, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x3, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x1,
        ],
        Format::Gzip,
        false,
    );
}

#[test]
fn zlib_ng_pull_17() {
    try_inflate(
        &[
            0x5, 0xc0, 0x21, 0xd, 0x0, 0x0, 0x0, 0x80, 0xb0, 0xfe, 0x6d, 0x2f, 0x91, 0x6c,
        ],
        Format::Raw,
        true,
    );
}

#[test]
fn long_code() {
    try_inflate(
        &[
            0x5, 0xe0, 0x81, 0x91, 0x24, 0xcb, 0xb2, 0x2c, 0x49, 0xe2, 0xf, 0x2e, 0x8b, 0x9a, 0x47,
            0x56, 0x9f, 0xfb, 0xfe, 0xec, 0xd2, 0xff, 0x1f,
        ],
        Format::Raw,
        true,
    );
}

#[test]
fn length_extra() {
    try_inflate(
        &[
            0xed, 0xc0, 0x1, 0x1, 0x0, 0x0, 0x0, 0x40, 0x20, 0xff, 0x57, 0x1b, 0x42, 0x2c, 0x4f,
        ],
        Format::Raw,
        true,
    );
}

#[test]
fn long_distance_and_extra() {
    try_inflate(
        &[
            0xed, 0xcf, 0xc1, 0xb1, 0x2c, 0x47, 0x10, 0xc4, 0x30, 0xfa, 0x6f, 0x35, 0x1d, 0x1,
            0x82, 0x59, 0x3d, 0xfb, 0xbe, 0x2e, 0x2a, 0xfc, 0xf, 0xc,
        ],
        Format::Raw,
        true,
    );
}

#[test]
fn window_end() {
    try_inflate(
        &[
            0xed, 0xc0, 0x81, 0x0, 0x0, 0x0, 0x0, 0x80, 0xa0, 0xfd, 0xa9, 0x17, 0xa9, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
            0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x6,
        ],
        Format::Raw,
        true,
    );
}

/// Upstream ran this through `inflateBack` only; `inflate` also finds the distance too far back.
#[test]
fn back_too_far() {
    try_inflate(
        &[75, 39, 108, 46, 8, 59, 81, 81, 0, 81, 81, 0, 0, 0, 10, 10],
        Format::Raw,
        false,
    );
}

/// Decompresses a whole zlib stream, as zlib's one-shot `uncompress` does.
#[track_caller]
fn uncompress(input: &[u8]) -> Vec<u8> {
    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        decompress_with(decompressor, input, 1 << 16)
    });
    assert_eq!(output.read_size, input.len());
    output.unwrap()
}

#[test]
fn hello_world_uncompressed() {
    // "Hello World!" compressed at level 0.
    let deflated = [
        0x78, 0x01, 0x01, 0x0d, 0x00, 0xf2, 0xff, 0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x20, 0x57, 0x6f,
        0x72, 0x6c, 0x64, 0x21, 0x0a, 0x20, 0x91, 0x04, 0x48,
    ];
    assert_eq!(uncompress(&deflated), b"Hello World!\n");
}

#[test]
fn copy_direct_from_next_in_to_next_out() {
    let input = [120, 1, 1, 2, 0, 253, 255, 6, 10, 0, 24, 0, 17];
    assert_eq!(uncompress(&input), [6, 10]);
}

/// Upstream's `compress_uncompress_z`, without the one-shot functions: the round trip.
#[test]
fn compress_uncompress() {
    let source = b"there is no horizon";
    for level in [6, 9] {
        let options = CompressorOptions {
            level,
            ..CompressorOptions::default()
        };
        assert_eq!(uncompress(&compress(source, options)), source);
    }
}

#[test]
fn hello_world_fixed() {
    // "Hello World!" compressed with `minideflate -k -f -9`.
    let deflated = [
        0x78, 0x01, 0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0x08, 0xcf, 0x2f, 0xca, 0x49, 0x51, 0xe4,
        0x02, 0x00, 0x20, 0x91, 0x04, 0x48,
    ];
    assert_eq!(uncompress(&deflated), b"Hello World!\n");
}

#[test]
fn hello_world_dynamic() {
    // The smallest input the fuzzer found that makes a dynamic block.
    let input = "\n\0\0\0\0l\0\nl\0l\0l\u{1}llll\n";
    let deflated = [
        120, 156, 5, 193, 177, 1, 0, 0, 8, 195, 160, 184, 246, 86, 254, 159, 133, 85, 105, 146,
        131, 61, 24, 141, 3, 128,
    ];
    assert_eq!(uncompress(&deflated), input.as_bytes());
}

/// Upstream's test, without the Adler-32 the safe interface doesn't expose: the stream, whose
/// trailer has it, decompresses.
#[test]
fn inflate_adler() {
    const ORIGINAL: &str = "The quick brown fox jumped over the lazy dog\0";
    const COMPRESSED: [u8; 52] = [
        0x78, 0x9c, 0x0b, 0xc9, 0x48, 0x55, 0x28, 0x2c, 0xcd, 0x4c, 0xce, 0x56, 0x48, 0x2a, 0xca,
        0x2f, 0xcf, 0x53, 0x48, 0xcb, 0xaf, 0x50, 0xc8, 0x2a, 0xcd, 0x2d, 0x48, 0x4d, 0x51, 0xc8,
        0x2f, 0x4b, 0x2d, 0x52, 0x28, 0xc9, 0x48, 0x55, 0xc8, 0x49, 0xac, 0xaa, 0x54, 0x48, 0xc9,
        0x4f, 0x07, 0x00, 0x6b, 0x93, 0x10, 0x30,
    ];
    assert_eq!(COMPRESSED[48..], 0x6b931030u32.to_be_bytes());
    // As upstream, compared up to the shorter: the data has no trailing nul.
    let output = uncompress(&COMPRESSED);
    let size = Ord::min(output.len(), ORIGINAL.len());
    assert_eq!(output.len(), ORIGINAL.len() - 1);
    assert_eq!(output[..size], ORIGINAL.as_bytes()[..size]);
}

/// Window bits 0, zlib's "the window in the header", is not an option.
#[test]
fn inflate_window_bits_0_is_15() {
    let options = DecompressorOptions {
        format: Format::Zlib,
        window_bits: 0,
        size_limit: None,
    };
    assert_eq!(
        Decompressor::new(options).unwrap_err(),
        OptionsError::WindowBits
    );

    let input = b"Hello World!\n";
    let compressed = compress(input, CompressorOptions::default());
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
}

/// Upstream's one-shot `uncompress` returns a data error for missing input or output; streaming,
/// the call makes no progress and the stream is not finished.
#[test]
fn uncompress_edge_cases() {
    let compressed = compress(b"Hello World!\n", CompressorOptions::default());
    for (input, output_size) in [(&[][..], 0), (&[][..], 1), (&compressed[..], 0)] {
        let progress = same_decompression(Format::Zlib, 15, |decompressor| {
            let mut output = vec![0u8; output_size];
            decompressor.decompress(input, &mut output)
        });
        let progress = progress.unwrap();
        assert_eq!(progress.written_size, 0);
        assert!(!progress.finished);
    }
}

/// zlib-ng writes gzip with header fields, which base-deflate's compressor doesn't.
fn gzip_with_header_fields(input: &[u8], extra: &[u8], name: &[u8], comment: &[u8]) -> Vec<u8> {
    let options = CompressorOptions {
        format: Format::Gzip,
        ..CompressorOptions::default()
    };
    let mut header = NgGzipHeader::new(extra, name, comment, true);
    let mut compressor = NgCompressor::new(&options).unwrap();
    assert_eq!(compressor.set_gzip_header(&mut header), Code::Ok);
    compress_with(&mut compressor, input, Flush::Finish, 1024)
}

/// Upstream's `gzip_chunked_*` and `gzip_header_fields_insufficient_space`, without reading the
/// header fields: a gzip stream with long header fields, given `chunk_size` bytes at a time.
fn gzip_chunked(chunk_size: usize) {
    // zlib-ng writes the stream.
    if !ZLIB_NG_RUNS {
        return;
    }
    let input = b"Hello World\n";
    let extra =
        b"Scheduling and executing async tasks is a job handled by an async runtime, such as";
    let name = "tokio, async-std, and smol. You\u{2019}ve probably used them at some point, either directly or";
    let comment =
        b"indirectly. They, along with many frameworks that require async, do their best to hide";
    let compressed = gzip_with_header_fields(input, extra, name.as_bytes(), comment);

    let output = same_decompression(Format::Gzip, 15, |decompressor| {
        let mut output = [0u8; 64];
        let mut written_size = 0;
        for chunk in compressed.chunks(chunk_size) {
            let progress = decompressor
                .decompress(chunk, &mut output[written_size..])
                .unwrap();
            assert_eq!(progress.read_size, chunk.len());
            written_size += progress.written_size;
            if progress.finished {
                break;
            }
        }
        output[..written_size].to_vec()
    });
    assert_eq!(output, input);
}

#[test]
fn gzip_chunked_1_byte() {
    gzip_chunked(1);
}

#[test]
fn gzip_chunked_2_bytes() {
    gzip_chunked(2);
}

#[test]
fn gzip_chunked_15_bytes() {
    gzip_chunked(15);
}

#[test]
fn gzip_chunked_16_bytes() {
    gzip_chunked(16);
}

#[test]
fn gzip_chunked_17_bytes() {
    gzip_chunked(17);
}

#[test]
fn gzip_chunked_32_bytes() {
    gzip_chunked(32);
}

#[test]
fn gzip_chunked_512_bytes() {
    gzip_chunked(512);
}

#[test]
fn chunked_output_rs() {
    let input = [99u8, 96, 192, 11, 24, 25, 0];
    let total = same_decompression(Format::Raw, 15, |decompressor| {
        let mut output = [0u8; 33];
        let first = decompressor.decompress(&input, &mut output[..32]).unwrap();
        assert_eq!(first.written_size, 32);
        assert!(!first.finished);
        let rest = &input[first.read_size..];
        let second = decompressor.decompress(rest, &mut output[32..]).unwrap();
        assert!(second.finished);
        first.written_size + second.written_size
    });
    assert_eq!(total, 33);
}

/// Decompresses `input` with output of `output_size` bytes, emptied after every call, and checks
/// that zlib-ng does the same.
fn decompress_in_pieces(
    input: &[u8],
    format: Format,
    window_bits: u8,
    output_size: usize,
) -> support::Decompressed {
    same_decompression(format, window_bits, |decompressor| {
        let mut output = Vec::new();
        let mut piece = vec![0u8; output_size];
        let mut read_size = 0;
        let mut failure = None;
        let mut finished = false;
        loop {
            match decompressor.decompress(&input[read_size..], &mut piece) {
                Ok(progress) => {
                    read_size += progress.read_size;
                    output.extend_from_slice(&piece[..progress.written_size]);
                    if progress.finished {
                        finished = true;
                        break;
                    }
                    if progress.read_size == 0 && progress.written_size == 0 {
                        break;
                    }
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        support::Decompressed {
            output,
            read_size,
            finished,
            failure,
        }
    })
}

/// The deflate data of a gzip member, cut short.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn issue_109() {
    let input = &ISSUE_109[10..][..32758];
    let output = decompress_in_pieces(input, Format::Raw, 15, 8192);
    assert_eq!(output.failure, None);
    assert!(!output.finished);
    assert_eq!(output.read_size, input.len());
}

/// Hit invalid logic in inflate's `match_`, which copied the wrong bytes to the output.
#[test]
fn window_match_bug() {
    let input = include_bytes!("data/window-match-bug.zraw");
    let output = decompress_in_pieces(input, Format::Raw, 10, 402);
    assert_eq!(output.failure, None);
    assert!(output.finished);
}

#[test]
fn op_len_edge_case() {
    let input = include_bytes!("data/op-len-edge-case.zraw");
    let output = decompress_in_pieces(input, Format::Raw, 9, 266);
    assert_eq!(output.failure, None);
    assert_eq!(output.read_size, input.len());
}

/// Every input piece size from 1 up.
#[test]
fn issue_172() {
    const BUF: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 75, 173, 40, 72, 77, 46, 73, 77, 81, 200, 47, 45, 41, 40,
        45, 1, 0, 176, 1, 57, 179, 15, 0, 0, 0,
    ];

    for chunk_size in 1..BUF.len() {
        let output = same_decompression(Format::Gzip, 15, |decompressor| {
            let mut output = [0u8; 32];
            let (mut read_size, mut written_size) = (0, 0);
            loop {
                let end = Ord::min(read_size + chunk_size, BUF.len());
                let progress = decompressor
                    .decompress(&BUF[read_size..end], &mut output[written_size..])
                    .unwrap();
                read_size += progress.read_size;
                written_size += progress.written_size;
                if progress.finished {
                    break;
                }
                assert!(
                    read_size < BUF.len(),
                    "chunk size {chunk_size}: did not finish"
                );
            }
            output[..written_size].to_vec()
        });
        assert_eq!(output, b"expected output", "chunk size {chunk_size}");
    }
}

/// Upstream's test, without the gzip header struct it checked: raw data given to a gzip
/// decompressor.
#[test]
fn header_configured_but_no_gzip() {
    let input: &[u8] = &[0x63, 0x18, 0x68, 0x30, 0xd0, 0x0, 0x0];
    let result = same_decompression(Format::Gzip, 15, |decompressor| {
        decompressor.decompress(input, &mut [0u8; 32])
    });
    assert_eq!(
        result,
        Err(Failure::InvalidData("incorrect header check".into()))
    );
}

/// Upstream detected the format, zlib or gzip; this is zlib, with a 9-bit window.
#[test]
fn issue_232() {
    #[rustfmt::skip]
    const INPUT: &[u8] = &[
        0x18, 0x57, 0x0a, 0xa8, 0xa8, 0xa8, 0xa8, 0x7e, 0x18, 0x57, 0xa8, 0xa8, 0xa8, 0xa8, 0xa8,
        0xa8, 0x83, 0x83, 0xa8, 0x83, 0x83, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a,
        0x57, 0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe0,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83,
        0x83, 0x84, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x01, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11,
        0x04, 0xe8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0x3a, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8,
        0xa8, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0xa8,
        0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8, 0xa8, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01,
        0x04, 0xa8, 0xa8, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8, 0x04, 0xa8, 0xa8, 0xa8,
        0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8,
        0xa8, 0x11, 0x04, 0xe8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0x3a, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18,
        0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8, 0xa8, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xc2, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8,
        0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8,
        0xa8, 0x11, 0x04, 0xa8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0xa8, 0x18,
        0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xe8, 0xa8, 0xe1, 0xe1,
        0xe1, 0xe1, 0xa8, 0xa8, 0x11, 0x04, 0xe8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83, 0x83,
        0x84, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x01,
        0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0x83, 0x83, 0x01, 0x04,
        0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57, 0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0xa8,
        0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xc2, 0x83, 0x83, 0x84, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83, 0x83,
        0x83, 0x83, 0x83, 0x83, 0x83, 0x7d, 0xfe, 0x04, 0xa8, 0xa8, 0x18, 0x57, 0x18, 0x0a, 0x57,
        0x4f, 0xa8, 0xa8, 0xa8, 0xa8, 0x11, 0x04, 0x68, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xa8, 0xa8, 0x11, 0x04, 0xe8, 0xa8, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1, 0xe1,
        0xe1, 0xe1, 0xe1, 0xa8, 0xa8, 0xa8, 0xa8, 0x83, 0x61, 0xa8, 0xa8, 0x7e, 0x18, 0x57, 0xa8,
        0xa8, 0xa8, 0xa8, 0xa8, 0xa8, 0x83, 0x83, 0x83, 0x01, 0x04, 0xa8, 0x83, 0xa8, 0xa8, 0xa8,
        0xa8, 0x0e,
    ];

    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        decompress_with(decompressor, INPUT, Ord::max(1024, INPUT.len()))
    });
    assert_eq!(output.failure, None);
}

/// Needs a sequence of states that would overflow the stack if inflate were recursive. As
/// upstream, with zlib's default options, the zlib format, whatever the file's name says.
fn blow_up_the_stack(input: &[u8]) -> support::Decompressed {
    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        decompress_with(decompressor, input, input.len() * 128)
    });
    assert!(
        matches!(output.failure, Some(Failure::InvalidData(_))),
        "{:?}",
        output.failure
    );
    output
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn blow_up_the_stack_1() {
    let output = blow_up_the_stack(include_bytes!("data/blow_up_the_stack_1.gz"));
    assert_eq!(
        output.failure,
        Some(Failure::InvalidData("invalid stored block lengths".into()))
    );
}

/// This file is gzip, so upstream's zlib decompressor stops at the header; as gzip, it
/// decompresses without error up to where it is cut short.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn blow_up_the_stack_2() {
    const INPUT: &[u8] = include_bytes!("data/blow_up_the_stack_2.gz");
    let output = blow_up_the_stack(INPUT);
    assert_eq!(
        output.failure,
        Some(Failure::InvalidData("incorrect header check".into()))
    );

    let output = same_decompression(Format::Gzip, 15, |decompressor| {
        decompress_with(decompressor, INPUT, 1 << 20)
    });
    assert_eq!(output.failure, None);
    assert!(!output.finished);
    assert_eq!(output.read_size, INPUT.len());
    assert_eq!(output.output.len(), 3329436);
}

/// Upstream's `codes_used`, without `inflateCodesUsed`: each strategy's output, 16 bytes of input
/// at a time.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn codes_used() {
    let inputs = [
        &include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-0.gz")[..],
        include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-9.gz"),
        include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-filtered-9.gz"),
        include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-fixed-9.gz"),
        include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-huffman-9.gz"),
        include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-rle-9.gz"),
    ];

    let mut outputs = Vec::new();
    for input in inputs {
        let output = same_decompression(Format::Gzip, 15, |decompressor| {
            let mut output = vec![0u8; 1 << 15];
            let mut written_size = 0;
            for chunk in input.chunks(16) {
                let progress = decompressor
                    .decompress(chunk, &mut output[written_size..])
                    .unwrap();
                written_size += progress.written_size;
                if progress.finished {
                    break;
                }
                assert_eq!(progress.read_size, chunk.len());
            }
            output.truncate(written_size);
            output
        });
        outputs.push(output);
    }
    // The same file, compressed six ways.
    assert!(!outputs[0].is_empty());
    assert!(outputs.iter().all(|output| *output == outputs[0]));
}

/// Upstream's test, without `inflateGetDictionary`.
#[test]
fn test_dict_inflate() {
    let dictionary = b"hello\0";
    let hello = b"hello\0";

    let options = CompressorOptions {
        level: 9,
        ..CompressorOptions::default()
    };
    let compressed = support::same_compression(options, |compressor| {
        assert!(compressor.set_dictionary(dictionary));
        compress_with(compressor, hello, Flush::Finish, 1024)
    });

    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        let mut output = *b"garbage garbage garbage\0";
        let mut read_size = 0;
        let mut written_size = 0;
        loop {
            match decompressor.decompress(&compressed[read_size..], &mut output[written_size..]) {
                Ok(progress) => {
                    read_size += progress.read_size;
                    written_size += progress.written_size;
                    if progress.finished {
                        break;
                    }
                }
                Err(Failure::DictionaryNeeded(id)) => {
                    assert_eq!(id, 0x0841_0215, "the Adler-32 of the dictionary");
                    // The header, with the dictionary's ID, has been read.
                    read_size = 6;
                    assert!(decompressor.set_dictionary(dictionary));
                }
                Err(error) => panic!("{error:?}"),
            }
        }
        // Bytes after the output may differ: base-deflate copies matches in whole chunks.
        output[..written_size].to_vec()
    });
    assert_eq!(output, *hello);
}

mod stable_interface {
    use super::*;

    fn with_format(format: Format) {
        let input = b"Hello World!";
        let compressed = compress(
            input,
            CompressorOptions {
                format,
                ..CompressorOptions::default()
            },
        );

        let mut decompressor = Decompressor::new(DecompressorOptions {
            format,
            window_bits: 15,
            size_limit: None,
        })
        .unwrap();
        let mut output = [0u8; 64];
        let progress = decompressor.decompress(&compressed, &mut output).unwrap();
        assert!(progress.finished);
        assert_eq!(decompressor.total_read_size(), compressed.len() as u64);
        assert_eq!(&output[..decompressor.total_written_size() as usize], input);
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
    fn invalid_config() {
        let options = DecompressorOptions {
            format: Format::Zlib,
            window_bits: 123,
            size_limit: None,
        };
        assert_eq!(
            Decompressor::new(options).unwrap_err(),
            OptionsError::WindowBits
        );
    }

    /// Upstream's `new_panics_for_*`: window bits out of range.
    #[test]
    fn invalid_window_bits() {
        for format in support::FORMATS {
            for window_bits in [0, 7, 16, 16 + 7, 32 + 7, 32 + 16] {
                let options = DecompressorOptions {
                    format,
                    window_bits,
                    size_limit: None,
                };
                assert_eq!(
                    Decompressor::new(options).unwrap_err(),
                    OptionsError::WindowBits
                );
            }
        }
    }

    #[test]
    fn invalid_data() {
        let result = same_decompression(Format::Zlib, 15, |decompressor| {
            decompressor.decompress(&[0xAA; 64], &mut [0u8; 64])
        });
        assert!(matches!(result, Err(Failure::InvalidData(_))), "{result:?}");
    }

    #[test]
    fn need_dict() {
        let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
        let compressed = [0x08, 0xb8, 0x0, 0x0, 0x0, 0x1];
        assert_eq!(
            decompressor.decompress(&compressed, &mut [0u8; 64]),
            Err(DecompressError::DictionaryNeeded { dictionary_id: 1 })
        );
    }

    /// Upstream switched from zlib to raw at the reset; a reset here keeps the options, so the
    /// second stream is zlib too.
    #[test]
    fn reset_reuse() {
        let input1 = b"Hello World!";
        let input2 = b"Goodbye World!";
        let compressed1 = compress(input1, CompressorOptions::default());
        let compressed2 = compress(input2, CompressorOptions::default());

        let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
        for (compressed, input) in [(&compressed1, &input1[..]), (&compressed2, &input2[..])] {
            let mut output = [0u8; 64];
            let progress = decompressor.decompress(compressed, &mut output).unwrap();
            assert!(progress.finished);
            assert_eq!(decompressor.total_read_size(), compressed.len() as u64);
            assert_eq!(&output[..decompressor.total_written_size() as usize], input);
            decompressor.reset();
            assert_eq!(decompressor.total_read_size(), 0);
            assert_eq!(decompressor.total_written_size(), 0);
        }
    }

    /// Input larger than a `c_uint` can count.
    #[test]
    #[cfg_attr(
        not(target_pointer_width = "64"),
        ignore = "needs a 64-bit address space"
    )]
    #[cfg_attr(miri, ignore = "slow")]
    fn buffer_overflows_c_uint() {
        // "Hello World!" compressed at level 0.
        let deflated = [
            0x78u8, 0x01, 0x01, 0x0d, 0x00, 0xf2, 0xff, 0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x20, 0x57,
            0x6f, 0x72, 0x6c, 0x64, 0x21, 0x0a, 0x20, 0x91, 0x04, 0x48,
        ];

        // Zeroed, so the pages past the stream are never touched.
        let mut input = vec![0u8; u32::MAX as usize + deflated.len() / 2];
        input[..deflated.len()].copy_from_slice(&deflated);
        assert!(((input.len() as u32) as usize) < deflated.len());

        let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
        let mut output = [0u8; 64];
        let progress = decompressor.decompress(&input, &mut output).unwrap();
        assert!(progress.finished);
        assert_eq!(progress.read_size, deflated.len());
        assert_eq!(&output[..progress.written_size], b"Hello World!\n");
    }
}

/// After the end of the stream, a call with no input finishes again with nothing done. zlib-ng
/// ignores input after the end; base-deflate reads it as the next gzip member, or else refuses it.
#[test]
fn done_state_returns_stream_end() {
    let input = [
        31u8, 139, 8, 0, 0, 0, 0, 0, 0, 3, 203, 72, 205, 201, 201, 87, 40, 207, 47, 202, 73, 81,
        200, 0, 179, 33, 36, 68, 4, 89, 28, 137, 13, 0, 181, 147, 9, 162, 53, 0, 0, 0,
    ];

    let (first, second) = same_decompression(Format::Gzip, 15, |decompressor| {
        let mut output = [0u8; 64];
        let first = decompressor.decompress(&input, &mut output).unwrap();
        let second = decompressor.decompress(&[], &mut output).unwrap();
        (first, second)
    });
    assert!(first.finished);
    assert_eq!(first.read_size, input.len());
    assert_eq!(
        (second.read_size, second.written_size, second.finished),
        (0, 0, true)
    );

    // Given the stream again, a gzip decompressor reads a second member.
    let mut decompressor = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        window_bits: 15,
        size_limit: None,
    })
    .unwrap();
    let mut output = [0u8; 64];
    decompressor.decompress(&input, &mut output).unwrap();
    let again = decompressor.decompress(&input, &mut output).unwrap();
    assert!(again.finished);
    assert_eq!(
        (again.read_size, again.written_size),
        (first.read_size, first.written_size)
    );

    // A zlib decompressor refuses anything after the end.
    let zlib = compress(b"hello", CompressorOptions::default());
    let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
    assert!(
        decompressor
            .decompress(&zlib, &mut output)
            .unwrap()
            .finished
    );
    assert_eq!(
        decompressor.decompress(&zlib, &mut output),
        Err(DecompressError::InvalidData {
            reason: "trailing data after the end of the stream"
        })
    );
}

/// Upstream's test, without `inflateCopy`: half the input, then the rest.
#[test]
fn inflate_copy_after_half_input() {
    let input = include_bytes!("data/compression-corpus/The fastest WASM zlib.md.gzip-9.gz");
    let output = same_decompression(Format::Gzip, 15, |decompressor| {
        let mut output = vec![0u8; 16 * 1024];
        let half = input.len() / 2;
        let first = decompressor
            .decompress(&input[..half], &mut output)
            .unwrap();
        assert_eq!(first.read_size, half);
        assert!(!first.finished);
        let rest = decompressor
            .decompress(&input[half..], &mut output[first.written_size..])
            .unwrap();
        assert!(rest.finished);
        output.truncate(first.written_size + rest.written_size);
        output
    });
    let whole = decompress(input, Format::Gzip, 15).unwrap();
    assert_eq!(output, whole);
}

/// stable.rs's `inflate_new_valid_inputs`, for the formats and windows the options express.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn inflate_new_valid_inputs() {
    let expected = input_text();
    for format in support::FORMATS {
        for window_bits in [9, 15] {
            let compressed = compressed_text(format, window_bits);
            assert_eq!(
                decompress(&compressed, format, window_bits).unwrap(),
                expected.as_bytes()
            );
            // A larger window reads it too.
            assert_eq!(
                decompress(&compressed, format, 15).unwrap(),
                expected.as_bytes()
            );
        }
    }
}

/// A gzip decompressor with a 9-bit window refuses a stream that refers back further. base-deflate
/// refuses the first distance past the window, which RFC 1951 §3.2 makes invalid; zlib-ng only one
/// that goes back further than the bytes it still holds, so it refuses later, after more output.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn gzip_inflate_rejects_distance_beyond_configured_window() {
    let input = compressed_text(Format::Gzip, 15);
    let options = DecompressorOptions {
        format: Format::Gzip,
        window_bits: 9,
        size_limit: None,
    };
    let output = decompress_with(&mut Decompressor::new(options).unwrap(), &input, 256);
    let too_far_back = Some(Failure::InvalidData("invalid distance too far back".into()));
    assert_eq!(output.failure, too_far_back);
    assert!(!output.finished);
    if ZLIB_NG_RUNS {
        let ng = decompress_with(
            &mut NgDecompressor::new(Format::Gzip, 9).unwrap(),
            &input,
            256,
        );
        assert_eq!(ng.failure, too_far_back);
        assert!(ng.output.len() > output.output.len());
        assert!(ng.output.starts_with(&output.output));
    }
}

/// Upstream's runs with window bits 0, the window in the header, which the options can't express;
/// a header asking for a 64 KiB window is invalid whatever the options allow.
#[test]
fn inflate_rejects_window_over_32_kib() {
    let result = same_decompression(Format::Zlib, 15, |decompressor| {
        decompressor.decompress(&[0x88, 0x98], &mut [0u8; 256])
    });
    assert_eq!(
        result,
        Err(Failure::InvalidData("invalid window size".into()))
    );
}

/// Previously the reason was inaccurate.
#[test]
fn invalid_distance_error_message() {
    let input: [u8; 38] = [
        0x78, 0x9c, 0x73, 0x04, 0x2a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    for output_size in [64, 259, 260, 4096] {
        let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
        let mut output = vec![0u8; output_size];
        assert_eq!(
            decompressor.decompress(&input, &mut output),
            Err(DecompressError::InvalidData {
                reason: "invalid distance too far back"
            })
        );
    }
}

/// Upstream's `streaming_inflate_updates_adler_each_call`, without the Adler-32: one byte of
/// output per call.
#[test]
fn streaming_one_byte_of_output() {
    let input = [
        0x78u8, 0x01, 0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c', 0x02, 0x4d, 0x01, 0x27,
    ];
    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        let mut output = [0u8; 3];
        let mut read_size = 0;
        for i in 0..3 {
            let progress = decompressor
                .decompress(&input[read_size..], &mut output[i..i + 1])
                .unwrap();
            read_size += progress.read_size;
            assert_eq!(progress.written_size, 1);
            assert_eq!(progress.finished, i == 2);
        }
        output
    });
    assert_eq!(&output, b"abc");
}

/// lib.rs's test: with zlib's `INFLATE_STRICT`, this input is "invalid distance too far back"; it
/// is off in both.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn inflate_strict_is_off() {
    let source = [
        56, 203, 203, 203, 203, 203, 203, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131,
        131, 131, 131, 131, 131, 131, 131, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 134,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 3, 131, 131,
        131, 131, 135, 135, 135, 135, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 3, 131, 131, 131, 131, 135, 56, 17, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 134,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 61, 135, 135, 135, 135, 135, 135, 135, 134, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 203, 203, 203, 131, 131, 131, 203,
        135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 131, 203, 203, 203, 131, 131, 131, 203, 135, 135, 135, 135, 135, 135, 135, 135,
        134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 3, 131, 131, 131, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 3,
        131, 131, 131, 131, 135, 135, 135, 135, 131, 131, 131, 131, 131, 131, 131, 131, 131, 131,
        131, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 3, 131, 131, 131, 131, 135, 56, 17, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 61, 135, 135, 135, 135, 135, 135, 135,
        134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 203, 203, 203, 131, 131,
        131, 203, 135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 131, 203, 203, 203, 131, 131, 131, 203, 135, 135, 135, 135, 135, 135,
        135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 3, 131, 131, 131, 131, 135, 135, 135, 135, 131, 131, 131, 131,
        131, 131, 131, 131, 131, 131, 131, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 134,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 3, 131, 131, 131, 131, 135, 56, 17,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 61, 135,
        135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        131, 203, 203, 203, 131, 131, 131, 203, 135, 135, 135, 135, 135, 135, 135, 135, 134, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 203, 203, 203, 131, 131, 135, 135,
        135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 3, 131, 131, 131, 131, 135, 56, 17, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 61, 135, 135, 135, 135, 135, 135,
        135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 131, 203, 203, 203, 131,
        131, 131, 203, 135, 135, 135, 135, 135, 135, 135, 135, 134, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 131, 203, 203, 203, 131, 131, 131, 203, 135, 135, 135, 135, 135,
        135, 135, 135, 134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 3, 131, 131, 131, 131, 135, 135, 135, 135, 131, 131, 131,
        131, 131, 131, 131, 131, 131, 131, 131, 131, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135,
        134, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 135, 121,
    ];

    let output = same_decompression(Format::Zlib, 15, |decompressor| {
        decompress_with(decompressor, &source, 1 << 16)
    });
    assert!(
        !matches!(output.failure, Some(Failure::InvalidData(ref reason)) if reason == "invalid distance too far back"),
        "{:?}",
        output.failure
    );
}

/// lib.rs's `inflate_reset_after_inflate`.
#[test]
fn inflate_reset_after_inflate() {
    const FERRIS_BYTES: [u8; 14] = [120, 156, 115, 75, 45, 42, 202, 44, 6, 0, 8, 6, 2, 108];
    same_decompression(Format::Zlib, 15, |decompressor| {
        for _ in 0..2 {
            let mut output = [0u8; 100];
            let progress = decompressor.decompress(&FERRIS_BYTES, &mut output).unwrap();
            assert!(progress.finished);
            assert_eq!(&output[..progress.written_size], b"Ferris");
            decompressor.reset();
        }
    });
}

/// lib.rs's `inflate_with_uninitialized_output_buffer`.
#[test]
fn inflate_with_uninitialized_output_buffer() {
    let mut decompressor = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        window_bits: 15,
        size_limit: None,
    })
    .unwrap();
    let mut output = [MaybeUninit::<u8>::uninit(); 256];
    let progress = decompressor
        .decompress_uninit(&ISSUE_109[..128], &mut output)
        .unwrap();
    assert!(!progress.finished);
    assert_eq!(progress.read_size, 128);
}
