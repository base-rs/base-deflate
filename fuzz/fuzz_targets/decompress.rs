// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Decompresses arbitrary input in arbitrary pieces, and checks every call against zlib-ng's,
//! made with the same pieces. Also checks that, under an arbitrary size limit, arbitrary pieces
//! and rooms, empty ones included, give the same result as the input whole into ample room.

#![no_main]

mod common;

use arbitrary::Arbitrary;
use base_deflate::{DecompressError, Decompressor, DecompressorOptions, Format};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    options: common::Options,
    data: &'a [u8],
    input_sizes: Vec<u16>,
    output_sizes: Vec<u16>,
    size_limit: Option<u16>,
}

/// Output beyond this is not compared, to keep each run fast.
const OUTPUT_SIZE_LIMIT: usize = 1 << 20;

/// Output beyond this is compared only as far as both reads got, when a split read is compared
/// with a whole one.
const SPLIT_OUTPUT_SIZE_LIMIT: usize = 1 << 16;

/// Checks that zlib-ng, reading `data` into rooms of a byte, so that no distance reaches into a
/// call's output, refuses a distance as too far back after `written_size` bytes, or reads all of
/// `data` there and waits for more, where the input ends in the distance's extra bits, which
/// base-deflate needn't read to refuse it.
fn check_too_far_back(window_bits: i32, data: &[u8], written_size: usize) {
    let mut ng = common::NgInflater::new(window_bits);
    let mut rest = data;
    let mut ng_written_size = 0;
    loop {
        let progress = ng.inflate(rest, &mut [0]);
        rest = &rest[progress.read_size..];
        ng_written_size += progress.written_size;
        assert!(ng_written_size <= written_size, "zlib-ng wrote past {written_size}: {progress:?}");
        match progress.code {
            libz_sys::Z_OK if progress.read_size > 0 || progress.written_size > 0 => {}
            libz_sys::Z_DATA_ERROR => {
                assert_eq!(progress.message, "invalid distance too far back");
                break;
            }
            // zlib-ng reports a buffer error when it can go no further, here for want of input.
            _ => {
                assert_eq!(progress.code, libz_sys::Z_BUF_ERROR, "{progress:?}");
                assert!(rest.is_empty(), "zlib-ng stopped with input left: {progress:?}");
                break;
            }
        }
    }
    assert_eq!(ng_written_size, written_size);
}

fuzz_target!(|input: Input| {
    let options = input.options.decompressor();

    let limited = DecompressorOptions {
        size_limit: input.size_limit.map(u64::from),
        ..options
    };
    let chunks: Vec<&[u8]> = common::pieces_with_empty(&input.input_sizes, input.data.len())
        .into_iter()
        .map(|range| &input.data[range])
        .collect();
    let split = common::read_stream(
        &mut Decompressor::new(limited).unwrap(),
        &chunks,
        &mut common::rooms(&input.output_sizes),
        SPLIT_OUTPUT_SIZE_LIMIT,
    );
    let whole = common::read_stream(
        &mut Decompressor::new(limited).unwrap(),
        &[input.data],
        &mut common::rooms(&[]),
        SPLIT_OUTPUT_SIZE_LIMIT + common::WHOLE_EXTRA_SIZE,
    );
    assert!(
        split.agrees(&whole),
        "{limited:?} {chunks:x?}\nsplit {split:x?}\nwhole {whole:x?}"
    );

    let mut decompressor = Decompressor::new(options).unwrap();
    let window_bits = i32::from(options.window_bits);
    let ng_window_bits = match options.format {
        Format::Raw => -window_bits,
        Format::Zlib => window_bits,
        Format::Gzip => window_bits + 16,
    };
    let mut ng = common::NgInflater::new(ng_window_bits);
    let mut room = vec![0; 1 << 16];
    let mut ng_room = vec![0; 1 << 16];
    let mut outputs = common::output_sizes(&input.output_sizes);
    let mut written_size = 0;
    for range in common::pieces(&input.input_sizes, input.data.len()) {
        let mut piece = &input.data[range];
        loop {
            let size = outputs.next().unwrap().min(room.len());
            let before_size = decompressor.total_written_size();
            let result = decompressor.decompress(piece, &mut room[..size]);
            let expected = ng.inflate(piece, &mut ng_room[..size]);
            match (result, expected.code) {
                (Ok(progress), libz_sys::Z_OK | libz_sys::Z_BUF_ERROR | libz_sys::Z_STREAM_END) => {
                    assert_eq!(progress.read_size, expected.read_size, "{expected:?}");
                    assert_eq!(progress.written_size, expected.written_size, "{expected:?}");
                    assert_eq!(room[..progress.written_size], ng_room[..progress.written_size]);
                    assert_eq!(progress.finished, expected.code == libz_sys::Z_STREAM_END, "{expected:?}");
                    piece = &piece[progress.read_size..];
                    written_size += progress.written_size;
                    if progress.finished {
                        // zlib-ng reads one gzip member, and base-deflate goes on to the next,
                        // so they are compared up to the end of the first.
                        return;
                    }
                    if progress.read_size == 0 && progress.written_size < size {
                        break;
                    }
                }
                // base-deflate doesn't check checksums under `cfg(fuzzing)`.
                (_, libz_sys::Z_DATA_ERROR) if expected.message.contains("incorrect data check") => return,
                // The one difference: RFC 1951 §3.2 forbids a distance that goes back further than
                // the window, and base-deflate refuses one wherever it is, while zlib-ng refuses
                // it only if the bytes are no longer in the call's output. The two agree until
                // then, and zlib-ng refuses it too when each call has a byte of room. A distance
                // can't go back further than 32 KiB, so with a window of 15 bits they agree.
                (Err(DecompressError::InvalidData { reason: "invalid distance too far back" }), _) if options.window_bits < 15 => {
                    let failed_size = common::failed_call_size(&decompressor, before_size, size);
                    assert!(expected.written_size >= failed_size, "{failed_size} {expected:?}");
                    assert_eq!(room[..failed_size], ng_room[..failed_size]);
                    check_too_far_back(ng_window_bits, input.data, written_size + failed_size);
                    return;
                }
                (Err(DecompressError::InvalidData { reason }), libz_sys::Z_DATA_ERROR) => {
                    assert_eq!(reason, expected.message);
                    return;
                }
                (Err(DecompressError::DictionaryNeeded { .. }), libz_sys::Z_NEED_DICT) => return,
                (result, _) => panic!("base-deflate: {result:?}, zlib-ng: {expected:?}"),
            }
            if written_size > OUTPUT_SIZE_LIMIT {
                return;
            }
        }
    }
});
