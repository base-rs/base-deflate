// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Compresses arbitrary messages, each in arbitrary pieces, with every way a message can end and
//! with and without context takeover, then decompresses them from arbitrary fragments into
//! arbitrary output sizes under an arbitrary size limit, and checks that zlib-ng reads the same
//! messages. Arbitrary bytes are also decompressed as a message, which must fail cleanly or
//! succeed within the limit, and give the same result from arbitrary fragments into arbitrary
//! rooms, empty ones included, as from one fragment into ample room.

#![no_main]

mod common;

use arbitrary::Arbitrary;
use base_deflate::{
    CompressError, DecompressError, DecompressorOptions, Format, MessageCompressor,
    MessageDecompressor, MessageEnd, Messages, Tail,
};
use libfuzzer_sys::fuzz_target;

#[derive(Debug, Clone, Copy, Arbitrary)]
enum End {
    Omit,
    Keep,
    Finish,
}

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    options: common::Options,
    end: End,
    context_takeover: bool,
    size_limit: Option<u16>,
    messages: Vec<&'a [u8]>,
    piece_sizes: Vec<u16>,
    fragment_sizes: Vec<u16>,
    output_sizes: Vec<u16>,
    junk: &'a [u8],
}

const TAIL: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

/// Output of arbitrary bytes beyond this is compared only as far as both reads got.
const JUNK_OUTPUT_SIZE_LIMIT: usize = 1 << 16;

/// Decompresses one message from `fragments` into outputs of the sizes `outputs` gives.
fn decompress_message(
    decompressor: &mut MessageDecompressor,
    fragments: &[&[u8]],
    outputs: &mut impl Iterator<Item = usize>,
) -> Result<Vec<u8>, DecompressError> {
    let mut output = Vec::new();
    loop {
        let size = outputs.next().unwrap();
        let start = output.len();
        output.resize(start + size, 0);
        let progress = decompressor.decompress_message(fragments, &mut output[start..])?;
        assert!(progress.written_size <= size);
        output.truncate(start + progress.written_size);
        if progress.finished {
            return Ok(output);
        }
        // An unfinished call has filled its output.
        assert_eq!(progress.written_size, size);
    }
}

fn ng_window_bits(format: Format, window_bits: u8) -> i32 {
    let window_bits = i32::from(window_bits);
    match format {
        Format::Raw => -window_bits,
        Format::Zlib => window_bits,
        Format::Gzip => window_bits + 16,
    }
}

fuzz_target!(|input: Input| {
    let mut options = input.options.compressor();
    let end = match input.end {
        End::Omit => {
            options.format = Format::Raw;
            MessageEnd::SyncFlush(Tail::Omit)
        }
        End::Keep => MessageEnd::SyncFlush(Tail::Keep),
        End::Finish => MessageEnd::Finish,
    };
    let messages = Messages {
        end,
        context_takeover: input.context_takeover && end != MessageEnd::Finish,
    };
    let size_limit = input.size_limit.map(u64::from);
    let decompressor_options = DecompressorOptions {
        format: options.format,
        window_bits: options.window_bits,
        size_limit,
    };
    let mut compressor = MessageCompressor::new(options, messages).unwrap();
    let mut decompressor = MessageDecompressor::new(decompressor_options, messages).unwrap();
    let window_bits = ng_window_bits(options.format, options.window_bits);
    let mut ng = common::NgInflater::new(window_bits);
    let mut outputs = common::output_sizes(&input.output_sizes);

    for message in &input.messages {
        let pieces: Vec<&[u8]> =
            common::pieces(&input.piece_sizes, message.len()).map(|range| &message[range]).collect();

        // A byte short of the bound is refused before anything is read; the bound is enough.
        let bound = compressor.bound(message.len());
        let mut payload = vec![0; bound];
        if bound > 0 {
            assert_eq!(
                compressor.compress_message(&pieces, &mut payload[..bound - 1]),
                Err(CompressError::OutputTooSmall { needed_size: bound })
            );
        }
        let size = compressor.compress_message(&pieces, &mut payload).unwrap();
        payload.truncate(size);
        if end == MessageEnd::SyncFlush(Tail::Omit) {
            assert!(!payload.ends_with(&TAIL) || payload.len() == 5, "{payload:x?}");
        }

        let fragments: Vec<&[u8]> =
            common::pieces(&input.fragment_sizes, payload.len()).map(|range| &payload[range]).collect();
        match decompress_message(&mut decompressor, &fragments, &mut outputs) {
            Ok(output) => {
                assert!(size_limit.is_none_or(|limit| output.len() as u64 <= limit));
                assert_eq!(&output, message);
            }
            Err(error) => {
                // Only the limit refuses a message the compressor wrote, and the error stays
                // until a reset, which starts both ends afresh.
                assert_eq!(error, DecompressError::SizeLimit);
                assert!(message.len() as u64 > size_limit.unwrap());
                assert_eq!(decompressor.decompress_message([&payload], &mut [0; 16]), Err(error));
                decompressor.reset();
                compressor.reset();
                ng = common::NgInflater::new(window_bits);
                continue;
            }
        }

        // zlib-ng reads the message, given an omitted tail, from a fresh decompressor when the
        // message refers to none before it.
        if !messages.context_takeover {
            ng = common::NgInflater::new(window_bits);
        }
        let whole = match end {
            MessageEnd::SyncFlush(Tail::Omit) => [&payload[..], &TAIL].concat(),
            _ => payload.clone(),
        };
        let mut output = vec![0; message.len() + 1];
        let progress = ng.inflate(&whole, &mut output);
        assert_eq!(progress.read_size, whole.len(), "zlib-ng: {}", progress.message);
        assert_eq!(&output[..progress.written_size], *message, "zlib-ng: {}", progress.message);
        let expected = match end {
            MessageEnd::Finish => libz_sys::Z_STREAM_END,
            // zlib-ng reports a buffer error when a call has nothing to write and nothing to read.
            _ if message.is_empty() && progress.code == libz_sys::Z_BUF_ERROR => libz_sys::Z_BUF_ERROR,
            _ => libz_sys::Z_OK,
        };
        assert_eq!(progress.code, expected, "zlib-ng: {}", progress.message);
    }

    // Arbitrary bytes, as a message from a peer: an error, or output within the limit, read alike
    // from any fragments into any rooms, empty ones included, as from one fragment into ample
    // room.
    let fragments: Vec<&[u8]> = common::pieces_with_empty(&input.fragment_sizes, input.junk.len())
        .into_iter()
        .map(|range| &input.junk[range])
        .collect();
    let mut decompressor = MessageDecompressor::new(decompressor_options, messages).unwrap();
    let mut rooms = common::rooms(&input.output_sizes);
    let split = common::read_message(&mut decompressor, &fragments, &mut rooms, JUNK_OUTPUT_SIZE_LIMIT);
    if let common::Outcome::Finished(output) | common::Outcome::Large(output) = &split {
        assert!(size_limit.is_none_or(|limit| output.len() as u64 <= limit));
    }
    let read_whole = |rooms: &mut dyn Iterator<Item = usize>, output_size_limit: usize| {
        let mut decompressor = MessageDecompressor::new(decompressor_options, messages).unwrap();
        common::read_message(&mut decompressor, &[input.junk], rooms, output_size_limit)
    };
    let mut whole = read_whole(&mut common::rooms(&[]), JUNK_OUTPUT_SIZE_LIMIT + common::WHOLE_EXTRA_SIZE);
    // A failing call reports nothing of what it wrote, so after an error the input is read again
    // into rooms of a byte, which leave at most a byte unreported, to say where the error came: as
    // far as the failing call could have written, and no further.
    if let common::Outcome::Error { output, unreported_size_limit, .. } = &whole {
        let fine = read_whole(&mut core::iter::repeat(1), output.len() + unreported_size_limit);
        assert!(whole.agrees(&fine), "whole {whole:x?}\nfine {fine:x?}");
        whole = fine;
    }
    assert!(
        split.agrees(&whole),
        "{fragments:x?}\nsplit {split:x?}\nwhole {whole:x?}"
    );
});
