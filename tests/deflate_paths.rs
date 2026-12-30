// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Compression paths that the ported tests leave out: flushes at every level and strategy into
//! small output, dictionaries that fill the window, stored blocks that slide the window, and input
//! a byte at a time after a flush. Each compares base-deflate's output with zlib-ng's byte for
//! byte, or, with base-deflate's own hash table, checks that both decompressors read it back.

mod support;

use base_deflate::{Compressor, CompressorOptions, Decompressor, Flush, Format, Strategy};
use support::{
    Compress, NgCompressor, NgDecompressor, STRATEGIES, ZLIB_NG_RUNS, compress_with, decompress,
    decompress_with, decompressor_options, ng_decompress, ng_hash, same_compression,
};

const LCET10: &[u8] = include_bytes!("data/lcet10.txt");

/// Text, then runs, then bytes from a generator: matches of every length, runs for the RLE
/// strategy, and literals.
fn mixed_input() -> Vec<u8> {
    let mut input = LCET10[..6000].to_vec();
    for (byte, run) in [(b'a', 300), (b'b', 3), (b'c', 40), (b'a', 258), (b'd', 1)] {
        input.extend(core::iter::repeat_n(byte, run));
    }
    let mut state: u32 = 0x1234_5678;
    input.extend((0..1500).map(|_| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        b'a' + (state >> 28) as u8
    }));
    input
}

/// Compresses `input` in pieces of `piece_size`, ending each with `flush` and the last with
/// `Finish`, into output given `output_step` bytes at a time.
fn in_pieces(
    compressor: &mut dyn Compress,
    input: &[u8],
    piece_size: usize,
    flush: Flush,
    output_step: usize,
) -> Vec<u8> {
    let mut output = Vec::new();
    let pieces = input.chunks(piece_size).count();
    for (index, piece) in input.chunks(piece_size).enumerate() {
        let flush = if index + 1 == pieces {
            Flush::Finish
        } else {
            flush
        };
        output.extend(compress_stepped(compressor, piece, flush, output_step));
    }
    output
}

/// As `compress_with`, but fails rather than loop forever when a call never says it finished.
fn compress_stepped(
    compressor: &mut dyn Compress,
    mut input: &[u8],
    flush: Flush,
    output_step: usize,
) -> Vec<u8> {
    let mut output = Vec::new();
    let mut calls = 0;
    loop {
        let mut step = vec![0; output_step];
        let progress = compressor.compress(input, &mut step, flush);
        input = &input[progress.read_size..];
        output.extend_from_slice(&step[..progress.written_size]);
        if progress.finished {
            return output;
        }
        calls += 1;
        assert!(calls < 1 << 16, "{flush:?} never finished: {progress:?}");
    }
}

/// Every level and strategy, with every flush between pieces, into output of a few bytes at a
/// time: the algorithms' block flushes that find the output full, and their ends of a flushed
/// block. A memory level of 1 makes blocks of 128 symbols, so they end often.
///
/// zlib-ng can't take the same small steps through flushes: when a call ends with the output
/// full, it isn't sure the flush is done and writes another empty block on the next call, which
/// base-deflate doesn't. Without flushes, both take the same steps and write the same bytes. With
/// them, zlib-ng gets all the room it needs, which writes the same bytes where they don't depend
/// on the room: everywhere but level 0, which copies input straight to the output when there is
/// room, and the medium levels, which find their next match again after the output fills. Every
/// output is read back.
#[test]
#[cfg_attr(miri, ignore = "slow")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn flushes_into_small_output_match_zlib_ng() {
    let input = mixed_input();
    for (window_bits, memory_level, output_step) in [(9, 1, 7), (15, 8, 61)] {
        for level in 0..=9 {
            for strategy in STRATEGIES {
                for flush in [
                    Flush::None,
                    Flush::Partial,
                    Flush::Sync,
                    Flush::Full,
                    Flush::Block,
                ] {
                    let options = ng_hash(CompressorOptions {
                        format: Format::Raw,
                        level,
                        window_bits,
                        memory_level,
                        hash_bits: None,
                        strategy,
                    });
                    let context = format!("{options:?} {flush:?}");
                    let mut compressor = Compressor::new(options).unwrap();
                    let compressed = in_pieces(&mut compressor, &input, 1000, flush, output_step);
                    let mut ng = NgCompressor::new(&options).unwrap();
                    let room_matters = level == 0
                        || ((3..=6).contains(&level)
                            && !matches!(strategy, Strategy::HuffmanOnly | Strategy::Rle));
                    if flush == Flush::None {
                        let expected = in_pieces(&mut ng, &input, 1000, flush, output_step);
                        assert_eq!(compressed, expected, "{context}");
                    } else if !room_matters {
                        let expected = in_pieces(&mut ng, &input, 1000, flush, 1 << 16);
                        assert_eq!(compressed, expected, "{context}");
                    }
                    assert_eq!(
                        decompress(&compressed, Format::Raw, window_bits).unwrap(),
                        input,
                        "{context}"
                    );
                    assert_eq!(
                        ng_decompress(&compressed, Format::Raw, window_bits).unwrap(),
                        input,
                        "{context}"
                    );
                }
            }
        }
    }
}

/// As above, with base-deflate's own, smaller hash table, which zlib-ng doesn't have: the output
/// is checked by reading it back with both decompressors. A full flush restarts the window, which
/// leaves the medium levels' matches pointing at or past where they start.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn flushes_with_own_hash_table_round_trip() {
    let input = mixed_input();
    for (window_bits, memory_level) in [(9, 1), (10, 9), (15, 8)] {
        for level in 1..=9 {
            for strategy in [Strategy::Default, Strategy::Filtered] {
                for (piece_size, flush) in [(997, Flush::Full), (1500, Flush::Sync)] {
                    let options = CompressorOptions {
                        format: Format::Zlib,
                        level,
                        window_bits,
                        memory_level,
                        hash_bits: None,
                        strategy,
                    };
                    let mut compressor = Compressor::new(options).unwrap();
                    let compressed = in_pieces(&mut compressor, &input, piece_size, flush, 61);
                    let context = format!("{options:?} {flush:?}");
                    assert_eq!(
                        decompress(&compressed, Format::Zlib, window_bits).unwrap(),
                        input,
                        "{context}"
                    );
                    if ZLIB_NG_RUNS {
                        assert_eq!(
                            ng_decompress(&compressed, Format::Zlib, window_bits).unwrap(),
                            input,
                            "{context}"
                        );
                    }
                }
            }
        }
    }
}

/// One byte per call, each ended by a sync flush: after a flush, the compressor keeps the last
/// two bytes to hash with the next input, and a single byte of lookahead hashes one of them.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn single_bytes_after_sync_flushes_match_zlib_ng() {
    let input = b"abcabcabcabcabdabcabcabcabcabcabcabd";
    for level in 0..=9 {
        let options = CompressorOptions {
            format: Format::Zlib,
            level,
            ..CompressorOptions::default()
        };
        let compressed = same_compression(options, |compressor| {
            in_pieces(compressor, input, 1, Flush::Sync, 64)
        });
        assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
    }
}

/// Level 0 with a 512-byte window: a piece larger than the window replaces the history, and the
/// smaller pieces after it, each copied straight to the output by its sync flush, slide the window
/// again and again.
#[test]
fn stored_pieces_slide_the_window_match_zlib_ng() {
    let input = mixed_input();
    let options = CompressorOptions {
        format: Format::Gzip,
        level: 0,
        window_bits: 9,
        ..CompressorOptions::default()
    };
    let compressed = same_compression(options, |compressor| {
        let mut output = compress_with(compressor, &input[..2000], Flush::Sync, 1 << 16);
        output.extend(in_pieces(
            compressor,
            &input[2000..],
            300,
            Flush::Sync,
            1 << 16,
        ));
        output
    });
    assert_eq!(decompress(&compressed, Format::Gzip, 9).unwrap(), input);
}

/// A partial flush with no input after a block flush still writes the empty fixed block that
/// aligns the stream, as zlib-ng does.
#[test]
fn partial_flush_after_block_flush_matches_zlib_ng() {
    let input = &LCET10[..3000];
    let options = CompressorOptions::default();
    let compressed = same_compression(options, |compressor| {
        let mut output = compress_with(compressor, input, Flush::Block, 1 << 16);
        output.extend(compress_with(compressor, &[], Flush::Partial, 1 << 16));
        output.extend(compress_with(compressor, &[], Flush::Finish, 1 << 16));
        output
    });
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
}

/// After a flush, there is nothing left for a lower-ranked flush with no input to do (a block
/// flush ranks below a partial one, then sync, then full): zlib-ng says so with `Z_BUF_ERROR`,
/// which zlib's callers read as done, and `Compressor` finishes the call having written nothing,
/// so a caller that loops until it finishes stops.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn lower_ranked_flush_after_a_flush_finishes() {
    let options = ng_hash(CompressorOptions::default());
    for (first, second) in [
        (Flush::Partial, Flush::Block),
        (Flush::Sync, Flush::Block),
        (Flush::Sync, Flush::Partial),
        (Flush::Full, Flush::Block),
        (Flush::Full, Flush::Partial),
        (Flush::Full, Flush::Sync),
    ] {
        let mut compressor = Compressor::new(options).unwrap();
        let mut ng = NgCompressor::new(&options).unwrap();
        let mut output = [0u8; 256];
        let progress = compressor
            .compress(b"hello hello", &mut output, first)
            .unwrap();
        assert!(progress.finished);
        assert!(Compress::compress(&mut ng, b"hello hello", &mut output, first).finished);

        let ng_progress = Compress::compress(&mut ng, &[], &mut output, second);
        assert!(ng_progress.finished);
        assert_eq!(ng_progress.written_size, 0);
        let progress = compressor.compress(&[], &mut output, second).unwrap();
        assert_eq!(progress.written_size, 0);
        assert!(progress.finished, "{first:?} then {second:?}: {progress:?}");
    }
}

/// A dictionary at least as large as the window's buffer, twice the window, replaces the history
/// with its tail: raw streams clear the hash table, zlib streams start with it empty.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn dictionary_larger_than_the_window_matches_zlib_ng() {
    let dictionary = &LCET10[10_000..13_000];
    let input = &LCET10[12_000..14_000];
    for format in [Format::Raw, Format::Zlib] {
        for window_bits in [9, 10] {
            let options = CompressorOptions {
                format,
                window_bits,
                ..CompressorOptions::default()
            };
            assert!(dictionary.len() >= 2 << window_bits);
            let compressed = same_compression(options, |compressor| {
                assert!(compressor.set_dictionary(dictionary));
                compress_with(compressor, input, Flush::Finish, 1 << 16)
            });

            // Only the last `1 << window_bits` bytes of the dictionary are the history.
            let history = &dictionary[dictionary.len() - (1 << window_bits)..];
            let mut decompressor = Decompressor::new(decompressor_options(&options)).unwrap();
            let mut ng = NgDecompressor::new(format, window_bits).unwrap();
            if format == Format::Raw {
                decompressor.set_dictionary(history).unwrap();
                assert!(support::Decompress::set_dictionary(&mut ng, history));
                assert_eq!(
                    decompress_with(&mut decompressor, &compressed, 1 << 16).unwrap(),
                    input
                );
                assert_eq!(
                    decompress_with(&mut ng, &compressed, 1 << 16).unwrap(),
                    input
                );
            } else {
                // The zlib header names the dictionary given, all of it.
                let expected = support::Failure::DictionaryNeeded(adler32(dictionary));
                let first = decompress_with(&mut decompressor, &compressed, 1 << 16);
                assert_eq!(first.failure, Some(expected.clone()));
                assert_eq!(
                    decompress_with(&mut ng, &compressed, 1 << 16).failure,
                    Some(expected)
                );
                // The header and the dictionary's Adler-32 were read. (zlib-ng returns
                // `Z_NEED_DICT` before it counts them in `total_in`.)
                assert_eq!(decompressor.total_read_size(), 6);
                decompressor.set_dictionary(dictionary).unwrap();
                assert!(support::Decompress::set_dictionary(&mut ng, dictionary));
                let rest = &compressed[6..];
                assert_eq!(
                    decompress_with(&mut decompressor, rest, 1 << 16).unwrap(),
                    input
                );
                assert_eq!(decompress_with(&mut ng, rest, 1 << 16).unwrap(), input);
            }
        }
    }
}

/// With a dictionary, the zlib header has four more bytes, the dictionary's Adler-32, and `bound`
/// counts them, as zlib-ng's `deflateBound` does.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn bound_counts_the_dictionary_id() {
    let options = ng_hash(CompressorOptions::default());
    let mut compressor = Compressor::new(options).unwrap();
    let mut ng = NgCompressor::new(&options).unwrap();
    let without: Vec<usize> = [0, 1, 1000, 1 << 20]
        .map(|size| compressor.bound(size))
        .to_vec();
    compressor.set_dictionary(b"a dictionary").unwrap();
    assert!(Compress::set_dictionary(&mut ng, b"a dictionary"));
    for (index, size) in [0, 1, 1000, 1 << 20].into_iter().enumerate() {
        assert_eq!(
            compressor.bound(size),
            ng.bound(size).unwrap() + 5,
            "{size}"
        );
        assert_eq!(compressor.bound(size), without[index] + 4, "{size}");
    }
    let input = &LCET10[..1000];
    let mut output = vec![0; compressor.bound(input.len())];
    let progress = compressor
        .compress(input, &mut output, Flush::Finish)
        .unwrap();
    assert!(progress.finished);
    assert!(progress.written_size <= compressor.bound(input.len()));
}

/// A call with no input and no flush has nothing to do, and a repeated flush with no input,
/// once done, has nothing more: both finish at once without writing, where zlib-ng returns
/// `Z_BUF_ERROR`.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn calls_with_nothing_to_do_finish_without_writing() {
    let options = ng_hash(CompressorOptions::default());
    for flush in [
        Flush::None,
        Flush::Partial,
        Flush::Sync,
        Flush::Full,
        Flush::Block,
    ] {
        let mut compressor = Compressor::new(options).unwrap();
        let mut ng = NgCompressor::new(&options).unwrap();
        let mut output = [0u8; 256];
        let mut ng_output = [0u8; 256];
        let progress = compressor
            .compress(b"hello hello", &mut output, flush)
            .unwrap();
        let ng_progress = ng.deflate(b"hello hello", &mut ng_output, flush);
        assert!(progress.finished);
        assert_eq!(
            output[..progress.written_size],
            ng_output[..ng_progress.written_size]
        );

        let progress = compressor.compress(&[], &mut output, flush).unwrap();
        let ng_progress = ng.deflate(&[], &mut ng_output, flush);
        assert_eq!(ng_progress.code, support::Code::BufError, "{flush:?}");
        assert_eq!(ng_progress.written_size, 0);
        assert_eq!(progress.written_size, 0, "{flush:?}");
        assert!(progress.finished, "{flush:?}");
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
