# `base-deflate`

Safe, streaming DEFLATE compression and decompression, raw or in the zlib or gzip format, for HTTP bodies and WebSocket messages. It is a fork of [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) 0.6.10, keeping its engine, which follows zlib-ng and uses SIMD where the CPU has it, behind a slice-based interface that callers use without `unsafe`, and with buffers sized from their options, so that a WebSocket connection's compressor and decompressor need 83.8 KiB rather than 207.8 KiB.

## Usage

```sh
cargo add base-deflate
```

The interface is experimental. A `Compressor` compresses as much input as its output has room for, and says how much of each it used; `Flush::Finish` ends the stream. A `Decompressor` does the reverse:

```rust
use base_deflate::{Compressor, CompressorOptions, Decompressor, DecompressorOptions, Flush, Format};

let input = b"Hello, hello, hello, hello!";

let mut compressor = Compressor::new(CompressorOptions {
    format: Format::Gzip,
    ..CompressorOptions::default()
})?;
let mut compressed = vec![0; compressor.bound(input.len())];
let progress = compressor.compress(input, &mut compressed, Flush::Finish)?;
assert!(progress.finished);
compressed.truncate(progress.written_size);

let mut decompressor = Decompressor::new(DecompressorOptions {
    format: Format::Gzip,
    ..DecompressorOptions::default()
})?;
let mut output = [0; 64];
let progress = decompressor.decompress(&compressed, &mut output)?;
assert!(progress.finished);
assert_eq!(&output[..progress.written_size], input);
# Ok::<(), Box<dyn core::error::Error>>(())
```

- `compress` and `decompress` take any amount of input and output; a call that fills its output returns, and the next call resumes, so a caller compresses straight into the storage it sends from and stops when the connection can take no more. Their `_uninit` variants write into `&mut [MaybeUninit<u8>]`.
- The options choose the format, level, window, memory level, hash table size and strategy, with zlib's meanings; `new` checks them and makes the one allocation, and no later call allocates. `reset` starts a new stream in the same allocation.
- `bound` gives the most a stream's compressed output can be, for output that one call always fits.

The [interface design](design/interface.md) describes the stream interface and the message one for WebSocket; [HTTP](design/http.md) shows response and request bodies, events, `Content-Encoding: deflate`, precompressed assets and pooling; [sizing](design/sizing.md) gives the memory each option takes; [upstream](design/upstream.md) says what changed from zlib-rs and how its later changes are brought in; and [removed features](design/removed.md) lists what zlib's C interface had that this crate doesn't.

## Licence

The package is under `MIT AND Zlib`. The code from zlib-rs, which is the engine (`src/deflate*`, `src/inflate*`, `src/adler32*`, `src/crc32*` and their supporting files), its test data and the tests ported from it, is under the zlib License, in [license-zlib.md](license-zlib.md), as is any file that mixes it with new code. The rest, the interface, the message layer, the design documents and the tests and fuzz targets written for base-deflate, is under the MIT License, in [license.md](license.md). Each file's header names its licence, and [upstream](design/upstream.md#licences) lists the files.

## Releases

<!-- bake-readme:releases:start -->

See [releases.md](releases.md) for the full release history.

<!-- bake-readme:releases:end -->

## See Also

- [base-deflate](https://github.com/base-rs/base-deflate) — Safe, streaming DEFLATE, zlib and gzip compression, derived from zlib-rs, with buffers sized from their options <!-- bake-readme:package -->
