# Sizing

A compressor's and a decompressor's memory is one allocation each, made by `new` and sized from the options. zlib-rs 0.6.10 sized two of its buffers from constants instead: its hash table always had 65,536 entries and its decompressor's window always 32 KiB, whatever the options asked for. base-deflate sizes both from the options, as zlib does, which is most of the difference between 207.8 KiB and 83.8 KiB for a WebSocket connection's compressor and decompressor.

## Compressor

| part | size |
|---|---|
| state | about 3.4 KiB |
| window | `2 << window_bits` bytes |
| chain of previous positions | `2 << window_bits` bytes |
| hash table | `2 << hash_bits` bytes |
| pending buffer | `4 << (memory_level + 6)` bytes |
| symbol buffer | `3 << (memory_level + 6)` bytes |

Each part starts on a 64-byte boundary. `hash_bits` is `min(memory_level + 7, 16)` unless the options give it, as zlib's `hash_bits = memLevel + 7` with zlib-ng's 16-bit cap, so the memory level again sizes the table as it does in zlib.

| window bits, memory level, hash bits | compressor |
|---|---|
| 15, 9, 16 | 483 KiB |
| 15, 8, 15 (the defaults) | 307 KiB |
| 15, 8, 16 (zlib-rs 0.6.10 at the defaults) | 371 KiB |
| 15, 5, 16 | 273 KiB |
| 15, 5, 14 | 177 KiB |
| 12, 5, 14 (WebSocket) | 65 KiB |
| 12, 5, 12 | 41 KiB |

### The defaults

`CompressorOptions::default()` uses zlib's sizes: window 15, memory level 8, and a 15-bit hash table from `min(memory_level + 7, 16)`. That's 307 KiB per compressor. `DecompressorOptions::default()` has window 15, which is 46.4 KiB.

The user decided on 2026-12-30 to keep these for 0.1.0. The reasons:

- **zlib compatibility.** They are what zlib's users and other implementations expect.
- **Ratio.** A 15-bit window gives the best ratio for HTTP bodies and files, where a compressor is short-lived or pooled.

Callers bound by memory, such as WebSocket servers with thousands of long-lived contexts, pass their own options: base-http's WebSocket design plans a 12-bit window and memory level 5, and the 14-bit table measured below suits that window. The decompressor's window stays 15 in any case: gzip needs it, and a smaller default would refuse ordinary zlib streams.

Measured on HTTP JSON and HTML documents and on chat-sized messages:

- **A 12-bit window:** output was 13–30% larger.
- **At a 15-bit window:** the memory level and the table's size changed the output by at most 0.3%. Smaller tables cost instructions, not ratio.

### The hash table

The table's size is a power of two from 8 to 16 bits. The hash function, the insertion of strings and the match search need it on every byte they process, so a size read from the state on each use would cost about 3–5% more instructions than zlib-rs's constant. Instead, the compression functions take the size as a constant parameter and are compiled once for each size from 12 to 16 bits, and once with the size read at run time, for 8 to 11 bits, which are rare and small enough that the cost doesn't matter. Each call to the engine chooses the instance from the table's size once, by a `match` in `deflate::algorithm::dispatch`. Each instance adds about 15 KB of code, about 74 KB for the five.

The table is a `WeakHead`: a pointer and the table's bits. An instance compiled for `B` bits asks for the table through `as_mut_slice_for::<B>()`, which asserts that the table has `B` bits, so an instance can never index a table smaller than it was compiled for; the run-time instance, `B = 0`, takes the table's own bits. The assertion costs a comparison per access in the instances and is [optimisation 4](interface.md#optimisations), hoisting it.

Measured against zlib-rs's fixed 16-bit table (memory level 5, context takeover, the worst of JSON and binary at 16 and 64 KiB; the ratio changed by at most 0.1% in every case):

| hash bits | 12 | 13 | 14 | 15 | 16 |
|---|---|---|---|---|---|
| compressor memory, window 12 | 41 KiB | 49 KiB | 65 KiB | 97 KiB | 161 KiB |
| compressor memory, window 15 | 153 KiB | 161 KiB | 177 KiB | 209 KiB | 273 KiB |

With 12-bit windows, a 14-bit table is the smallest whose instruction count is within 1% of the 16-bit table's, and saves 96 KiB per compressor; with 15-bit windows, every smaller table costs instructions, 15 bits +1.8% to 3.9% to save 64 KiB. These are measurements of time against memory for WebSocket messages; HTTP's choice is base-http's ([HTTP](http.md#pooling)).

## Decompressor

| part | size |
|---|---|
| state | about 14 KiB, most of it the Huffman tables |
| window | `1 << window_bits` bytes, plus 64 bytes of padding for SIMD reads |

The window has `1 << window_bits` bytes in every format, where zlib-rs allocated 32 KiB. A stream that refers further back than the window is refused with `DecompressError::InvalidData` ("invalid distance too far back") unless the match lies within output the same call has written: as in zlib and zlib-ng, a call copies from its own output as well as the window, so whether such a stream is refused depends on the sizes of the caller's output slices. A stream that keeps to its window always decodes, whatever the slices. A zlib stream whose header asks for a larger window is refused with "invalid window size". A gzip header doesn't say its window, and gzip compressors use 32 KiB, so a gzip decompressor needs `window_bits` 15. `window_bits` 8 runs as 9, because zlib before 1.2.9 compressed a raw stream asked for 8 bits with 9, so a WebSocket peer that negotiated 8 bits may send distances up to 512; later versions refuse a raw window of 8 bits.

| window bits | decompressor |
|---|---|
| 15 | 46.4 KiB |
| 12 | 18.4 KiB |
| 9 | about 15 KiB |

A smaller window also makes decompression with fresh state per message 8–26% faster and its initialisation 67% faster, measured on WebSocket messages; with context takeover, it executes the same instructions as zlib-rs's.

The edge check sends hand-built streams to every window from 8 to 15 bits: matches at exactly the window's distance must decode, including through 7-byte output slices and within one message, and a distance one beyond, or a match reaching before a reset, must be refused. It fails, as it should, when the decompressor's window is one bit too small.

## How these were measured

The WebSocket figures come from a benchmark of permessage-deflate backends on 2026-12-29: bytes allocated per connection with 10,000 connections in one process, where resident memory was within 4 KiB of it, and instruction counts as the primary measure of time, which agreed between runs to 0.02%. The other compressor sizes follow from the table above; the tests check `allocation_size` against it.
