// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! HTTP's `Content-Encoding: deflate`, which servers send as zlib, as RFC 9110 says, or as raw
//! DEFLATE, and which clients read as either: `Format::detect_deflate_body`.

mod support;

use base_deflate::{
    Compressor, CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush,
    Format, Progress,
};
use support::{Decompress, Failure, NgDecompressor, STRATEGIES, ZLIB_NG_RUNS};

const BODY: &[u8] = include_bytes!("data/lcet10.txt");

/// The output of decompressing a whole stream in one call.
fn decompress(decompressor: &mut dyn Decompress, input: &[u8]) -> Result<Vec<u8>, Failure> {
    let mut output = vec![0; BODY.len() + 1];
    let Progress {
        written_size,
        finished,
        ..
    } = decompressor.decompress(input, &mut output)?;
    assert!(finished, "the stream is complete");
    output.truncate(written_size);
    Ok(output)
}

fn ours(format: Format) -> Decompressor {
    Decompressor::new(DecompressorOptions {
        format,
        ..DecompressorOptions::default()
    })
    .unwrap()
}

/// What servers send: zlib and raw DEFLATE, from every level, strategy and window.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn deflate_bodies_are_read_as_what_they_are() {
    let body = &BODY[..20_000];
    for format in [Format::Zlib, Format::Raw] {
        let window_bits = if format == Format::Zlib { 8 } else { 9 };
        for window_bits in window_bits..=15 {
            for level in 0..=9 {
                for strategy in STRATEGIES {
                    let options = CompressorOptions {
                        format,
                        level,
                        window_bits,
                        strategy,
                        ..CompressorOptions::default()
                    };
                    let mut compressor = Compressor::new(options).unwrap();
                    let mut compressed = vec![0; compressor.bound(body.len())];
                    let progress = compressor
                        .compress(body, &mut compressed, Flush::Finish)
                        .unwrap();
                    compressed.truncate(progress.written_size);

                    let detected = Format::detect_deflate_body([compressed[0], compressed[1]]);
                    assert_eq!(detected, format, "{options:?}");
                    assert_eq!(
                        decompress(&mut ours(detected), &compressed).unwrap(),
                        body,
                        "{options:?}"
                    );
                }
            }
        }
    }
}

/// Every two bytes are taken as a zlib header exactly when a zlib decompressor reads them as one
/// that asks for no dictionary, as clients first try: here, ahead of an empty final block and
/// the Adler-32 of nothing, which finish a zlib stream.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn zlib_headers_are_those_zlib_decompressors_read() {
    let mut zlib_count = 0;
    for prefix in 0..=u16::MAX {
        let [first, second] = prefix.to_be_bytes();
        let stream = [first, second, 0x03, 0x00, 0, 0, 0, 1];
        let detected = Format::detect_deflate_body([first, second]);
        let mut output = [0; 1];
        let zlib = matches!(
            ours(Format::Zlib).decompress(&stream, &mut output),
            Ok(Progress { finished: true, .. })
        );
        assert_eq!(detected == Format::Zlib, zlib, "{prefix:04x}");
        if ZLIB_NG_RUNS {
            let mut ng = NgDecompressor::new(Format::Zlib, 15).unwrap();
            let ng_zlib = matches!(
                ng.decompress(&stream, &mut output),
                Ok(Progress { finished: true, .. })
            );
            assert_eq!(ng_zlib, zlib, "{prefix:04x}");
        }
        zlib_count += usize::from(zlib);
    }
    // For each of the 8 windows, 4 flag bytes pass the check with the dictionary bit clear.
    assert_eq!(zlib_count, 8 * 4);
}

/// A raw stream that starts with a zlib header: a stored block whose padding bits are not zero,
/// which zlib never writes but RFC 1951 allows, holding `A`, and an empty final block. It is
/// detected as zlib, and as zlib it fails before writing anything; as raw it reads. Browsers and
/// curl recover by starting again as raw after such an early failure.
#[test]
fn a_raw_body_can_start_with_a_zlib_header() {
    let raw = [0x78, 0x01, 0x00, 0xfe, 0xff, b'A', 0x03, 0x00];
    assert_eq!(Format::detect_deflate_body([raw[0], raw[1]]), Format::Zlib);

    let mut output = [0; 8];
    let mut zlib = ours(Format::Zlib);
    assert_eq!(
        zlib.decompress(&raw, &mut output),
        Err(DecompressError::InvalidData {
            reason: "invalid stored block lengths"
        })
    );
    assert_eq!(zlib.total_written_size(), 0);
    assert_eq!(decompress(&mut ours(Format::Raw), &raw).unwrap(), b"A");

    if ZLIB_NG_RUNS {
        let mut ng = NgDecompressor::new(Format::Zlib, 15).unwrap();
        assert!(ng.decompress(&raw, &mut output).is_err());
        let mut ng = NgDecompressor::new(Format::Raw, 15).unwrap();
        assert_eq!(decompress(&mut ng, &raw).unwrap(), b"A");
    }
}
