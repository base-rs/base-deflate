# Removed features

base-deflate keeps zlib-rs's compression and decompression and drops what only zlib's C interface needs, or what no caller of a safe Rust interface uses. Each removal makes the code smaller to audit and the interface harder to misuse; any of them can come back as a safe method if a caller needs it.

| zlib feature | why it's gone | instead |
|---|---|---|
| `z_stream`, `deflateInit2`, `inflateInit2`, `deflateEnd`, `inflateEnd` and the rest of the C functions | the interface is safe Rust | `Compressor` and `Decompressor`, with `new` and `Drop` |
| `libz-rs-sys` and `libz-rs-sys-cdylib` | a C library is zlib-rs's purpose, not this crate's | zlib-rs itself |
| custom allocators (`zalloc`, `zfree`, `c-allocator`) | they exist for C callers; the allocation's failure paths can't be tested or recovered from safely | the global allocator, which aborts on failure as the rest of Rust does |
| `msg`, error codes | a pointer to a C string and integers | error types with the reason in them |
| `compress`, `compress2`, `uncompress`, `compressBound` | one-shot C helpers | `compress` with `Flush::Finish` and `bound`, or message mode |
| gzip header fields (`gz_header`, `deflateSetHeader`, `inflateGetHeader`) | HTTP and files don't need the name, comment, time, extra field or header CRC | a minimal header, with no time and the operating system "unknown", so output is the same everywhere; the decompressor checks and skips any header |
| `gzopen`, `gzread` and the rest of `gz*` | file I/O, which zlib-rs doesn't provide either | the caller's I/O |
| `inflateBack` | a callback interface for C | `decompress` |
| `deflateParams` | changes level and strategy mid-stream, flushing as it does | `reset_with` between streams |
| `deflatePrime`, `inflatePrime` | insert bits, for appending to streams made elsewhere | none |
| `deflateTune` | sets match parameters directly | the level |
| `deflateCopy`, `inflateCopy` | copy a stream's state | none; a caller makes a new stream |
| `inflateSync`, `inflateSyncPoint` | search damaged data for a full flush point | none |
| `inflateMark`, `inflateUndermine`, `inflateValidate`, `inflateCodesUsed`, `deflatePending`, `deflateResetKeep` | introspection and testing hooks | `total_read_size` and `total_written_size` |
| `deflateGetDictionary`, `inflateGetDictionary` | read the dictionary back | the caller keeps its dictionary |
| `data_type` | a guess at whether the input is text, which zlib's own documentation calls unreliable | none |
| `adler32`, `crc32` and their `combine` functions as public functions | checksums are a different crate's concern | the `crc32fast` or `adler2` crates |
| `zlibCompileFlags`, `zlibVersion` | C build introspection | the crate's version |

The features `__internal-api`, `__internal-fuzz`, `__internal-fuzz-disable-checksum` and `__internal-test` went with them: the fuzz targets disable checksum checks through `cfg(fuzzing)`, which cargo-fuzz sets, and unit tests use `cfg(test)`.
