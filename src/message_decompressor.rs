// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Decompresses whole messages.

use core::mem::MaybeUninit;

use crate::{
    DecompressError, Decompressor, DecompressorOptions, Format, MessageEnd, MessageProgress,
    Messages, OptionsError, SYNC_FLUSH_TAIL, Tail,
};

/// Decompresses a whole message per call from its fragments, framed as its [`Messages`] say.
///
/// It is a [`Decompressor`] that reads messages: `new` makes the one allocation, and no later call
/// allocates. The options' `size_limit` applies to each message.
///
/// For any message, valid or not, and any size limit, the result doesn't depend on how the message
/// is divided into fragments or how the output room is given, empty rooms included: the same bytes
/// are reported written, and the message finishes or fails with the same error.
#[derive(Debug)]
pub struct MessageDecompressor {
    decompressor: Decompressor,
    messages: Messages,
    /// How far the current message has been read, when a call returned before its end.
    position: Option<Position>,
    /// Whether the next message starts from a reset stream.
    reset_pending: bool,
    /// The error that stopped the decompressor, which it returns until a reset.
    error: Option<DecompressError>,
}

/// How far a message has been read.
#[derive(Debug, Clone, Copy, Default)]
struct Position {
    /// The fragment being read, and the bytes of it read.
    fragment_index: usize,
    fragment_offset: usize,
    /// The bytes of an omitted tail read, or 4 when it isn't to be read.
    tail_offset: usize,
    /// Whether all of the message's input has been read, so that only its output remains.
    read: bool,
}

impl MessageDecompressor {
    /// Makes a message decompressor, or says which option is invalid.
    pub fn new(options: DecompressorOptions, messages: Messages) -> Result<Self, OptionsError> {
        messages.check(options.format)?;
        Ok(Self {
            decompressor: Decompressor::new(options)?,
            messages,
            position: None,
            reset_pending: false,
            error: None,
        })
    }

    /// The options the decompressor was made with.
    pub fn options(&self) -> &DecompressorOptions {
        self.decompressor.options()
    }

    /// How the messages are framed.
    pub fn messages(&self) -> &Messages {
        &self.messages
    }

    /// The size of the decompressor's one allocation.
    pub fn allocation_size(&self) -> usize {
        self.decompressor.allocation_size()
    }

    /// Starts a new stream with the same options, keeping the allocation, as after a broadcast
    /// or an error, including [`DecompressError::Poisoned`] after a panic.
    pub fn reset(&mut self) {
        self.decompressor.reset();
        self.position = None;
        self.reset_pending = false;
        self.error = None;
    }

    /// Starts a new stream with new options and messages in the same allocation, or returns
    /// [`OptionsError::Allocation`] when they need a larger window, keeping the stream as it was.
    pub fn reset_with(
        &mut self,
        options: DecompressorOptions,
        messages: Messages,
    ) -> Result<(), OptionsError> {
        messages.check(options.format)?;
        self.decompressor.reset_with(options)?;
        self.messages = messages;
        self.position = None;
        self.reset_pending = false;
        self.error = None;
        Ok(())
    }

    /// Decompresses a message from its fragments, read in place, into `output`.
    ///
    /// When the message is complete, [`MessageProgress::finished`] is true. When `output` fills
    /// first, it is false: call again with the same fragments and the new room only, and the
    /// decompressor goes on from where it stopped. A message that would pass the options'
    /// `size_limit` returns [`DecompressError::SizeLimit`]; after any error, the decompressor
    /// returns it again until it is reset.
    ///
    /// As with [`Decompressor::decompress`], the bytes of `output` after `written_size` may be
    /// changed too.
    ///
    /// # Panics
    ///
    /// A panic during the call, such as in the fragments' iterator or a fragment's `as_ref`, passes
    /// through, and leaves the stream somewhere in the message: the decompressor is then poisoned,
    /// and returns [`DecompressError::Poisoned`] until it is reset.
    pub fn decompress_message<I>(
        &mut self,
        fragments: I,
        output: &mut [u8],
    ) -> Result<MessageProgress, DecompressError>
    where
        I: IntoIterator<Item: AsRef<[u8]>>,
    {
        // SAFETY: `MaybeUninit<u8>` has the layout of `u8`, and the decompressor writes only
        // initialized bytes, so `output` stays initialized.
        let output = unsafe { &mut *(output as *mut [u8] as *mut [MaybeUninit<u8>]) };
        self.decompress_message_uninit(fragments, output)
    }

    /// As [`MessageDecompressor::decompress_message`], into output that may be uninitialized; the
    /// written bytes are `output[..written_size]`.
    ///
    /// # Panics
    ///
    /// As [`MessageDecompressor::decompress_message`].
    pub fn decompress_message_uninit<I>(
        &mut self,
        fragments: I,
        output: &mut [MaybeUninit<u8>],
    ) -> Result<MessageProgress, DecompressError>
    where
        I: IntoIterator<Item: AsRef<[u8]>>,
    {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut position = match self.position.take() {
            Some(position) => position,
            None => {
                self.begin_message();
                Position::default()
            }
        };
        let mut written_size = 0;
        // Until the call returns, so that a panic during it, such as in the fragments' iterator,
        // which leaves the stream somewhere in the message, isn't taken for the start of the next
        // one.
        self.error = Some(DecompressError::Poisoned);
        let result = self.read(fragments, output, &mut position, &mut written_size);
        self.error = None;
        match result {
            Ok(finished) => {
                if finished {
                    self.reset_pending = self.messages.resets();
                } else {
                    self.position = Some(position);
                }
                Ok(MessageProgress {
                    written_size,
                    finished,
                })
            }
            Err(error) => {
                self.error = Some(error);
                Err(error)
            }
        }
    }

    /// Readies the stream for a new message.
    fn begin_message(&mut self) {
        if self.reset_pending {
            self.decompressor.reset();
        } else if self.decompressor.is_done() && self.decompressor.options().format == Format::Raw {
            // After a message that ended its stream with a final block, the next message begins
            // the next stream, so that the tail is skipped only for a stream that ends in the
            // message itself. A message that finishes resets instead.
            self.decompressor.continue_after_end();
        }
        self.decompressor.limit_start = self.decompressor.total_written_size();
    }

    /// Reads the message from `position`, and says whether it is complete.
    fn read<I>(
        &mut self,
        fragments: I,
        output: &mut [MaybeUninit<u8>],
        position: &mut Position,
        written_size: &mut usize,
    ) -> Result<bool, DecompressError>
    where
        I: IntoIterator<Item: AsRef<[u8]>>,
    {
        if position.read {
            // Only output is left, which the engine writes with no more input.
            self.feed(&[], output, written_size)?;
        } else {
            for (index, fragment) in fragments
                .into_iter()
                .enumerate()
                .skip(position.fragment_index)
            {
                let fragment = fragment.as_ref();
                let data = fragment.get(position.fragment_offset..).unwrap_or_default();
                let read_size = self.feed(data, output, written_size)?;
                if read_size < data.len() {
                    position.fragment_offset += read_size;
                    return Ok(false);
                }
                position.fragment_index = index + 1;
                position.fragment_offset = 0;
            }

            if self.messages.end == MessageEnd::SyncFlush(Tail::Omit) {
                // A message whose data ends at the end of a stream, with a final block, is
                // complete without the tail, which would otherwise begin a new stream. The stream
                // may end only after output that didn't fit is written, and the engine reads the
                // tail only once the data has run out, so the tail is offered to the engine
                // without starting a new stream: if the stream ends without reading any of it,
                // the tail isn't needed.
                if position.tail_offset == 0 && self.decompressor.is_done() {
                    position.tail_offset = SYNC_FLUSH_TAIL.len();
                }
                let tail = &SYNC_FLUSH_TAIL[position.tail_offset..];
                if !tail.is_empty() {
                    let progress = self
                        .decompressor
                        .decompress_uninit(tail, &mut output[*written_size..])?;
                    *written_size += progress.written_size;
                    // Skipped only if the stream ended before any of the tail was read, in this
                    // call or an earlier one that ran out of room.
                    if position.tail_offset == 0
                        && progress.read_size == 0
                        && self.decompressor.is_done()
                    {
                        position.tail_offset = SYNC_FLUSH_TAIL.len();
                    } else {
                        // A stream may also end inside the tail, after which the rest of it begins
                        // another stream, as any data after a final block does.
                        position.tail_offset += progress.read_size;
                        let rest = &SYNC_FLUSH_TAIL[position.tail_offset..];
                        position.tail_offset += self.feed(rest, output, written_size)?;
                    }
                    if position.tail_offset < SYNC_FLUSH_TAIL.len() {
                        return Ok(false);
                    }
                }
            }
            position.read = true;
        }

        let complete = match self.messages.end {
            MessageEnd::SyncFlush(_) => self.decompressor.is_between_blocks(),
            MessageEnd::Finish => self.decompressor.is_done(),
        };
        if complete {
            Ok(true)
        } else if *written_size == output.len() {
            // The engine may hold output that didn't fit.
            Ok(false)
        } else {
            Err(DecompressError::InvalidData {
                reason: match self.messages.end {
                    MessageEnd::SyncFlush(_) => "the message ends inside a block",
                    MessageEnd::Finish => "the message ends before the end of its stream",
                },
            })
        }
    }

    /// Decompresses `data` into the rest of `output`, and returns the bytes of it read, all of
    /// them unless `output` filled first.
    ///
    /// Inlined into `read`'s instantiations, except in coverage builds; see `design/tests.md`.
    #[cfg_attr(not(coverage), inline(always))]
    #[cfg_attr(coverage, inline(never))]
    fn feed(
        &mut self,
        mut data: &[u8],
        output: &mut [MaybeUninit<u8>],
        written_size: &mut usize,
    ) -> Result<usize, DecompressError> {
        let data_size = data.len();
        loop {
            if self.decompressor.is_done()
                && !data.is_empty()
                && self.decompressor.options().format == Format::Raw
                && self.messages.end != MessageEnd::Finish
            {
                // RFC 7692 §7.2.3.4: a final block ends nothing; the next one starts a new stream
                // that may refer to the old one's output.
                self.decompressor.continue_after_end();
            }
            let room = &mut output[*written_size..];
            let room_size = room.len();
            let progress = self.decompressor.decompress_uninit(data, room)?;
            data = &data[progress.read_size..];
            *written_size += progress.written_size;
            // The engine stops with data and room left only at the end of a stream; the loop
            // then starts the next stream, or refuses the data after it.
            if data.is_empty() || progress.written_size == room_size || !progress.finished {
                return Ok(data_size - data.len());
            }
        }
    }
}

#[cfg(test)]
mod test {
    use crate::{
        CompressorOptions, DecompressError, DecompressorOptions, Format, MessageCompressor,
        MessageDecompressor, MessageEnd, Messages, Tail,
    };

    /// At the size limit, a message's count is the bytes in the output, though the decompressor
    /// decoded a byte past the limit to find that the message passes it. The count is the inner
    /// decompressor's, so it is checked here, inside the crate.
    #[test]
    fn size_limits_count_only_the_output() {
        let messages = Messages {
            end: MessageEnd::SyncFlush(Tail::Omit),
            context_takeover: true,
        };
        let compressor_options = CompressorOptions {
            format: Format::Raw,
            ..CompressorOptions::default()
        };
        let mut compressor = MessageCompressor::new(compressor_options, messages).unwrap();
        let compress = |compressor: &mut MessageCompressor, data: &[u8]| {
            let mut payload = vec![0; compressor.bound(data.len())];
            let size = compressor.compress_message([data], &mut payload).unwrap();
            payload.truncate(size);
            payload
        };
        // An earlier message, so that this one's count starts after it.
        let earlier = compress(&mut compressor, b"Hi");
        let data = b"Hello, hello, hello";
        let payload = compress(&mut compressor, data);
        let options = DecompressorOptions {
            format: Format::Raw,
            size_limit: Some(5),
            ..DecompressorOptions::default()
        };
        // Into one room, and split, with the limit in the middle of a call's room or at its end.
        for (fragment_size, room) in [(payload.len(), 64), (1, 1), (2, 3), (3, 5)] {
            let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
            let mut output = [0xaa; 64];
            let progress = decompressor
                .decompress_message([&earlier[..]], &mut output)
                .unwrap();
            assert!(progress.finished, "{progress:?}");
            assert_eq!(&output[..progress.written_size], b"Hi");
            output = [0xaa; 64];
            let fragments: alloc::vec::Vec<&[u8]> = payload.chunks(fragment_size).collect();
            let mut reported_size = 0;
            let error = loop {
                let room = &mut output[reported_size..reported_size + room];
                match decompressor.decompress_message(&fragments, room) {
                    Ok(progress) => reported_size += progress.written_size,
                    Err(error) => break error,
                }
            };
            let case = (fragment_size, room);
            assert_eq!(error, DecompressError::SizeLimit, "{case:?}");
            let inner = &decompressor.decompressor;
            assert_eq!(
                inner.total_written_size() - inner.limit_start,
                5,
                "{case:?}"
            );
            assert_eq!(&output[..5], &data[..5], "{case:?}");
            assert!(output[5..].iter().all(|&byte| byte == 0xaa), "{case:?}");
        }
    }

    /// A message's size limit holds after 4 GiB of a connection's output, on 32-bit targets too,
    /// where the engine once counted in a `usize` that wrapped.
    #[test]
    fn size_limits_hold_past_4_gib() {
        let messages = Messages {
            end: MessageEnd::SyncFlush(Tail::Omit),
            context_takeover: true,
        };
        let compressor_options = CompressorOptions {
            format: Format::Raw,
            ..CompressorOptions::default()
        };
        let mut compressor = MessageCompressor::new(compressor_options, messages).unwrap();
        let mut compress = |data: &[u8]| {
            let mut payload = vec![0; compressor.bound(data.len())];
            let size = compressor.compress_message([data], &mut payload).unwrap();
            payload.truncate(size);
            payload
        };
        let payloads = [
            compress(b"Hi"),
            compress(b"Hello"),
            compress(b"Hello, hello"),
        ];
        let options = DecompressorOptions {
            format: Format::Raw,
            size_limit: Some(5),
            ..DecompressorOptions::default()
        };
        let mut decompressor = MessageDecompressor::new(options, messages).unwrap();
        // Reads a message into rooms of 3 bytes.
        let read = |decompressor: &mut MessageDecompressor, payload: &[u8]| {
            let mut output = vec![0; 64];
            let mut reported_size = 0;
            // The messages are 2, 5 and 12 bytes, and the size limit stops the last after 5, so
            // rooms of 3 bytes take at most 2 calls; any more is a stall, which fails rather than
            // hangs.
            let mut calls = 0;
            loop {
                calls += 1;
                assert!(calls <= 16, "the decompressor stalled");
                let room = &mut output[reported_size..reported_size + 3];
                let progress = decompressor.decompress_message([payload], room)?;
                reported_size += progress.written_size;
                if progress.finished {
                    output.truncate(reported_size);
                    return Ok(output);
                }
            }
        };
        assert_eq!(read(&mut decompressor, &payloads[0]), Ok(b"Hi".to_vec()));
        // As if the connection had written 4 GiB, less a byte, before the next message.
        let start_size = (1u64 << 32) - 1;
        decompressor.decompressor.set_written_size(start_size);
        assert_eq!(read(&mut decompressor, &payloads[1]), Ok(b"Hello".to_vec()));
        assert_eq!(
            read(&mut decompressor, &payloads[2]),
            Err(DecompressError::SizeLimit)
        );
        let inner = &decompressor.decompressor;
        assert_eq!(inner.total_written_size() - inner.limit_start, 5);
        assert_eq!(inner.limit_start, start_size + 5);
    }

    /// `tests/messages.rs` checks this too, from outside the crate, where coverage doesn't count
    /// the inlined accessor.
    #[test]
    fn messages_are_those_it_was_made_with() {
        let messages = Messages {
            end: MessageEnd::SyncFlush(Tail::Omit),
            context_takeover: true,
        };
        let options = DecompressorOptions {
            format: Format::Raw,
            ..DecompressorOptions::default()
        };
        let decompressor = MessageDecompressor::new(options, messages).unwrap();
        assert_eq!(decompressor.messages(), &messages);
    }
}
