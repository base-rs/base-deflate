# HTTP

base-deflate's stream and message calls cover HTTP's uses of compression: response bodies compressed as they are sent, events flushed one at a time, request bodies decompressed under limits, `Content-Encoding: deflate` in both its forms, precompressed assets, and compressors pooled across requests. This document shows each, with an example that the tests run. Choosing an encoding from `Accept-Encoding`, ETags of compressed representations and ranges are base-http's to decide; the interface leaves them free (see [Representations](#representations)).

base-http has no compression yet. Its bodies are read into a caller's `BufferList`, appending through `spare_up_to` and `filled`, and its writers send chunk lines and frame headers as separate slices of one vectored write. The examples write into plain vectors so that they stand alone; in base-http, the output slice is the room `spare_up_to` returns.

## Summary

- **Response bodies stream.** `compress` writes into whatever room the caller has, such as the rest of a 16 KiB frame or the room its flow-control credit allows, and stops when it is full; the next call resumes. `Flush::Finish` writes the gzip or zlib trailer. Nothing is copied but the pending-buffer copy every compression has.
- **Events flush.** `Flush::Sync` after each event makes it decodable at once; a stream never leaves out the tail.
- **Request bodies decompress under limits.** `size_limit` bounds the output, without writing past it; a ratio limit is three lines over the totals. A gzip body may have several members, and anything after the end is an error.
- **`Content-Encoding: deflate` reads both forms.** `Format::detect_deflate_body` chooses zlib, as RFC 9110 says, or raw DEFLATE, as some servers send and as browsers and curl accept, from the body's first two bytes.
- **Assets compress in one call.** A `MessageCompressor` with `MessageEnd::Finish` makes each call a complete gzip or zlib stream.
- **Compressors pool.** `reset` and `reset_with` reuse the allocation, so a pool hands out compressors without allocating.
- **Small bodies are the caller's call.** The overhead is a fixed few bytes per format and `bound` gives the worst case; base-http picks the threshold.

## Copies and allocations

Per message or body, after `new`:

| Path | allocations by base-deflate | copies of input | copies of output |
|---|---|---|---|
| WebSocket message, compress | none | none: the slices are read in place | pending buffer to the payload ([optimisation 2](interface.md#optimisations)) |
| WebSocket message, decompress | none | none: fragments in place, the tail from a constant | written once into the caller's room; window update (3) |
| response body, chunked or DATA frames | none | none | pending buffer to the frame's storage (2); no copy for the chunk line or frame header |
| events with a sync flush each | none | none | as above |
| request body, decompress | none | none: each piece in place | written once into the body's chunk storage; window update |
| `deflate` detected as zlib or raw | none | none: the caller holds the first byte if it arrives alone | as above |
| asset, one call | none | none | pending buffer to the output (2) |
| pooled compressor, `reset` or `reset_with` | none | — | — |

A caller's own allocations are its output storage, which base-buffer pools, and, for WebSocket messages larger than its buffer, the growth of that buffer ([output growth](interface.md#output-growth)).

## Response bodies

A compressed response is compressed as it is sent: each piece of the body that a read returns is compressed into the storage the connection sends from, and the compressed bytes go out in HTTP/1.1 chunks or HTTP/2 and HTTP/3 DATA frames. `compress` writes as much as fits and says what it read and wrote, so the caller can give it exactly the room it has, stop when that room is full, send it, and resume with the rest of the input when the connection can take more, which is backpressure. The compressor keeps its state, including compressed data it has not yet written, between calls.

base-http sends a chunk line or frame header as a slice of its own in a vectored write, so the compressed bytes need no room in front of them. A writer that wants the header in front of the data, in one contiguous buffer, gives `compress` the storage after the room it keeps; the example does that, writing each frame's header into the room afterwards, since its size is only known then. With `Flush::None`, the compressor may hold back output until it has enough input to compress well, so an empty frame is never sent: the caller sends only when bytes were written.

```rust
use base_deflate::{Compressor, CompressorOptions, Decompressor, DecompressorOptions, Flush, Format};

const FRAME_SIZE_LIMIT: usize = 16 * 1024;

/// Compresses a body read in `pieces` into frames of at most `FRAME_SIZE_LIMIT` bytes of
/// payload, each with `header_room` bytes in front that `header` fills once the size is known.
fn compress_body(
    pieces: &[&[u8]],
    header_room: usize,
    header: impl Fn(usize, &mut [u8]) -> usize,
) -> Result<Vec<Vec<u8>>, base_deflate::CompressError> {
    let mut compressor = Compressor::new(CompressorOptions {
        format: Format::Gzip,
        ..CompressorOptions::default()
    })
    .unwrap();
    let mut frames = Vec::new();
    let mut frame = vec![0; header_room + FRAME_SIZE_LIMIT];
    let mut payload_size = 0;
    for (index, piece) in pieces.iter().enumerate() {
        let flush = if index + 1 == pieces.len() { Flush::Finish } else { Flush::None };
        let mut input = *piece;
        loop {
            let progress =
                compressor.compress(input, &mut frame[header_room + payload_size..], flush)?;
            input = &input[progress.read_size..];
            payload_size += progress.written_size;
            // The frame is full, or the body has ended: send it. A flow-controlled writer
            // waits here for credit, then resumes with the rest of `input`.
            if payload_size == FRAME_SIZE_LIMIT || (progress.finished && flush == Flush::Finish) {
                if payload_size > 0 {
                    let start = header_room - header(payload_size, &mut frame[..header_room]);
                    frames.push(frame[start..header_room + payload_size].to_vec());
                }
                payload_size = 0;
            }
            if progress.finished {
                break;
            }
        }
    }
    Ok(frames)
}

/// An HTTP/2 DATA frame header: length, type 0, no flags, stream 1.
fn data_frame_header(size: usize, room: &mut [u8]) -> usize {
    let [_, a, b, c] = (size as u32).to_be_bytes();
    room.copy_from_slice(&[a, b, c, 0, 0, 0, 0, 0, 1]);
    9
}

/// An HTTP/1.1 chunk line, right-aligned in its room: at most four hex digits for 16 KiB.
fn chunk_line(size: usize, room: &mut [u8]) -> usize {
    let line = format!("{size:x}\r\n");
    let start = room.len() - line.len();
    room[start..].copy_from_slice(line.as_bytes());
    line.len()
}

let body: Vec<u8> = (0..20_000u32).flat_map(|i| format!("{{\"id\":{i},\"ok\":true}}\n").into_bytes()).collect();
let pieces: Vec<&[u8]> = body.chunks(5_000).collect();

for (header_room, header) in [(9, data_frame_header as fn(usize, &mut [u8]) -> usize), (6, chunk_line)] {
    let frames = compress_body(&pieces, header_room, header)?;
    assert!(frames.len() > 1);
    let mut compressed = Vec::new();
    for frame in &frames {
        let payload = if header_room == 9 {
            &frame[9..]
        } else {
            let line = frame.iter().position(|&byte| byte == b'\n').unwrap() + 1;
            &frame[line..]
        };
        assert!(payload.len() <= FRAME_SIZE_LIMIT);
        compressed.extend_from_slice(payload);
    }

    let mut decompressor = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        ..DecompressorOptions::default()
    })?;
    let mut output = vec![0; body.len()];
    let progress = decompressor.decompress(&compressed, &mut output)?;
    assert!(progress.finished);
    assert_eq!(output, body);
}
# Ok::<(), Box<dyn core::error::Error>>(())
```

`finished` after `Flush::Finish` means the trailer has been written: gzip's CRC-32 and size, or zlib's Adler-32. A body whose length is known in advance can be compressed with the smallest window that holds it, as nginx does; see [Pooling](#pooling).

## Events

Server-sent events and streamed JSON need each event delivered when it is written, not when the compressor has enough to fill a block. `Flush::Sync` after each event ends the block and aligns it to a byte, so the client can decompress everything up to it; the stream keeps its context, so later events still refer back to earlier ones. A stream always writes the flush's `00 00 ff ff`, which the client's decompressor needs to finish the block. With `bound` of the event's size as room, one call does it.

```rust
use base_deflate::{Compressor, CompressorOptions, Decompressor, DecompressorOptions, Flush, Format};

let mut compressor = Compressor::new(CompressorOptions { format: Format::Gzip, ..CompressorOptions::default() })?;
let mut decompressor = Decompressor::new(DecompressorOptions { format: Format::Gzip, ..DecompressorOptions::default() })?;

for index in 0..5 {
    let event = format!("event: tick\ndata: {{\"index\":{index}}}\n\n");
    let mut piece = vec![0; compressor.bound(event.len())];
    let progress = compressor.compress(event.as_bytes(), &mut piece, Flush::Sync)?;
    assert!(progress.finished);
    piece.truncate(progress.written_size);
    assert!(piece.ends_with(&[0x00, 0x00, 0xff, 0xff]));

    // The client sees the whole event from this piece alone.
    let mut received = vec![0; 256];
    let progress = decompressor.decompress(&piece, &mut received)?;
    assert_eq!(&received[..progress.written_size], event.as_bytes());
}
# Ok::<(), Box<dyn core::error::Error>>(())
```

Each flush costs five bytes and ends a block, so flushing much more often than events arrive compresses worse; a caller with events arriving faster than it sends can flush once per batch instead.

## Request bodies

A server that accepts compressed request bodies must bound what they decompress to, since a few kilobytes of DEFLATE can decompress to gigabytes. `size_limit` makes `decompress` return `DecompressError::SizeLimit` before its output passes the limit; it writes nothing beyond it, so a body's buffer never grows past the limit either. A server maps it to 413.

A ratio limit, which Apache offers as `DeflateInflateRatioLimit` (200 by default), catches a bomb earlier than a size limit large enough for honest uploads. It compares `total_written_size` with `total_read_size` after each call; the example allows any ratio for the first megabyte, since short bodies of repetitive data honestly compress far better than 200 to 1.

The output goes straight into the body's chunk storage: in base-http, `spare_up_to` room on the `BufferList` the request's reader is given, then `filled` with `written_size`. A gzip body may be several members, one after another (RFC 1952 §2.2), and a gzip decompressor reads each as it comes; once the body ends, `finished` says whether its last stream ended, so a truncated body is an error rather than a short one. Bytes after the end of a zlib or raw stream, or after a gzip member that are not another member, return `DecompressError::InvalidData`.

**Members and trailing data,** as the coordinator decided: `finished` is reported at the end of each gzip member, and that call reads nothing after it. Given more input, a gzip decompressor reads it as the next member when it starts with `0x1f`, gzip's first magic byte. Any other bytes after the end, in any format, return `InvalidData { reason: "trailing data after the end of the stream" }` without being read. So a body is complete when its input has run out and the last call said `finished`, which is what the loop below checks. A caller that reads every member, as RFC 1952 and `gzip -d` do, keeps feeding input, as the loop does. One that ignores whatever follows the first member, as Chromium does and zlib-ng's `inflate` leaves to its caller, stops at the first `finished` instead.

```rust
use base_deflate::{
    Compressor, CompressorOptions, DecompressError, Decompressor, DecompressorOptions, Flush,
    Format,
};

#[derive(Debug, PartialEq)]
enum BodyError {
    Decompress(DecompressError),
    Ratio,
    Truncated,
}

const RATIO_LIMIT: u64 = 200;
const RATIO_FREE_SIZE: u64 = 1 << 20;
const READ_SIZE: usize = 16 * 1024;

fn decompress_body(pieces: &[&[u8]], size_limit: u64) -> Result<Vec<u8>, BodyError> {
    let mut decompressor = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        size_limit: Some(size_limit),
        ..DecompressorOptions::default()
    })
    .unwrap();
    let mut output = Vec::new();
    let mut finished = false;
    // An empty piece at the end lets the decompressor write what it holds after the last input.
    for piece in pieces.iter().copied().chain([&[][..]]) {
        let mut input = piece;
        loop {
            // `spare_up_to(READ_SIZE)` in base-http.
            let start = output.len();
            output.resize(start + READ_SIZE, 0);
            let progress = decompressor
                .decompress(input, &mut output[start..])
                .map_err(BodyError::Decompress)?;
            output.truncate(start + progress.written_size); // `filled`
            input = &input[progress.read_size..];
            finished = progress.finished;

            let written = decompressor.total_written_size();
            if written > RATIO_FREE_SIZE && written > RATIO_LIMIT * decompressor.total_read_size() {
                return Err(BodyError::Ratio);
            }
            if input.is_empty() && progress.written_size < READ_SIZE {
                break;
            }
        }
    }
    if finished { Ok(output) } else { Err(BodyError::Truncated) }
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut compressor = Compressor::new(CompressorOptions { format: Format::Gzip, ..CompressorOptions::default() }).unwrap();
    let mut output = vec![0; compressor.bound(data.len())];
    let progress = compressor.compress(data, &mut output, Flush::Finish).unwrap();
    output.truncate(progress.written_size);
    output
}

// Two members, split anywhere.
let mut body = gzip(b"first member, ");
body.extend(gzip(b"second member"));
for split in 0..=body.len() {
    let (a, b) = body.split_at(split);
    assert_eq!(decompress_body(&[a, b], 1 << 20).unwrap(), b"first member, second member");
}

// Truncated, and followed by garbage.
assert_eq!(decompress_body(&[&body[..body.len() - 1]], 1 << 20), Err(BodyError::Truncated));
let mut garbage = body.clone();
garbage.extend_from_slice(b"garbage");
assert!(matches!(decompress_body(&[&garbage], 1 << 20), Err(BodyError::Decompress(DecompressError::InvalidData { .. }))));

// A bomb: 64 MiB of zeros in about 64 KiB, stopped by the ratio at once, and by the size limit
// when the ratio would allow it.
let bomb = gzip(&vec![0; 64 << 20]);
assert_eq!(decompress_body(&[&bomb], 1 << 30), Err(BodyError::Ratio));
let exact = gzip(&vec![7; 1 << 20]);
assert_eq!(decompress_body(&[&exact], 1 << 20).unwrap().len(), 1 << 20);
assert_eq!(decompress_body(&[&exact], (1 << 20) - 1), Err(BodyError::Decompress(DecompressError::SizeLimit)));
```

## `Content-Encoding: deflate`

RFC 9110 §8.4.1.2 defines `deflate` as the zlib format, but some servers have sent raw DEFLATE under that name, and clients accept both:

- **Chromium** (`net/filter/gzip_source_stream.cc`) decompresses `deflate` as zlib and, if the first bytes fail, starts again as raw. After a gzip member it ignores everything else.
- **Firefox** (`nsHTTPCompressConv`) also retries a `deflate` body as raw when it is not zlib.
- **curl** (`lib/content_encoding.c`) decompresses `deflate` with `inflateInit`, as zlib, and on a data error before any output resets to raw, tolerating four unknown bytes after it. For `gzip` it uses `windowBits` 15 + 32, which accepts gzip or zlib, and it refuses a second gzip member.

`Format::detect_deflate_body` chooses the format from the first two bytes, as the coordinator decided, rather than as a decompress-only format: `Zlib` when they are a zlib header without a preset dictionary (method 8, window at most 32 KiB, the two bytes a multiple of 31, RFC 1950 §2.2), and `Raw` otherwise. A pure function means no engine mode, no format a compressor would have to refuse, and no input held inside the decompressor. The caller makes the decompressor once two bytes have arrived, holding a first byte that arrives alone, and nothing is decompressed twice.

```rust
use base_deflate::{Compressor, CompressorOptions, Decompressor, DecompressorOptions, Flush, Format};

/// Decompresses a `deflate` body arriving in `chunks` into `output`, returning its size.
fn read_deflate_body(chunks: &[&[u8]], output: &mut [u8]) -> Result<usize, Box<dyn core::error::Error>> {
    let mut decompressor = None;
    // A first byte that arrived alone, until the second does.
    let mut first = None;
    let mut written_size = 0;
    let mut finished = false;
    for &chunk in chunks {
        let decompressor = match &mut decompressor {
            Some(decompressor) => decompressor,
            None => {
                let prefix = match (first, chunk) {
                    (Some(a), [b, ..]) => [a, *b],
                    (None, [a, b, ..]) => [*a, *b],
                    (None, [a]) => {
                        first = Some(*a);
                        continue;
                    }
                    (_, []) => continue,
                };
                let format = Format::detect_deflate_body(prefix);
                let decompressor: &mut Decompressor = decompressor.insert(Decompressor::new(DecompressorOptions { format, ..DecompressorOptions::default() })?);
                if let Some(a) = first.take() {
                    written_size += decompressor.decompress(&[a], &mut output[written_size..])?.written_size;
                }
                decompressor
            }
        };
        let progress = decompressor.decompress(chunk, &mut output[written_size..])?;
        assert_eq!(progress.read_size, chunk.len(), "the output has room for the body");
        written_size += progress.written_size;
        finished = progress.finished;
    }
    if !finished {
        return Err("the body ended before its stream".into());
    }
    Ok(written_size)
}

let body = b"deflate, either way, deflate";
for format in [Format::Zlib, Format::Raw] {
    let mut compressor = Compressor::new(CompressorOptions { format, ..CompressorOptions::default() })?;
    let mut compressed = vec![0; compressor.bound(body.len())];
    let size = compressor.compress(body, &mut compressed, Flush::Finish)?.written_size;

    // The first byte alone, then the rest.
    let mut output = [0; 64];
    let written_size = read_deflate_body(&[&compressed[..1], &compressed[1..size]], &mut output)?;
    assert_eq!(&output[..written_size], body);
}
# Ok::<(), Box<dyn core::error::Error>>(())
```

**When a raw body starts with a zlib header.** The choice is certain for raw streams from zlib and compressors like it: a raw stream whose first byte passes the test begins with a stored block whose padding bits are not all zero, which they never write. RFC 1951 lets padding be anything, though, so another compressor's raw stream can start with a zlib header (about one stored block in 31 with non-zero padding and a window nibble of 7 or less, and the dictionary bit clear). `detect_deflate_body` then says `Zlib`, and decompressing fails: the zlib decompressor reads the raw stream's third byte onwards as DEFLATE, and in practice fails before writing anything, as `a_raw_body_can_start_with_a_zlib_header` in `tests/http.rs` shows. Clients resolve it by retrying:

- **Chromium** (`GzipSourceStream`, `STATE_SNIFFING_DEFLATE_HEADER`) decompresses as zlib and, on any error before the first output, within the first 1000 bytes, inserts the zlib header `78 01` ahead of the body and replays it, so the body is read as raw. A header that asks for a dictionary is such an error too, which is why `detect_deflate_body` doesn't take one as zlib.
- **Firefox** (`nsHTTPCompressConv`) decompresses as zlib and, on `Z_DATA_ERROR`, inserts a header and replays the current chunk, once.
- **curl** (`inflate_stream` in `lib/content_encoding.c`) decompresses as zlib and, on `Z_DATA_ERROR` before any output, restarts with `inflateReset2(z, -MAX_WBITS)` as raw.

A client that wants that tolerance keeps the body's bytes until its first output, and on `DecompressError::InvalidData` before any output starts again with `Format::Raw`. base-deflate leaves that to the caller, since it means holding input, and the case doesn't arise for compressors in use. A server should send zlib, which `Format::Zlib` writes.

base-deflate doesn't offer zlib's `windowBits + 32`, gzip or zlib detected from the header: a `gzip` body is gzip, and a client that wants curl's tolerance can look for gzip's `1f 8b` itself and choose the format. Few servers send `deflate` at all; browsers and curl ask for `gzip, deflate` and most servers answer with gzip.

## Assets

Precompressed assets and small cached responses are compressed once, whole, and sent many times. A `MessageCompressor` with `MessageEnd::Finish` does that in one call: each call writes a complete gzip or zlib stream, header, trailer and all, from fresh state, into room of `bound` size. A build step compresses at level 9; a cache of dynamic responses may prefer a lower level.

```rust
use base_deflate::{
    CompressorOptions, Decompressor, DecompressorOptions, Format, MessageCompressor, MessageEnd,
    Messages,
};

let messages = Messages { end: MessageEnd::Finish, context_takeover: false };
for format in [Format::Gzip, Format::Zlib] {
    let mut compressor = MessageCompressor::new(CompressorOptions { format, level: 9, ..CompressorOptions::default() }, messages)?;
    for asset in [&b"body { color: black; } body { color: black; }"[..], b"<!doctype html><title>t</title>"] {
        let mut compressed = vec![0; compressor.bound(asset.len())];
        let size = compressor.compress_message([asset], &mut compressed)?;
        compressed.truncate(size);

        // Any decompressor reads it as a complete stream.
        let mut decompressor = Decompressor::new(DecompressorOptions { format, ..DecompressorOptions::default() })?;
        let mut output = vec![0; asset.len()];
        let progress = decompressor.decompress(&compressed, &mut output)?;
        assert!(progress.finished && progress.read_size == size);
        assert_eq!(output, asset);
    }
}
# Ok::<(), Box<dyn core::error::Error>>(())
```

The same call, in the zlib format, is what TLS certificate compression (RFC 8879) needs, so a rustls `CertCompressor` and `CertDecompressor` can be built on it later: the decompressor's `size_limit` is the certificate's declared uncompressed length.

## Pooling

A compressor's memory is one allocation, made by `new`:

- the state, about 3.4 KiB;
- the window, twice `1 << window_bits` bytes, and the chain of previous matches, as much again;
- the hash table, two bytes per entry, `1 << min(memory_level + 7, 16)` entries unless `hash_bits` says otherwise;
- the literal and pending buffers, seven times `1 << (memory_level + 6)` bytes.

| window bits, memory level, hash bits | compressor | decompressor | notes |
|---|---|---|---|
| 15, 8, 15 (zlib's defaults) | 307 KiB | 46 KiB | nginx's and zlib's default sizes |
| 15, 9, 16 | 483 KiB | 46 KiB | Apache's default `DeflateMemLevel` 9 |
| 15, 5, 16 | 273 KiB | 46 KiB | |
| 15, 5, 14 | 177 KiB | 46 KiB | |
| 12, 5, 14 | 65 KiB | 18 KiB | the WebSocket default |
| 12, 5, 12 | 41 KiB | 18 KiB | |

The WebSocket rows were measured; the others follow from the layout, and the tests check `allocation_size` against it. The level changes no memory, only time: zlib's default, 6, is the usual choice for dynamic responses, nginx defaults to 1, and Apache to zlib's default.

A server that compresses many responses keeps compressors in a pool rather than allocating one per response. `reset` starts a new stream with the same options: it clears the hash table and the stream's counters and keeps the allocation; it took 0.17 µs with a 14-bit table. `reset_with` starts one with new options, as long as they fit the allocation: a window, memory level and hash table no larger than it was made for, with any format, level or strategy, and for the message types any `Messages`. A pool therefore needs only to make its compressors with the largest options it will use, and can then shrink a compressor's window for a response whose length is known and small, as nginx does, which makes it faster to reset without making it smaller. Compressors are `Send` and `Sync`, so a pool can be shared between threads; it is base-http's to write, a few lines over a `Vec` or a lock-free stack.

```rust
use base_deflate::{Compressor, CompressorOptions, Flush, Format, OptionsError};

let largest = CompressorOptions { format: Format::Gzip, ..CompressorOptions::default() };
let mut pool: Vec<Compressor> = (0..4).map(|_| Compressor::new(largest)).collect::<Result<_, _>>()?;

let mut compressor = pool.pop().unwrap();
let size = compressor.allocation_size();
// A 2 KiB response with a known length: an 11-bit window holds all of it.
compressor.reset_with(CompressorOptions { window_bits: 11, level: 4, ..largest })?;
assert_eq!(compressor.allocation_size(), size);
let mut output = vec![0; compressor.bound(2048)];
assert!(compressor.compress(&[b'a'; 2048], &mut output, Flush::Finish)?.finished);
// Back to the pool, ready for the next response.
compressor.reset_with(largest)?;
pool.push(compressor);

// Options larger than the allocation are refused, and the compressor is unchanged.
let mut small = Compressor::new(CompressorOptions { window_bits: 12, ..largest })?;
assert_eq!(small.reset_with(largest), Err(OptionsError::Allocation));
# Ok::<(), Box<dyn core::error::Error>>(())
```

Decompressors pool the same way, with `reset_with` taking any format, size limit or window up to the allocation's.

## Small bodies

Compression has a fixed cost: the gzip header and trailer are 18 bytes, the zlib ones 6, and the last block's header and end about one byte more. A body of a few dozen bytes therefore grows; in measurements for WebSocket, 16 bytes of JSON grew by 110% and 125 bytes by 144%, while 1 KiB shrank by half. Compressing a small body also costs a reset and the compression itself for little saving on the wire, where a packet carries 1.4 KiB anyway.

base-deflate doesn't impose a threshold, because the right one depends on the content and the connection, and leaves it to base-http, which knows both. What it offers for the decision is `bound`, the worst case for a body of a given size, and the totals after a call, which a caller that has the whole body can compare with the body's size to send whichever is smaller. For reference, nginx's `gzip_min_length` is 20 bytes by default, and many CDNs and frameworks skip bodies under about 1 KiB.

## Representations

Nothing in the interface stands in the way of base-http's handling of the representation:

- **`Accept-Encoding`** chooses between `gzip`, `deflate` and none; each is a `Format`, and the choice is made before a compressor is taken from the pool.
- **ETags** of compressed representations need compression to be repeatable: base-deflate writes the same output for the same input and options on every platform and every SIMD path, with a gzip header that has no time and the operating system "unknown", so a precompressed asset's ETag holds.
- **Ranges** of a compressed representation are ranges of its compressed bytes; an asset compressed in one call knows its compressed size, and a streamed body is not ranged.
- **BREACH**: compressing secrets alongside attacker-chosen text in one response can leak the secrets through the size; deciding which responses to compress is base-http's or the application's.
