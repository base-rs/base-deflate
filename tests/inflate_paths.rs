// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Decompression paths that the ported tests leave out: streams given a byte at a time, with
//! calls that bring no input between, into a byte of output at a time; hand-built blocks with
//! invalid codes where the fast path decodes them; a distance code long enough to empty the bit
//! buffer; and dictionaries given when they weren't asked for or don't match. Each compares
//! base-deflate with zlib-ng.

mod support;

use base_deflate::{
    CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Format, Strategy,
};
use support::{Decompress, Failure, NgDecompressor, compress, same_decompression};

const LCET10: &[u8] = include_bytes!("data/lcet10.txt");

/// Writes DEFLATE's bit stream: values from their least significant bit, Huffman codes from
/// their most significant bit (RFC 1951 §3.1.1).
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl Bits {
    fn value(&mut self, value: u32, count: u32) -> &mut Self {
        self.buffer |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.bytes.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
        self
    }

    fn code(&mut self, (code, length): (u32, u32)) -> &mut Self {
        self.value(code.reverse_bits() >> (32 - length), length)
    }

    fn align(&mut self) -> &mut Self {
        let padding = (8 - self.count % 8) % 8;
        self.value(0, padding)
    }

    fn finish(&mut self) -> Vec<u8> {
        self.align();
        core::mem::take(&mut self.bytes)
    }
}

/// The fixed literal/length code for `symbol` (RFC 1951 §3.2.6), as (code, length).
fn fixed_literal(symbol: u32) -> (u32, u32) {
    match symbol {
        0..=143 => (0x30 + symbol, 8),
        144..=255 => (0x190 + symbol - 144, 9),
        256..=279 => (symbol - 256, 7),
        _ => (0xc0 + symbol - 280, 8),
    }
}

/// The canonical codes for `lengths` (RFC 1951 §3.2.2), as (code, length), 0 for unused symbols.
fn canonical(lengths: &[u32]) -> Vec<(u32, u32)> {
    let mut length_count = [0u32; 16];
    for &length in lengths {
        length_count[length as usize] += 1;
    }
    length_count[0] = 0;
    let mut next_code = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + length_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    lengths
        .iter()
        .map(|&length| {
            let code = next_code[length as usize];
            next_code[length as usize] += 1;
            (code, length)
        })
        .collect()
}

/// The order of the code length code's lengths in a dynamic block header.
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// A dynamic block's header, after its first three bits: the counts, then the code length code's lengths
/// `code_length_lengths`, by symbol, then `lengths`, the literal/length and distance code lengths
/// as code length symbols with their extra bits, (symbol, extra, extra bits).
fn dynamic_header(
    bits: &mut Bits,
    literal_count: u32,
    distance_count: u32,
    code_length_lengths: [u32; 19],
    lengths: &[(u32, u32, u32)],
) {
    bits.value(literal_count - 257, 5)
        .value(distance_count - 1, 5)
        .value(19 - 4, 4);
    for symbol in CODE_LENGTH_ORDER {
        bits.value(code_length_lengths[symbol], 3);
    }
    let codes = canonical(&code_length_lengths);
    for &(symbol, extra, extra_bits) in lengths {
        bits.code(codes[symbol as usize]).value(extra, extra_bits);
    }
}

/// A dynamic block's header, after its first three bits, with these literal/length and distance
/// code lengths, each sent as itself with a code length code of 4 bits for 0 to 15.
fn plain_dynamic_header(bits: &mut Bits, literal_lengths: &[u32], distance_lengths: &[u32]) {
    let mut code_length_lengths = [4; 19];
    code_length_lengths[16..].fill(0);
    let lengths: Vec<_> = literal_lengths
        .iter()
        .chain(distance_lengths)
        .map(|&length| (length, 0, 0))
        .collect();
    dynamic_header(
        bits,
        literal_lengths.len() as u32,
        distance_lengths.len() as u32,
        code_length_lengths,
        &lengths,
    );
}

/// What decompressing did: the output, and the failure that stopped it, if any.
type Outcome = (Vec<u8>, Option<Failure>);

/// Decompresses `input` with base-deflate and zlib-ng, `input_step` bytes at a time into output
/// `output_step` bytes at a time, each call after one with no input and one with neither input
/// nor room for output, and checks that both do the same. Asked for a dictionary by a zlib header, it gives `dictionary`.
#[track_caller]
fn stepped(
    input: &[u8],
    format: Format,
    input_step: usize,
    output_step: usize,
    dictionary: &[u8],
) -> Outcome {
    same_decompression(format, 15, |decompressor| {
        let mut output = Vec::new();
        let mut room = vec![0u8; output_step];
        let mut read_size = 0;
        loop {
            for (size, room_size) in [(0, output_step), (0, 0), (input_step, output_step)] {
                let end = Ord::min(read_size + size, input.len());
                let room = &mut room[..room_size];
                match decompressor.decompress(&input[read_size..end], room) {
                    Ok(progress) => {
                        read_size += progress.read_size;
                        output.extend_from_slice(&room[..progress.written_size]);
                        if progress.finished {
                            return (output, None);
                        }
                        let stuck = progress.read_size == 0 && progress.written_size == 0;
                        if stuck && end == input.len() && room_size != 0 {
                            return (output, Some(Failure::Other("input ended".into())));
                        }
                    }
                    Err(Failure::DictionaryNeeded(_)) if !dictionary.is_empty() => {
                        // The call read the zlib header, with the dictionary's ID: 6 bytes.
                        read_size = 6;
                        assert!(decompressor.set_dictionary(dictionary));
                    }
                    Err(failure) => return (output, Some(failure)),
                }
            }
        }
    })
}

/// A gzip header with a name and a comment but no header CRC, given a byte at a time: each
/// field is left half read when the input runs out, and the comment is reached by a call with no
/// input.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn gzip_name_and_comment_in_pieces() {
    let input = &LCET10[..2000];
    let options = CompressorOptions {
        format: Format::Gzip,
        ..CompressorOptions::default()
    };
    let compressed = compress(input, options);
    // FNAME and FCOMMENT, then the fields after the 10-byte header.
    let mut stream = compressed[..10].to_vec();
    stream[3] = 0x08 | 0x10;
    stream.extend_from_slice(b"lcet10.txt\0a comment\0");
    stream.extend_from_slice(&compressed[10..]);
    for input_step in [1, 3] {
        assert_eq!(
            stepped(&stream, Format::Gzip, input_step, 1, &[]),
            (input.to_vec(), None)
        );
    }
}

/// Stored, fixed and dynamic blocks, and a zlib header naming a dictionary, given a byte at a
/// time into a byte of output at a time: every field of every block, and every code, is left
/// half read when the input runs out, and every literal finds the output full.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn streams_a_byte_at_a_time() {
    let input = &LCET10[..20_000];
    let dictionary = &LCET10[30_000..31_000];
    for (level, strategy, format, dictionary) in [
        (0, Strategy::Default, Format::Raw, &[][..]),
        (6, Strategy::Fixed, Format::Raw, &[][..]),
        (9, Strategy::Default, Format::Raw, &[][..]),
        (6, Strategy::Default, Format::Zlib, dictionary),
    ] {
        let options = CompressorOptions {
            format,
            level,
            strategy,
            ..CompressorOptions::default()
        };
        let mut compressor = base_deflate::Compressor::new(options).unwrap();
        if !dictionary.is_empty() {
            compressor.set_dictionary(dictionary).unwrap();
        }
        let mut compressed = vec![0; compressor.bound(input.len())];
        let progress = compressor
            .compress(input, &mut compressed, base_deflate::Flush::Finish)
            .unwrap();
        assert!(progress.finished);
        compressed.truncate(progress.written_size);
        assert_eq!(
            stepped(&compressed, format, 1, 1, dictionary),
            (input.to_vec(), None),
            "level {level}, {strategy:?}, {format:?}"
        );
    }
}

/// A code length repeat, of the previous length (16) or of zeros (17), that runs past the
/// literal/length and distance codes is refused, read at once or a byte at a time.
#[test]
fn bit_length_repeats_past_the_end_are_refused() {
    // A code length code with 1, 16 and 17 only: 257 literal/length codes and 1 distance code,
    // 258 lengths, of which a 1 and 25 runs of 10 zeros make 251, and 5 more zeros 256.
    let mut code_length_lengths = [0; 19];
    code_length_lengths[1] = 1;
    code_length_lengths[16] = 2;
    code_length_lengths[17] = 2;
    let mut lengths = vec![(1, 0, 0)];
    lengths.extend([(17, 7, 3); 25]);
    lengths.push((17, 2, 3));
    for (last, repeat) in [((16, 0, 2), "previous"), ((17, 5, 3), "zeros")] {
        // Then 3 more of the previous length, or 8 more zeros, 259 or more.
        let mut with_last = lengths.clone();
        with_last.push(last);
        let mut bits = Bits::default();
        bits.value(0, 1).value(2, 2);
        dynamic_header(&mut bits, 257, 1, code_length_lengths, &with_last);
        let stream = bits.finish();
        let refused = (
            Vec::new(),
            Some(Failure::InvalidData("invalid bit length repeat".into())),
        );
        for input_step in [1, stream.len()] {
            assert_eq!(
                stepped(&stream, Format::Raw, input_step, 64, &[]),
                refused,
                "repeat of {repeat}"
            );
        }
    }
}

/// Fixed distance codes 30 and 31 are invalid: decoded a byte at a time, after 0 to 7 9-bit
/// literals so that they start at every bit of a byte, and by the fast path, with at least 15
/// bytes of input after them and room for 260 bytes of output, the fast path's minimum. So are
/// fixed literal/length codes 286 and 287.
#[test]
fn invalid_fixed_codes_are_refused() {
    for (symbols, reason) in [
        (&[(257, Some(30))][..], "invalid distance code"),
        (&[(258, Some(31))][..], "invalid distance code"),
        (&[(286, None)][..], "invalid literal/length code"),
        (&[(287, None)][..], "invalid literal/length code"),
    ] {
        for literals in 0..8 {
            let mut bits = Bits::default();
            bits.value(1, 1).value(1, 2);
            for _ in 0..literals {
                bits.code(fixed_literal(200));
            }
            for &(symbol, distance) in symbols {
                bits.code(fixed_literal(symbol));
                if let Some(distance) = distance {
                    bits.code((distance, 5));
                }
            }
            let mut stream = bits.finish();
            stream.extend([0; 32]);
            let refused = Some(Failure::InvalidData(reason.into()));
            for (input_step, output_step) in [(1, 1), (stream.len(), 1024)] {
                let (output, failure) = stepped(&stream, Format::Raw, input_step, output_step, &[]);
                assert_eq!(failure, refused, "{symbols:?} after {literals} literals");
                // The literals written by calls before the one that fails, which reports none.
                assert!(output.len() <= literals && output.iter().all(|&byte| byte == 200));
            }
        }
    }
}

/// The fast path refills its bit buffer once per symbol group, so a group can leave it with
/// fewer bits than the literal/length table's: two 9-bit literals, a 9-bit length code, and a
/// 15-bit distance code with 13 extra bits use 55 of the 56 to 63 bits a refill leaves, and the
/// next group has to read its first code after refilling. The distances reach back past 16 KiB,
/// into a stored block of 32 KiB, the window.
#[test]
fn distance_codes_that_empty_the_bit_buffer() {
    let history: Vec<u8> = LCET10[..1 << 15].to_vec();
    let mut bits = Bits::default();
    bits.value(0, 1).value(0, 2).align();
    let size = history.len() as u32;
    bits.value(size, 16).value(!size & 0xffff, 16);
    let mut stream = bits.finish();
    stream.extend_from_slice(&history);

    // Literals 0 to 225 in 8 bits, the rest, the end of block and the lengths in 9; distance
    // codes 0 to 13 in 1 to 14 bits, 28 and 29 in 15.
    let literal_lengths: Vec<u32> = (0..286)
        .map(|symbol| if symbol < 226 { 8 } else { 9 })
        .collect();
    let mut distance_lengths = vec![0; 30];
    for (code, length) in distance_lengths[..14].iter_mut().zip(1..) {
        *code = length;
    }
    distance_lengths[28] = 15;
    distance_lengths[29] = 15;
    let mut bits = Bits::default();
    bits.value(1, 1).value(2, 2);
    plain_dynamic_header(&mut bits, &literal_lengths, &distance_lengths);
    let literal_codes = canonical(&literal_lengths);
    let distance_codes = canonical(&distance_lengths);

    let mut expected = history.clone();
    for group in 0..12u32 {
        bits.code(literal_codes[230]).code(literal_codes[230]);
        expected.extend([230, 230]);
        // Length 3, then distance code 28, 16385 and up, or 29, 24577 and up.
        bits.code(literal_codes[257]);
        let (code, base) = if group % 2 == 0 {
            (28, 16385)
        } else {
            (29, 24577)
        };
        let extra = (group * 997) % 8192;
        bits.code(distance_codes[code]).value(extra, 13);
        let distance = (base + extra) as usize;
        for _ in 0..3 {
            expected.push(expected[expected.len() - distance]);
        }
    }
    bits.code(literal_codes[256]);
    let mut stream = [stream, bits.finish()].concat();
    // A last, empty stored block.
    stream.extend([0x01, 0x00, 0x00, 0xff, 0xff]);

    assert_eq!(
        stepped(&stream, Format::Raw, stream.len(), 1 << 16, &[]),
        (expected, None)
    );
}

/// A zlib stream takes its dictionary only once it has asked for it, and only the one it named;
/// a raw stream takes one before it starts. Refused, the decompressor can still be given the
/// right one.
#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng, which is C")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn dictionaries_given_out_of_turn_are_refused() {
    let dictionary = b"a dictionary of words in the input";
    let input = b"the input has words of a dictionary in it, words of the input";
    let options = CompressorOptions {
        format: Format::Zlib,
        ..CompressorOptions::default()
    };
    let mut compressor = base_deflate::Compressor::new(options).unwrap();
    compressor.set_dictionary(dictionary).unwrap();
    let mut compressed = vec![0; 256];
    let progress = compressor
        .compress(input, &mut compressed, base_deflate::Flush::Finish)
        .unwrap();
    compressed.truncate(progress.written_size);

    let zlib = DecompressorOptions {
        format: Format::Zlib,
        window_bits: 15,
        size_limit: None,
    };
    let mut decompressor = Decompressor::new(zlib).unwrap();
    let mut ng = NgDecompressor::new(Format::Zlib, 15).unwrap();
    // Before the header asks for it.
    assert_eq!(
        decompressor.set_dictionary(dictionary),
        Err(DecompressError::Dictionary)
    );
    assert!(!Decompress::set_dictionary(&mut ng, dictionary));

    let mut output = [0u8; 256];
    let asked = Err(DecompressError::DictionaryNeeded {
        dictionary_id: u32::from_be_bytes(compressed[2..6].try_into().unwrap()),
    });
    assert_eq!(decompressor.decompress(&compressed, &mut output), asked);
    assert!(matches!(
        Decompress::decompress(&mut ng, &compressed, &mut output),
        Err(Failure::DictionaryNeeded(_))
    ));
    // Not the one the header named.
    assert_eq!(
        decompressor.set_dictionary(b"another dictionary"),
        Err(DecompressError::Dictionary)
    );
    assert!(!Decompress::set_dictionary(&mut ng, b"another dictionary"));

    decompressor.set_dictionary(dictionary).unwrap();
    assert!(Decompress::set_dictionary(&mut ng, dictionary));
    let progress = decompressor
        .decompress(&compressed[6..], &mut output)
        .unwrap();
    assert!(progress.finished);
    assert_eq!(&output[..progress.written_size], input);
    let ng_progress = Decompress::decompress(&mut ng, &compressed[6..], &mut output).unwrap();
    assert!(ng_progress.finished);
    assert_eq!(&output[..ng_progress.written_size], input);
}
