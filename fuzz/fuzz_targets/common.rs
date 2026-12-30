// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#![allow(dead_code)]
//! Options and chunking chosen by the fuzzer.

use arbitrary::Arbitrary;
use base_deflate::{
    CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush, Format, MessageDecompressor, Strategy,
};

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzFormat {
    Raw,
    Zlib,
    Gzip,
}

impl From<FuzzFormat> for Format {
    fn from(format: FuzzFormat) -> Self {
        match format {
            FuzzFormat::Raw => Format::Raw,
            FuzzFormat::Zlib => Format::Zlib,
            FuzzFormat::Gzip => Format::Gzip,
        }
    }
}

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzStrategy {
    Default,
    Filtered,
    HuffmanOnly,
    Rle,
    Fixed,
}

impl From<FuzzStrategy> for Strategy {
    fn from(strategy: FuzzStrategy) -> Self {
        match strategy {
            FuzzStrategy::Default => Strategy::Default,
            FuzzStrategy::Filtered => Strategy::Filtered,
            FuzzStrategy::HuffmanOnly => Strategy::HuffmanOnly,
            FuzzStrategy::Rle => Strategy::Rle,
            FuzzStrategy::Fixed => Strategy::Fixed,
        }
    }
}

#[derive(Debug, Clone, Copy, Arbitrary)]
pub enum FuzzFlush {
    None,
    Partial,
    Sync,
    Full,
    Block,
}

impl From<FuzzFlush> for Flush {
    fn from(flush: FuzzFlush) -> Self {
        match flush {
            FuzzFlush::None => Flush::None,
            FuzzFlush::Partial => Flush::Partial,
            FuzzFlush::Sync => Flush::Sync,
            FuzzFlush::Full => Flush::Full,
            FuzzFlush::Block => Flush::Block,
        }
    }
}

/// Options in range, chosen from arbitrary bytes.
#[derive(Debug, Clone, Copy, Arbitrary)]
pub struct Options {
    pub format: FuzzFormat,
    pub level: u8,
    pub window_bits: u8,
    pub memory_level: u8,
    pub hash_bits: Option<u8>,
    pub strategy: FuzzStrategy,
}

impl Options {
    pub fn compressor(&self) -> CompressorOptions {
        CompressorOptions {
            format: self.format.into(),
            level: self.level % 10,
            window_bits: 9 + self.window_bits % 7,
            memory_level: 1 + self.memory_level % 9,
            hash_bits: self.hash_bits.map(|bits| 8 + bits % 9),
            strategy: self.strategy.into(),
        }
    }

    pub fn decompressor(&self) -> DecompressorOptions {
        DecompressorOptions {
            format: self.format.into(),
            window_bits: 9 + self.window_bits % 7,
            size_limit: None,
        }
    }
}

/// Splits `size` bytes into pieces of the given sizes, each at least 1, cycling.
pub fn pieces(sizes: &[u16], size: usize) -> impl Iterator<Item = core::ops::Range<usize>> + '_ {
    let mut start = 0;
    let mut index = 0;
    core::iter::from_fn(move || {
        if start >= size {
            return None;
        }
        let piece = sizes.get(index % sizes.len().max(1)).map_or(size, |&piece| usize::from(piece).max(1));
        index += 1;
        let end = (start + piece).min(size);
        let range = start..end;
        start = end;
        Some(range)
    })
}

/// The result of decompressing with zlib-ng in one call.
pub struct NgResult {
    pub code: i32,
    pub output: Vec<u8>,
    pub read_size: usize,
    pub message: String,
}

/// Decompresses `input` with zlib-ng in one call, writing at most `output_size_limit` bytes.
pub fn ng_decompress(input: &[u8], window_bits: i32, output_size_limit: usize) -> NgResult {
    use core::mem::MaybeUninit;
    use core::ptr::addr_of_mut;

    let mut output = vec![0u8; output_size_limit];
    // zlib reads null allocator functions as its defaults, but they are not valid Rust function
    // pointers, so the stream is only ever reached through a raw pointer.
    let mut stream = Box::new(MaybeUninit::<libz_sys::z_stream>::zeroed());
    let stream = stream.as_mut_ptr();
    // SAFETY: `stream` points to a zeroed stream, which is what `inflateInit2_` expects, and the
    // version and size are libz-sys's own.
    let code = unsafe {
        libz_sys::inflateInit2_(
            stream,
            window_bits,
            libz_sys::zlibVersion(),
            core::mem::size_of::<libz_sys::z_stream>() as i32,
        )
    };
    assert_eq!(code, libz_sys::Z_OK);
    // SAFETY: `stream` is valid for writes, and its fields are written through the pointer
    // without making a reference to the stream.
    unsafe {
        addr_of_mut!((*stream).next_in).write(input.as_ptr().cast_mut());
        addr_of_mut!((*stream).avail_in).write(input.len() as u32);
        addr_of_mut!((*stream).next_out).write(output.as_mut_ptr());
        addr_of_mut!((*stream).avail_out).write(output.len() as u32);
    }
    // SAFETY: the stream was initialized above, and its pointers cover `input` and `output`.
    let code = unsafe { libz_sys::inflate(stream, libz_sys::Z_FINISH) };
    // SAFETY: zlib has initialized these fields, which are plain data.
    let (message, total_out, total_in) =
        unsafe { ((*stream).msg, (*stream).total_out, (*stream).total_in) };
    let message = if message.is_null() {
        String::new()
    } else {
        // SAFETY: zlib-ng's messages are static, nul-terminated strings.
        unsafe { core::ffi::CStr::from_ptr(message) }.to_string_lossy().into_owned()
    };
    output.truncate(total_out as usize);
    // SAFETY: the stream was initialized above and is not used again.
    unsafe { libz_sys::inflateEnd(stream) };
    NgResult { code, output, read_size: total_in as usize, message }
}

/// Output sizes for successive calls: the given sizes, each at least 1, cycling, or 64 KiB each
/// when none are given.
pub fn output_sizes(sizes: &[u16]) -> impl Iterator<Item = usize> + '_ {
    let mut index = 0;
    core::iter::from_fn(move || {
        let size = sizes.get(index % sizes.len().max(1)).map_or(1 << 16, |&size| usize::from(size).max(1));
        index += 1;
        Some(size)
    })
}

/// A zlib-ng decompressor, driven call by call as base-deflate's is.
pub struct NgInflater {
    stream: Box<core::mem::MaybeUninit<libz_sys::z_stream>>,
}

/// What one call to zlib-ng's `inflate` did.
#[derive(Debug)]
pub struct NgProgress {
    pub code: i32,
    pub read_size: usize,
    pub written_size: usize,
    pub message: String,
}

impl NgInflater {
    pub fn new(window_bits: i32) -> Self {
        // zlib reads null allocator functions as its defaults, but they are not valid Rust
        // function pointers, so the stream is only ever reached through a raw pointer.
        let mut stream = Box::new(core::mem::MaybeUninit::<libz_sys::z_stream>::zeroed());
        // SAFETY: the stream is zeroed, which is what `inflateInit2_` expects, and the version
        // and size are libz-sys's own.
        let code = unsafe {
            libz_sys::inflateInit2_(
                stream.as_mut_ptr(),
                window_bits,
                libz_sys::zlibVersion(),
                core::mem::size_of::<libz_sys::z_stream>() as i32,
            )
        };
        assert_eq!(code, libz_sys::Z_OK);
        Self { stream }
    }

    pub fn inflate(&mut self, input: &[u8], output: &mut [u8]) -> NgProgress {
        use core::ptr::addr_of_mut;
        let stream = self.stream.as_mut_ptr();
        // SAFETY: the stream was initialized by `new`; its fields are written through the
        // pointer, and its buffers cover `input` and `output` for this call only.
        unsafe {
            addr_of_mut!((*stream).next_in).write(input.as_ptr().cast_mut());
            addr_of_mut!((*stream).avail_in).write(input.len() as u32);
            addr_of_mut!((*stream).next_out).write(output.as_mut_ptr());
            addr_of_mut!((*stream).avail_out).write(output.len() as u32);
        }
        // SAFETY: as above.
        let code = unsafe { libz_sys::inflate(stream, libz_sys::Z_NO_FLUSH) };
        // SAFETY: zlib has initialized these fields, which are plain data.
        let (message, avail_in, avail_out) =
            unsafe { ((*stream).msg, (*stream).avail_in, (*stream).avail_out) };
        let message = if message.is_null() {
            String::new()
        } else {
            // SAFETY: zlib-ng's messages are static, nul-terminated strings.
            unsafe { core::ffi::CStr::from_ptr(message) }.to_string_lossy().into_owned()
        };
        NgProgress {
            code,
            read_size: input.len() - avail_in as usize,
            written_size: output.len() - avail_out as usize,
            message,
        }
    }
}

impl Drop for NgInflater {
    fn drop(&mut self) {
        // SAFETY: the stream was initialized by `new` and is not used again.
        unsafe { libz_sys::inflateEnd(self.stream.as_mut_ptr()) };
    }
}

/// Splits `size` bytes into pieces of the given sizes, cycling, where a 0 is an empty piece. Sizes
/// that are all 0 give one piece.
pub fn pieces_with_empty(sizes: &[u16], size: usize) -> Vec<core::ops::Range<usize>> {
    if sizes.iter().all(|&piece| piece == 0) {
        return vec![0..size];
    }
    let mut pieces = Vec::new();
    let mut start = 0;
    for &piece in sizes.iter().cycle() {
        if start >= size {
            break;
        }
        let end = (start + usize::from(piece)).min(size);
        pieces.push(start..end);
        start = end;
    }
    pieces
}

/// Output rooms of the given sizes, cycling, where a 0 is an empty room. Sizes that are all 0
/// give rooms of 64 KiB.
pub fn rooms(sizes: &[u16]) -> impl Iterator<Item = usize> + '_ {
    let all_empty = sizes.iter().all(|&size| size == 0);
    let mut index = 0;
    core::iter::from_fn(move || {
        let size = if all_empty {
            1 << 16
        } else {
            usize::from(sizes[index % sizes.len()])
        };
        index += 1;
        Some(size)
    })
}

/// How far past a split read's output limit a whole read, with rooms of 64 KiB, goes before it
/// stops: more than any room, so that a split read's error can't come after the whole read
/// stopped.
pub const WHOLE_EXTRA_SIZE: usize = 1 << 17;

/// What reading an input came to.
#[derive(Debug, PartialEq)]
pub enum Outcome {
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
    /// Output that passed the read's output limit, so far.
    Large(Vec<u8>),
}

/// Whether `a` and `b` agree as far as both go.
fn prefixes_agree(a: &[u8], b: &[u8]) -> bool {
    let size = a.len().min(b.len());
    a[..size] == b[..size]
}

impl Outcome {
    /// Whether `self`, a split read, is what `whole` gave, a read of the input whole whose output
    /// limit is `WHOLE_EXTRA_SIZE` larger.
    pub fn agrees(&self, whole: &Outcome) -> bool {
        match (self, whole) {
            (Outcome::Large(split), Outcome::Large(whole)) => prefixes_agree(split, whole),
            (Outcome::Large(split), Outcome::Finished(whole) | Outcome::Unfinished(whole)) => whole.starts_with(split),
            (Outcome::Finished(split) | Outcome::Unfinished(split), Outcome::Large(whole)) => split.starts_with(whole),
            // The whole read's error may come after the split read stopped, but no further than
            // the failing call could have written.
            (Outcome::Large(split), Outcome::Error { output: whole, unreported_size_limit, .. }) => {
                prefixes_agree(split, whole) && split.len() <= whole.len() + unreported_size_limit
            }
            // The same error at the same place, as far as each read reported it.
            (
                Outcome::Error { error: split_error, output: split, unreported_size_limit: split_unreported_size_limit },
                Outcome::Error { error, output: whole, unreported_size_limit },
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

/// Reads one message from `fragments`, with output rooms of the sizes `rooms` gives, until it
/// finishes, fails, or passes `output_size_limit` bytes. Checks that an error stays.
pub fn read_message(
    decompressor: &mut MessageDecompressor,
    fragments: &[&[u8]],
    rooms: &mut (impl Iterator<Item = usize> + ?Sized),
    output_size_limit: usize,
) -> Outcome {
    let mut output = Vec::new();
    loop {
        let room = rooms.next().unwrap();
        let start = output.len();
        output.resize(start + room, 0);
        match decompressor.decompress_message(fragments, &mut output[start..]) {
            Ok(progress) => {
                assert!(progress.written_size <= room);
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
                assert_eq!(decompressor.decompress_message(fragments, &mut [0; 8]), Err(error));
                // A failing call reports nothing, so what it wrote is left out.
                output.truncate(start);
                return Outcome::Error { error, output, unreported_size_limit: room };
            }
        }
    }
}

/// The bytes a stream's failing call wrote into its room of `room` bytes, given the decompressor's
/// `total_written_size` before it.
pub fn failed_call_size(decompressor: &Decompressor, before_size: u64, room: usize) -> usize {
    let size = (decompressor.total_written_size() - before_size) as usize;
    assert!(size <= room, "{size} > {room}");
    size
}

/// Reads a stream from `chunks`, one call or more for each, then with no input until the output
/// stops, with output rooms of the sizes `rooms` gives, until it fails or passes
/// `output_size_limit` bytes. Checks that an error stays.
pub fn read_stream(
    decompressor: &mut Decompressor,
    chunks: &[&[u8]],
    rooms: &mut (impl Iterator<Item = usize> + ?Sized),
    output_size_limit: usize,
) -> Outcome {
    let mut output = Vec::new();
    let mut finished = false;
    let mut stalled_count = 0;
    for &chunk in chunks.iter().chain([&[][..]].iter()) {
        let mut rest = chunk;
        loop {
            let room = rooms.next().unwrap();
            let start = output.len();
            output.resize(start + room, 0);
            let before_size = decompressor.total_written_size();
            match decompressor.decompress(rest, &mut output[start..]) {
                Ok(progress) => {
                    assert!(progress.written_size <= room && progress.read_size <= rest.len());
                    output.truncate(start + progress.written_size);
                    rest = &rest[progress.read_size..];
                    finished = progress.finished;
                    if output.len() > output_size_limit {
                        return Outcome::Large(output);
                    }
                    // Room left over means the call wrote all it could. A call may read nothing
                    // as it moves to the stream's end, but not again and again.
                    if room > 0 && progress.written_size < room {
                        if rest.is_empty() {
                            break;
                        }
                        stalled_count = if progress.read_size == 0 { stalled_count + 1 } else { 0 };
                        assert!(stalled_count < 3, "calls with input and room read nothing: {rest:x?}");
                    }
                }
                Err(error) => {
                    output.truncate(start + failed_call_size(decompressor, before_size, room));
                    assert_eq!(decompressor.decompress(rest, &mut [0; 8]), Err(error));
                    return Outcome::Error { error, output, unreported_size_limit: 0 };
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
