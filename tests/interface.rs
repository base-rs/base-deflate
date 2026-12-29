// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The interface's own behaviour: errors, their messages, `Debug`, options and edge cases of the
//! calls, apart from the engine's compression and decompression.

use base_deflate::{
    CompressError, Compressor, CompressorOptions, DecompressError, Decompressor,
    DecompressorOptions, Flush, Format, OptionsError, Progress,
};

#[test]
fn errors_say_what_is_wrong() {
    let cases: [(&dyn core::error::Error, &str); 10] = [
        (&OptionsError::Level, "the level must be 0 to 9"),
        (
            &OptionsError::WindowBits,
            "the window bits must be 8 to 15, and a raw or gzip compressor's 9 to 15",
        ),
        (
            &OptionsError::MemoryLevel,
            "the memory level must be 1 to 9",
        ),
        (&OptionsError::HashBits, "the hash bits must be 8 to 16"),
        (&CompressError::Finished, "the stream has finished"),
        (&CompressError::Dictionary, "a dictionary can't be set now"),
        (
            &DecompressError::InvalidData {
                reason: "invalid block type",
            },
            "invalid data: invalid block type",
        ),
        (
            &DecompressError::DictionaryNeeded {
                dictionary_id: 0x0620_0221,
            },
            "the stream needs the dictionary 0x06200221",
        ),
        (&DecompressError::Dictionary, "the dictionary can't be used"),
        (
            &DecompressError::Poisoned,
            "an earlier call panicked, and the decompressor needs a reset",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
        assert!(error.source().is_none());
    }
}

#[test]
fn options_are_checked() {
    let compressor = |options: CompressorOptions| Compressor::new(options).map(|_| ()).unwrap_err();
    let defaults = CompressorOptions::default();
    assert_eq!(
        compressor(CompressorOptions {
            level: 10,
            ..defaults
        }),
        OptionsError::Level
    );
    for window_bits in [7, 16] {
        assert_eq!(
            compressor(CompressorOptions {
                window_bits,
                ..defaults
            }),
            OptionsError::WindowBits
        );
    }
    for format in [Format::Raw, Format::Gzip] {
        assert_eq!(
            compressor(CompressorOptions {
                format,
                window_bits: 8,
                ..defaults
            }),
            OptionsError::WindowBits
        );
    }
    for memory_level in [0, 10] {
        assert_eq!(
            compressor(CompressorOptions {
                memory_level,
                ..defaults
            }),
            OptionsError::MemoryLevel
        );
    }
    for hash_bits in [7, 17] {
        assert_eq!(
            compressor(CompressorOptions {
                hash_bits: Some(hash_bits),
                ..defaults
            }),
            OptionsError::HashBits
        );
    }
    for window_bits in [7, 16] {
        let options = DecompressorOptions {
            window_bits,
            ..DecompressorOptions::default()
        };
        assert_eq!(
            Decompressor::new(options).map(|_| ()).unwrap_err(),
            OptionsError::WindowBits
        );
    }
}

#[test]
fn options_and_totals_are_reported() {
    let options = CompressorOptions {
        format: Format::Gzip,
        level: 1,
        ..CompressorOptions::default()
    };
    let mut compressor = Compressor::new(options).unwrap();
    assert_eq!(compressor.options(), &options);
    let mut compressed = [0; 64];
    let progress = compressor
        .compress(b"hello", &mut compressed, Flush::Finish)
        .unwrap();
    assert!(progress.finished);
    assert_eq!(
        format!("{compressor:?}"),
        format!(
            "Compressor {{ options: {options:?}, total_read_size: 5, total_written_size: {}, .. }}",
            progress.written_size
        )
    );

    let options = DecompressorOptions {
        format: Format::Gzip,
        ..DecompressorOptions::default()
    };
    let mut decompressor = Decompressor::new(options).unwrap();
    assert_eq!(decompressor.options(), &options);
    let mut output = [0; 8];
    let read_size = progress.written_size;
    let progress = decompressor
        .decompress(&compressed[..read_size], &mut output)
        .unwrap();
    assert_eq!(&output[..progress.written_size], b"hello");
    assert_eq!(
        format!("{decompressor:?}"),
        format!(
            "Decompressor {{ options: {options:?}, total_read_size: {read_size}, total_written_size: 5, .. }}"
        )
    );
}

#[test]
fn no_output_room_does_nothing() {
    let mut compressor = Compressor::new(CompressorOptions::default()).unwrap();
    let progress = compressor
        .compress(b"hello", &mut [], Flush::Finish)
        .unwrap();
    assert_eq!(progress, Progress::default());
    assert_eq!(compressor.total_read_size(), 0);

    // The stream is unchanged, so it still compresses as a new one does.
    let mut compressed = [0; 64];
    let progress = compressor
        .compress(b"hello", &mut compressed, Flush::Finish)
        .unwrap();
    assert!(progress.finished);
    let mut fresh = Compressor::new(CompressorOptions::default()).unwrap();
    let mut expected = [0; 64];
    let expected_progress = fresh
        .compress(b"hello", &mut expected, Flush::Finish)
        .unwrap();
    assert_eq!(progress, expected_progress);
    assert_eq!(compressed, expected);
}

#[test]
fn block_flush_ends_a_block_without_aligning() {
    // A block flush ends the block but, unlike a sync flush, adds no empty stored block, so the
    // output needn't end on a byte boundary and the rest of the stream follows in the same bits.
    let options = CompressorOptions {
        format: Format::Raw,
        ..CompressorOptions::default()
    };
    let mut compressor = Compressor::new(options).unwrap();
    let mut compressed = vec![0; 256];
    let mut written_size = 0;
    for (input, flush) in [(&b"hello, "[..], Flush::Block), (b"world", Flush::Finish)] {
        let progress = compressor
            .compress(input, &mut compressed[written_size..], flush)
            .unwrap();
        assert!(progress.finished);
        written_size += progress.written_size;
    }
    assert!(!compressed[..written_size].ends_with(&[0, 0, 0xff, 0xff]));

    let mut decompressor = Decompressor::new(DecompressorOptions {
        format: Format::Raw,
        ..DecompressorOptions::default()
    })
    .unwrap();
    let mut output = [0; 32];
    let progress = decompressor
        .decompress(&compressed[..written_size], &mut output)
        .unwrap();
    assert!(progress.finished);
    assert_eq!(&output[..progress.written_size], b"hello, world");
}

#[test]
fn a_wrong_dictionary_is_refused() {
    let options = CompressorOptions {
        format: Format::Zlib,
        ..CompressorOptions::default()
    };
    let mut compressor = Compressor::new(options).unwrap();
    compressor.set_dictionary(b"hello").unwrap();
    let mut compressed = [0; 64];
    let progress = compressor
        .compress(b"hello, hello", &mut compressed, Flush::Finish)
        .unwrap();
    let compressed = &compressed[..progress.written_size];

    let mut decompressor = Decompressor::new(DecompressorOptions::default()).unwrap();
    let mut output = [0; 32];
    let error = decompressor
        .decompress(compressed, &mut output)
        .unwrap_err();
    let DecompressError::DictionaryNeeded { dictionary_id } = error else {
        panic!("{error:?}");
    };
    assert_eq!(dictionary_id, 0x062c_0215);
    assert_eq!(
        decompressor.set_dictionary(b"jello"),
        Err(DecompressError::Dictionary)
    );
    decompressor.set_dictionary(b"hello").unwrap();
}

/// Input longer than the engine takes in one call is read in parts, and the call that can't read
/// it all doesn't flush.
#[test]
#[cfg(target_pointer_width = "64")]
#[cfg_attr(miri, ignore = "allocates 4 GiB")]
fn input_beyond_u32_is_read_in_parts() {
    // Zeroed memory is mapped lazily, so only the pages the compressor reads are touched.
    let input = vec![0u8; (1 << 32) + 1];
    let mut compressor = Compressor::new(CompressorOptions {
        format: Format::Raw,
        level: 1,
        ..CompressorOptions::default()
    })
    .unwrap();
    let mut compressed = [0; 64];
    let progress = compressor
        .compress(&input, &mut compressed, Flush::Finish)
        .unwrap();
    assert!(!progress.finished);
    assert!(progress.read_size < input.len());
}
