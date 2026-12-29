// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Compresses whole messages.

use core::mem::MaybeUninit;

use crate::{
    CompressError, Compressor, CompressorOptions, Flush, MessageEnd, Messages, OptionsError, Tail,
};

/// Compresses a whole message per call, framed as its [`Messages`] say: WebSocket's
/// `permessage-deflate`, or one-shot payloads such as precompressed HTTP assets.
///
/// It is a [`Compressor`] that takes no flushes: `new` makes the one allocation, and no later call
/// allocates.
#[derive(Debug)]
pub struct MessageCompressor {
    compressor: Compressor,
    messages: Messages,
    /// Whether the next message starts from a reset stream.
    reset_pending: bool,
}

impl MessageCompressor {
    /// Makes a message compressor, or says which option is invalid.
    pub fn new(options: CompressorOptions, messages: Messages) -> Result<Self, OptionsError> {
        let config = options.config()?;
        messages.check(options.format)?;
        Ok(Self {
            compressor: Compressor::with_config(options, Self::config_for(config, messages)),
            messages,
            reset_pending: false,
        })
    }

    fn config_for(
        mut config: crate::deflate::DeflateConfig,
        messages: Messages,
    ) -> crate::deflate::DeflateConfig {
        config.omit_sync_flush_tail = messages.end == MessageEnd::SyncFlush(Tail::Omit);
        config
    }

    /// The options the compressor was made with.
    pub fn options(&self) -> &CompressorOptions {
        self.compressor.options()
    }

    /// How the messages are framed.
    pub fn messages(&self) -> &Messages {
        &self.messages
    }

    /// The size of the compressor's one allocation.
    pub fn allocation_size(&self) -> usize {
        self.compressor.allocation_size()
    }

    /// The room that [`MessageCompressor::compress_message`] needs for a message of
    /// `input_size` bytes, whatever messages came before.
    pub fn bound(&self, input_size: usize) -> usize {
        // A message either begins a new stream, whose header the bound counts, or continues one
        // without a header. The stream's bound allows for the whole sync flush that ends a stream
        // call; an omitted tail leaves out four of its five bytes, the lengths, but not the
        // block's header bits.
        let bound = self.compressor.new_stream_bound(input_size);
        match self.messages.end {
            MessageEnd::SyncFlush(Tail::Omit) if bound != usize::MAX => bound - 4,
            _ => bound,
        }
    }

    /// Starts a new stream with the same options, keeping the allocation. With context takeover,
    /// the next message is then decodable alone, which is what a broadcast needs; the peer's
    /// decompressor must start again too.
    pub fn reset(&mut self) {
        self.compressor.reset();
        self.reset_pending = false;
    }

    /// Starts a new stream with new options and messages in the same allocation, or returns
    /// [`OptionsError::Allocation`] when they need a larger one, keeping the stream as it was.
    pub fn reset_with(
        &mut self,
        options: CompressorOptions,
        messages: Messages,
    ) -> Result<(), OptionsError> {
        let config = options.config()?;
        messages.check(options.format)?;
        self.compressor
            .reset_with_config(options, Self::config_for(config, messages))?;
        self.messages = messages;
        self.reset_pending = false;
        Ok(())
    }

    /// Compresses a whole message, given as any number of slices, into `output`, and returns the
    /// bytes written.
    ///
    /// `output` must have at least [`MessageCompressor::bound`] of the message's size; otherwise
    /// the call returns [`CompressError::OutputTooSmall`] before reading anything. The input is
    /// iterated twice, to total its size and to compress it.
    ///
    /// # Panics
    ///
    /// If the second iteration yields more bytes than the first, so that `output` has less room
    /// than the message needs; a panic in the input's iterator or pieces, in either pass, passes
    /// through too. The next message then starts a new stream, as after
    /// [`MessageCompressor::reset`]: in zlib or gzip with context takeover, where the new stream
    /// begins with a header, the peer's decompressor must start again too.
    pub fn compress_message<I>(
        &mut self,
        input: I,
        output: &mut [u8],
    ) -> Result<usize, CompressError>
    where
        I: IntoIterator<Item: AsRef<[u8]>, IntoIter: Clone>,
    {
        // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the compressor writes only
        // initialized bytes, so `output` stays initialized.
        let output = unsafe { &mut *(output as *mut [u8] as *mut [MaybeUninit<u8>]) };
        Ok(self.compress_message_uninit(input, output)?.len())
    }

    /// As [`MessageCompressor::compress_message`], into output that may be uninitialized; returns
    /// the written part of `output`.
    ///
    /// # Panics
    ///
    /// As [`MessageCompressor::compress_message`].
    pub fn compress_message_uninit<'o, I>(
        &mut self,
        input: I,
        output: &'o mut [MaybeUninit<u8>],
    ) -> Result<&'o mut [u8], CompressError>
    where
        I: IntoIterator<Item: AsRef<[u8]>, IntoIter: Clone>,
    {
        let pieces = input.into_iter();
        // A panic in the input's iterator or pieces in either pass starts the next message on a
        // new stream, so that what the caller must do after one doesn't depend on when it came.
        let reset_pending = core::mem::replace(&mut self.reset_pending, true);
        // A total too large for `usize` needs more room than any output has, as does its
        // saturated sum.
        let input_size = pieces.clone().fold(0usize, |size, piece| {
            size.saturating_add(piece.as_ref().len())
        });
        self.reset_pending = reset_pending;
        let needed_size = self.bound(input_size);
        if output.len() < needed_size {
            return Err(CompressError::OutputTooSmall { needed_size });
        }

        if self.reset_pending {
            self.compressor.reset();
        }
        // Until the message is whole, so that one left unfinished by a panic isn't continued.
        self.reset_pending = true;
        self.compressor.clear_flush();
        let end = match self.messages.end {
            MessageEnd::SyncFlush(_) => Flush::Sync,
            MessageEnd::Finish => Flush::Finish,
        };

        let mut written_size = 0;
        let mut pieces = pieces.peekable();
        loop {
            // A message with no pieces is ended as one with an empty piece.
            let piece = pieces.next();
            let last = pieces.peek().is_none();
            let mut rest: &[u8] = piece.as_ref().map_or(&[], |piece| piece.as_ref());
            let flush = if last { end } else { Flush::None };
            loop {
                // A stream that finished was reset before the message, so it is open.
                let progress =
                    self.compressor
                        .compress_open(rest, &mut output[written_size..], flush);
                rest = &rest[progress.read_size..];
                written_size += progress.written_size;
                if progress.finished {
                    break;
                }
                if progress.read_size + progress.written_size == 0 {
                    panic!("the message's pieces yielded more bytes the second time");
                }
            }
            if last {
                break;
            }
        }
        self.reset_pending = self.messages.resets();
        // SAFETY: the compressor initialized the first `written_size` bytes of `output`.
        Ok(unsafe { &mut *(&mut output[..written_size] as *mut [MaybeUninit<u8>] as *mut [u8]) })
    }
}

#[cfg(test)]
mod test {
    use crate::{CompressorOptions, Format, MessageCompressor, MessageEnd, Messages, Tail};

    /// `tests/messages.rs` checks this too, from outside the crate, where coverage doesn't count
    /// the inlined accessor.
    #[test]
    fn messages_are_those_it_was_made_with() {
        let messages = Messages {
            end: MessageEnd::SyncFlush(Tail::Omit),
            context_takeover: true,
        };
        let options = CompressorOptions {
            format: Format::Raw,
            ..CompressorOptions::default()
        };
        let compressor = MessageCompressor::new(options, messages).unwrap();
        assert_eq!(compressor.messages(), &messages);
    }
}
