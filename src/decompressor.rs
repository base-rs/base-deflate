// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Decompresses a stream.

use core::mem::MaybeUninit;

use crate::inflate::{self, InflateStream};
use crate::{
    DecompressError, DecompressorOptions, Format, InflateFlush, OptionsError, Progress, ReturnCode,
};

/// Decompresses DEFLATE, raw or in the zlib or gzip format.
///
/// `new` makes the decompressor's one allocation, with a window of `1 << window_bits` bytes; no
/// later call allocates.
///
/// For any input, valid or not, and any size limit, the result doesn't depend on how the input is
/// divided into calls or how the output room is given, empty rooms included: the same bytes are
/// reported written, and the stream finishes, runs out of input or fails with the same error.
pub struct Decompressor {
    stream: InflateStream<'static>,
    options: DecompressorOptions,
    /// The input read and output written by the gzip members before the current one.
    earlier_read_size: u64,
    earlier_written_size: u64,
    /// The total output from which `size_limit` counts.
    pub(crate) limit_start: u64,
    /// Whether the output has passed `size_limit`, which stops the stream until a reset.
    limit_passed: bool,
}

impl core::fmt::Debug for Decompressor {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Decompressor")
            .field("options", &self.options)
            .field("total_read_size", &self.total_read_size())
            .field("total_written_size", &self.total_written_size())
            .finish_non_exhaustive()
    }
}

impl Decompressor {
    /// Makes a decompressor, or says which option is invalid.
    pub fn new(options: DecompressorOptions) -> Result<Self, OptionsError> {
        let (wrap, window_bits) = options.config()?;
        Ok(Self {
            stream: inflate::init(wrap, window_bits),
            options,
            earlier_read_size: 0,
            earlier_written_size: 0,
            limit_start: 0,
            limit_passed: false,
        })
    }

    /// The options the decompressor was made with.
    pub fn options(&self) -> &DecompressorOptions {
        &self.options
    }

    /// The size of the decompressor's one allocation, which holds its state and window.
    pub fn allocation_size(&self) -> usize {
        self.stream.state.allocation_size()
    }

    /// Starts a new stream with the same options, keeping the allocation.
    pub fn reset(&mut self) {
        inflate::reset(&mut self.stream);
        self.clear_counts();
    }

    /// Starts a new stream with new options in the same allocation, or returns
    /// [`OptionsError::Allocation`] when they need a larger window than `new` allocated, keeping
    /// the stream as it was.
    pub fn reset_with(&mut self, options: DecompressorOptions) -> Result<(), OptionsError> {
        let (wrap, window_bits) = options.config()?;
        if !inflate::reinit(&mut self.stream, wrap, window_bits) {
            return Err(OptionsError::Allocation);
        }
        self.options = options;
        self.clear_counts();
        Ok(())
    }

    fn clear_counts(&mut self) {
        self.earlier_read_size = 0;
        self.earlier_written_size = 0;
        self.limit_start = 0;
        self.limit_passed = false;
    }

    /// The input read since `new` or the last reset.
    pub fn total_read_size(&self) -> u64 {
        self.earlier_read_size + self.stream.total_in
    }

    /// The output written since `new` or the last reset.
    pub fn total_written_size(&self) -> u64 {
        self.earlier_written_size + self.stream.total_out
    }

    /// Decompresses as much of `input` into `output` as fits.
    ///
    /// [`Progress::finished`] says the stream has ended; the call reads no input after its end.
    /// Given more input after that, a gzip decompressor reads it as the next member, and any other
    /// returns [`DecompressError::InvalidData`].
    ///
    /// The output is `output[..written_size]`. The bytes after it may be changed too, since
    /// the decompressor copies matches in whole chunks.
    pub fn decompress(
        &mut self,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<Progress, DecompressError> {
        // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the decompressor writes only
        // initialized bytes, so `output` stays initialized.
        let output = unsafe { &mut *(output as *mut [u8] as *mut [MaybeUninit<u8>]) };
        self.decompress_uninit(input, output)
    }

    /// As [`Decompressor::decompress`], into output that may be uninitialized; the written bytes
    /// are `output[..written_size]`.
    pub fn decompress_uninit(
        &mut self,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
    ) -> Result<Progress, DecompressError> {
        // Without a limit, the call is the engine's alone.
        match self.options.size_limit {
            None => self.decompress_unlimited(input, output),
            Some(size_limit) => self.decompress_limited(size_limit, input, output),
        }
    }

    /// Decompresses without writing past `size_limit`.
    #[inline(never)]
    fn decompress_limited(
        &mut self,
        size_limit: u64,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
    ) -> Result<Progress, DecompressError> {
        if self.limit_passed {
            return Err(DecompressError::SizeLimit);
        }
        // The engine is offered no more room than the limit leaves, and when that fills, one byte
        // of the decompressor's own says whether more output follows.
        let room = size_limit.saturating_sub(self.total_written_size() - self.limit_start);
        let limited = output.len() as u64 >= room;
        let output = if limited {
            &mut output[..room as usize]
        } else {
            output
        };
        let mut progress = self.decompress_unlimited(input, output)?;
        if limited && progress.written_size == output.len() && !progress.finished {
            let mut probe = [MaybeUninit::uninit()];
            let written_size = self.total_written_size();
            let more = self.decompress_unlimited(&input[progress.read_size..], &mut probe);
            // A byte past the limit passes it, whatever the input after it holds, so that the
            // error doesn't depend on how much of that input this call has. The engine counts
            // what it writes even in a call that fails.
            if self.total_written_size() != written_size {
                // The probe's byte is never output, so it is taken off the stream's count. The
                // engine's own count, which it copies into the stream's at the end of each call,
                // still has it, but the engine is never called again until a reset, which zeroes
                // both: from here every call returns this error first.
                self.stream.total_out -= 1;
                self.limit_passed = true;
                return Err(DecompressError::SizeLimit);
            }
            let more = more?;
            progress.read_size += more.read_size;
            progress.finished = more.finished;
        }
        Ok(progress)
    }

    #[inline(always)]
    fn decompress_unlimited(
        &mut self,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
    ) -> Result<Progress, DecompressError> {
        if self.stream.state.is_done() && !input.is_empty() {
            self.next_member(input)?;
        }

        let input_size = input.len().min(u32::MAX as usize);
        let output_size = output.len().min(u32::MAX as usize);
        self.stream.next_in = input.as_ptr().cast_mut();
        self.stream.avail_in = input_size as u32;
        self.stream.next_out = output.as_mut_ptr().cast();
        self.stream.avail_out = output_size as u32;

        // The stream's count of the output may be a byte short of the engine's after the size limit
        // was passed, which this call would undo; but then no call reaches here until a reset.
        debug_assert!(!self.limit_passed);
        // SAFETY: `next_in` and `next_out` come from `input` and `output`, which have at least
        // `avail_in` and `avail_out` bytes.
        let code = unsafe { inflate::inflate(&mut self.stream, InflateFlush::NoFlush) };

        let progress = Progress {
            read_size: input_size - self.stream.avail_in as usize,
            written_size: output_size - self.stream.avail_out as usize,
            finished: self.stream.state.is_done(),
        };
        self.stream.next_in = core::ptr::null_mut();
        self.stream.avail_in = 0;
        self.stream.next_out = core::ptr::null_mut();
        self.stream.avail_out = 0;

        match code {
            ReturnCode::NeedDict => Err(DecompressError::DictionaryNeeded {
                dictionary_id: self.stream.adler,
            }),
            ReturnCode::DataError => Err(DecompressError::InvalidData {
                reason: self.stream.state.error_reason(),
            }),
            _ => Ok(progress),
        }
    }

    /// Starts the next gzip member, or refuses the data after the end of the stream.
    fn next_member(&mut self, input: &[u8]) -> Result<(), DecompressError> {
        if self.options.format != Format::Gzip || input[0] != 0x1f {
            return Err(DecompressError::InvalidData {
                reason: "trailing data after the end of the stream",
            });
        }
        self.earlier_read_size += self.stream.total_in;
        self.earlier_written_size += self.stream.total_out;
        // A member may not refer to the one before it, so its window starts empty.
        inflate::reset(&mut self.stream);
        Ok(())
    }

    /// Starts a new raw stream after one that has ended, keeping the window, so that the new
    /// stream may refer to the old one's output, as RFC 7692 allows within a connection.
    pub(crate) fn continue_after_end(&mut self) {
        debug_assert!(self.stream.state.is_done());
        self.earlier_read_size += self.stream.total_in;
        self.earlier_written_size += self.stream.total_out;
        inflate::reset_keep(&mut self.stream);
    }

    /// Whether the stream has ended.
    pub(crate) fn is_done(&self) -> bool {
        self.stream.state.is_done()
    }

    /// Whether the stream is between blocks or has ended.
    pub(crate) fn is_between_blocks(&self) -> bool {
        self.stream.state.is_between_blocks()
    }

    /// Sets the dictionary a zlib stream asked for with [`DecompressError::DictionaryNeeded`], or
    /// a raw stream's, before decompressing.
    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Result<(), DecompressError> {
        match inflate::set_dictionary(&mut self.stream, dictionary) {
            ReturnCode::Ok => Ok(()),
            _ => Err(DecompressError::Dictionary),
        }
    }
}

#[cfg(test)]
impl Decompressor {
    /// Sets the count of the output written, as if the decompressor had written that much, so that
    /// tests can read past 4 GiB without writing it.
    pub(crate) fn set_written_size(&mut self, size: u64) {
        self.earlier_written_size = 0;
        inflate::set_output_size(&mut self.stream, size);
    }
}

#[cfg(test)]
mod test {
    use crate::{
        Compressor, CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush,
    };

    /// A stream's count and size limit go on past 4 GiB, on 32-bit targets too, where the engine
    /// once counted in a `usize` that wrapped.
    #[test]
    fn size_limits_hold_past_4_gib() {
        let data = b"Hello, hello, hello";
        let mut compressor = Compressor::new(CompressorOptions::default()).unwrap();
        let mut compressed = [0; 64];
        let progress = compressor
            .compress(data, &mut compressed, Flush::Finish)
            .unwrap();
        let wrap_size = 1u64 << 32;
        let mut decompressor = Decompressor::new(DecompressorOptions {
            size_limit: Some(wrap_size + 1),
            ..DecompressorOptions::default()
        })
        .unwrap();
        let mut input = &compressed[..progress.written_size];
        let mut output = [0xaa; 8];
        let progress = decompressor.decompress(input, &mut output[..1]).unwrap();
        input = &input[progress.read_size..];
        // As if 4 GiB less two bytes had come after the first, which leaves room for two more.
        decompressor.set_written_size(wrap_size - 1);
        let mut reported_size = 1;
        // Two calls should do, one that writes "e" and one that fails; a few more allow for calls
        // that make no progress, and any more than that is a stall, which fails rather than hangs.
        let mut calls = 0;
        let error = loop {
            assert!(reported_size < 3, "the size limit didn't stop the stream");
            calls += 1;
            assert!(calls <= 8, "the decompressor stalled");
            let room = &mut output[reported_size..reported_size + 1];
            match decompressor.decompress(input, room) {
                Ok(progress) => {
                    assert!(!progress.finished);
                    input = &input[progress.read_size..];
                    reported_size += progress.written_size;
                }
                Err(error) => break error,
            }
        };
        // The call that writes the last byte the limit allows finds that more follows, and fails,
        // reporting none of it; the output and the count have it.
        assert_eq!(error, DecompressError::SizeLimit);
        assert_eq!(reported_size, 2);
        assert_eq!(&output[..4], b"Hel\xaa");
        assert_eq!(decompressor.total_written_size(), wrap_size + 1);
    }
}
