// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Compresses arbitrary data in arbitrary pieces with arbitrary flushes and output sizes, then
//! decompresses it in arbitrary pieces, with base-deflate and with zlib-ng.

#![no_main]

mod common;

use arbitrary::Arbitrary;
use base_deflate::{Compressor, Decompressor, Flush};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    options: common::Options,
    data: &'a [u8],
    input_sizes: Vec<u16>,
    output_sizes: Vec<u16>,
    flushes: Vec<common::FuzzFlush>,
}

fuzz_target!(|input: Input| {
    let mut compressor = Compressor::new(input.options.compressor()).unwrap();
    let mut compressed = Vec::new();
    let mut outputs = common::output_sizes(&input.output_sizes);
    let mut room = vec![0; 1 << 16];
    let pieces: Vec<_> = common::pieces(&input.input_sizes, input.data.len()).collect();
    let count = pieces.len();
    for (index, range) in pieces.into_iter().chain((count == 0).then_some(0..0)).enumerate() {
        let flush = if index + 1 >= count {
            Flush::Finish
        } else {
            input.flushes.get(index).map_or(Flush::None, |&flush| flush.into())
        };
        let mut piece = &input.data[range];
        loop {
            let size = outputs.next().unwrap().min(room.len());
            let progress = compressor.compress(piece, &mut room[..size], flush).unwrap();
            assert!(progress.read_size <= piece.len() && progress.written_size <= size);
            piece = &piece[progress.read_size..];
            compressed.extend_from_slice(&room[..progress.written_size]);
            if progress.finished {
                break;
            }
        }
    }
    assert_eq!(compressor.total_read_size(), input.data.len() as u64);
    assert_eq!(compressor.total_written_size(), compressed.len() as u64);

    let mut decompressor = Decompressor::new(input.options.decompressor()).unwrap();
    let mut decompressed = Vec::new();
    let mut rest = &compressed[..];
    let mut outputs = common::output_sizes(&input.output_sizes);
    loop {
        let size = outputs.next().unwrap().min(room.len());
        let progress = decompressor.decompress(rest, &mut room[..size]).unwrap();
        rest = &rest[progress.read_size..];
        decompressed.extend_from_slice(&room[..progress.written_size]);
        if progress.finished {
            break;
        }
        assert!(progress.read_size + progress.written_size > 0 || size == 0);
    }
    assert!(rest.is_empty(), "{compressed:x?} {rest:x?}");
    assert_eq!(decompressed, input.data);

    // zlib-ng reads it too.
    let window_bits = i32::from(input.options.decompressor().window_bits);
    let window_bits = match input.options.compressor().format {
        base_deflate::Format::Raw => -window_bits,
        base_deflate::Format::Zlib => window_bits,
        base_deflate::Format::Gzip => window_bits + 16,
    };
    let ng = common::ng_decompress(&compressed, window_bits, input.data.len() + 1);
    assert_eq!(ng.code, libz_sys::Z_STREAM_END, "zlib-ng: {}", ng.message);
    assert_eq!(ng.output, input.data);
});
