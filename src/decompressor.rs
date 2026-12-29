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
pub struct Decompressor {
    stream: InflateStream<'static>,
    options: DecompressorOptions,
    /// The input read and output written by the gzip members before the current one.
    earlier_read_size: u64,
    earlier_written_size: u64,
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
        })
    }

    /// The options the decompressor was made with.
    pub fn options(&self) -> &DecompressorOptions {
        &self.options
    }

    /// Starts a new stream with the same options, keeping the allocation.
    pub fn reset(&mut self) {
        inflate::reset(&mut self.stream);
        self.earlier_read_size = 0;
        self.earlier_written_size = 0;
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
        if self.stream.state.is_done() && !input.is_empty() {
            self.next_member(input)?;
        }

        let input_size = input.len().min(u32::MAX as usize);
        let output_size = output.len().min(u32::MAX as usize);
        self.stream.next_in = input.as_ptr().cast_mut();
        self.stream.avail_in = input_size as u32;
        self.stream.next_out = output.as_mut_ptr().cast();
        self.stream.avail_out = output_size as u32;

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

    /// Sets the dictionary a zlib stream asked for with [`DecompressError::DictionaryNeeded`], or
    /// a raw stream's, before decompressing.
    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Result<(), DecompressError> {
        match inflate::set_dictionary(&mut self.stream, dictionary) {
            ReturnCode::Ok => Ok(()),
            _ => Err(DecompressError::Dictionary),
        }
    }
}
