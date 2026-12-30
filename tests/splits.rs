// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The decompressors' results don't depend on how their input is divided into fragments or calls,
//! or how their output room is given, empty rooms included: for any input bytes, valid or not,
//! and any size limit, every split gives the output of reading the input whole, or the same error.

use base_deflate::{
    Compressor, CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush,
    Format, MessageCompressor, MessageDecompressor, MessageEnd, Messages, Tail,
};

/// Output beyond this is compared only as far as both reads got.
const OUTPUT_SIZE_LIMIT: usize = 1 << 20;

/// What reading an input came to.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// A message or stream that finished, with all of its output.
    Finished(Vec<u8>),
    /// A stream whose input ran out before it finished, with the output so far.
    Unfinished(Vec<u8>),
    Error {
        error: DecompressError,
        /// The output before the error: what the calls before it reported, and for a stream what
        /// the failing call wrote too, which `total_written_size` gives.
        output: Vec<u8>,
        /// How many bytes more the failing call may have written without reporting them: its
        /// room for a message, and 0 for a stream.
        unreported_size_limit: usize,
    },
    /// Output that passed the read's output limit, `OUTPUT_SIZE_LIMIT` unless it says otherwise, so
    /// far.
    Large(Vec<u8>),
}

/// Whether `a` and `b` agree as far as both go.
fn prefixes_agree(a: &[u8], b: &[u8]) -> bool {
    let size = a.len().min(b.len());
    a[..size] == b[..size]
}

impl Outcome {
    /// Whether `self`, read with a split, is what reading the input whole gave.
    fn agrees(&self, whole: &Outcome) -> bool {
        match (self, whole) {
            (Outcome::Large(split), Outcome::Large(whole)) => prefixes_agree(split, whole),
            (Outcome::Large(split), Outcome::Finished(whole) | Outcome::Unfinished(whole)) => {
                whole.starts_with(split)
            }
            (Outcome::Finished(split) | Outcome::Unfinished(split), Outcome::Large(whole)) => {
                split.starts_with(whole)
            }
            // The whole read's error may come after the split read stopped, but no further than
            // the failing call could have written.
            (
                Outcome::Large(split),
                Outcome::Error {
                    output: whole,
                    unreported_size_limit,
                    ..
                },
            ) => prefixes_agree(split, whole) && split.len() <= whole.len() + unreported_size_limit,
            // The same error at the same place, as far as each read reported it.
            (
                Outcome::Error {
                    error: split_error,
                    output: split,
                    unreported_size_limit: split_unreported_size_limit,
                },
                Outcome::Error {
                    error,
                    output: whole,
                    unreported_size_limit,
                },
            ) => {
                split_error == error
                    && prefixes_agree(split, whole)
                    && split.len() <= whole.len() + unreported_size_limit
                    && whole.len() <= split.len() + split_unreported_size_limit
            }
            _ => self == whole,
        }
    }
}

/// Room sizes, given in turn and repeated.
struct Rooms<'a> {
    sizes: &'a [usize],
    index: usize,
}

impl<'a> Rooms<'a> {
    fn new(sizes: &'a [usize]) -> Self {
        assert!(sizes.iter().any(|&size| size > 0));
        Rooms { sizes, index: 0 }
    }

    fn next(&mut self) -> usize {
        let size = self.sizes[self.index % self.sizes.len()];
        self.index += 1;
        size
    }
}

/// Reads one message from `fragments`, with output rooms of the sizes `rooms` gives.
fn read_message(
    decompressor: &mut MessageDecompressor,
    fragments: &[&[u8]],
    rooms: &mut Rooms,
    output_size_limit: usize,
) -> Outcome {
    let mut output = Vec::new();
    loop {
        let room = rooms.next();
        let start = output.len();
        output.resize(start + room, 0);
        match decompressor.decompress_message(fragments, &mut output[start..]) {
            Ok(progress) => {
                output.truncate(start + progress.written_size);
                if progress.finished {
                    return Outcome::Finished(output);
                }
                // An unfinished call has filled its room.
                assert_eq!(progress.written_size, room);
                if output.len() > output_size_limit {
                    return Outcome::Large(output);
                }
            }
            Err(error) => {
                // An error stays.
                assert_eq!(
                    decompressor.decompress_message(fragments, &mut [0; 8]),
                    Err(error)
                );
                // A failing call reports nothing, so what it wrote is left out.
                output.truncate(start);
                return Outcome::Error {
                    error,
                    output,
                    unreported_size_limit: room,
                };
            }
        }
    }
}

/// The bytes a stream's failing call wrote into its room of `room` bytes, given the decompressor's
/// `total_written_size` before it.
fn failed_call_size(decompressor: &Decompressor, before_size: u64, room: usize) -> usize {
    let size = (decompressor.total_written_size() - before_size) as usize;
    assert!(size <= room, "{size} > {room}");
    size
}

/// Reads a stream from `chunks`, one call or more for each, then with no input until the output
/// stops, with output rooms of the sizes `rooms` gives.
fn read_stream(decompressor: &mut Decompressor, chunks: &[&[u8]], rooms: &mut Rooms) -> Outcome {
    let mut output = Vec::new();
    let mut finished = false;
    let mut stalled_count = 0;
    for &chunk in chunks.iter().chain([&[][..]].iter()) {
        let mut rest = chunk;
        loop {
            let room = rooms.next();
            let start = output.len();
            output.resize(start + room, 0);
            let before_size = decompressor.total_written_size();
            match decompressor.decompress(rest, &mut output[start..]) {
                Ok(progress) => {
                    output.truncate(start + progress.written_size);
                    rest = &rest[progress.read_size..];
                    finished = progress.finished;
                    if output.len() > OUTPUT_SIZE_LIMIT {
                        return Outcome::Large(output);
                    }
                    // Room left over means the call wrote all it could. A call may read
                    // nothing as it moves to the stream's end, but not again and again.
                    if room > 0 && progress.written_size < room {
                        if rest.is_empty() {
                            break;
                        }
                        stalled_count = if progress.read_size == 0 {
                            stalled_count + 1
                        } else {
                            0
                        };
                        assert!(
                            stalled_count < 3,
                            "calls with input and room read nothing: {rest:x?}"
                        );
                    }
                }
                Err(error) => {
                    output.truncate(start + failed_call_size(decompressor, before_size, room));
                    assert_eq!(decompressor.decompress(rest, &mut [0; 8]), Err(error));
                    return Outcome::Error {
                        error,
                        output,
                        unreported_size_limit: 0,
                    };
                }
            }
        }
    }
    if finished {
        Outcome::Finished(output)
    } else {
        Outcome::Unfinished(output)
    }
}

/// Whether to check a sample of the splits rather than all of them: under Miri, and where
/// `BASE_DEFLATE_SAMPLE_SPLITS` is set and not empty, as CI sets it for the architectures it
/// emulates, since a full run there takes longer than its timeout. The full property is checked
/// natively on Linux x86-64, aarch64 and i686, on Windows and macOS, and under wasmtime on
/// wasm32-wasip1.
fn sampled() -> bool {
    cfg!(miri)
        || std::env::var_os("BASE_DEFLATE_SAMPLE_SPLITS").is_some_and(|value| !value.is_empty())
}

/// A small xorshift generator, so that every run tries the same splits.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn bytes(&mut self, size: usize) -> Vec<u8> {
        (0..size).map(|_| self.next() as u8).collect()
    }
}

/// The ways to split `input` into fragments, and the output rooms to give.
struct Splits {
    fragments: Vec<Vec<core::ops::Range<usize>>>,
    rooms: Vec<Vec<usize>>,
}

/// Room schedules: steady sizes, and ones with empty rooms between.
const ROOMS: [&[usize]; 9] = [
    &[1],
    &[2],
    &[3],
    &[5],
    &[7],
    &[64],
    &[0, 1],
    &[0, 3, 0, 0, 2],
    &[9, 0, 1, 0, 4],
];

/// Every placement of up to two cuts, empty fragments included, for short inputs; random cuts
/// and rooms for longer ones.
fn splits(size: usize, random: &mut Random) -> Splits {
    let short_size = if sampled() { 6 } else { 16 };
    let mut fragments = Vec::new();
    let mut rooms: Vec<Vec<usize>> = ROOMS.iter().map(|sizes| sizes.to_vec()).collect();
    if size <= short_size {
        for first in 0..=size {
            for second in first..=size {
                fragments.push(vec![0..first, first..second, second..size]);
            }
        }
    } else {
        let count = if sampled() { 4 } else { 200 };
        for _ in 0..count {
            let mut cuts: Vec<usize> = (0..random.below(9))
                .map(|_| random.below(size + 1))
                .collect();
            cuts.push(0);
            cuts.push(size);
            cuts.sort_unstable();
            fragments.push(cuts.windows(2).map(|pair| pair[0]..pair[1]).collect());
        }
        for _ in 0..count / 20 {
            let mut sizes: Vec<usize> = (0..1 + random.below(8))
                .map(|_| {
                    if random.below(3) == 0 {
                        0
                    } else {
                        random.below(80)
                    }
                })
                .collect();
            sizes.push(1 + random.below(80));
            rooms.push(sizes);
        }
    }
    if sampled() {
        // One split, since a read takes about half a second under Miri, which checks the memory
        // safety of resuming, and an emulated architecture its own code paths, rather than the
        // property, which the native run checks in full: a placement of the cuts, and steady
        // rooms of a byte or rooms with empty ones between.
        fragments = vec![fragments.swap_remove(random.below(fragments.len()))];
        rooms = vec![[ROOMS[0], ROOMS[7]][random.below(2)].to_vec()];
    }
    Splits { fragments, rooms }
}

/// Variants of a valid input that are mostly invalid: cut short, with bits flipped, and with
/// bytes after it.
fn variants(input: &[u8]) -> Vec<Vec<u8>> {
    if sampled() {
        // The input, and one invalid variant of it.
        let mut flipped = input.to_vec();
        match flipped.get_mut(input.len() / 2) {
            Some(byte) => *byte ^= 0x01,
            None => flipped.push(0x00),
        }
        return vec![input.to_vec(), flipped];
    }
    let mut variants = vec![input.to_vec()];
    if !input.is_empty() {
        variants.push(input[..input.len() - 1].to_vec());
        variants.push(input[..input.len() / 2].to_vec());
        for position in [0, input.len() / 2, input.len() - 1] {
            for bit in [0x01, 0x80] {
                let mut flipped = input.to_vec();
                flipped[position] ^= bit;
                variants.push(flipped);
            }
        }
    }
    for after in [&[0x00][..], &[0xff], &[0x01, 0x02, 0x00, 0xfd, 0xff]] {
        variants.push([input, after].concat());
    }
    variants
}

/// The messages and stream inputs the variants are made from.
fn contents(random: &mut Random) -> Vec<Vec<u8>> {
    let json: Vec<u8> = (0..20)
        .flat_map(|index| format!("{{\"id\":{index},\"ok\":true}},").into_bytes())
        .collect();
    if sampled() {
        return vec![b"Hello".to_vec()];
    }
    vec![
        Vec::new(),
        b"Hello".to_vec(),
        b"Hello, hello, hello, hello!".to_vec(),
        random.bytes(12),
        json,
        random.bytes(600),
    ]
}

fn message_framings() -> Vec<(Format, Messages)> {
    let mut framings = Vec::new();
    for context_takeover in [true, false] {
        framings.push((
            Format::Raw,
            Messages {
                end: MessageEnd::SyncFlush(Tail::Omit),
                context_takeover,
            },
        ));
        for format in [Format::Raw, Format::Zlib, Format::Gzip] {
            framings.push((
                format,
                Messages {
                    end: MessageEnd::SyncFlush(Tail::Keep),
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

/// When sampled, one of `limits`: for a valid input, which `unlimited` says finished, the given
/// one, `limits[0]`, under which a regression that refuses valid input shows, and otherwise one at
/// random. When not sampled, all of them.
fn sample(
    mut limits: Vec<Option<u64>>,
    unlimited: &Outcome,
    random: &mut Random,
) -> Vec<Option<u64>> {
    if sampled() && !limits.is_empty() {
        let index = if let Outcome::Finished(_) = unlimited {
            0
        } else {
            random.below(limits.len())
        };
        limits = vec![limits.swap_remove(index)];
    }
    limits
}

/// The size limits to read under: the given one, small ones, and ones at and just below
/// `output_size`, the output of the valid input a variant was made from, which an invalid
/// variant's output may reach or pass before its error.
fn limits(size_limit: Option<u64>, output_size: usize, unlimited: &Outcome) -> Vec<Option<u64>> {
    if sampled() {
        // The given limit, or one a byte short of the valid input's output, as `sample` picks.
        return vec![
            size_limit,
            output_size.checked_sub(1).map(|size| size as u64),
        ];
    }
    let mut sizes = vec![0, 1, 5, output_size];
    if let Outcome::Finished(output) | Outcome::Unfinished(output) = unlimited {
        sizes.push(output.len());
    }
    let mut limits = vec![size_limit];
    for size in sizes {
        limits.push(Some(size as u64));
        limits.extend(size.checked_sub(1).map(|size| Some(size as u64)));
    }
    limits.sort_unstable();
    limits.dedup();
    limits
}

/// Checks that every split of `payload`, read after `before`, agrees with reading it whole,
/// under the limits `limits` gives.
fn check_message(
    options: DecompressorOptions,
    messages: Messages,
    before: Option<&[u8]>,
    (payload, output_size): (&[u8], usize),
    random: &mut Random,
) {
    let read_limited = |options: DecompressorOptions,
                        fragments: &[&[u8]],
                        rooms: &[usize],
                        output_size_limit: usize| {
        let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
        if let Some(before) = before {
            let mut rooms = Rooms::new(&[1 << 16]);
            let outcome = read_message(&mut decompressor, &[before], &mut rooms, OUTPUT_SIZE_LIMIT);
            assert!(matches!(outcome, Outcome::Finished(_)), "{outcome:?}");
        }
        read_message(
            &mut decompressor,
            fragments,
            &mut Rooms::new(rooms),
            output_size_limit,
        )
    };
    let read = |options: DecompressorOptions, fragments: &[&[u8]], rooms: &[usize]| {
        read_limited(options, fragments, rooms, OUTPUT_SIZE_LIMIT)
    };
    let unlimited = read(options, &[payload], &[1 << 16]);
    // The size limit is a message's, and the earlier message is read under it too.
    let before_size = before.map_or(0, |before| {
        let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
        let mut rooms = Rooms::new(&[1 << 16]);
        match read_message(&mut decompressor, &[before], &mut rooms, OUTPUT_SIZE_LIMIT) {
            Outcome::Finished(output) => output.len(),
            outcome => panic!("{outcome:?}"),
        }
    });
    let mut limits = limits(options.size_limit, output_size, &unlimited);
    limits.retain(|limit| limit.is_none_or(|limit| limit >= before_size as u64));
    let limits = sample(limits, &unlimited, random);
    let splits = splits(payload.len(), random);
    for size_limit in limits {
        let options = DecompressorOptions {
            size_limit,
            ..options
        };
        let mut whole = read(options, &[payload], &[1 << 16]);
        // A failing call reports nothing of what it wrote, so after an error the input is read
        // again into rooms of a byte, which leave at most a byte unreported, to say where the
        // error came: as far as the failing call could have written, and no further.
        if let Outcome::Error {
            output,
            unreported_size_limit,
            ..
        } = &whole
        {
            let output_size_limit = output.len() + unreported_size_limit;
            let fine = read_limited(options, &[payload], &[1], output_size_limit);
            assert!(whole.agrees(&fine), "whole {whole:x?}\nfine {fine:x?}");
            whole = fine;
        }
        for ranges in &splits.fragments {
            let fragments: Vec<&[u8]> =
                ranges.iter().map(|range| &payload[range.clone()]).collect();
            for rooms in &splits.rooms {
                let split = read(options, &fragments, rooms);
                assert!(
                    split.agrees(&whole),
                    "{options:?} {messages:?} before {before:x?}\nfragments {fragments:x?}, rooms {rooms:?}\nsplit {split:x?}\nwhole {whole:x?}"
                );
            }
        }
    }
}

/// Checks that every split of `input` agrees with reading it whole, as `check_message` does.
fn check_stream(
    options: DecompressorOptions,
    (input, output_size): (&[u8], usize),
    random: &mut Random,
) {
    let read = |options: DecompressorOptions, chunks: &[&[u8]], rooms: &[usize]| {
        let mut decompressor = Decompressor::new(options).unwrap();
        read_stream(&mut decompressor, chunks, &mut Rooms::new(rooms))
    };
    let unlimited = read(options, &[input], &[1 << 16]);
    let limits = limits(options.size_limit, output_size, &unlimited);
    let limits = sample(limits, &unlimited, random);
    let splits = splits(input.len(), random);
    for size_limit in limits {
        let options = DecompressorOptions {
            size_limit,
            ..options
        };
        let whole = read(options, &[input], &[1 << 16]);
        for ranges in &splits.fragments {
            let chunks: Vec<&[u8]> = ranges.iter().map(|range| &input[range.clone()]).collect();
            for rooms in &splits.rooms {
                let split = read(options, &chunks, rooms);
                assert!(
                    split.agrees(&whole),
                    "{options:?}\nchunks {chunks:x?}, rooms {rooms:?}\nsplit {split:x?}\nwhole {whole:x?}"
                );
            }
        }
    }
}

#[test]
fn messages_read_alike_at_every_split() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let contents = contents(&mut random);
    let mut framings = message_framings();
    if cfg!(miri) {
        // Under Miri, which checks the memory safety of resuming, two framings: the tail omitted
        // with context takeover, as WebSocket peers use it, and gzip with the tail kept, whose
        // header and trailer a message reads too. `tests/messages.rs` runs every framing there.
        framings.retain(|&(format, messages)| {
            (messages.end == MessageEnd::SyncFlush(Tail::Omit) && messages.context_takeover)
                || (format == Format::Gzip
                    && messages.end == MessageEnd::SyncFlush(Tail::Keep)
                    && !messages.context_takeover)
        });
        assert_eq!(framings.len(), 2);
    }
    for (format, messages) in framings {
        // When sampled, only the small window, whose allocation is quicker to set up;
        // `streams_read_alike_at_every_split` keeps the default 15-bit window then.
        let windows: &[u8] = if sampled() {
            &[9]
        } else if format == Format::Raw {
            &[9, 15]
        } else {
            &[15]
        };
        for &window_bits in windows {
            let compressor_options = CompressorOptions {
                format,
                window_bits,
                ..CompressorOptions::default()
            };
            let options = DecompressorOptions {
                format,
                window_bits,
                size_limit: None,
            };
            let compress = |inputs: &[&[u8]]| {
                let mut compressor = MessageCompressor::new(compressor_options, messages).unwrap();
                inputs
                    .iter()
                    .map(|input| {
                        let mut payload = vec![0; compressor.bound(input.len())];
                        let size = compressor.compress_message([input], &mut payload).unwrap();
                        payload.truncate(size);
                        payload
                    })
                    .collect::<Vec<_>>()
            };
            for content in &contents {
                // Alone, and after an earlier message that it may refer to; when sampled, one of
                // the two.
                let (check_alone, check_after) = if sampled() {
                    let alone = random.below(2) == 0;
                    (alone, !alone)
                } else {
                    (true, true)
                };
                if check_alone {
                    let alone = compress(&[content]).remove(0);
                    for payload in variants(&alone) {
                        let payload = (&payload[..], content.len());
                        check_message(options, messages, None, payload, &mut random);
                    }
                }
                if check_after {
                    let after = compress(&[b"Hello, hello", content]);
                    for payload in variants(&after[1]) {
                        let payload = (&payload[..], content.len());
                        check_message(options, messages, Some(&after[0]), payload, &mut random);
                    }
                }
            }
        }
    }
}

#[test]
fn raw_final_blocks_read_alike_at_every_split() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let messages = Messages {
        end: MessageEnd::SyncFlush(Tail::Omit),
        context_takeover: true,
    };
    // RFC 7692 §7.2.3.4's message, with and without the 0x00 that completes the tail, and a final
    // fixed block whose last literal and end code are in the tail's first byte, each with the
    // size of its output.
    let payloads: [(&[u8], usize); 3] = [
        (&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x00], 5),
        (&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], 5),
        (&[0xfb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x19], 7),
    ];
    // As in `messages_read_alike_at_every_split`, the stream test keeps 15 bits when sampled.
    let windows: &[u8] = if sampled() { &[9] } else { &[9, 15] };
    for &window_bits in windows {
        let options = DecompressorOptions {
            format: Format::Raw,
            window_bits,
            size_limit: None,
        };
        // Under Miri, alone or after an earlier message, in turn by payload.
        let befores = [None, Some(payloads[1].0)];
        for (index, (payload, output_size)) in payloads.into_iter().enumerate() {
            for before in befores {
                if cfg!(miri) && before.is_some() != (index % 2 == 1) {
                    continue;
                }
                for payload in variants(payload) {
                    let payload = (&payload[..], output_size);
                    check_message(options, messages, before, payload, &mut random);
                }
            }
        }
    }
}

#[test]
fn streams_read_alike_at_every_split() {
    let mut random = Random(0xd1b5_4a32_d192_ed03);
    let contents = contents(&mut random);
    for format in [Format::Raw, Format::Zlib, Format::Gzip] {
        let compressor_options = CompressorOptions {
            format,
            ..CompressorOptions::default()
        };
        let options = DecompressorOptions {
            format,
            ..DecompressorOptions::default()
        };
        let compress = |input: &[u8]| {
            let mut compressor = Compressor::new(compressor_options).unwrap();
            let mut output = vec![0; compressor.bound(input.len())];
            let progress = compressor
                .compress(input, &mut output, Flush::Finish)
                .unwrap();
            assert!(progress.finished);
            output.truncate(progress.written_size);
            output
        };
        for content in &contents {
            let stream = compress(content);
            for input in variants(&stream) {
                check_stream(options, (&input, content.len()), &mut random);
            }
            // Two gzip members, or a stream with another after it.
            check_stream(
                options,
                (
                    &[&stream[..], &compress(b"Hello")].concat(),
                    content.len() + 5,
                ),
                &mut random,
            );
        }
    }
}

#[test]
fn a_corrupt_stream_past_its_limit_reads_alike_at_every_split() {
    // Five bytes, "hello", then a wrong Adler-32: past a limit of four bytes, and corrupt.
    let input = [
        0x48, 0x89, 0xcb, 0xc8, 0xc9, 0xc9, 0xcf, 0x07, 0x00, 0x06, 0x4e, 0x12, 0x1f,
    ];
    let options = DecompressorOptions {
        format: Format::Zlib,
        window_bits: 15,
        size_limit: Some(4),
    };
    let mut random = Random(0x0123_4567_89ab_cdef);
    check_stream(options, (&input, 5), &mut random);
    let messages = Messages {
        end: MessageEnd::Finish,
        context_takeover: false,
    };
    check_message(options, messages, None, (&input, 5), &mut random);
}

#[test]
fn a_distance_past_a_small_window_reads_alike_at_every_split() {
    // A raw stream, found by fuzzing, whose distances go back further than a 512-byte window, which
    // RFC 1951 §3.2 makes invalid: refused at the first such distance, whatever the room.
    let input = [
        0x2a, 0x2a, 0x2a, 0x2a, 0x2a, 0xf8, 0xff, 0xfe, 0x00, 0x2a, 0x2a, 0x2a, 0x2a, 0x59, 0x3d,
        0x2a, 0x2a, 0x2a, 0xf8, 0xff, 0xfe, 0x00, 0x2a, 0x6a, 0x2a, 0x2a, 0x2a, 0x3d, 0x2a, 0x3f,
        0x2a, 0x32, 0x2a, 0xdc, 0x3f, 0x65, 0x00, 0x44, 0x85, 0xff, 0x00, 0x13, 0x00, 0x00, 0xe9,
        0x2d, 0xd2, 0x76,
    ];
    let options = DecompressorOptions {
        format: Format::Raw,
        window_bits: 9,
        size_limit: None,
    };
    let mut decompressor = Decompressor::new(options).unwrap();
    let outcome = read_stream(&mut decompressor, &[&input], &mut Rooms::new(&[1 << 16]));
    let reason = "invalid distance too far back";
    assert!(
        matches!(
            outcome,
            Outcome::Error {
                error: DecompressError::InvalidData { reason: r },
                ..
            } if r == reason
        ),
        "{outcome:?}"
    );
    let mut random = Random(0x5851_f42d_4c95_7f2d);
    check_stream(options, (&input, 1054), &mut random);
}
