// Released under the zlib License.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! What the tests share: zlib-ng, through libz-sys in its zlib-compatible build, behind a safe
//! interface shaped like base-deflate's, and helpers to run the same steps through both.
//!
//! Derived from zlib-rs's `test-libz-rs-sys/src/helpers.rs`.

// Each test file uses part of this module.
#![allow(dead_code)]

use core::ffi::{CStr, c_int};
use core::mem::MaybeUninit;

use base_deflate::{
    CompressError, Compressor, CompressorOptions, DecompressError, Decompressor,
    DecompressorOptions, Flush, Format, Progress, Strategy,
};
use libz_sys as ng;

/// A zlib return code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Ok,
    StreamEnd,
    NeedDict,
    StreamError,
    DataError,
    MemError,
    BufError,
    Other(c_int),
}

impl From<c_int> for Code {
    fn from(code: c_int) -> Self {
        match code {
            ng::Z_OK => Code::Ok,
            ng::Z_STREAM_END => Code::StreamEnd,
            ng::Z_NEED_DICT => Code::NeedDict,
            ng::Z_STREAM_ERROR => Code::StreamError,
            ng::Z_DATA_ERROR => Code::DataError,
            ng::Z_MEM_ERROR => Code::MemError,
            ng::Z_BUF_ERROR => Code::BufError,
            other => Code::Other(other),
        }
    }
}

/// zlib's `windowBits` for a format: negative for raw DEFLATE, plus 16 for gzip.
pub fn ng_window_bits(format: Format, window_bits: u8) -> c_int {
    let window_bits = c_int::from(window_bits);
    match format {
        Format::Raw => -window_bits,
        Format::Zlib => window_bits,
        Format::Gzip => window_bits + 16,
    }
}

fn strategy_code(strategy: Strategy) -> c_int {
    match strategy {
        Strategy::Default => ng::Z_DEFAULT_STRATEGY,
        Strategy::Filtered => ng::Z_FILTERED,
        Strategy::HuffmanOnly => ng::Z_HUFFMAN_ONLY,
        Strategy::Rle => ng::Z_RLE,
        Strategy::Fixed => ng::Z_FIXED,
    }
}

fn flush_code(flush: Flush) -> c_int {
    match flush {
        Flush::None => ng::Z_NO_FLUSH,
        Flush::Partial => ng::Z_PARTIAL_FLUSH,
        Flush::Sync => ng::Z_SYNC_FLUSH,
        Flush::Full => ng::Z_FULL_FLUSH,
        Flush::Block => ng::Z_BLOCK,
        Flush::Finish => ng::Z_FINISH,
    }
}

/// A `z_stream`, boxed, since zlib-ng's state points back at it.
///
/// The stream starts zeroed, which zlib-ng reads as "use your own allocator". A null function
/// pointer is not a valid Rust value, so the stream is never a `z_stream` to Rust: it stays
/// `MaybeUninit`, and its fields are reached only through raw pointers, never through a reference
/// to the whole stream.
struct Stream(Box<MaybeUninit<ng::z_stream>>);

impl Stream {
    fn zeroed() -> Self {
        Self(Box::new(MaybeUninit::zeroed()))
    }

    fn as_mut_ptr(&mut self) -> *mut ng::z_stream {
        self.0.as_mut_ptr()
    }

    #[allow(
        clippy::unnecessary_cast,
        reason = "`adler` is a 64-bit `c_ulong` on 64-bit Unix and 32-bit elsewhere"
    )]
    fn adler(&self) -> u32 {
        // SAFETY: the pointer is to a live, zeroed or zlib-ng-initialized stream, and the field is
        // an integer, which every bit pattern is.
        unsafe { (&raw const (*self.0.as_ptr()).adler).read() as u32 }
    }

    #[allow(
        clippy::useless_conversion,
        reason = "`z_size` is a 32-bit `c_ulong` on Windows"
    )]
    fn total_in(&self) -> u64 {
        // SAFETY: as in `adler`.
        u64::from(unsafe { (&raw const (*self.0.as_ptr()).total_in).read() })
    }

    #[allow(
        clippy::useless_conversion,
        reason = "`z_size` is a 32-bit `c_ulong` on Windows"
    )]
    fn total_out(&self) -> u64 {
        // SAFETY: as in `adler`.
        u64::from(unsafe { (&raw const (*self.0.as_ptr()).total_out).read() })
    }

    fn msg(&self) -> *const core::ffi::c_char {
        // SAFETY: as in `adler`; the field is a pointer, null when zeroed.
        unsafe { (&raw const (*self.0.as_ptr()).msg).read() }
    }

    /// Points the stream at `input` and `output` for one call, runs `call`, and measures what it
    /// did.
    fn step(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        call: impl FnOnce(*mut ng::z_stream) -> c_int,
    ) -> NgProgress {
        let input_size = input.len();
        let output_size = output.len();
        let avail_in = ng::uInt::try_from(input_size).expect("input fits a uInt");
        let avail_out = ng::uInt::try_from(output_size).expect("output fits a uInt");
        let stream = self.as_mut_ptr();
        // SAFETY: `stream` points at a live stream, and the fields are written in place through
        // it. zlib-ng reads only `avail_in` bytes of `input` and writes only `avail_out` bytes of
        // `output`, which both outlive this call, and the pointers are cleared before returning.
        unsafe {
            (&raw mut (*stream).next_in).write(input.as_ptr().cast_mut());
            (&raw mut (*stream).avail_in).write(avail_in);
            (&raw mut (*stream).next_out).write(output.as_mut_ptr());
            (&raw mut (*stream).avail_out).write(avail_out);
        }
        let code = Code::from(call(stream));
        // SAFETY: as above.
        let (avail_in, avail_out) = unsafe {
            let left = (
                (&raw const (*stream).avail_in).read(),
                (&raw const (*stream).avail_out).read(),
            );
            (&raw mut (*stream).next_in).write(core::ptr::null_mut());
            (&raw mut (*stream).avail_in).write(0);
            (&raw mut (*stream).next_out).write(core::ptr::null_mut());
            (&raw mut (*stream).avail_out).write(0);
            left
        };
        NgProgress {
            read_size: input_size - avail_in as usize,
            written_size: output_size - avail_out as usize,
            code,
            room_left: avail_out != 0,
        }
    }
}

const STREAM_SIZE: c_int = core::mem::size_of::<ng::z_stream>() as c_int;

/// What a zlib-ng call did: the sizes as in [`Progress`], and its return code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NgProgress {
    pub read_size: usize,
    pub written_size: usize,
    pub code: Code,
    /// Whether the output had room left after the call.
    pub room_left: bool,
}

/// A zlib-ng compressor.
pub struct NgCompressor {
    stream: Stream,
}

impl NgCompressor {
    /// A compressor with `options`; zlib-ng has no `hash_bits`, its hash table always has
    /// `1 << 16` entries.
    pub fn new(options: &CompressorOptions) -> Result<Self, Code> {
        Self::with_params(
            c_int::from(options.level),
            ng_window_bits(options.format, options.window_bits),
            c_int::from(options.memory_level),
            strategy_code(options.strategy),
        )
    }

    /// A compressor with zlib's parameters, which may be invalid.
    pub fn with_params(
        level: c_int,
        window_bits: c_int,
        memory_level: c_int,
        strategy: c_int,
    ) -> Result<Self, Code> {
        let mut stream = Stream::zeroed();
        // SAFETY: `stream` is a zeroed, boxed `z_stream`, which takes zlib-ng's own allocator,
        // the version and size are zlib-ng's own, and the stream is ended in `drop`.
        let code = unsafe {
            ng::deflateInit2_(
                stream.as_mut_ptr(),
                level,
                ng::Z_DEFLATED,
                window_bits,
                memory_level,
                strategy,
                ng::zlibVersion(),
                STREAM_SIZE,
            )
        };
        match Code::from(code) {
            Code::Ok => Ok(Self { stream }),
            code => Err(code),
        }
    }

    /// One `deflate` call.
    pub fn deflate(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> NgProgress {
        self.stream.step(input, output, |stream| {
            // SAFETY: the stream is initialized and points at `input` and `output`, with their
            // sizes, for this call only.
            unsafe { ng::deflate(stream, flush_code(flush)) }
        })
    }

    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Code {
        let size = ng::uInt::try_from(dictionary.len()).unwrap();
        // SAFETY: the stream is initialized, and `dictionary` has `size` bytes.
        Code::from(unsafe {
            ng::deflateSetDictionary(self.stream.as_mut_ptr(), dictionary.as_ptr(), size)
        })
    }

    /// zlib-ng's `deflateBound`, or `None` where it wrapped in a 32-bit `c_ulong`, as on
    /// Windows and 32-bit targets: a bound smaller than its input.
    pub fn bound(&mut self, input_size: usize) -> Option<usize> {
        // SAFETY: the stream is initialized.
        let bound =
            unsafe { ng::deflateBound(self.stream.as_mut_ptr(), input_size as ng::uLong) as usize };
        (bound >= input_size).then_some(bound)
    }

    /// Writes a gzip header with these fields; `text` and `hcrc` are flags.
    pub fn set_gzip_header(&mut self, header: &mut NgGzipHeader) -> Code {
        header.raw.extra = header.extra.as_mut_ptr();
        header.raw.extra_len = header.extra.len() as ng::uInt;
        header.raw.name = header.name.as_mut_ptr();
        header.raw.comment = header.comment.as_mut_ptr();
        // SAFETY: the stream is initialized, and the header and its fields, which zlib-ng reads
        // while it writes the header, live as long as `header`, which the caller keeps until the
        // stream ends.
        Code::from(unsafe { ng::deflateSetHeader(self.stream.as_mut_ptr(), &mut *header.raw) })
    }

    pub fn reset(&mut self) {
        // SAFETY: the stream is initialized.
        let code = unsafe { ng::deflateReset(self.stream.as_mut_ptr()) };
        assert_eq!(Code::from(code), Code::Ok);
    }

    pub fn adler(&self) -> u32 {
        self.stream.adler()
    }

    pub fn total_in(&self) -> u64 {
        self.stream.total_in()
    }

    pub fn total_out(&self) -> u64 {
        self.stream.total_out()
    }
}

impl Drop for NgCompressor {
    fn drop(&mut self) {
        // SAFETY: the stream is initialized and is not used after this.
        unsafe { ng::deflateEnd(self.stream.as_mut_ptr()) };
    }
}

/// gzip header fields for zlib-ng to write, which base-deflate's compressor doesn't write.
pub struct NgGzipHeader {
    raw: Box<ng::gz_header>,
    extra: Vec<u8>,
    name: Vec<u8>,
    comment: Vec<u8>,
}

impl NgGzipHeader {
    /// A header with these fields; `name` and `comment` must not contain nul bytes.
    pub fn new(extra: &[u8], name: &[u8], comment: &[u8], hcrc: bool) -> Self {
        assert!(!name.contains(&0) && !comment.contains(&0));
        let with_nul = |field: &[u8]| field.iter().copied().chain([0]).collect::<Vec<u8>>();
        Self {
            raw: Box::new(ng::gz_header {
                text: 0,
                time: 0,
                xflags: 0,
                os: 3,
                extra: core::ptr::null_mut(),
                extra_len: 0,
                extra_max: 0,
                name: core::ptr::null_mut(),
                name_max: 0,
                comment: core::ptr::null_mut(),
                comm_max: 0,
                hcrc: c_int::from(hcrc),
                done: 0,
            }),
            extra: extra.to_vec(),
            name: with_nul(name),
            comment: with_nul(comment),
        }
    }
}

/// A zlib-ng decompressor.
pub struct NgDecompressor {
    stream: Stream,
}

impl NgDecompressor {
    /// A decompressor configured as base-deflate's with these options would be. base-deflate runs
    /// window bits 8 as 9; zlib-ng keeps 8, and then rejects the 9-bit window that its own
    /// compressor writes in the zlib header when asked for 8.
    pub fn new(format: Format, window_bits: u8) -> Result<Self, Code> {
        let window_bits = if window_bits == 8 { 9 } else { window_bits };
        Self::with_window_bits(ng_window_bits(format, window_bits))
    }

    /// A decompressor with zlib's `windowBits`, such as 0 for the window in the zlib header, or
    /// 47 for zlib or gzip.
    pub fn with_window_bits(window_bits: c_int) -> Result<Self, Code> {
        let mut stream = Stream::zeroed();
        // SAFETY: as in `NgCompressor::with_params`.
        let code = unsafe {
            ng::inflateInit2_(
                stream.as_mut_ptr(),
                window_bits,
                ng::zlibVersion(),
                STREAM_SIZE,
            )
        };
        match Code::from(code) {
            Code::Ok => Ok(Self { stream }),
            code => Err(code),
        }
    }

    /// One `inflate` call with `Z_NO_FLUSH`.
    pub fn inflate(&mut self, input: &[u8], output: &mut [u8]) -> NgProgress {
        self.stream.step(input, output, |stream| {
            // SAFETY: as in `NgCompressor::deflate`.
            unsafe { ng::inflate(stream, ng::Z_NO_FLUSH) }
        })
    }

    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Code {
        let size = ng::uInt::try_from(dictionary.len()).unwrap();
        // SAFETY: the stream is initialized, and `dictionary` has `size` bytes.
        Code::from(unsafe {
            ng::inflateSetDictionary(self.stream.as_mut_ptr(), dictionary.as_ptr(), size)
        })
    }

    pub fn reset(&mut self) {
        // SAFETY: the stream is initialized.
        let code = unsafe { ng::inflateReset(self.stream.as_mut_ptr()) };
        assert_eq!(Code::from(code), Code::Ok);
    }

    pub fn adler(&self) -> u32 {
        self.stream.adler()
    }

    pub fn total_in(&self) -> u64 {
        self.stream.total_in()
    }

    pub fn total_out(&self) -> u64 {
        self.stream.total_out()
    }

    /// The message of the last error.
    pub fn message(&self) -> Option<String> {
        let message = self.stream.msg();
        if message.is_null() {
            return None;
        }
        // SAFETY: zlib-ng's messages are nul-terminated static strings.
        let message = unsafe { CStr::from_ptr(message) };
        Some(message.to_string_lossy().into_owned())
    }
}

impl Drop for NgDecompressor {
    fn drop(&mut self) {
        // SAFETY: the stream is initialized and is not used after this.
        unsafe { ng::inflateEnd(self.stream.as_mut_ptr()) };
    }
}

/// zlib-ng's `compressBound`, or `None` where it wrapped, as [`NgCompressor::bound`] says.
pub fn ng_compress_bound(input_size: usize) -> Option<usize> {
    // SAFETY: `compressBound` only computes.
    let bound = unsafe { ng::compressBound(input_size as ng::uLong) as usize };
    (bound >= input_size).then_some(bound)
}

/// A compressor that takes the same steps as base-deflate's, to compare the two.
pub trait Compress {
    /// As [`Compressor::compress`]; for zlib-ng, `finished` is computed as zlib's callers do: all
    /// input read and, for a flush, room left in the output, or for `Finish`, the end of the
    /// stream.
    fn compress(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> Progress;
    /// Whether the dictionary was accepted.
    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool;
    fn reset(&mut self);
    fn total_read_size(&self) -> u64;
    fn total_written_size(&self) -> u64;
}

impl Compress for Compressor {
    fn compress(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> Progress {
        match Compressor::compress(self, input, output, flush) {
            Ok(progress) => progress,
            Err(error) => panic!("compress: {error}"),
        }
    }

    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool {
        match Compressor::set_dictionary(self, dictionary) {
            Ok(()) => true,
            Err(CompressError::Dictionary) => false,
            Err(error) => panic!("set_dictionary: {error}"),
        }
    }

    fn reset(&mut self) {
        Compressor::reset(self)
    }

    fn total_read_size(&self) -> u64 {
        Compressor::total_read_size(self)
    }

    fn total_written_size(&self) -> u64 {
        Compressor::total_written_size(self)
    }
}

impl Compress for NgCompressor {
    fn compress(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> Progress {
        let progress = self.deflate(input, output, flush);
        assert!(
            matches!(progress.code, Code::Ok | Code::StreamEnd | Code::BufError),
            "deflate: {:?}",
            progress.code
        );
        let finished = progress.read_size == input.len()
            && match flush {
                Flush::None => true,
                Flush::Finish => progress.code == Code::StreamEnd,
                _ => progress.room_left,
            };
        Progress {
            read_size: progress.read_size,
            written_size: progress.written_size,
            finished,
        }
    }

    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool {
        NgCompressor::set_dictionary(self, dictionary) == Code::Ok
    }

    fn reset(&mut self) {
        NgCompressor::reset(self)
    }

    fn total_read_size(&self) -> u64 {
        self.total_in()
    }

    fn total_written_size(&self) -> u64 {
        self.total_out()
    }
}

/// Why a decompressor stopped, comparable across base-deflate and zlib-ng.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Invalid data, with base-deflate's reason or zlib-ng's message.
    InvalidData(String),
    /// A dictionary with this Adler-32 is needed.
    DictionaryNeeded(u32),
    /// Anything else.
    Other(String),
}

impl From<DecompressError> for Failure {
    fn from(error: DecompressError) -> Self {
        match error {
            DecompressError::InvalidData { reason } => Failure::InvalidData(reason.to_owned()),
            DecompressError::DictionaryNeeded { dictionary_id } => {
                Failure::DictionaryNeeded(dictionary_id)
            }
            other => Failure::Other(other.to_string()),
        }
    }
}

/// A decompressor that takes the same steps as base-deflate's, to compare the two.
pub trait Decompress {
    /// As [`Decompressor::decompress`]; for zlib-ng, `finished` is `Z_STREAM_END`.
    fn decompress(&mut self, input: &[u8], output: &mut [u8]) -> Result<Progress, Failure>;
    /// Whether the dictionary was accepted.
    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool;
    fn reset(&mut self);
}

impl Decompress for Decompressor {
    fn decompress(&mut self, input: &[u8], output: &mut [u8]) -> Result<Progress, Failure> {
        Ok(Decompressor::decompress(self, input, output)?)
    }

    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool {
        Decompressor::set_dictionary(self, dictionary).is_ok()
    }

    fn reset(&mut self) {
        Decompressor::reset(self)
    }
}

impl Decompress for NgDecompressor {
    fn decompress(&mut self, input: &[u8], output: &mut [u8]) -> Result<Progress, Failure> {
        let progress = self.inflate(input, output);
        let finished = match progress.code {
            Code::Ok | Code::BufError => false,
            Code::StreamEnd => true,
            Code::NeedDict => return Err(Failure::DictionaryNeeded(self.adler())),
            Code::DataError => {
                return Err(Failure::InvalidData(self.message().unwrap_or_default()));
            }
            code => return Err(Failure::Other(format!("{code:?}"))),
        };
        Ok(Progress {
            read_size: progress.read_size,
            written_size: progress.written_size,
            finished,
        })
    }

    fn set_dictionary(&mut self, dictionary: &[u8]) -> bool {
        NgDecompressor::set_dictionary(self, dictionary) == Code::Ok
    }

    fn reset(&mut self) {
        NgDecompressor::reset(self)
    }
}

/// The options with zlib-ng's hash table, `1 << 16` entries, so that the compressed bytes can be
/// compared with zlib-ng's.
pub fn ng_hash(options: CompressorOptions) -> CompressorOptions {
    CompressorOptions {
        hash_bits: Some(16),
        ..options
    }
}

/// Makes zlib-ng's gzip header the same as base-deflate's: zlib-ng writes the operating system
/// it was built for, base-deflate always 255, "unknown". Neither writes a time without a header
/// set.
pub fn patch_gzip_header(format: Format, compressed: &mut [u8]) {
    if format == Format::Gzip && compressed.len() >= 10 {
        compressed[9] = 255;
    }
}

/// Compresses all of `input` and ends with `flush`, giving `output_step` more bytes of output
/// whenever the output fills.
pub fn compress_with<C: Compress + ?Sized>(
    compressor: &mut C,
    input: &[u8],
    flush: Flush,
    output_step: usize,
) -> Vec<u8> {
    let mut output = Vec::new();
    let mut input = input;
    let mut written_size = 0;
    loop {
        output.resize(written_size + output_step, 0);
        let progress = compressor.compress(input, &mut output[written_size..], flush);
        input = &input[progress.read_size..];
        written_size += progress.written_size;
        if progress.finished {
            break;
        }
    }
    output.truncate(written_size);
    output
}

/// Compresses `input` with base-deflate in one call into `bound` bytes, which must suffice.
pub fn compress_flush(input: &[u8], options: CompressorOptions, flush: Flush) -> Vec<u8> {
    let mut compressor = Compressor::new(options).expect("valid options");
    let mut output = vec![0; compressor.bound(input.len())];
    let progress = compressor.compress(input, &mut output, flush).unwrap();
    assert!(progress.finished, "{options:?}: bound too small");
    assert_eq!(progress.read_size, input.len());
    output.truncate(progress.written_size);
    output
}

/// Compresses `input` with base-deflate to the end of the stream.
pub fn compress(input: &[u8], options: CompressorOptions) -> Vec<u8> {
    compress_flush(input, options, Flush::Finish)
}

/// Compresses `input` with zlib-ng and ends with `flush`, with the gzip header patched to
/// base-deflate's.
pub fn ng_compress_flush(input: &[u8], options: CompressorOptions, flush: Flush) -> Vec<u8> {
    let mut compressor = NgCompressor::new(&options).expect("valid options");
    let step = compressor
        .bound(input.len())
        .expect("a bound that fits a `c_ulong`")
        + 64;
    let mut output = compress_with(&mut compressor, input, flush, step);
    patch_gzip_header(options.format, &mut output);
    output
}

/// Compresses `input` with zlib-ng to the end of the stream, with the gzip header patched to
/// base-deflate's.
pub fn ng_compress(input: &[u8], options: CompressorOptions) -> Vec<u8> {
    ng_compress_flush(input, options, Flush::Finish)
}

/// Whether the comparisons run zlib-ng. Not under Miri, which can't call C, nor on big-endian
/// aarch64, where zlib-ng's ARM code is wrong: `crc32_armv8.c`, for one, passes words to
/// `__crc32d` in native byte order. The tests that call zlib-ng directly are ignored in both.
pub const ZLIB_NG_RUNS: bool = !cfg!(any(
    miri,
    all(target_arch = "aarch64", target_endian = "big")
));

/// Runs the same compression steps with base-deflate and zlib-ng, both with zlib-ng's hash table,
/// checks that they wrote the same bytes, the gzip header patched, and returns them. Where
/// [`ZLIB_NG_RUNS`] is false, only base-deflate runs.
#[track_caller]
pub fn same_compression(
    options: CompressorOptions,
    steps: impl Fn(&mut dyn Compress) -> Vec<u8>,
) -> Vec<u8> {
    let options = ng_hash(options);
    let rs = steps(&mut Compressor::new(options).expect("valid options"));
    if !ZLIB_NG_RUNS {
        return rs;
    }
    let mut ng = steps(&mut NgCompressor::new(&options).expect("valid options"));
    patch_gzip_header(options.format, &mut ng);
    assert_eq!(rs, ng, "{options:?}: base-deflate and zlib-ng differ");
    rs
}

/// Runs the same decompression steps with base-deflate and zlib-ng, checks that they did the
/// same, and returns what base-deflate did. Where [`ZLIB_NG_RUNS`] is false, only base-deflate
/// runs.
#[track_caller]
pub fn same_decompression<T: PartialEq + core::fmt::Debug>(
    format: Format,
    window_bits: u8,
    steps: impl Fn(&mut dyn Decompress) -> T,
) -> T {
    let options = DecompressorOptions {
        format,
        window_bits,
        size_limit: None,
    };
    let rs = steps(&mut Decompressor::new(options).expect("valid options"));
    if !ZLIB_NG_RUNS {
        return rs;
    }
    let ng = steps(&mut NgDecompressor::new(format, window_bits).expect("valid options"));
    assert_eq!(rs, ng, "{options:?}: base-deflate and zlib-ng differ");
    rs
}

/// What decompressing some input did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decompressed {
    pub output: Vec<u8>,
    pub read_size: usize,
    pub finished: bool,
    /// The error that stopped it, if any.
    pub failure: Option<Failure>,
}

impl Decompressed {
    /// The output of a stream that finished without error.
    #[track_caller]
    pub fn unwrap(self) -> Vec<u8> {
        assert_eq!(self.failure, None);
        assert!(self.finished, "the stream did not finish");
        self.output
    }
}

/// Decompresses `input` until the stream ends, an error, or a call that does nothing, giving
/// `output_step` more bytes of output whenever the output fills.
pub fn decompress_with<D: Decompress + ?Sized>(
    decompressor: &mut D,
    input: &[u8],
    output_step: usize,
) -> Decompressed {
    let mut output = Vec::new();
    let mut read_size = 0;
    let mut written_size = 0;
    let mut finished = false;
    let mut failure = None;
    loop {
        if output.len() == written_size {
            output.resize(written_size + output_step, 0);
        }
        match decompressor.decompress(&input[read_size..], &mut output[written_size..]) {
            Ok(progress) => {
                read_size += progress.read_size;
                written_size += progress.written_size;
                if progress.finished {
                    finished = true;
                    break;
                }
                if progress.read_size == 0 && progress.written_size == 0 {
                    break;
                }
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    output.truncate(written_size);
    Decompressed {
        output,
        read_size,
        finished,
        failure,
    }
}

/// Decompresses `input` with base-deflate.
pub fn decompress(input: &[u8], format: Format, window_bits: u8) -> Decompressed {
    let mut decompressor = Decompressor::new(DecompressorOptions {
        format,
        window_bits,
        size_limit: None,
    })
    .expect("valid options");
    decompress_with(&mut decompressor, input, 1 << 16)
}

/// Decompresses `input` with zlib-ng.
pub fn ng_decompress(input: &[u8], format: Format, window_bits: u8) -> Decompressed {
    let mut decompressor = NgDecompressor::new(format, window_bits).expect("valid options");
    decompress_with(&mut decompressor, input, 1 << 16)
}

/// The decompressor options that read what a compressor with `options` writes.
pub fn decompressor_options(options: &CompressorOptions) -> DecompressorOptions {
    DecompressorOptions {
        format: options.format,
        window_bits: options.window_bits,
        size_limit: None,
    }
}

/// Text with long repeats, from zlib-rs's tests.
pub fn input_text() -> String {
    let paragraph = concat!(
        "Tweebuffelsmeteenslagmorsdoodgeskietfontein is 'n plaas wat in die provinsie Noordwes ongeveer 200 km wes van ",
        "Pretoria lê en amptelik by die Landmeter-Generaal geregistreer is.",
        "\n\n",
        "Die naam illustreer die saamflansende kenmerk van 'n Afrikaanse samestelling: ",
        "al die beskrywende aspekte van 'n konsep kan in die algemeen saamgebind word in een lang woord. ",
        "'n Ander voorbeeld sou wees wildewaatlemoenkonfytkompetisiebeoordelaarshandleiding of wat van een met so 70 letters: ",
        "maketaanwaatlemoenkonfyttentoonstellingbeoordelaarshandleidingsboekies. ",
        "Sulke uiterste gebruik is egter nie algemeen nie, en daar is ooreenstemming dat woorde met koppeltekens geskei word",
        "indien dit té lank begin raak."
    );

    // Large enough for the window size to matter.
    paragraph.repeat(64)
}

/// `input_text` compressed at level 9.
pub fn compressed_text(format: Format, window_bits: u8) -> Vec<u8> {
    compress(
        input_text().as_bytes(),
        CompressorOptions {
            format,
            level: 9,
            window_bits,
            ..CompressorOptions::default()
        },
    )
}

/// Options for quickcheck: any valid compressor options.
#[derive(Debug, Clone, Copy)]
pub struct AnyOptions(pub CompressorOptions);

impl quickcheck::Arbitrary for AnyOptions {
    fn arbitrary(g: &mut quickcheck::Gen) -> Self {
        let format = *g
            .choose(&[Format::Raw, Format::Zlib, Format::Gzip])
            .unwrap();
        let window_bits = match format {
            Format::Zlib => 8 + u8::arbitrary(g) % 8,
            _ => 9 + u8::arbitrary(g) % 7,
        };
        let strategies = [
            Strategy::Default,
            Strategy::Filtered,
            Strategy::HuffmanOnly,
            Strategy::Rle,
            Strategy::Fixed,
        ];
        AnyOptions(CompressorOptions {
            format,
            level: u8::arbitrary(g) % 10,
            window_bits,
            memory_level: 1 + u8::arbitrary(g) % 9,
            hash_bits: if bool::arbitrary(g) {
                None
            } else {
                Some(8 + u8::arbitrary(g) % 9)
            },
            strategy: *g.choose(&strategies).unwrap(),
        })
    }
}

/// Every strategy.
pub const STRATEGIES: [Strategy; 5] = [
    Strategy::Default,
    Strategy::Filtered,
    Strategy::HuffmanOnly,
    Strategy::Rle,
    Strategy::Fixed,
];

/// Every format.
pub const FORMATS: [Format; 3] = [Format::Raw, Format::Zlib, Format::Gzip];

/// Every flush.
pub const FLUSHES: [Flush; 6] = [
    Flush::None,
    Flush::Partial,
    Flush::Sync,
    Flush::Full,
    Flush::Block,
    Flush::Finish,
];
