// Released under the zlib License.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Compression and decompression across every option, with zlib-ng on either side.
//!
//! Derived from zlib-rs's `test-libz-rs-sys/src/end_to_end.rs`; see `design/tests.md`.

mod support;

use base_deflate::{CompressorOptions, Format};
use support::{
    AnyOptions, FORMATS, STRATEGIES, compress, decompress, ng_compress, ng_decompress, ng_hash,
};

/// Compresses `data` with `options`, checks that the bytes are zlib-ng's when the hash table is
/// zlib-ng's, and that both decompressors read them back, with the options' own hash table too.
fn end_to_end_test(data: &[u8], options: CompressorOptions) -> bool {
    let compressed = compress(data, ng_hash(options));
    assert_eq!(
        compressed,
        ng_compress(data, ng_hash(options)),
        "{options:?}"
    );

    let own = compress(data, options);
    for compressed in [compressed, own] {
        let window_bits = options.window_bits;
        assert_eq!(
            ng_decompress(&compressed, options.format, window_bits).unwrap(),
            data,
            "{options:?}: zlib-ng cannot decompress these bytes"
        );
        assert_eq!(
            decompress(&compressed, options.format, window_bits).unwrap(),
            data,
            "{options:?}"
        );
    }
    true
}

/// Upstream ran the zlib and gzip formats; this runs raw too.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn end_to_end() {
    quickcheck::quickcheck(
        (|data: Vec<u8>, options: AnyOptions| end_to_end_test(&data, options.0)) as fn(_, _) -> _,
    );
}

/// Text with matches near and far, and bytes without.
fn mixed_input() -> Vec<u8> {
    let text = include_bytes!("data/lcet10.txt");
    let mut input = text[..12 * 1024].to_vec();
    let mut state = 0x2545_f491u32;
    input.extend((0..4 * 1024).map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    }));
    input.extend_from_slice(&text[100 * 1024..104 * 1024]);
    input
}

/// base-deflate's output with its default hash table decompresses with zlib-ng, and zlib-ng's
/// output decompresses with base-deflate, for every format, level, window and memory level. The
/// strategy turns with the other options, so that each is used.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn cross_compatibility() {
    let input = mixed_input();
    let mut count = 0;
    for format in FORMATS {
        for level in 0..=9 {
            for window_bits in 9..=15 {
                for memory_level in 1..=9 {
                    let strategy = STRATEGIES
                        [usize::from(level + window_bits + memory_level) % STRATEGIES.len()];
                    let options = CompressorOptions {
                        format,
                        level,
                        window_bits,
                        memory_level,
                        hash_bits: None,
                        strategy,
                    };

                    let rs = compress(&input, options);
                    assert_eq!(
                        ng_decompress(&rs, format, window_bits).unwrap(),
                        input,
                        "{options:?}: zlib-ng cannot decompress base-deflate's output"
                    );

                    let ng = ng_compress(&input, options);
                    assert_eq!(
                        decompress(&ng, format, window_bits).unwrap(),
                        input,
                        "{options:?}: base-deflate cannot decompress zlib-ng's output"
                    );
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 3 * 10 * 7 * 9);
}

/// A zlib stream with window bits 8, which both compressors write as 9.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn cross_compatibility_window_bits_8() {
    let input = mixed_input();
    for level in 0..=9 {
        let options = CompressorOptions {
            format: Format::Zlib,
            level,
            window_bits: 8,
            ..CompressorOptions::default()
        };
        let rs = compress(&input, options);
        assert_eq!(rs[0], 0x18, "a 9-bit window in the header");
        assert_eq!(ng_decompress(&rs, Format::Zlib, 9).unwrap(), input);
        let ng = ng_compress(&input, options);
        assert_eq!(decompress(&ng, Format::Zlib, 8).unwrap(), input);
    }
}
