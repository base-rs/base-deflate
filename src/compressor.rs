// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Compresses a stream.

use core::mem::MaybeUninit;

use crate::deflate::{self, DeflateConfig, DeflateStream};
use crate::{
    CompressError, CompressorOptions, DeflateFlush, Flush, OptionsError, Progress, ReturnCode,
};

/// Compresses DEFLATE, raw or in the zlib or gzip format.
///
/// `new` makes the compressor's one allocation, sized from its options; no later call allocates.
pub struct Compressor {
    stream: DeflateStream<'static>,
    options: CompressorOptions,
    /// The flush of the last call, to tell a repeated call, which only writes what that flush left
    /// behind, from a new one.
    last_flush: Flush,
    /// Whether the engine has said the stream ended.
    ended: bool,
}

impl core::fmt::Debug for Compressor {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Compressor")
            .field("options", &self.options)
            .field("total_read_size", &self.total_read_size())
            .field("total_written_size", &self.total_written_size())
            .finish_non_exhaustive()
    }
}

impl Compressor {
    /// Makes a compressor, or says which option is invalid.
    pub fn new(options: CompressorOptions) -> Result<Self, OptionsError> {
        Ok(Self::with_config(options, options.config()?))
    }

    /// Makes a compressor whose engine has `config`, made from `options`.
    pub(crate) fn with_config(options: CompressorOptions, config: DeflateConfig) -> Self {
        Self {
            stream: deflate::init(config),
            options,
            last_flush: Flush::None,
            ended: false,
        }
    }

    /// The size of the compressor's one allocation, which holds its state, window, hash table and
    /// buffers.
    pub fn allocation_size(&self) -> usize {
        self.stream.state.allocation_size()
    }

    /// The options the compressor was made with.
    pub fn options(&self) -> &CompressorOptions {
        &self.options
    }

    /// An upper bound on the output of compressing `input_size` bytes, including the format's
    /// header and trailer, from a new or reset compressor, or from one whose last flush was
    /// [`Flush::Sync`], [`Flush::Full`] or [`Flush::Finish`] and has finished, through any one
    /// flush.
    pub fn bound(&self, input_size: usize) -> usize {
        // zlib's bound is for one `Finish`; a sync flush's empty stored block, five bytes, may
        // come in its place.
        deflate::bound(&self.stream, input_size).saturating_add(5)
    }

    /// [`Compressor::bound`] for a new stream with the same options, whatever this one has
    /// written: a header with the dictionary's id that was never written, or a trailer that was.
    pub(crate) fn new_stream_bound(&self, input_size: usize) -> usize {
        deflate::new_stream_bound(&self.stream, input_size).saturating_add(5)
    }

    /// Starts a new stream with the same options, keeping the allocation.
    pub fn reset(&mut self) {
        deflate::reset(&mut self.stream);
        self.clear_flush();
        self.ended = false;
    }

    /// Starts a new stream with new options in the same allocation, or returns
    /// [`OptionsError::Allocation`] when they need a larger one than `new` made, keeping the
    /// stream as it was. Any format, level or strategy fits, and any window, memory level and
    /// hash table no larger than the allocation's.
    pub fn reset_with(&mut self, options: CompressorOptions) -> Result<(), OptionsError> {
        self.reset_with_config(options, options.config()?)
    }

    pub(crate) fn reset_with_config(
        &mut self,
        options: CompressorOptions,
        config: DeflateConfig,
    ) -> Result<(), OptionsError> {
        if !deflate::reinit(&mut self.stream, config) {
            return Err(OptionsError::Allocation);
        }
        self.options = options;
        self.clear_flush();
        self.ended = false;
        Ok(())
    }

    /// Forgets the last flush, so that the next call's flush is written whatever came before: a
    /// message's sync flush, even when the message is empty and follows another.
    pub(crate) fn clear_flush(&mut self) {
        self.stream.flush_emitted = false;
        self.stream.state.forget_last_flush();
        self.last_flush = Flush::None;
    }

    /// The input read since `new` or the last reset.
    pub fn total_read_size(&self) -> u64 {
        self.stream.total_in
    }

    /// The output written since `new` or the last reset.
    pub fn total_written_size(&self) -> u64 {
        self.stream.total_out
    }

    /// Compresses as much of `input` into `output` as fits, and ends with `flush`.
    ///
    /// When `output` fills first, [`Progress::finished`] is false; call again with the rest of the
    /// input, the same flush and more room.
    pub fn compress(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        flush: Flush,
    ) -> Result<Progress, CompressError> {
        // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the compressor writes only
        // initialized bytes, so `output` stays initialized.
        let output = unsafe { &mut *(output as *mut [u8] as *mut [MaybeUninit<u8>]) };
        self.compress_uninit(input, output, flush)
    }

    /// As [`Compressor::compress`], into output that may be uninitialized; the written bytes are
    /// `output[..written_size]`.
    pub fn compress_uninit(
        &mut self,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
        flush: Flush,
    ) -> Result<Progress, CompressError> {
        // Once the stream has begun to finish, it takes only `Finish` with no input, which writes
        // the rest of its output.
        if self.stream.state.is_finishing() && (flush != Flush::Finish || !input.is_empty()) {
            return Err(CompressError::Finished);
        }
        Ok(self.compress_open(input, output, flush))
    }

    /// As [`Compressor::compress_uninit`], for a stream known to be open: one that hasn't begun
    /// to finish, or is given `Finish` with no input.
    pub(crate) fn compress_open(
        &mut self,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
        flush: Flush,
    ) -> Progress {
        debug_assert!(
            !self.stream.state.is_finishing() || (flush == Flush::Finish && input.is_empty())
        );

        // A call with no input and the same flush only writes what the last one left behind.
        let repeated = input.is_empty() && flush == self.last_flush;
        if !repeated {
            self.stream.flush_emitted = false;
        }
        self.last_flush = flush;

        let input_size = input.len().min(u32::MAX as usize);
        let output_size = output.len().min(u32::MAX as usize);
        // Input beyond what the engine takes in one call is read by later calls, so this one
        // must not flush.
        let mut engine_flush = if input_size < input.len() {
            DeflateFlush::NoFlush
        } else {
            DeflateFlush::from(flush)
        };
        if repeated && self.stream.flush_emitted {
            engine_flush = DeflateFlush::NoFlush;
        }

        let mut progress = Progress::default();
        if output_size != 0 {
            self.stream.next_in = input.as_ptr().cast_mut();
            self.stream.avail_in = input_size as u32;
            self.stream.next_out = output.as_mut_ptr().cast();
            self.stream.avail_out = output_size as u32;

            // SAFETY: `next_in` and `next_out` come from the slices above, borrowed for this call,
            // with their sizes, and they can't overlap the compressor's own state.
            let code = unsafe { deflate::deflate(&mut self.stream, engine_flush) };
            debug_assert!(matches!(
                code,
                ReturnCode::Ok | ReturnCode::StreamEnd | ReturnCode::BufError
            ));
            self.ended |= code == ReturnCode::StreamEnd;
            // With no input, the engine refuses a flush ranked no higher than the last one, as
            // zlib does, since everything read is already decodable: there is nothing to do.
            if code == ReturnCode::BufError && input.is_empty() {
                self.stream.flush_emitted = true;
            }

            progress.read_size = input_size - self.stream.avail_in as usize;
            progress.written_size = output_size - self.stream.avail_out as usize;
            self.stream.next_in = core::ptr::null_mut();
            self.stream.avail_in = 0;
            self.stream.next_out = core::ptr::null_mut();
            self.stream.avail_out = 0;
        }

        let drained = self.stream.state.pending_is_empty();
        progress.finished = progress.read_size == input.len()
            && match flush {
                Flush::None => true,
                Flush::Finish => self.ended,
                _ => self.stream.flush_emitted && drained,
            };
        progress
    }

    /// Sets the dictionary: in the zlib format before the first call to `compress`, and in the raw
    /// format at the start or after a flush.
    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Result<(), CompressError> {
        match deflate::set_dictionary(&mut self.stream, dictionary) {
            ReturnCode::Ok => Ok(()),
            _ => Err(CompressError::Dictionary),
        }
    }
}
