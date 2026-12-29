// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Decompresses arbitrary input in arbitrary pieces, and checks every call against zlib-ng's,
//! made with the same pieces.

#![no_main]

mod common;

use arbitrary::Arbitrary;
use base_deflate::{DecompressError, Decompressor, Format};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    options: common::Options,
    data: &'a [u8],
    input_sizes: Vec<u16>,
    output_sizes: Vec<u16>,
}

/// Output beyond this is not compared, to keep each run fast.
const OUTPUT_SIZE_LIMIT: usize = 1 << 20;

fuzz_target!(|input: Input| {
    let options = input.options.decompressor();
    let mut decompressor = Decompressor::new(options).unwrap();
    let window_bits = i32::from(options.window_bits);
    let mut ng = common::NgInflater::new(match options.format {
        Format::Raw => -window_bits,
        Format::Zlib => window_bits,
        Format::Gzip => window_bits + 16,
    });
    let mut room = vec![0; 1 << 16];
    let mut ng_room = vec![0; 1 << 16];
    let mut outputs = common::output_sizes(&input.output_sizes);
    let mut written_size = 0;
    for range in common::pieces(&input.input_sizes, input.data.len()) {
        let mut piece = &input.data[range];
        loop {
            let size = outputs.next().unwrap().min(room.len());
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
