//! Decompresses arbitrary input in arbitrary pieces, and checks the result against zlib-ng's.

#![no_main]

mod common;

use arbitrary::Arbitrary;
use base_deflate::Decompressor;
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
    let mut output = Vec::new();
    let mut room = vec![0; 1 << 16];
    let mut outputs = common::pieces(&input.output_sizes, usize::MAX).map(|range| range.len());
    let mut result = Ok(false);
    'pieces: for range in common::pieces(&input.input_sizes, input.data.len()) {
        let mut piece = &input.data[range];
        loop {
            let size = outputs.next().unwrap().min(room.len());
            match decompressor.decompress(piece, &mut room[..size]) {
                Ok(progress) => {
                    assert!(progress.read_size <= piece.len() && progress.written_size <= size);
                    piece = &piece[progress.read_size..];
                    output.extend_from_slice(&room[..progress.written_size]);
                    if progress.finished {
                        result = Ok(true);
                        // What follows is another gzip member or an error, which the next
                        // call says.
                        if piece.is_empty() {
                            continue 'pieces;
                        }
                    } else if progress.read_size == 0 && progress.written_size < size {
                        result = Ok(false);
                        continue 'pieces;
                    }
                }
                Err(error) => {
                    result = Err(error);
                    break 'pieces;
                }
            }
            if output.len() > OUTPUT_SIZE_LIMIT {
                return;
            }
        }
    }

    // zlib-ng, in one call. It checks checksums, which base-deflate doesn't under `cfg(fuzzing)`,
    // and reads only one gzip member.
    let window_bits = i32::from(options.window_bits);
    let window_bits = match options.format {
        base_deflate::Format::Raw => -window_bits,
        base_deflate::Format::Zlib => window_bits,
        base_deflate::Format::Gzip => window_bits + 16,
    };
    let (code, ng_output, ng_read_size, message) = ng_decompress(input.data, window_bits);
    match code {
        libz_sys::Z_STREAM_END => {
            // A complete stream: base-deflate wrote the same, unless it went on to a further
            // gzip member or refused what followed.
            assert!(output.starts_with(&ng_output), "{result:?}");
            if ng_read_size == input.data.len() {
                assert_eq!(result, Ok(true));
                assert_eq!(output, ng_output);
            }
        }
        libz_sys::Z_DATA_ERROR if message.contains("incorrect data check") || message.contains("incorrect length check") => {}
        libz_sys::Z_DATA_ERROR => {
            assert!(result.is_err(), "zlib-ng: {message}, base-deflate: {result:?}");
        }
        libz_sys::Z_NEED_DICT => {
            assert!(
                matches!(result, Err(base_deflate::DecompressError::DictionaryNeeded { .. })),
                "{result:?}"
            );
        }
        _ => {
            // Truncated input: base-deflate wrote the same, and has not finished.
            if ng_output.len() <= OUTPUT_SIZE_LIMIT {
                assert_eq!(result, Ok(false));
                assert_eq!(output, ng_output);
            }
        }
    }
});

fn ng_decompress(input: &[u8], window_bits: i32) -> (i32, Vec<u8>, usize, String) {
    let mut output = vec![0u8; OUTPUT_SIZE_LIMIT + 1];
    // SAFETY: an all-zero `z_stream` is how zlib expects an uninitialized stream, with no
    // allocator functions.
    let mut stream: libz_sys::z_stream = unsafe { core::mem::zeroed() };
    // SAFETY: `stream` is zeroed, and the version and size are libz-sys's own.
    let code = unsafe {
        libz_sys::inflateInit2_(
            &mut stream,
            window_bits,
            libz_sys::zlibVersion(),
            core::mem::size_of::<libz_sys::z_stream>() as i32,
        )
    };
    assert_eq!(code, libz_sys::Z_OK);
    stream.next_in = input.as_ptr().cast_mut();
    stream.avail_in = input.len() as u32;
    stream.next_out = output.as_mut_ptr();
    stream.avail_out = output.len() as u32;
    // SAFETY: the stream was initialized above, and its pointers cover `input` and `output`.
    let code = unsafe { libz_sys::inflate(&mut stream, libz_sys::Z_FINISH) };
    let message = if stream.msg.is_null() {
        String::new()
    } else {
        // SAFETY: zlib-ng's messages are static, nul-terminated strings.
        unsafe { core::ffi::CStr::from_ptr(stream.msg) }.to_string_lossy().into_owned()
    };
    output.truncate(stream.total_out as usize);
    let read_size = stream.total_in as usize;
    // SAFETY: the stream was initialized above and is not used again.
    unsafe { libz_sys::inflateEnd(&mut stream) };
    (code, output, read_size, message)
}
