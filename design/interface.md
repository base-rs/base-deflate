# Interface

base-deflate compresses and decompresses DEFLATE, raw or in the zlib or gzip format, through safe types of two kinds. `Compressor` and `Decompressor` work a stream: they take input and output slices of any size and report how much of each they used, which is what HTTP bodies need. `MessageCompressor` and `MessageDecompressor` compress or decompress one whole message per call, which is what WebSocket messages and one-shot payloads need. Each message type wraps its stream type and its calls are a thin loop over the stream calls, not a second implementation; since the mode is the type, a stream can't be given a message call or a message instance a stream call, and no error exists for it. A caller never writes `unsafe` code. The engine underneath is zlib-rs's, which follows zlib-ng; the interface replaces zlib's `z_stream` and C functions, which this crate does not provide.

## Summary

- **Streams for bodies.** `compress(input, output, flush)` and `decompress(input, output)` take slices and return a `Progress`: the bytes read, the bytes written, and whether the call finished what it was asked. A caller can stop when its output is full and resume later, and compress straight into the storage it sends from. Each has an `_uninit` variant whose output is `&mut [MaybeUninit<u8>]`.
- **Messages for WebSocket and one-shot payloads.** `MessageCompressor::compress_message(input, output)` compresses a whole message, given as any number of slices, into output sized by `bound`, in one call, and ends it as the options say: with a sync flush, its `00 00 ff ff` tail kept or left out as RFC 7692 wants, or with the end of the stream. `decompress_message(fragments, output)` decompresses a message from its fragments, supplying a left-out tail itself, and stops at the options' size limit.
- **Context takeover is an option.** Without it, each message starts from fresh state, automatically.
- **Options are checked once, and memory follows them.** `new` validates the options and makes the stream's one allocation, sized from them; no later call allocates. The compressor's hash table has `1 << min(memory_level + 7, 16)` entries unless `hash_bits` says otherwise, and the decompressor's window is `1 << window_bits` bytes in every format. With 12-bit windows, memory level 5 and a 14-bit table, a WebSocket connection's compressor and decompressor need 83.8 KiB together, against zlib-rs's 207.8 KiB. See [sizing](sizing.md).
- **Reuse without allocating.** `reset` starts a new stream, and `reset_with` starts one with new options that fit the existing allocation, so a server can pool compressors across requests.
- **Errors say what happened.** Invalid options, compression's and decompression's errors are separate types with the reason in them.

[HTTP](http.md) shows the HTTP uses: streamed response and request bodies, a flush per event, `Content-Encoding: deflate`, precompressed assets and pooling.

## Types

```rust ignore
pub enum Format { Raw, Zlib, Gzip }                 // default Zlib
impl Format { pub const fn detect_deflate_body(prefix: [u8; 2]) -> Format }  // Zlib or Raw
pub enum Strategy { Default, Filtered, HuffmanOnly, Rle, Fixed }
pub enum Flush { None, Partial, Sync, Full, Block, Finish }

pub struct Messages {
    pub end: MessageEnd,
    pub context_takeover: bool,
}
pub enum MessageEnd { SyncFlush(Tail), Finish }
pub enum Tail { Keep, Omit }

pub struct CompressorOptions {
    pub format: Format,
    pub level: u8,                  // 0 to 9, default 6
    pub window_bits: u8,            // 8 to 15, default 15
    pub memory_level: u8,           // 1 to 9, default 8
    pub hash_bits: Option<u8>,      // 8 to 16, default None: min(memory_level + 7, 16)
    pub strategy: Strategy,
}

pub struct DecompressorOptions {
    pub format: Format,
    pub window_bits: u8,            // 8 to 15, default 15
    pub size_limit: Option<u64>,    // per stream, or per message; default None
}

pub struct Progress { pub read_size: usize, pub written_size: usize, pub finished: bool }
pub struct MessageProgress { pub written_size: usize, pub finished: bool }

impl Compressor {
    pub fn new(options: CompressorOptions) -> Result<Self, OptionsError>;
    pub fn options(&self) -> &CompressorOptions;
    pub fn allocation_size(&self) -> usize;
    pub fn bound(&self, input_size: usize) -> usize;
    pub fn reset(&mut self);
    pub fn reset_with(&mut self, options: CompressorOptions) -> Result<(), OptionsError>;
    pub fn total_read_size(&self) -> u64;
    pub fn total_written_size(&self) -> u64;
    pub fn compress(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> Result<Progress, CompressError>;
    pub fn compress_uninit(&mut self, input: &[u8], output: &mut [MaybeUninit<u8>], flush: Flush) -> Result<Progress, CompressError>;
    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Result<(), CompressError>;
}

impl Decompressor {
    pub fn new(options: DecompressorOptions) -> Result<Self, OptionsError>;
    pub fn options(&self) -> &DecompressorOptions;
    pub fn allocation_size(&self) -> usize;
    pub fn reset(&mut self);
    pub fn reset_with(&mut self, options: DecompressorOptions) -> Result<(), OptionsError>;
    pub fn total_read_size(&self) -> u64;
    pub fn total_written_size(&self) -> u64;
    pub fn decompress(&mut self, input: &[u8], output: &mut [u8]) -> Result<Progress, DecompressError>;
    pub fn decompress_uninit(&mut self, input: &[u8], output: &mut [MaybeUninit<u8>]) -> Result<Progress, DecompressError>;
    pub fn set_dictionary(&mut self, dictionary: &[u8]) -> Result<(), DecompressError>;
}

impl MessageCompressor {
    pub fn new(options: CompressorOptions, messages: Messages) -> Result<Self, OptionsError>;
    pub fn options(&self) -> &CompressorOptions;
    pub fn messages(&self) -> &Messages;
    pub fn allocation_size(&self) -> usize;
    pub fn bound(&self, input_size: usize) -> usize;
    pub fn reset(&mut self);
    pub fn reset_with(&mut self, options: CompressorOptions, messages: Messages) -> Result<(), OptionsError>;
    pub fn compress_message<I>(&mut self, input: I, output: &mut [u8]) -> Result<usize, CompressError>
    where I: IntoIterator<Item: AsRef<[u8]>, IntoIter: Clone>;
    pub fn compress_message_uninit<'o, I>(&mut self, input: I, output: &'o mut [MaybeUninit<u8>]) -> Result<&'o mut [u8], CompressError>
    where I: IntoIterator<Item: AsRef<[u8]>, IntoIter: Clone>;
}

impl MessageDecompressor {
    pub fn new(options: DecompressorOptions, messages: Messages) -> Result<Self, OptionsError>;
    pub fn options(&self) -> &DecompressorOptions;
    pub fn messages(&self) -> &Messages;
    pub fn allocation_size(&self) -> usize;
    pub fn reset(&mut self);
    pub fn reset_with(&mut self, options: DecompressorOptions, messages: Messages) -> Result<(), OptionsError>;
    pub fn decompress_message<I>(&mut self, fragments: I, output: &mut [u8]) -> Result<MessageProgress, DecompressError>
    where I: IntoIterator<Item: AsRef<[u8]>>;
    pub fn decompress_message_uninit<I>(&mut self, fragments: I, output: &mut [MaybeUninit<u8>]) -> Result<MessageProgress, DecompressError>
    where I: IntoIterator<Item: AsRef<[u8]>>;
}

pub enum OptionsError { Level, WindowBits, MemoryLevel, HashBits, Messages, Allocation }
pub enum CompressError { Finished, Dictionary, OutputTooSmall { needed_size: usize } }
pub enum DecompressError { InvalidData { reason: &'static str }, DictionaryNeeded { dictionary_id: u32 }, Dictionary, SizeLimit, Poisoned }
```

Each public type has a file of its own. The options, progress and errors implement `Debug`, `Clone`, `Copy`, `PartialEq` and `Eq`, the options `Default`, and the errors `Display` and `core::error::Error`. The four stream and message types are `Send` and `Sync`.

## Options

`new` and `reset_with` return `OptionsError` naming the first invalid option:

- **`Level`, `MemoryLevel`, `HashBits`:** `level` above 9, `memory_level` outside 1 to 9, or `hash_bits` outside 8 to 16.
- **`WindowBits`:** `window_bits` outside 8 to 15. A compressor takes 8 only in the zlib format, where it runs with 9 and says 9 in its header, as zlib does; raw and gzip compressors refuse 8, so a raw stream never uses more window than its options allow, which RFC 7692's `max_window_bits` relies on.
- **`Messages`:** `MessageEnd::SyncFlush(Tail::Omit)` with a format other than `Raw`, since only a raw stream is framed by something else, or `MessageEnd::Finish` with `context_takeover`, since a finished stream has no context to keep.
- **`Allocation`:** `reset_with` options that need a larger allocation than `new` made: in practice a larger window, memory level or hash table.

## Streams

### Progress

`read_size` and `written_size` are the bytes of `input` read and of `output` written; the written bytes are `output[..written_size]`. Input that is read is in the stream's own buffers, so it never needs to be offered again, and the stream keeps no reference to `input` or `output` after the call. A call that can make no progress, such as one with an empty `output`, returns zero sizes rather than an error.

`finished` is true when the call did everything it was asked:

- **`compress`:** it read all of `input` and, for any flush but `Flush::None`, wrote all of that flush's output. After `Flush::Finish` that means the stream has ended. When `output` fills first, `finished` is false; the caller calls again with the rest of the input, the same flush and more room, whenever it has room, which is how backpressure works.
- **`decompress`:** the stream ended: the final block, and for zlib and gzip the trailer, has been read, and all of its output written. The call reads no input after it, so `read_size` shows where the stream ended. Given more input after that, a gzip decompressor reads it as the next member, since RFC 1952 makes a gzip file a series of members, and the next call's `finished` is false until that member ends; anything else, and any input after a raw or zlib stream, returns `DecompressError::InvalidData` naming trailing data. A caller that wants to ignore what follows, as browsers do after a gzip member, stops calling. The size limit and the totals count across members.

### Flushes

`Flush` has zlib's meanings. `None` lets the compressor hold input to compress better. `Partial`, `Sync` and `Full` make everything read so far decodable: `Partial` ends the block with an empty fixed block, `Sync` with an empty stored block, which is byte-aligned and ends in `00 00 ff ff`, and `Full` does as `Sync` and also forgets the history, so decompression can start again there. `Block` ends the block without aligning it. `Finish` ends the stream, with the format's trailer. A stream always writes its tails; only a `MessageCompressor` leaves one out.

After `Finish` has finished, `compress` returns `CompressError::Finished` unless it is given no input and `Flush::Finish` again, which returns zero sizes and `finished`; `reset` starts a new stream.

### Size limit

With `size_limit`, `decompress` returns `DecompressError::SizeLimit` when the stream's output since `new` or the last reset would exceed the limit. It never writes past the limit: it offers the engine at most the room left under it, and when that fills, it checks with one byte of its own whether more output follows. A ratio limit, output against input, is the caller's to check with `total_read_size` and `total_written_size`; [HTTP](http.md) shows one.

### Splits

For any input bytes, valid or not, and any size limit, a decompressor's result doesn't depend on how the input is divided into fragments or calls, or how the output room is given, empty rooms included. The result is all the bytes reported written, in order, and how the read ends: finished, or for a `Decompressor` unfinished when the input runs out, or the same error. A call that fails reports none of what it wrote; a failed message ends a WebSocket connection, so no caller needs those bytes. So a peer sees the same answer whatever buffers its receiver uses, such as the same WebSocket close code. `tests/splits.rs` checks this, the bytes before an error included, against reading each input whole, for valid streams and messages in every format and framing and for invalid ones made from them, cut short, with bits flipped and with bytes after them, at every placement of up to two cuts for short inputs and random ones for longer inputs, under several room schedules with empty rooms and under size limits around each output's size. The `decompress` and `messages` fuzz targets check the same for arbitrary input.

### Window

A stream may refer back at most `1 << window_bits` bytes. base-deflate refuses a distance beyond that with `DecompressError::InvalidData { reason: "invalid distance too far back" }` wherever it comes, as RFC 1951 §3.2 makes such a stream invalid for the window. zlib and zlib-ng are not strict here, unless built with `INFLATE_STRICT`: they accept the distance when the bytes it refers to are still in the call's output, and refuse it only when they are not, so whether they refuse depends on the room. With a 15-bit window they and base-deflate agree, since no distance code goes back further than 32 KiB. The check costs nothing per match: each pair of distance codes ends at a power of two, so a window of `1 << w` bytes allows exactly codes `0` to `2w - 1`, and the decoding tables built for the window mark the codes after those invalid, as codes 30 and 31 always are. The window is the options', not the smaller one a zlib header may name, as in zlib.

### Dictionaries

`Compressor::set_dictionary` works before the first `compress` in the zlib format, and at any point between flushes in the raw format, as in zlib; in gzip, or once a zlib stream has begun, it returns an error. The message types have no dictionaries. A zlib decompressor that meets a stream needing a dictionary returns `DecompressError::DictionaryNeeded` with the dictionary's Adler-32; the caller calls `set_dictionary` and decompresses the rest. `Decompressor::set_dictionary` returns `DecompressError::Dictionary` when the dictionary's Adler-32 is not the one asked for, or in the gzip format.

## Messages

`MessageCompressor::new(options, messages)` and `MessageDecompressor::new(options, messages)` take the stream options and a `Messages { end, context_takeover }`, and work a whole message per call. Each wraps a `Compressor` or `Decompressor` and has only the message calls, `reset`, `reset_with` and the sizes; the stream types have no message calls. The wrapper adds two fields and a branch per message, which compile to nothing per byte.

### Ends

`end` says how each message ends:

- **`MessageEnd::SyncFlush(Tail::Omit)`:** RFC 7692's `permessage-deflate`. The compressor ends each message with a sync flush whose empty stored block has its header bits and padding but not `00 00 ff ff`; the four bytes are never generated, so no split of the output can leave part of them behind. The decompressor supplies them itself after the message's last fragment. Raw only.
- **`MessageEnd::SyncFlush(Tail::Keep)`:** each message ends with a whole sync flush, for protocols that keep it.
- **`MessageEnd::Finish`:** each message is a complete stream, with the format's header and trailer, from fresh state: one-shot payloads such as precompressed HTTP assets, cached responses and TLS certificate compression (RFC 8879), which uses the zlib format.

### Context takeover

With `context_takeover`, a message may refer to the ones before it, and the decompressor resolves those references, as RFC 7692's context takeover allows. Without it, `compress_message` and `decompress_message` reset the stream before each message after the first, so each message is decodable alone and nothing of the earlier ones is kept. A broadcast, compressed once and sent to many recipients, needs a message decodable alone from a compressor that keeps its context; `reset` followed by `compress_message` gives one without allocating, and each recipient's own compressor must then `reset` too, since its peer's window now holds the broadcast.

### Compressing

`compress_message` compresses all of its input, given as any number of slices so that a message held in several buffers is not joined first, and ends it. `output` must have at least `bound` of the input's total size; otherwise the call returns `CompressError::OutputTooSmall` with that size before reading anything, so the compressor is unchanged. With that room the call always completes. It returns the bytes written, or for `compress_message_uninit` the written part of `output` as `&mut [u8]`. The input is iterated twice, once to total its size and once to compress it, which is why its iterator must be `Clone`; slice iterators and arrays of slices are.

### Decompressing

`decompress_message` decompresses a message from its fragments, read in place, then, with `Tail::Omit`, the tail from a constant. The decompressed size isn't known in advance, so the caller sizes `output`:

- When the message fits, the call returns `finished` with the bytes written.
- When `output` fills first, it returns `finished: false` with the bytes written. The caller makes more room, such as by growing its buffer, and calls again with the same fragments and the new room only; the decompressor remembers how far into the fragments and the tail it is, so nothing is decoded twice. How the message is split into fragments and how the room is given never changes the result, as [splits](#splits) says.
- When the message would exceed the options' `size_limit`, which counts per message, the call returns `DecompressError::SizeLimit`, having written nothing past the limit. A WebSocket endpoint sets the limit from its own message size limit, and closes with 1009.

The limit is optional, since the decompressor writes only into the slices it is given and so can never grow memory itself: the caller's loop decides how far its buffer grows, and `size_limit` is that decision checked by the decompressor, at the exact byte. After any error, the decompressor returns the same error until `reset`, since the stream can't go on from a broken message. A panic during the call, such as in the caller's fragment iterator or a fragment's `as_ref`, leaves the stream at an unknown point in a message, so the decompressor is then poisoned, as a `std::sync::Mutex` is: it returns `DecompressError::Poisoned` until `reset`. That is its own variant because the input is not at fault, and a caller may want to tell the two apart.

A message ending with `MessageEnd::SyncFlush` must end between blocks; a message cut short inside a block returns `DecompressError::InvalidData` rather than losing its end. A raw message may also contain blocks with `BFINAL` set, padded to a byte and followed by further blocks, which RFC 7692 §7.2.1 allows: the end of a DEFLATE stream ends nothing, and the decompressor starts a new stream at the next byte, keeping its window, so a sender that ends messages with final blocks can still use context takeover. When a message's data ends exactly at the end of such a stream, the message is complete without the tail. With `MessageEnd::Finish`, each message must be one complete stream, or for gzip one or more members; data after it returns `DecompressError::InvalidData`.

An empty payload is read the same after any message. With the tail omitted it is the tail alone, which begins a stored block that the message doesn't finish, so it is refused; RFC 7692 §7.2.3.6's empty fragment is a single 0x00. With the tail kept it is no data, an empty message. A message after one that ended its stream with a final block begins the next stream at once, so the tail is skipped only for a stream that ends in the message itself.

### Output growth

The output is a slice the caller sizes, rather than a growable buffer the decompressor fills, because that is never more expensive and is often cheaper:

| | caller-sized slice, resumable (chosen) | growable `Vec<u8>` with a limit |
|---|---|---|
| allocations by base-deflate per message | none | none when the vector has room, else one per growth |
| allocations by the caller | none with a reused buffer, or a pool slot of the limit's size; else its own growth | the vector, unless reused |
| copies of the compressed input | none: fragments are read in place, the tail comes from a constant | none |
| copies of the output | written once into the caller's storage; growth copies what is written so far | written once into the vector; growth copies what is written so far |
| handing the output to base-buffer | none: decompress into `StreamBuffer::spare_up_to` room, then `filled` | none: `StreamBuffer::adopt` |

Both write each byte once when the room suffices; only the slice can always avoid allocating, since a caller can decompress into a fixed buffer of the limit's size or into a pool slot, and it serves base-buffer's own storage directly.

### Bound

`Compressor::bound(input_size)` is an upper bound on the output of compressing `input_size` bytes, including the format's header and trailer, from a new or reset compressor, or from one whose last flush was `Sync`, `Full` or `Finish` and has finished, through any one flush. `MessageCompressor::bound(input_size)` is the room `compress_message` needs for that much input, whatever messages came before: the same, less the four bytes of an omitted tail.

It is zlib-ng's `deflateBound` plus the empty stored block that a sync flush adds: one byte of header bits and padding, and four of tail when the tail is kept. For a 15-bit window with a memory level below 8, zlib-ng's bound is too small, because the shorter blocks cost more headers than it allows for (1 MiB of random bytes at memory level 7 and level 6 compresses to 313 bytes more than it), so there it is stock zlib's conservative bound instead, about 14% over the input; upstream zlib-rs has zlib-ng's bound. The tests check it against incompressible input for every format, level, window, memory level, strategy, flush and message end, and report the largest slack.

## WebSocket

RFC 7692's `permessage-deflate` is the message types with raw DEFLATE, `MessageEnd::SyncFlush(Tail::Omit)`, and context takeover as negotiated:

```rust
use base_deflate::{
    CompressorOptions, DecompressError, DecompressorOptions, Format, MessageCompressor,
    MessageDecompressor, MessageEnd, Messages, Tail,
};

let messages = Messages {
    end: MessageEnd::SyncFlush(Tail::Omit),
    context_takeover: true,
};
let mut compressor = MessageCompressor::new(
    CompressorOptions {
        format: Format::Raw,
        window_bits: 12,
        memory_level: 5,
        hash_bits: Some(14),
        ..CompressorOptions::default()
    },
    messages,
)?;
// The endpoint's own message size limit.
let message_size_limit = 16 << 20;
let mut decompressor = MessageDecompressor::new(
    DecompressorOptions {
        format: Format::Raw,
        window_bits: 12,
        size_limit: Some(message_size_limit),
    },
    messages,
)?;

for message in [&b"Hello, hello, hello!"[..], b"Hello again, hello again."] {
    // One call per message; `bound` leaves room for all of it.
    let mut payload = vec![0; compressor.bound(message.len())];
    let size = compressor.compress_message([message], &mut payload)?;
    payload.truncate(size);
    assert!(!payload.ends_with(&[0x00, 0x00, 0xff, 0xff]));

    // The payload arrives in frames, decompressed in place; the output starts small and grows,
    // never past the limit, beyond which the decompressor refuses the message.
    let frames: Vec<&[u8]> = payload.chunks(4).collect();
    let mut received = vec![0; 8];
    let mut received_size = 0;
    loop {
        let progress = match decompressor.decompress_message(&frames, &mut received[received_size..]) {
            Ok(progress) => progress,
            // Close the connection with 1009, message too big.
            Err(DecompressError::SizeLimit) => unreachable!("these messages are small"),
            Err(error) => return Err(error.into()),
        };
        received_size += progress.written_size;
        if progress.finished {
            break;
        }
        let size = (received.len() * 2).min(message_size_limit as usize);
        received.resize(size, 0);
    }
    assert_eq!(&received[..received_size], message);
}
# Ok::<(), Box<dyn core::error::Error>>(())
```

The second message refers back to the first, which is context takeover. With `context_takeover: false`, each message is compressed and decompressed alone.

## Not provided

This crate drops zlib's C interface and the parts of zlib that only it needs: `z_stream`, the C allocator hooks, `inflateBack`, gzip header fields (the compressor writes a minimal header, with no time and the operating system "unknown" so that output is the same on every platform, and the decompressor checks and skips one), `deflatePrime`, `deflateParams` and `deflateTune`, copying a stream, `inflateSync`, `inflateMark` and `inflateUndermine`, reading a dictionary back, the one-shot `compress` and `uncompress` functions, and the public checksum functions. [Removed features](removed.md) says why for each.

## Optimisations

The interface leaves room for these; a later change measures and makes them:

1. **Clearing the trees for every block.** About 14,800 of the 28,200 instructions that compressing a 16-byte message takes, half the cost of a small message, are libc's `memset` and `memcpy`: building the trees in `flush_block_only` swaps each whole tree descriptor into a `TreeDesc::EMPTY` temporary and back, and `init_block` zeroes every code's frequency. Taking the trees without copying them, and clearing only the frequencies a block used, would remove most of it. The coordinator put this first.
2. **The pending-buffer copy on compress.** The compressor builds its output in a pending buffer and copies it into `output`. Writing blocks directly into `output` when it has room would remove a copy of every compressed byte, on every path in the tables of this document and [HTTP](http.md).
3. **The window update after the end of a stream or before a reset.** The decompressor copies its output into its window after every call. When the stream has ended, or a message decompressor without context takeover is about to reset, that copy is wasted.
4. **The hash table's size check.** The constant-size hash instances check once per access that the table has the size they were compiled for; hoisting the check to once per call would make them as cheap as zlib-rs's fixed table.
5. **Clearing the hash table on reset.** `reset` zeroes the whole table, up to 128 KiB; tracking the entries used since the last reset would clear less for short messages and small responses.
6. **A lead, not a finding: Tree Borrows' cost in the compressor's hot loop.** Under Miri with Tree Borrows, compressing one piece into output too small for it took 38 seconds for 1 KiB, 221 for 4 KiB and more than 1,500 for 16 KiB, where Stacked Borrows took 2, 5 and about 20. Cost that grows faster than the input usually means a tag tree on a long-lived buffer, such as the window or the pending buffer, that the loop keeps adding to; collecting provenance every 100 basic blocks instead of every 10,000 only halved the 4 KiB case. It may point at a reborrow in the loop that also costs something natively. [Tests](tests.md#miri) has the measurements.
7. **Cold error paths in the decoding loops.** Moving the fast loop's invalid-distance reason into a `#[cold]` function, `invalid_distance_reason`, cut its instructions by 2.2% on `lcet10.txt` and 5.2% on `paper-100k.pdf`, at a 32 KiB window in one call, by callgrind; the rest of that change, the tables, measured within 0.13%. The loop's other error branches, and the slow paths', may gain the same way.
