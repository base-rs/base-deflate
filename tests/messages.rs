// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The message types: round trips at every fragment and output split, each way a message can end,
//! context takeover, final blocks, size limits, bounds, errors and zlib-ng's view of the bytes.

mod support;

use base_deflate::{
    CompressError, Compressor, CompressorOptions, DecompressError, DecompressorOptions, Flush,
    Format, MessageCompressor, MessageDecompressor, MessageEnd, Messages, OptionsError, Strategy,
    Tail,
};
use support::{Code, NgCompressor, NgDecompressor};

const OMIT: MessageEnd = MessageEnd::SyncFlush(Tail::Omit);
const KEEP: MessageEnd = MessageEnd::SyncFlush(Tail::Keep);

/// Bytes that don't compress.
fn random(size: usize, mut state: u64) -> Vec<u8> {
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Messages of each kind: short, empty, repetitive, structured and incompressible, several of
/// which refer to earlier ones under context takeover.
fn corpus() -> Vec<Vec<u8>> {
    let json: Vec<u8> = (0..60)
        .flat_map(|index| {
            format!("{{\"id\":{index},\"name\":\"item {index}\",\"ok\":true}},").into_bytes()
        })
        .collect();
    vec![
        b"Hello, hello, hello!".to_vec(),
        Vec::new(),
        json.clone(),
        random(3000, 0x2545_f491_4f6c_dd1d),
        b"Hello again, hello again, hello!".to_vec(),
        json,
        vec![b'a'; 1000],
    ]
}

/// The formats and message ends to test, with and without context takeover where it applies.
fn framings() -> Vec<(Format, Messages)> {
    let mut framings = Vec::new();
    for context_takeover in [true, false] {
        framings.push((
            Format::Raw,
            Messages {
                end: OMIT,
                context_takeover,
            },
        ));
        for format in [Format::Raw, Format::Zlib, Format::Gzip] {
            framings.push((
                format,
                Messages {
                    end: KEEP,
                    context_takeover,
                },
            ));
        }
    }
    for format in [Format::Raw, Format::Zlib, Format::Gzip] {
        framings.push((
            format,
            Messages {
                end: MessageEnd::Finish,
                context_takeover: false,
            },
        ));
    }
    framings
}

fn compressor_options(format: Format) -> CompressorOptions {
    CompressorOptions {
        format,
        window_bits: 12,
        memory_level: 5,
        hash_bits: Some(14),
        ..CompressorOptions::default()
    }
}

fn decompressor_options(format: Format, size_limit: Option<u64>) -> DecompressorOptions {
    DecompressorOptions {
        format,
        window_bits: 12,
        size_limit,
    }
}

fn compress_all(format: Format, messages: Messages, corpus: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut compressor = MessageCompressor::new(compressor_options(format), messages).unwrap();
    corpus
        .iter()
        .map(|message| {
            let mut payload = vec![0; compressor.bound(message.len())];
            let size = compressor
                .compress_message([message], &mut payload)
                .unwrap();
            payload.truncate(size);
            payload
        })
        .collect()
}

/// Decompresses one message from `fragments`, growing the output `step` bytes at a time.
fn decompress_message(
    decompressor: &mut MessageDecompressor,
    fragments: &[&[u8]],
    step: usize,
) -> Result<Vec<u8>, DecompressError> {
    let mut output = Vec::new();
    let mut written_size = 0;
    loop {
        output.resize(written_size + step, 0);
        let progress = decompressor.decompress_message(fragments, &mut output[written_size..])?;
        written_size += progress.written_size;
        if progress.finished {
            output.truncate(written_size);
            return Ok(output);
        }
        // A message that isn't finished has filled its output.
        assert_eq!(progress.written_size, step);
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn round_trips_at_every_fragment_split() {
    let corpus = corpus();
    for (format, messages) in framings() {
        let payloads = compress_all(format, messages, &corpus);
        // Every split of each message into two fragments, with every message before it read whole,
        // so that context takeover follows the split message.
        for (index, payload) in payloads.iter().enumerate() {
            for split in 0..=payload.len() {
                let mut decompressor =
                    MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
                for (before, expected) in payloads[..index].iter().zip(&corpus) {
                    assert_eq!(
                        &decompress_message(&mut decompressor, &[before], 1 << 16).unwrap(),
                        expected
                    );
                }
                let (first, second) = payload.split_at(split);
                let output =
                    decompress_message(&mut decompressor, &[first, second], 1 << 16).unwrap();
                assert_eq!(
                    output, corpus[index],
                    "{format:?} {messages:?} message {index} split {split}"
                );
            }
        }
        // One-byte fragments throughout, and an empty fragment between each.
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        for (payload, expected) in payloads.iter().zip(&corpus) {
            let fragments: Vec<&[u8]> =
                payload.chunks(1).flat_map(|byte| [byte, &[][..]]).collect();
            assert_eq!(
                &decompress_message(&mut decompressor, &fragments, 1 << 16).unwrap(),
                expected
            );
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn round_trips_at_every_output_split() {
    let corpus = corpus();
    for (format, messages) in framings() {
        let payloads = compress_all(format, messages, &corpus);
        for step in [1, 2, 3, 7, 64, 1000] {
            let mut decompressor =
                MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
            for (payload, expected) in payloads.iter().zip(&corpus) {
                let fragments: Vec<&[u8]> = payload.chunks(5).collect();
                let output = decompress_message(&mut decompressor, &fragments, step).unwrap();
                assert_eq!(&output, expected, "{format:?} {messages:?} step {step}");
            }
        }
        // Output of exactly the message's size, which the decompressor can't tell is enough until
        // it is asked again.
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        for (payload, expected) in payloads.iter().zip(&corpus) {
            let mut output = vec![0; expected.len()];
            let mut progress = decompressor
                .decompress_message([payload], &mut output)
                .unwrap();
            assert_eq!(progress.written_size, expected.len());
            if !progress.finished {
                progress = decompressor.decompress_message([payload], &mut []).unwrap();
                assert_eq!(progress.written_size, 0);
            }
            assert!(progress.finished);
            assert_eq!(&output, expected);
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn messages_are_input_in_pieces() {
    let corpus = corpus();
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let whole = compress_all(Format::Raw, messages, &corpus);
    let mut compressor = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    for (message, expected) in corpus.iter().zip(&whole) {
        let pieces: Vec<&[u8]> = message.chunks(100).collect();
        let mut payload = vec![0; compressor.bound(message.len())];
        let size = compressor.compress_message(&pieces, &mut payload).unwrap();
        // A message in one piece compresses as it does whole; in more, to a message that may
        // differ in its bytes but not in what it decompresses to.
        if pieces.len() <= 1 {
            assert_eq!(&payload[..size], &expected[..]);
        }
        assert_eq!(
            &decompress_message(&mut decompressor, &[&payload[..size]], 1 << 16).unwrap(),
            message
        );
    }
    // No pieces at all is an empty message.
    let mut payload = [0; 8];
    let size = compressor
        .compress_message::<[&[u8]; 0]>([], &mut payload)
        .unwrap();
    assert_eq!(&payload[..size], [0x00]);
}

#[test]
fn an_empty_message_is_one_byte() {
    // An empty message compresses to the sync flush's empty stored block, with its tail omitted:
    // a single 0x00, as RFC 7692 §7.2.3.6 sends for an empty final fragment.
    for context_takeover in [true, false] {
        let messages = Messages {
            end: OMIT,
            context_takeover,
        };
        let mut compressor =
            MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
        for _ in 0..3 {
            let mut payload = [0xaa; 8];
            let size = compressor.compress_message([b""], &mut payload).unwrap();
            assert_eq!(&payload[..size], [0x00]);
            let progress = decompressor
                .decompress_message([&payload[..size]], &mut [])
                .unwrap();
            assert!(progress.finished);
            assert_eq!(progress.written_size, 0);
        }
        // An empty message kept whole is the whole sync flush.
        let mut compressor = MessageCompressor::new(
            compressor_options(Format::Raw),
            Messages {
                end: KEEP,
                context_takeover,
            },
        )
        .unwrap();
        let mut payload = vec![0; compressor.bound(0)];
        for _ in 0..2 {
            let size = compressor.compress_message([b""], &mut payload).unwrap();
            assert_eq!(&payload[..size], [0x00, 0x00, 0x00, 0xff, 0xff]);
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn context_takeover_refers_to_earlier_messages() {
    let message = b"The quick brown fox jumps over the lazy dog, again and again.";
    let sizes = |context_takeover| {
        compress_all(
            Format::Raw,
            Messages {
                end: OMIT,
                context_takeover,
            },
            &[message.to_vec(), message.to_vec()],
        )
        .iter()
        .map(Vec::len)
        .collect::<Vec<_>>()
    };
    let with = sizes(true);
    let without = sizes(false);
    // The second message is a reference to the first with context takeover, and compressed afresh
    // without it.
    assert!(with[1] < 10, "{with:?}");
    assert_eq!(without[0], without[1]);
    assert_eq!(with[0], without[0]);

    // Without context takeover, every message decompresses alone.
    let payloads = compress_all(
        Format::Raw,
        Messages {
            end: OMIT,
            context_takeover: false,
        },
        &corpus(),
    );
    for (payload, expected) in payloads.iter().zip(corpus()).rev() {
        let mut decompressor = MessageDecompressor::new(
            decompressor_options(Format::Raw, None),
            Messages {
                end: OMIT,
                context_takeover: false,
            },
        )
        .unwrap();
        assert_eq!(
            decompress_message(&mut decompressor, &[payload], 1 << 16).unwrap(),
            expected
        );
    }
}

#[test]
fn a_broadcast_resets_first() {
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let mut compressor = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    let message = b"Hello, hello, hello, hello!";
    let mut payload = vec![0; compressor.bound(message.len())];
    compressor
        .compress_message([message], &mut payload)
        .unwrap();
    let allocation_size = compressor.allocation_size();

    // After a reset, the next message refers to nothing before it, so a fresh decompressor reads
    // it, and the reset allocated nothing.
    compressor.reset();
    let size = compressor
        .compress_message([message], &mut payload)
        .unwrap();
    assert_eq!(compressor.allocation_size(), allocation_size);
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    assert_eq!(
        decompress_message(&mut decompressor, &[&payload[..size]], 64).unwrap(),
        message
    );
}

/// A stream that ends with a final block, raw, compressed by a stream compressor; with
/// `dictionary`, it may refer to the dictionary as context takeover would to earlier messages.
fn final_block_stream(message: &[u8], dictionary: &[u8]) -> Vec<u8> {
    let mut compressor = Compressor::new(compressor_options(Format::Raw)).unwrap();
    if !dictionary.is_empty() {
        compressor.set_dictionary(dictionary).unwrap();
    }
    let mut output = vec![0; compressor.bound(message.len())];
    let progress = compressor
        .compress(message, &mut output, Flush::Finish)
        .unwrap();
    assert!(progress.finished);
    output.truncate(progress.written_size);
    output
}

#[test]
fn final_blocks_keep_the_window() {
    // RFC 7692 §7.2.3.4: a sender may end a message with a final block, and may still refer to
    // it from the next message. The RFC's sender appends a 0x00, so that the tail completes an
    // empty stored block; this decompressor also takes the message without it, when the stream
    // ends without reading the tail.
    let first = b"Hello, hello, hello, final block!";
    let second = b"Hello, hello, hello, final block! Once more.";
    let payloads = [
        final_block_stream(first, b""),
        final_block_stream(second, first),
    ];
    // Every output split: when the final block's output doesn't fit, the decompressor must
    // write it out before it can tell that no tail follows. Miri tries a few.
    let steps: Vec<usize> = if cfg!(miri) {
        vec![1, 2, 7, 16, 64]
    } else {
        (1..=48).chain([64]).collect()
    };
    for &step in &steps {
        let messages = Messages {
            end: OMIT,
            context_takeover: true,
        };
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
        assert_eq!(
            decompress_message(&mut decompressor, &[&payloads[0]], step).unwrap(),
            first
        );
        // Split inside it too.
        let (a, b) = payloads[1].split_at(3);
        assert_eq!(
            decompress_message(&mut decompressor, &[a, b], step).unwrap(),
            second
        );
    }

    // A final block followed, within one message, by further blocks: a new stream at the next
    // byte, ended by a sync flush whose tail is omitted.
    let mut compressor = Compressor::new(compressor_options(Format::Raw)).unwrap();
    compressor.set_dictionary(first).unwrap();
    let mut rest = vec![0; 256];
    let progress = compressor
        .compress(b" And after it.", &mut rest, Flush::Sync)
        .unwrap();
    rest.truncate(progress.written_size);
    assert!(rest.ends_with(&[0x00, 0x00, 0xff, 0xff]));
    rest.truncate(rest.len() - 4);
    let message = [payloads[0].clone(), rest].concat();
    for messages in [
        Messages {
            end: OMIT,
            context_takeover: true,
        },
        Messages {
            end: OMIT,
            context_takeover: false,
        },
    ] {
        // Every output split, including those inside the first stream's last match, after which
        // the end of that stream may be decoded from bits already read.
        for step in 1..=48 {
            let mut decompressor =
                MessageDecompressor::new(decompressor_options(Format::Raw, None), messages)
                    .unwrap();
            assert_eq!(
                decompress_message(&mut decompressor, &[&message], step).unwrap(),
                [&first[..], b" And after it."].concat(),
                "{step}"
            );
        }
    }

    // A first stream whose end-of-block code, seven bits in a fixed block, lies in the bits left
    // of the byte that ended its last match: eight nine-bit literals put it there. A call that
    // finishes the match then ends the stream having read nothing, with the next stream to come.
    let first: Vec<u8> = (144..152).chain(*b"hello hello hello").collect();
    let mut compressor = Compressor::new(compressor_options(Format::Raw)).unwrap();
    compressor.set_dictionary(&first).unwrap();
    let mut rest = vec![0; 256];
    let progress = compressor
        .compress(b" And after it.", &mut rest, Flush::Sync)
        .unwrap();
    rest.truncate(progress.written_size - 4);
    let message = [final_block_stream(&first, b""), rest].concat();
    for step in 1..=first.len() + 16 {
        let mut decompressor = MessageDecompressor::new(
            decompressor_options(Format::Raw, None),
            Messages {
                end: OMIT,
                context_takeover: true,
            },
        )
        .unwrap();
        assert_eq!(
            decompress_message(&mut decompressor, &[&message], step).unwrap(),
            [&first[..], b" And after it."].concat(),
            "{step}"
        );
    }
}

#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn zlib_ng_reads_the_messages() {
    let corpus = corpus();
    for (format, messages) in framings() {
        let payloads = compress_all(format, messages, &corpus);
        let mut decompressor = NgDecompressor::new(format, 12).unwrap();
        for (payload, expected) in payloads.iter().zip(&corpus) {
            if messages.end == MessageEnd::Finish || !messages.context_takeover {
                decompressor.reset();
            }
            // zlib-ng sees the omitted tail only when it is given.
            let input = if messages.end == OMIT {
                assert!(!payload.ends_with(&[0x00, 0x00, 0xff, 0xff]) || payload.len() == 5);
                [&payload[..], &[0x00, 0x00, 0xff, 0xff]].concat()
            } else {
                payload.clone()
            };
            let mut output = vec![0; expected.len() + 1];
            let progress = decompressor.inflate(&input, &mut output);
            assert_eq!(progress.read_size, input.len(), "{format:?} {messages:?}");
            assert_eq!(
                &output[..progress.written_size],
                &expected[..],
                "{format:?} {messages:?}"
            );
            let code = if messages.end == MessageEnd::Finish {
                Code::StreamEnd
            } else {
                Code::Ok
            };
            if !(expected.is_empty() && messages.end != MessageEnd::Finish) {
                assert_eq!(progress.code, code, "{format:?} {messages:?}");
            }
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn messages_from_zlib_ng_decompress() {
    // zlib-ng's sync flushes, with the tail stripped as RFC 7692 says.
    let corpus = corpus();
    for context_takeover in [true, false] {
        let options = compressor_options(Format::Raw);
        let mut compressor = NgCompressor::new(&options).unwrap();
        let messages = Messages {
            end: OMIT,
            context_takeover,
        };
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
        // zlib, and so zlib-ng, writes nothing for a sync flush with no input after another, so
        // the empty message is left out.
        for message in corpus.iter().filter(|message| !message.is_empty()) {
            if !context_takeover {
                compressor.reset();
            }
            let mut payload = vec![0; message.len() * 2 + 64];
            let progress = compressor.deflate(message, &mut payload, Flush::Sync);
            assert_eq!(progress.read_size, message.len());
            payload.truncate(progress.written_size);
            assert!(payload.ends_with(&[0x00, 0x00, 0xff, 0xff]));
            payload.truncate(payload.len() - 4);
            let fragments: Vec<&[u8]> = payload.chunks(3).collect();
            assert_eq!(
                &decompress_message(&mut decompressor, &fragments, 100).unwrap(),
                message
            );
        }
    }
}

#[test]
fn certificates_compress_as_rfc_8879_says() {
    // TLS certificate compression: one zlib stream per certificate, and a decompressor bounded by
    // the declared uncompressed length.
    let certificate = [random(600, 7), b"CN=example.com, O=Example".repeat(20)].concat();
    let messages = Messages {
        end: MessageEnd::Finish,
        context_takeover: false,
    };
    let mut compressor = MessageCompressor::new(
        CompressorOptions {
            format: Format::Zlib,
            ..CompressorOptions::default()
        },
        messages,
    )
    .unwrap();
    let mut compressed = vec![0; compressor.bound(certificate.len())];
    let size = compressor
        .compress_message([&certificate], &mut compressed)
        .unwrap();
    compressed.truncate(size);
    let declared = certificate.len() as u64;
    for size_limit in [declared, declared - 1] {
        let mut decompressor = MessageDecompressor::new(
            DecompressorOptions {
                size_limit: Some(size_limit),
                ..DecompressorOptions::default()
            },
            messages,
        )
        .unwrap();
        let mut output = vec![0; certificate.len()];
        let result = decompressor.decompress_message([&compressed], &mut output);
        if size_limit == declared {
            let progress = result.unwrap();
            assert!(progress.finished);
            assert_eq!(output, certificate);
        } else {
            assert_eq!(result, Err(DecompressError::SizeLimit));
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn size_limits_stop_bombs() {
    // 32 MiB of zeros compresses to about 32 KiB.
    let bomb = vec![0u8; 32 << 20];
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let mut compressor = MessageCompressor::new(
        CompressorOptions {
            format: Format::Raw,
            ..CompressorOptions::default()
        },
        messages,
    )
    .unwrap();
    let mut payload = vec![0; compressor.bound(bomb.len())];
    let size = compressor.compress_message([&bomb], &mut payload).unwrap();
    payload.truncate(size);
    assert!(size < 64 << 10);

    let size_limit = 1 << 20;
    let options = DecompressorOptions {
        format: Format::Raw,
        size_limit: Some(size_limit),
        ..DecompressorOptions::default()
    };
    // Into one large output: nothing is written past the limit.
    let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
    let mut output = vec![0xaa; 2 << 20];
    assert_eq!(
        decompressor.decompress_message([&payload], &mut output),
        Err(DecompressError::SizeLimit)
    );
    assert!(output[..size_limit as usize].iter().all(|&byte| byte == 0));
    assert!(
        output[size_limit as usize..]
            .iter()
            .all(|&byte| byte == 0xaa)
    );
    // The error stays until a reset.
    assert_eq!(
        decompressor.decompress_message([b"\x00"], &mut output),
        Err(DecompressError::SizeLimit)
    );
    decompressor.reset();
    assert_eq!(
        decompress_message(&mut decompressor, &[b"\x00"], 1).unwrap(),
        b""
    );

    // Into output that grows: it grows to the limit and no further.
    let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
    assert_eq!(
        decompress_message(&mut decompressor, &[&payload], 4096),
        Err(DecompressError::SizeLimit)
    );

    // Messages of exactly the limit decompress, since the limit counts per message.
    let exact = vec![b'x'; size_limit as usize];
    compressor.reset();
    let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
    for _ in 0..3 {
        let mut payload = vec![0; compressor.bound(exact.len())];
        let size = compressor.compress_message([&exact], &mut payload).unwrap();
        assert_eq!(
            decompress_message(&mut decompressor, &[&payload[..size]], 1 << 16).unwrap(),
            exact
        );
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn stream_size_limits_count_the_stream() {
    let data = random(5000, 11);
    let mut compressor = Compressor::new(CompressorOptions::default()).unwrap();
    let mut compressed = vec![0; compressor.bound(data.len())];
    let progress = compressor
        .compress(&data, &mut compressed, Flush::Finish)
        .unwrap();
    compressed.truncate(progress.written_size);
    for (size_limit, step) in [(5000, 5000), (5000, 7), (4999, 5000), (4999, 7), (0, 1)] {
        let mut decompressor = base_deflate::Decompressor::new(DecompressorOptions {
            size_limit: Some(size_limit),
            ..DecompressorOptions::default()
        })
        .unwrap();
        let mut output = vec![0xaa; 6000];
        let mut written_size = 0;
        let mut input = &compressed[..];
        let result = loop {
            let end = (written_size + step).min(output.len());
            match decompressor.decompress(input, &mut output[written_size..end]) {
                Ok(progress) => {
                    input = &input[progress.read_size..];
                    written_size += progress.written_size;
                    if progress.finished {
                        break Ok(());
                    }
                }
                Err(error) => break Err(error),
            }
        };
        if size_limit == 5000 {
            assert_eq!(result, Ok(()));
            assert_eq!(&output[..written_size], data);
        } else {
            // The call that passes the limit writes up to it, and nothing beyond.
            assert_eq!(result, Err(DecompressError::SizeLimit));
            let size_limit = size_limit as usize;
            assert_eq!(&output[..size_limit], &data[..size_limit]);
            assert!(output[size_limit..].iter().all(|&byte| byte == 0xaa));
            assert_eq!(decompressor.total_written_size(), size_limit as u64);
            assert_eq!(
                decompressor.decompress(&[], &mut output),
                Err(DecompressError::SizeLimit)
            );
        }
    }
}

/// At the size limit, the count is the bytes in the output, though the decompressor decoded a byte
/// past the limit to find that the output passes it.
#[test]
fn size_limits_count_only_the_output() {
    let data = b"Hello, hello, hello";
    let mut compressor = Compressor::new(CompressorOptions::default()).unwrap();
    let mut compressed = vec![0; compressor.bound(data.len())];
    let progress = compressor
        .compress(data, &mut compressed, Flush::Finish)
        .unwrap();
    compressed.truncate(progress.written_size);
    // Into one room, and split, with the limit in the middle of a call's room or at its end.
    for (input_size, room) in [(compressed.len(), 64), (2, 1), (3, 3), (1, 5)] {
        let mut decompressor = base_deflate::Decompressor::new(DecompressorOptions {
            size_limit: Some(5),
            ..DecompressorOptions::default()
        })
        .unwrap();
        let mut output = [0xaa; 64];
        let mut reported_size = 0;
        let mut input = &compressed[..];
        let error = loop {
            let end = input_size.min(input.len());
            let room = &mut output[reported_size..reported_size + room];
            match decompressor.decompress(&input[..end], room) {
                Ok(progress) => {
                    input = &input[progress.read_size..];
                    reported_size += progress.written_size;
                }
                Err(error) => break error,
            }
        };
        assert_eq!(error, DecompressError::SizeLimit, "{input_size} {room}");
        assert_eq!(decompressor.total_written_size(), 5, "{input_size} {room}");
        assert_eq!(&output[..5], &data[..5], "{input_size} {room}");
        assert!(output[5..].iter().all(|&byte| byte == 0xaa));
    }
}

#[test]
fn stream_size_limits_pass_errors_on() {
    let options = DecompressorOptions {
        format: Format::Raw,
        size_limit: Some(5),
        ..DecompressorOptions::default()
    };
    // Invalid data within the limit.
    let mut decompressor = base_deflate::Decompressor::new(options).unwrap();
    assert_eq!(
        decompressor.decompress(b"\xff", &mut [0; 64]),
        Err(DecompressError::InvalidData {
            reason: "invalid block type"
        })
    );

    // Invalid data just past the limit, found by the byte that checks for more: six literals (the
    // compressor starts its match one byte into the dictionary's copy), then a match into a
    // dictionary this decompressor doesn't have.
    let dictionary = random(300, 5);
    let mut compressor = Compressor::new(compressor_options(Format::Raw)).unwrap();
    compressor.set_dictionary(&dictionary).unwrap();
    let input = [&b"12345"[..], &dictionary[..100]].concat();
    let mut compressed = vec![0; compressor.bound(input.len())];
    let progress = compressor
        .compress(&input, &mut compressed, Flush::Finish)
        .unwrap();
    compressed.truncate(progress.written_size);
    let options = DecompressorOptions {
        size_limit: Some(6),
        ..options
    };
    let mut decompressor = base_deflate::Decompressor::new(options).unwrap();
    let mut output = [0; 64];
    assert_eq!(
        decompressor.decompress(&compressed, &mut output),
        Err(DecompressError::InvalidData {
            reason: "invalid distance too far back"
        })
    );
    assert_eq!(output[..6], input[..6]);
}

/// A piece longer than the engine takes in one call, 4 GiB, is compressed over several.
#[test]
#[cfg(target_pointer_width = "64")]
#[cfg_attr(miri, ignore = "allocates 8 GiB")]
fn pieces_beyond_u32_are_compressed_whole() {
    // Zeroed memory is mapped lazily, so only the pages read or written are touched: all of the
    // input, which maps the one zero page, and a few of the output's.
    let input = vec![0u8; (1 << 32) + 1];
    let mut compressor = MessageCompressor::new(
        CompressorOptions {
            level: 1,
            ..compressor_options(Format::Raw)
        },
        Messages {
            end: OMIT,
            context_takeover: true,
        },
    )
    .unwrap();
    let mut output = vec![0; compressor.bound(input.len())];
    let written_size = compressor
        .compress_message([&input[..1], &input[1..]], &mut output)
        .unwrap();
    output.truncate(written_size);

    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    let mut room = vec![0xAA; 1 << 20];
    let mut total_size = 0u64;
    loop {
        let progress = decompressor
            .decompress_message([&output], &mut room)
            .unwrap();
        assert!(room[..progress.written_size].iter().all(|&byte| byte == 0));
        total_size += progress.written_size as u64;
        if progress.finished {
            break;
        }
    }
    assert_eq!(total_size, input.len() as u64);
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn bound_holds_for_every_message() {
    // Each message is new incompressible data, so that context takeover finds nothing in earlier
    // ones, which is the case the bound has to cover: uniform bytes, and bytes 144 to 255, which
    // fixed codes spend nine bits on.
    let size_limit = 20_000;
    let mut seed = 3;
    let mut largest_slack = 0;
    for (format, messages) in framings() {
        for level in [0, 1, 6, 9] {
            for (window_bits, memory_level, strategy) in [
                (9, 1, Strategy::Default),
                (12, 5, Strategy::Fixed),
                (15, 8, Strategy::Default),
                (15, 8, Strategy::Fixed),
                (15, 9, Strategy::Default),
            ] {
                let options = CompressorOptions {
                    format,
                    level,
                    window_bits,
                    memory_level,
                    strategy,
                    ..CompressorOptions::default()
                };
                let mut compressor = MessageCompressor::new(options, messages).unwrap();
                for (index, size) in [0, 1, 300, size_limit, 300, size_limit]
                    .into_iter()
                    .enumerate()
                {
                    seed += 1;
                    let mut input = random(size, seed);
                    // The last two are high bytes, which dynamic codes can still compress.
                    let high = index >= 4;
                    if high {
                        input.iter_mut().for_each(|byte| *byte = 144 + *byte % 112);
                    }
                    let bound = compressor.bound(size);
                    // Whatever messages came before.
                    let new = MessageCompressor::new(options, messages).unwrap();
                    assert_eq!(bound, new.bound(size), "{options:?} {messages:?}");
                    let mut output = vec![0; bound];
                    // One byte short is refused before anything is read.
                    if bound > 0 {
                        assert_eq!(
                            compressor.compress_message([&input[..size]], &mut output[..bound - 1]),
                            Err(CompressError::OutputTooSmall { needed_size: bound })
                        );
                    }
                    let written_size = compressor
                        .compress_message([&input[..size]], &mut output)
                        .unwrap();
                    if size == size_limit && !high {
                        largest_slack = largest_slack.max(bound - written_size);
                    }
                }
            }
        }
    }
    // The bound leaves over no more than the engine's: zlib-ng's eighth for a nine-bit literal
    // per byte, or with a small window or memory level stock zlib's eighth and sixty-fourth.
    assert!(
        largest_slack <= size_limit / 8 + size_limit / 64 + 64,
        "{largest_slack}"
    );
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn too_small_output_changes_nothing() {
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let corpus = corpus();
    let expected = compress_all(Format::Raw, messages, &corpus);
    let mut compressor = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    for (message, expected) in corpus.iter().zip(&expected) {
        let mut output = vec![0; compressor.bound(message.len())];
        let needed_size = output.len();
        assert_eq!(
            compressor.compress_message([message], &mut output[..needed_size - 1]),
            Err(CompressError::OutputTooSmall { needed_size })
        );
        let size = compressor.compress_message([message], &mut output).unwrap();
        assert_eq!(&output[..size], &expected[..]);
    }
    // No message is too large for a bound, even with its tail omitted.
    let stream = Compressor::new(compressor_options(Format::Raw)).unwrap();
    assert_eq!(compressor.bound(usize::MAX), usize::MAX);
    assert_eq!(
        compressor.bound(usize::MAX / 2),
        stream.bound(usize::MAX / 2) - 4
    );
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn broken_messages_are_refused() {
    let corpus = corpus();
    let message = &corpus[2];
    for (format, messages) in framings() {
        let payload = &compress_all(format, messages, &corpus[2..3])[0];
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        let mut output = vec![0; message.len() * 2];
        // Cut short inside a block.
        let error = decompressor
            .decompress_message([&payload[..payload.len() / 2]], &mut output)
            .unwrap_err();
        // An omitted tail is read as the rest of the block, which it isn't.
        let expected = match messages.end {
            MessageEnd::SyncFlush(Tail::Omit) => "invalid distance too far back",
            MessageEnd::SyncFlush(Tail::Keep) => "the message ends inside a block",
            MessageEnd::Finish => "the message ends before the end of its stream",
        };
        assert_eq!(
            error,
            DecompressError::InvalidData { reason: expected },
            "{format:?} {messages:?}"
        );
        // It stays until a reset.
        assert_eq!(
            decompressor.decompress_message([payload], &mut output),
            Err(error)
        );
        decompressor.reset();
        assert_eq!(
            &decompress_message(&mut decompressor, &[payload], 1 << 16).unwrap(),
            message
        );
    }

    // After a finished stream, anything but a gzip member is trailing data.
    for format in [Format::Raw, Format::Zlib, Format::Gzip] {
        let messages = Messages {
            end: MessageEnd::Finish,
            context_takeover: false,
        };
        let payload = &compress_all(format, messages, &corpus[..1])[0];
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        let mut output = vec![0; 64];
        assert_eq!(
            decompressor.decompress_message([&payload[..], b"!"], &mut output),
            Err(DecompressError::InvalidData {
                reason: "trailing data after the end of the stream"
            })
        );
        // Two gzip members are one message.
        if format == Format::Gzip {
            decompressor.reset();
            let output = decompress_message(&mut decompressor, &[payload, payload], 64).unwrap();
            assert_eq!(output, [&corpus[0][..], &corpus[0]].concat());
        }
    }

    // A wrong checksum, found however the output is split.
    for (format, reason) in [
        (Format::Zlib, "incorrect data check"),
        (Format::Gzip, "incorrect data check"),
    ] {
        let messages = Messages {
            end: MessageEnd::Finish,
            context_takeover: false,
        };
        let mut payload = compress_all(format, messages, &corpus[..1]).remove(0);
        let check = payload.len() - if format == Format::Gzip { 8 } else { 4 };
        payload[check] ^= 1;
        for step in [1, 64] {
            let mut decompressor =
                MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
            assert_eq!(
                decompress_message(&mut decompressor, &[&payload], step),
                Err(DecompressError::InvalidData { reason }),
                "{format:?} {step}"
            );
        }
    }

    // Invalid data found after the whole message has been read, when only output is left: a run
    // compresses to long matches, and with one byte of output at a time the engine has read the
    // last of the data, its bad distance among it, while the matches before it are still being
    // written.
    let messages = Messages {
        end: MessageEnd::Finish,
        context_takeover: false,
    };
    let mut payload = compress_all(Format::Zlib, messages, &corpus[6..]).remove(0);
    let last = payload.len() - 5;
    payload[last] ^= 1;
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Zlib, None), messages).unwrap();
    assert_eq!(
        decompress_message(&mut decompressor, &[&payload], 1),
        Err(DecompressError::InvalidData {
            reason: "invalid distance too far back"
        })
    );

    // Invalid data in a block.
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    assert_eq!(
        decompressor.decompress_message([b"\xff"], &mut [0; 8]),
        Err(DecompressError::InvalidData {
            reason: "invalid block type"
        })
    );
}

#[test]
fn options_are_checked() {
    let invalid = [
        (
            Format::Zlib,
            Messages {
                end: OMIT,
                context_takeover: true,
            },
        ),
        (
            Format::Gzip,
            Messages {
                end: OMIT,
                context_takeover: false,
            },
        ),
        (
            Format::Raw,
            Messages {
                end: MessageEnd::Finish,
                context_takeover: true,
            },
        ),
    ];
    for (format, messages) in invalid {
        assert_eq!(
            MessageCompressor::new(compressor_options(format), messages).map(|_| ()),
            Err(OptionsError::Messages)
        );
        assert_eq!(
            MessageDecompressor::new(decompressor_options(format, None), messages).map(|_| ()),
            Err(OptionsError::Messages)
        );
    }
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    assert_eq!(
        MessageCompressor::new(
            CompressorOptions {
                level: 10,
                ..compressor_options(Format::Raw)
            },
            messages
        )
        .map(|_| ()),
        Err(OptionsError::Level)
    );
    assert_eq!(
        MessageDecompressor::new(
            DecompressorOptions {
                window_bits: 16,
                ..decompressor_options(Format::Raw, None)
            },
            messages
        )
        .map(|_| ()),
        Err(OptionsError::WindowBits)
    );
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn reset_with_reuses_the_allocation() {
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let largest = CompressorOptions {
        format: Format::Raw,
        ..CompressorOptions::default()
    };
    let mut compressor = MessageCompressor::new(largest, messages).unwrap();
    let allocation_size = compressor.allocation_size();
    let largest_decompressor = DecompressorOptions {
        format: Format::Raw,
        ..DecompressorOptions::default()
    };
    let mut decompressor = MessageDecompressor::new(largest_decompressor, messages).unwrap();
    let decompressor_allocation_size = decompressor.allocation_size();
    let message = corpus()[2].clone();

    // Smaller options, other messages, other formats: the same allocation.
    let finish = Messages {
        end: MessageEnd::Finish,
        context_takeover: false,
    };
    for (options, messages) in [
        (
            CompressorOptions {
                window_bits: 9,
                memory_level: 1,
                level: 1,
                ..largest
            },
            messages,
        ),
        (
            CompressorOptions {
                format: Format::Gzip,
                ..compressor_options(Format::Raw)
            },
            finish,
        ),
        (largest, messages),
    ] {
        compressor.reset_with(options, messages).unwrap();
        assert_eq!(compressor.allocation_size(), allocation_size);
        assert_eq!(compressor.options(), &options);
        assert_eq!(compressor.messages(), &messages);
        let decompressor_options = DecompressorOptions {
            format: options.format,
            window_bits: options.window_bits,
            size_limit: None,
        };
        decompressor
            .reset_with(decompressor_options, messages)
            .unwrap();
        assert_eq!(decompressor.allocation_size(), decompressor_allocation_size);
        assert_eq!(decompressor.options(), &decompressor_options);
        assert_eq!(decompressor.messages(), &messages);
        for _ in 0..2 {
            let mut payload = vec![0; compressor.bound(message.len())];
            let size = compressor
                .compress_message([&message], &mut payload)
                .unwrap();
            assert_eq!(
                decompress_message(&mut decompressor, &[&payload[..size]], 1 << 16).unwrap(),
                message
            );
        }
    }

    // Larger options don't fit, and change nothing.
    let mut small = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    assert_eq!(
        small.reset_with(largest, messages),
        Err(OptionsError::Allocation)
    );
    assert_eq!(
        small.reset_with(compressor_options(Format::Zlib), messages),
        Err(OptionsError::Messages)
    );
    assert_eq!(
        small.reset_with(
            CompressorOptions {
                level: 10,
                ..largest
            },
            messages
        ),
        Err(OptionsError::Level)
    );
    assert_eq!(small.options(), &compressor_options(Format::Raw));
    let mut small =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    let larger = DecompressorOptions {
        window_bits: 15,
        ..decompressor_options(Format::Raw, None)
    };
    assert_eq!(
        small.reset_with(larger, messages),
        Err(OptionsError::Allocation)
    );
    assert_eq!(
        small.reset_with(decompressor_options(Format::Zlib, None), messages),
        Err(OptionsError::Messages)
    );
    assert_eq!(small.options(), &decompressor_options(Format::Raw, None));

    // The stream types too.
    let mut stream = Compressor::new(compressor_options(Format::Raw)).unwrap();
    let size = stream.allocation_size();
    stream
        .reset_with(CompressorOptions {
            window_bits: 10,
            ..compressor_options(Format::Zlib)
        })
        .unwrap();
    assert_eq!(stream.allocation_size(), size);
    assert_eq!(stream.reset_with(largest), Err(OptionsError::Allocation));
    assert_eq!(
        stream.reset_with(CompressorOptions {
            memory_level: 0,
            ..compressor_options(Format::Raw)
        }),
        Err(OptionsError::MemoryLevel)
    );
    let mut stream =
        base_deflate::Decompressor::new(decompressor_options(Format::Raw, None)).unwrap();
    assert_eq!(stream.reset_with(larger), Err(OptionsError::Allocation));
    assert_eq!(
        stream.reset_with(DecompressorOptions {
            window_bits: 7,
            ..decompressor_options(Format::Raw, None)
        }),
        Err(OptionsError::WindowBits)
    );
    stream
        .reset_with(decompressor_options(Format::Gzip, Some(5)))
        .unwrap();
    assert_eq!(stream.options().size_limit, Some(5));
}

#[test]
fn the_types_debug() {
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let compressor = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    let decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    assert!(format!("{compressor:?}").starts_with("MessageCompressor { compressor: Compressor {"));
    assert!(
        format!("{decompressor:?}")
            .starts_with("MessageDecompressor { decompressor: Decompressor {")
    );
    assert_eq!(
        CompressError::OutputTooSmall { needed_size: 12 }.to_string(),
        "the message may need 12 bytes of output"
    );
    assert_eq!(
        DecompressError::SizeLimit.to_string(),
        "the output passes the size limit"
    );
    assert_eq!(
        OptionsError::Messages.to_string(),
        "an omitted tail needs raw DEFLATE, and finished messages can't take over context"
    );
    assert_eq!(
        OptionsError::Allocation.to_string(),
        "the options need a larger allocation"
    );
}

/// Pieces whose every clone yields more than the one before: an iterator `compress_message` can't
/// size from its first pass.
#[derive(Clone)]
struct Growing {
    passes: std::rc::Rc<std::cell::Cell<usize>>,
    started: bool,
}

impl Iterator for Growing {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        if self.started {
            return None;
        }
        self.started = true;
        let pass = self.passes.get();
        self.passes.set(pass + 1);
        // Too varied to compress much: 64 bytes, then 256, more than output sized for 64 holds.
        // Small, because Tree Borrows' cost grows faster than the input.
        Some(
            (0..64 << (2 * pass))
                .map(|i: u32| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
                .collect(),
        )
    }
}

#[test]
#[cfg_attr(panic = "abort", ignore = "catches a panic")]
fn pieces_that_grow_panic_and_the_next_message_starts_over() {
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    let mut compressor = MessageCompressor::new(compressor_options(Format::Raw), messages).unwrap();
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    let mut payload = vec![0; compressor.bound(64)];
    let first = b"Hello, hello, hello, hello.";
    let size = compressor.compress_message([first], &mut payload).unwrap();
    assert_eq!(
        decompress_message(&mut decompressor, &[&payload[..size]], 64).unwrap(),
        first
    );

    let growing = Growing {
        passes: Default::default(),
        started: false,
    };
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compressor.compress_message(growing, &mut payload)
    }))
    .unwrap_err();
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"the message's pieces yielded more bytes the second time")
    );

    // The unfinished message was never sent, so the next one may not refer to it, or continue it.
    let second = b"Hello, hello, hello, hello, again.";
    let size = compressor.compress_message([second], &mut payload).unwrap();
    assert_eq!(
        decompress_message(&mut decompressor, &[&payload[..size]], 64).unwrap(),
        second
    );
}

#[test]
fn a_stream_that_ends_inside_the_implied_tail_goes_on_after_it() {
    // A final stored block of one byte, `01 01 00 fe ff`, whose byte is the tail's first, `00`:
    // the stream ends with `00 ff ff` of the tail left, which begins a stored block that the
    // message doesn't finish.
    let messages = Messages {
        end: OMIT,
        context_takeover: true,
    };
    // With room left after the stream's byte, so that the message can't be waiting for room.
    for size in [2, 64] {
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
        let mut output = vec![0xaa; size];
        assert_eq!(
            decompressor.decompress_message([[0x01, 0x01, 0x00, 0xfe, 0xff]], &mut output),
            Err(DecompressError::InvalidData {
                reason: "the message ends inside a block"
            })
        );
        assert_eq!(output[0], 0x00);
    }

    // A final stored block of two bytes, `01 02 00 fd ff`, whose bytes are the tail's first two,
    // `00 00`: the stream ends with `ff ff` of the tail left, which begins a stream with a block
    // type that doesn't exist.
    let mut decompressor =
        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages).unwrap();
    assert_eq!(
        decompressor.decompress_message([[0x01, 0x02, 0x00, 0xfd, 0xff]], &mut [0; 64]),
        Err(DecompressError::InvalidData {
            reason: "invalid block type"
        })
    );
}

/// A piece that panics the first time it is read.
#[derive(Clone)]
struct PanicsOnce(std::rc::Rc<std::cell::Cell<bool>>);

impl AsRef<[u8]> for PanicsOnce {
    fn as_ref(&self) -> &[u8] {
        assert!(
            self.0.replace(true),
            "the piece panics the first time it is read"
        );
        b"Hello."
    }
}

#[test]
#[cfg_attr(panic = "abort", ignore = "catches a panic")]
fn after_a_panic_a_zlib_or_gzip_peer_starts_again() {
    let messages = Messages {
        end: KEEP,
        context_takeover: true,
    };
    for format in [Format::Zlib, Format::Gzip] {
        let mut compressor = MessageCompressor::new(compressor_options(format), messages).unwrap();
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        let mut payload = vec![0; compressor.bound(64)];
        let first = b"Hello, hello, hello, hello.";
        let size = compressor.compress_message([first], &mut payload).unwrap();
        assert_eq!(
            decompress_message(&mut decompressor, &[&payload[..size]], 64).unwrap(),
            first
        );
        let header = payload[..2].to_vec();
        // A panic while the input is first totalled, and one while it is compressed.
        for first_pass in [true, false] {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if first_pass {
                    let piece = PanicsOnce(Default::default());
                    compressor.compress_message([piece], &mut payload)
                } else {
                    let growing = Growing {
                        passes: Default::default(),
                        started: false,
                    };
                    compressor.compress_message(growing, &mut payload)
                }
            }))
            .unwrap_err();

            // The next message begins a new stream, with a header, which the peer reads only once
            // it starts again too.
            let second = b"Hello, hello, hello, hello, again.";
            let size = compressor.compress_message([second], &mut payload).unwrap();
            assert_eq!(payload[..2], header, "{format:?} {first_pass}");
            decompressor.reset();
            assert_eq!(
                decompress_message(&mut decompressor, &[&payload[..size]], 64).unwrap(),
                second
            );
        }
    }
}

#[test]
#[cfg_attr(panic = "abort", ignore = "catches a panic")]
fn fragments_that_panic_leave_the_decompressor_refusing() {
    for (format, messages) in framings() {
        let mut compressor = MessageCompressor::new(compressor_options(format), messages).unwrap();
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(format, None), messages).unwrap();
        let message = b"Hello, hello, hello, hello.";
        let mut payload = vec![0; compressor.bound(message.len())];
        let size = compressor
            .compress_message([message], &mut payload)
            .unwrap();
        let payload = &payload[..size];
        let (front, back) = payload.split_at(size / 2);

        // The iterator panics after the first fragment is read.
        let mut output = vec![0; 64];
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let fragments = [front, back]
                .into_iter()
                .enumerate()
                .map(|(index, fragment)| {
                    assert_eq!(index, 0, "the fragments' iterator panics");
                    fragment
                });
            decompressor.decompress_message(fragments, &mut output)
        }))
        .unwrap_err();
        assert_eq!(
            decompressor.decompress_message([payload], &mut output),
            Err(DecompressError::Poisoned),
            "{format:?} {messages:?}"
        );

        decompressor.reset();
        assert_eq!(
            decompress_message(&mut decompressor, &[payload], 64).unwrap(),
            message,
            "{format:?} {messages:?}"
        );
    }
}

#[test]
fn rfc_7692_examples() {
    let messages = |context_takeover| Messages {
        end: OMIT,
        context_takeover,
    };
    let hello: &[u8] = &[0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00];
    // §7.2.3.1, also in two fragments; §7.2.3.3, a stored block; §7.2.3.4, a final block with
    // the 0x00 that completes the tail, and without it; §7.2.3.5, two blocks.
    let alone: [&[&[u8]]; 6] = [
        &[hello],
        &[&hello[..3], &hello[3..]],
        &[&[
            0x00, 0x05, 0x00, 0xfa, 0xff, 0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x00,
        ]],
        &[&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x00]],
        &[&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00]],
        &[&[
            0xf2, 0x48, 0x05, 0x00, 0x00, 0x00, 0xff, 0xff, 0xca, 0xc9, 0xc9, 0x07, 0x00,
        ]],
    ];
    for step in [1, 2, 7] {
        for fragments in alone {
            let mut decompressor =
                MessageDecompressor::new(decompressor_options(Format::Raw, None), messages(false))
                    .unwrap();
            for _ in 0..2 {
                assert_eq!(
                    decompress_message(&mut decompressor, fragments, step).unwrap(),
                    b"Hello",
                    "{fragments:x?} {step}"
                );
            }
        }
        // §7.2.3.2: the second message refers to the first.
        let mut decompressor =
            MessageDecompressor::new(decompressor_options(Format::Raw, None), messages(true))
                .unwrap();
        for payload in [hello, &[0xf2, 0x00, 0x11, 0x00, 0x00]] {
            assert_eq!(
                decompress_message(&mut decompressor, &[payload], step).unwrap(),
                b"Hello"
            );
        }
    }

    // The compressor writes §7.2.3.1's and §7.2.3.2's bytes too.
    let mut compressor =
        MessageCompressor::new(compressor_options(Format::Raw), messages(true)).unwrap();
    let mut payload = vec![0; compressor.bound(5)];
    let size = compressor
        .compress_message([b"Hello"], &mut payload)
        .unwrap();
    assert_eq!(&payload[..size], hello);
    let size = compressor
        .compress_message([b"Hello"], &mut payload)
        .unwrap();
    assert_eq!(&payload[..size], [0xf2, 0x00, 0x11, 0x00, 0x00]);
}

#[test]
fn an_empty_payload_is_read_alike_after_any_message() {
    // With the tail omitted, an empty payload is the tail alone, an unfinished stored block,
    // whether or not the message before ended its stream. With the tail kept, it is no data, an
    // empty message. The same as a first message, with or without context takeover, and as no
    // fragments or one empty one.
    for (end, expected) in [
        (
            OMIT,
            Err(DecompressError::InvalidData {
                reason: "the message ends inside a block",
            }),
        ),
        (KEEP, Ok(Vec::new())),
    ] {
        // None, then RFC 7692 §7.2.3.1 and §7.2.3.4, with the 0x00 that completes the tail, and,
        // with the tail omitted, a final block without it, which ends the stream.
        let mut befores = vec![
            None,
            Some(&[0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00][..]),
            Some(&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x00]),
        ];
        if end == OMIT {
            befores.push(Some(&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00]));
        }
        for context_takeover in [true, false] {
            let messages = Messages {
                end,
                context_takeover,
            };
            for &before in &befores {
                for empty in [&[][..], &[&[][..]]] {
                    let mut decompressor =
                        MessageDecompressor::new(decompressor_options(Format::Raw, None), messages)
                            .unwrap();
                    if let Some(before) = before {
                        let mut before = before.to_vec();
                        if end == KEEP {
                            before.extend([0x00, 0x00, 0xff, 0xff]);
                        }
                        assert_eq!(
                            decompress_message(&mut decompressor, &[&before], 64).unwrap(),
                            b"Hello"
                        );
                    }
                    assert_eq!(
                        decompress_message(&mut decompressor, empty, 64),
                        expected,
                        "{messages:?} {before:x?} {empty:?}"
                    );
                }
            }
        }
    }
}
