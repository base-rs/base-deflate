# Tests

The integration tests are zlib-rs's `test-libz-rs-sys` suite, ported from zlib's C interface to `Compressor` and `Decompressor`. Where upstream ran a block of C calls against both zlib-rs and zlib-ng and compared the results (`assert_eq_rs_ng!`), the port runs the same steps through base-deflate and through zlib-ng and compares them. zlib-ng is libz-sys built from its bundled zlib-ng 2.3.3 in zlib-compatible mode, a dev-dependency only.

| File | Tests | What |
|---|---|---|
| `tests/deflate.rs` | 55 | Compression, compared with zlib-ng byte for byte. |
| `tests/inflate.rs` | 95 | Decompression, compared with zlib-ng call by call. |
| `tests/end_to_end.rs` | 3 | Every option, with zlib-ng on either side. |
| `tests/zlib_ng_cve.rs` | 3 | zlib-ng's regression inputs. |
| `tests/deflate_paths.rs` | 9 | Added for coverage: compression paths the port leaves out, compared with zlib-ng. |
| `tests/inflate_paths.rs` | 6 | Added for coverage: decompression paths the port leaves out, on hand-built streams, compared with zlib-ng. |
| `tests/messages.rs` | 27 | Added: the message layer, for WebSocket's and RFC 8879's framings, at every fragment and output split, with size limits, compared with zlib-ng. |
| `tests/splits.rs` | 5 | Added: the decompressors give the same result at every split of their input and output room, empty rooms included, as reading the input whole, for valid and invalid input and under size limits. See [splits](interface.md#splits). |
| `tests/http.rs` | 3 | Added: `Content-Encoding: deflate`, `Format::detect_deflate_body` against zlib decompressors. |
| `tests/interface.rs` | 7 | Added: the interface's own behaviour, errors, `Debug`, options and the calls' edge cases. |
| `tests/support/mod.rs` | | zlib-ng behind a safe interface shaped like base-deflate's, and the shared helpers. |
| `tests/smoke.rs` | 4 | Kept: single calls into `bound` with each hash table size, one-byte sync-flush output, and gzip members followed by garbage, which the port doesn't cover. |

Of upstream's 244 tests, 158 are ported and 86 are left out:

| Upstream file | Tests | Ported | Left out |
|---|---|---|---|
| `deflate.rs` | 63 | 45 | 18 |
| `inflate.rs` | 107 | 89 | 18 |
| `lib.rs` | 59 | 11 | 48 |
| `stable.rs` | 11 | 9 | 2 |
| `end_to_end.rs` | 1 | 1 | 0 |
| `zlib_ng_cve.rs` | 3 | 3 | 0 |

`gz.rs` and `infback.rs` are not ported: base-deflate has no gzip file functions and no `inflateBack`.

## Comparing with zlib-ng

- **Hash table.** zlib-ng's hash table always has `1 << 16` entries; base-deflate's defaults to `min(memory_level + 7, 16)` bits, fewer for every memory level below 9, the default 8 included. Byte-for-byte comparisons run with `hash_bits: Some(16)` (`support::ng_hash`); with the default hash table, the output is checked by round trip through both decompressors instead.
- **gzip header.** base-deflate writes operating system 255, "unknown", and no time; zlib-ng writes the system it was built for. Comparisons patch byte 9 of zlib-ng's header to 255 (`support::patch_gzip_header`); expected bytes copied from upstream are patched the same way.
- **Window bits 8.** base-deflate runs 8 as 9 in both directions, as its options say. zlib-ng's compressor does the same with a zlib header, but its decompressor keeps 8 and then rejects the 9-bit window its own compressor wrote ("invalid window size"). `NgDecompressor::new` gives zlib-ng 9 for 8, so that both are configured alike. infcover's raw cases with a 256-byte window (`-8`) therefore run with 512 bytes in both.
- **`bound`** is compared with zlib-ng's `deflateBound` plus 5, as `design/interface.md` describes it.
- **End of the stream.** zlib-ng ignores input after the end; base-deflate reads it as the next gzip member, or else returns `InvalidData`. The comparison loops stop at the end, and `done_state_returns_stream_end` checks base-deflate's own behaviour.
- **Where zlib-ng doesn't run.** Miri can't call C, and on big-endian aarch64 zlib-ng is wrong ([below](#big-endian-aarch64)). There, as upstream's macro did under Miri, `same_compression` and `same_decompression` run only base-deflate (`support::ZLIB_NG_RUNS`), and the tests that call zlib-ng directly are ignored.

## Differences found

**`bound` for memory levels below 8.** The engine (`src/deflate.rs`, `bound`) takes stock zlib's conservative path when `lit_bufsize < 1 << 14`, that is for memory levels below 8, as well as for windows other than 15 bits. zlib-ng 2.3.3 and upstream zlib-rs take it only for the window: their other condition, `HASH_BITS < 15`, is never true with a fixed 16-bit table. Their tighter bound is too small there: blocks hold `lit_bufsize` symbols, so a smaller memory level means more block headers, and 1 MiB of random bytes at memory level 7 and level 6 compresses to 313 bytes more than zlib-ng's bound, at memory level 1 to 40,948 more. So for a 15-bit window and memory levels 1 to 7, `bound` is larger than zlib-ng's plus 5 above level 0, and at level 0 is stock zlib's stored-block bound, which is smaller than zlib-ng's for some strategies:

```rust
# use base_deflate::{Compressor, CompressorOptions, Format, Strategy};
let options = CompressorOptions { format: Format::Raw, level: 2, memory_level: 5, ..Default::default() };
assert_eq!(Compressor::new(options).unwrap().bound(1), 13); // zlib-ng's deflateBound plus 5 is 11.

let options = CompressorOptions { level: 0, memory_level: 5, strategy: Strategy::HuffmanOnly, ..Default::default() };
# #[cfg(target_pointer_width = "64")]
assert_eq!(Compressor::new(options).unwrap().bound(4294967289), 4464836616); // zlib-ng's plus 5 is 4831838215.
```

**Flushes that fill the output.** When a flush call returns with no room left, zlib-ng can't tell whether the flush is done, and on the next call writes another empty stored block (or, for a partial flush, another empty fixed block); `Compressor` knows, says `finished`, and writes nothing more. So flushes into small output are compared with zlib-ng given all the room it needs, where the output doesn't depend on the room (`flushes_into_small_output_match_zlib_ng`).

**Distances beyond a small window.** base-deflate refuses a distance longer than the window wherever it comes, as RFC 1951 §3.2 requires (see [window](interface.md#window)); zlib-ng, like zlib without `INFLATE_STRICT`, refuses it only when the bytes it refers to are no longer in the call's output. So with a window under 32 KiB, zlib-ng may read further into such a stream, or all of it. `gzip_inflate_rejects_distance_beyond_configured_window` (`inflate.rs`) checks that both refuse a stream compressed with a 32 KiB window when given 9 bits, base-deflate first, and that zlib-ng's output begins with base-deflate's; the `decompress` fuzz target compares the two up to such a distance.

**`total_in` at `Z_NEED_DICT`.** zlib-ng returns `Z_NEED_DICT` before it counts the zlib header in `total_in`; `Decompressor::total_read_size` counts the 6 bytes it read.

**A lower-ranked flush with nothing to do finishes.** After a flush, a flush of lower rank with no input (block, then partial, then sync, then full) has nothing to write: zlib-ng returns `Z_BUF_ERROR`, which zlib's callers read as done. `Compressor` once reported such a call as not finished however often it was repeated, so a caller looping until `finished` never stopped; it now finishes it having written nothing, and `lower_ranked_flush_after_a_flush_finishes` (`deflate_paths.rs`) checks every pair against zlib-ng.

`deflate_bound_correct` compares with zlib-ng's plus 5 where they agree and checks `bound` is not smaller above level 0 elsewhere; `deflate_bound_correct_memory_level_8_or_9` runs it with only the levels where they agree; `bound_holds_for_incompressible_input` compresses random bytes in one call into output of exactly `bound` for every format, level, window, memory level and strategy.

## What replaced the C interface's checks

- Invalid `deflateInit2_` and `inflateInit2_` arguments that the options can express are `OptionsError` checks: `invalid_options` in `deflate.rs` (level, memory level, hash bits, window bits for each format, and window bits 8 outside zlib, which zlib-ng refuses too) and `invalid_config`, `invalid_window_bits` and `bad_window_size` in `inflate.rs`. Window bits 0, zlib's "the window in the header", is `OptionsError::WindowBits`.
- `deflateSetDictionary` returning `Z_STREAM_ERROR` is `CompressError::Dictionary`: after the first call in the zlib format, and always in gzip (`set_dictionary_errors`).
- A `Z_FINISH`-then-more misuse is `CompressError::Finished` (`finished_stream`).
- `Z_DATA_ERROR` and `Z_NEED_DICT` are `DecompressError::InvalidData` with zlib's message as its `reason`, compared with zlib-ng's `msg`, and `DecompressError::DictionaryNeeded` with the dictionary's Adler-32.
- Null pointers, invalid flush values, stream sizes and version strings can't be expressed, and have no replacement.
- zlib's one-shot `compress`, `compress2` and `uncompress` became one call, or a loop of calls, on a compressor or decompressor. Where `uncompress` returned `Z_DATA_ERROR` for missing input or output, the call makes no progress and doesn't finish (`uncompress_edge_cases`).
- infcover's `inf` and `try` harnesses, which fed input in steps and checked return codes, compare every call's `Progress` or error with zlib-ng's (`inflate.rs`, `inf` and `try_inflate`).

## Adapted tests

Tests that used a removed function keep their name and test what is left; the function's own part is dropped. Each says so in its doc comment.

- **`deflateParams`**: `crc32_hash_calc_uninitialized_memory` and `deflate_stored_window_out_of_bounds` changed level or strategy midway; each setting now compresses all of the input in the same pieces.
- **`deflateCopy`, `inflateCopy`**: `test_deflate_copy_*` compress half, sync-flush, then the rest; `inflate_copy_after_half_input` decompresses half, then the rest.
- **gzip header fields**: base-deflate's compressor writes none, so `gzip_with_header` and `gzip_chunked_*` have zlib-ng write them, and check that the decompressor skips them; `copy_uninitialized_window_section`, `test_gzip_deflate_config` and `reset_after_partial_output` run without them.
- **`deflateTune`, `deflatePending`**: `one_byte_buffers` keeps their one-byte input and output.
- **`deflateBound` with `compressBound`**: `test_compress_bound` covers `test_compress_bound_windows` too.
- **`inflateReset2` to another format**: `reset_reuse` resets to the same format, since a reset keeps the options.
- **`stream.adler`**: `inflate_adler` checks the trailer and the output; `streaming_one_byte_of_output` keeps the one byte of output per call.
- **`inflateGetDictionary`**: `test_dict_inflate` checks the output only.
- **`inflateCodesUsed`**: `codes_used` checks that the six compressions of one file decompress to the same output, 16 bytes of input at a time.
- **Window bits 0 or 47**: tests that took the window from the header, or detected zlib or gzip, use the input's format with a 15-bit window (`set_window_size_from_header`, `issue_232`, `inflate_rejects_window_over_32_kib`, and the gzip `inf` cases).
- **`blow_up_the_stack_*`**: as upstream, with zlib's default options, the zlib format; the second file is gzip, so `blow_up_the_stack_2` also decompresses it as gzip.
- **`back_too_far`** ran through `inflateBack` only; it runs through the decompressor.
- **`end_to_end`** ran the zlib and gzip formats; it runs raw too, and also round-trips with the options' own hash table.

## Added tests

- `cross_compatibility` (`end_to_end.rs`): base-deflate's output with its default hash table decompresses with zlib-ng, and zlib-ng's with base-deflate, for raw, zlib and gzip, levels 0 to 9, window bits 9 to 15 and memory levels 1 to 9, 1890 settings; the strategy turns with the other options. The input is 20 KiB of text and noise. `cross_compatibility_window_bits_8` does zlib with window bits 8 at each level.
- `deflate_bound_correct_memory_level_8_or_9`, `bound_holds_for_incompressible_input`, `set_dictionary_errors` and `finished_stream` (`deflate.rs`), described above.

### For coverage

Added to reach the engine's code that the port didn't, each checked against zlib-ng or a definition rather than only run:

- `deflate_paths.rs`: every level, strategy and flush between 1000-byte pieces into 7- and 61-byte output steps, with memory level 1 for frequent block ends (the algorithms' block ends and full-output returns), compared with zlib-ng where the bytes don't depend on the room and read back by both decompressors always; the same with base-deflate's own hash table and a full flush, read back; one byte per sync flush; level 0 pieces that slide a 512-byte window; a partial flush after a block flush; dictionaries larger than the window's buffer, raw and zlib; `bound` with a zlib dictionary's 4 bytes; calls with nothing to do.
- `inflate_paths.rs`, with a small DEFLATE bit writer: gzip names and comments split across calls; stored, fixed and dynamic blocks and a zlib dictionary a byte at a time, with calls that bring no input or have no room between; code length repeats (16 and 17) past the end; fixed distance codes 30 and 31 and literal/length codes 286 and 287 at every bit alignment and in the fast path; 15-bit distance codes with 13 extra bits that leave the fast path's bit buffer with fewer bits than the literal/length table's; dictionaries given before they were asked for, or the wrong one.
- Unit tests in the engine: the CRC-32 tables built at run time against the compile-time ones and known values (`crc32/braid.rs`), the static Huffman trees against the canonical fixed codes of RFC 1951 (`deflate/trees_tbl.rs`), `Pending::rewind` (`deflate/pending.rs`), literal/length tables too large for `ENOUGH_LENS` (`inflate/inftrees.rs`), the engine's option to leave out a sync flush's stored lengths (`deflate.rs`), Adler-32 of inputs longer than `NMAX` against the definition (`adler32/generic.rs`), and `__m256i_literal`'s byte order (`adler32/avx2.rs`).

## Left out

Each upstream test not ported, and why.

### `deflate.rs`

| Test | Why |
|---|---|
| `gz_header_text_and_hcrc_check` | gzip header fields; the compressor writes none. |
| `deflate_bound_gzip_header` | `deflateBound` with gzip header fields. |
| `deflate_bound_gzip_header_basic` | `deflateBound` with gzip header fields. |
| `flood_pending_buffer` | Large gzip header fields into a small pending buffer. |
| `test_compress_param` | `deflateParams`. |
| `test_deflate_hash_head_0` | Changing parameters between calls with `deflateParams` is the test. |
| `set_level_no_flush` | `set_level`, zlib-rs's `deflateParams`. |
| `test_deflate_prime` | `deflatePrime`. |
| `zero_width_prime_preserves_compressed_output` | `deflatePrime`. |
| `prime_ignores_bits_above_requested_width` | `deflatePrime`. |
| `test_deflate_used` | `deflateUsed`. |
| `test_deflate_used_stored` | `deflateUsed`. |
| `test_deflate_used_copy` | `deflateUsed` and `deflateCopy`. |
| `test_deflate_get_dict` | `deflateGetDictionary`. |
| `total_out_wraps` | Sets `total_out` in the C stream. |
| `stored_total_in_wraps` | Sets `total_in` in the C stream. |
| `reset_keep_reclaims_pending_capacity_after_partial_gzip_header` | `deflateResetKeep` with gzip header fields. |
| `version_error` | Version and stream size errors. |

### `inflate.rs`

| Test | Why |
|---|---|
| `gzip_header_check` | `inflateGetHeader`. |
| `inflate_get_header_non_gzip_stream` | `inflateGetHeader`. |
| `gzip_header_fields_insufficient_space` | `inflateGetHeader` with small buffers; its stream, read 16 bytes at a time, is `gzip_chunked_16_bytes`. |
| `support` | `inflateSetDictionary` with a null pointer. |
| `cover_wrap` | Null pointers, allocation limits, `inflatePrime`, `inflateSync`, `inflateCopy`, `inflateUndermine`, `inflateMark`. |
| `cover_back` | `inflateBack`. |
| `version_error` | Version and stream size errors. |
| `test_inflate_flush_block` | `data_type` with `Z_BLOCK`. |
| `stored_block_trees_resumes_payload` | `Z_TREES`. |
| `test_inflate_sync` | `inflateSync`. |
| `test_inflate_sync_preserves_buffered_bytes_after_bit_alignment` | `inflateSync` and `inflatePrime`. |
| `sync_total_in_wraps` | `inflateSync`, and sets `total_in`. |
| `test_bit_buffer_with_whole_bytes_does_not_rewind_past_next_in` | `inflatePrime`. |
| `inflate_validate_toggles_checksum_update` | `inflateValidate`. |
| `total_in_wraps` | Sets `total_in` in the C stream. |
| `mark_includes_distance_bits_when_match_awaits_output` | `inflateMark`. |
| `mark_includes_distance_bits_after_input_resume` | `inflateMark`. |
| `mark_resets_back_after_fast_end_of_block` | `inflateMark`. |

### `lib.rs`

| Test | Why |
|---|---|
| `flags` | `zlibCompileFlags`. |
| `adler`, `adler32`, `adler32_combine_negative`, `test_adler32_z`, `test_adler32_combine64` | Checksum functions, not public. |
| `crc32`, `crc32_combine_negative`, `test_crc32_combine`, `test_crc32_z`, `test_crc32_combine64`, `test_get_crc_table` | Checksum functions, not public. |
| `uncompress`, `compress_dest_len`, `compress_dest`, `compress_source`, `compress_source_and_dest` | One-shot functions with null pointers. |
| `inflate_init`, `inflate_init2`, `inflate`, `inflate_end`, `inflate_copy`, `inflate_get_header`, `inflate_get_header_zeroed`, `inflate_mark`, `inflate_prime`, `inflate_reset`, `inflate_set_dictionary`, `inflate_sync`, `inflate_undocumented` | Null-pointer checks. |
| `deflate_init`, `deflate`, `deflate_end`, `deflate_copy`, `deflate_bound`, `deflate_params`, `deflate_tune`, `deflate_set_header`, `deflate_reset`, `deflate_prime`, `deflate_pending` | Null-pointer checks. |
| `inflate_end_after_inflate` | `inflateEnd`'s return code. |
| `deflate_insufficient_output_space` | `deflateEnd`'s `Z_DATA_ERROR` for an unfinished stream. |
| `inflate_reset_keep_after_inflate` | `inflateResetKeep`. |
| `inflate_init_uninitialized`, `deflate_init_uninitialized` | C allocators and uninitialized streams. |
| `error_message` | zlib's message strings for return codes. |
| `deflate_invalid_flush` | An invalid flush value, which `Flush` can't express. |

### `stable.rs`

| Test | Why |
|---|---|
| `raw_window_bits_0` | Window bits 0; `invalid_window_bits` checks that it is refused. |
| `gzip_window_bits_0` | Window bits 0 and 32; the same. |

## Miri

CI runs under Miri, with Stacked Borrows and again with Tree Borrows:

- the unit tests;
- the unit tests again with every x86-64 SIMD feature enabled at compile time, so that the AVX2, AVX-512, PCLMULQDQ and VPCLMULQDQ paths, which Miri can't choose at run time, run too;
- the integration tests, except those that call zlib-ng directly, which Miri can't run, those that allocate more than Miri can hold, and those marked `slow` or `too slow`.

Stacked Borrows runs all three in one job. Tree Borrows costs about twice the wall time, and on a slow runner its integration tests alone took 1,420 seconds, against 943 on another runner for nearly the same tests, so its work is split over three parallel jobs: the unit tests, `miri (Tree Borrows, unit tests)`; the compression tests, `tests/deflate.rs` and `tests/deflate_paths.rs`, `miri (Tree Borrows, compression tests)`; and every other file in `tests/`, `miri (Tree Borrows, other integration tests)`, listed by the step itself so that a new file runs without a workflow change. The required check `test-result` needs every `miri` job.

The tests marked `slow` or `too slow` are mostly the exhaustive ones, which run every level, every split of a message or every byte of a file, and whose code faster tests reach too.

`tests/splits.rs` runs under Miri with a sample instead, and so does it under emulation, where the job sets `BASE_DEFLATE_SAMPLE_SPLITS=1`, since every split there takes longer than the job's timeout: on the architectures CI emulates with QEMU (aarch64_be, s390x, powerpc64, powerpc64le and loongarch64), and in the coverage job under Intel's emulator, where the sample still reaches every region. The sample keeps every framing and format, and takes one split, one room schedule, either steady rooms of a byte or rooms with empty ones between, and one size limit for each input, one content, the input and one invalid variant of it, and 9-bit windows except in `streams_read_alike_at_every_split`, which keeps the default 15 bits. The full property, every split, is checked natively on Linux x86-64, aarch64 and i686, on Windows and macOS, and under wasmtime on wasm32-wasip1; on macOS, after the merge when the pull request's job never got a runner ([below](#continuous-integration)). Under Miri the sample is cut further, to two message framings, the tail omitted with context takeover and gzip with the tail kept, and for `raw_final_blocks_read_alike_at_every_split` to each payload either alone or after an earlier message, in turn; `tests/messages.rs` runs every framing under Miri. Miri checks the memory safety of resuming there, and the runs listed above check the property in full. Its slowest test, `streams_read_alike_at_every_split`, takes 34 seconds under Tree Borrows and 28 under Stacked Borrows, and the file 77 and 63. When sampled, a valid input is read under its given limit, under which a regression that refuses valid input shows, and an invalid one under a limit chosen at random; the regression tests for the tail, the order of the size limit's errors and its count still fail under the sample when their fixes are reverted.

A test is marked `slow` when it takes more than two minutes of wall time alone, under either model. Miri's own clock doesn't decide it, because it counts the same work under both models: Tree Borrows costs wall time that the clock doesn't show. `gzip_name_and_comment_in_pieces` is marked for that reason, at 533 seconds under Tree Borrows, on a busier machine, against 18 under Stacked Borrows. To measure, with the host's clock and one test at a time:

```sh
MIRIFLAGS="-Zmiri-tree-borrows -Zmiri-disable-isolation" cargo +nightly miri test --all-features --test '*' -- -Zunstable-options --report-time --test-threads=1
```

and again without `-Zmiri-tree-borrows`. Here, the integration tests that run take 373 seconds under Tree Borrows, the slowest `partial_flush_after_block_flush_matches_zlib_ng` at 118, and 99 seconds under Stacked Borrows, the slowest the same test at 8, out of the 25 minutes each CI step allows. `gzip_name_and_comment_in_pieces` was marked before this rule, so it is ignored under both models. A test marked from now on for Tree Borrows alone would be ignored there only, with a `--cfg base_deflate_tree_borrows` that the Tree Borrows step sets and `Cargo.toml` declares, so that Stacked Borrows still runs it; neither exists yet, since every test that runs fits the step.

Tree Borrows' cost grows faster than the input in the compressor: compressing one piece into output too small for it took 38 seconds for 1 KiB, 221 for 4 KiB and more than 1,500 for 16 KiB, where Stacked Borrows took 2, 5 and about 20, and collecting provenance every 100 basic blocks instead of every 10,000 only halved the 4 KiB case. That is why `pieces_that_grow_panic_and_the_next_message_starts_over` grows its pieces to 256 bytes and not further. It is a lead for [optimisation](interface.md#optimisations), not a finding.

## Big-endian aarch64

**A bug found.** `compare256_quick_slice`, which level 1 uses on aarch64, found the first differing byte of 16 with `u128::from_ne_bytes` and `trailing_zeros`, which is right only on little-endian. On big-endian aarch64 a difference in byte 0 counted as 15 equal bytes, so level 1 wrote streams that decompress to other data. It came from upstream's `4e727e6` (25 October 2026), after upstream had stopped running Miri for `aarch64_be` (`9e53713`, 29 May), and is still in zlib-rs's `main` ([zlib-rs#660](https://github.com/trifectatechfoundation/zlib-rs/issues/660)). It reads the bytes as little-endian now, and `quick_slice_finds_the_first_difference` checks the first 16 bytes quickly enough for Miri, where the exhaustive `every_level_matches_generic` is too slow.

**Wrong references.** The `architectures` CI job runs the whole suite for `aarch64_be-unknown-linux-gnu` under qemu. There two of the references are wrong, not base-deflate:

- crc32fast 1.5.6 (`src/specialized/aarch64.rs`) and zlib-ng 2.3.3 (`arch/arm/crc32_armv8.c`) pass 8-byte words to the CRC instruction `__crc32d` in native byte order, so their CRC-32 of 8 or more bytes is wrong. base-deflate's own CRC-32 and Adler-32, software and hardware paths alike, agree with Python's `zlib` there, and qemu's CRC instruction is right.
- zlib-ng's decompression is wrong there too, on raw streams, which have no checksum: with the comparisons turned on, 42 tests fail, and among them zlib-ng decompresses `op-len-edge-case.zraw` to other bytes from byte 83 on, where base-deflate's output is the same as on x86-64, which zlib-ng agrees with.

So on that target the CRC-32 unit tests check against the bit-at-a-time definition (`crc32::reference`), the comparisons run only base-deflate, and the tests that call zlib-ng directly are ignored. To check base-deflate itself there, its output for 4,050 combinations of format, level, strategy, window, memory level, hash table and flush, each read back, and its decompression of every test file, were compared between x86-64 and `aarch64_be` under qemu: they are byte for byte the same, and on x86-64 they match zlib-ng. Without the fix, level 1 failed to read back.

## Fuzzing

`fuzz/` has three cargo-fuzz targets, each checked against zlib-ng:

- `round_trip` compresses arbitrary data in arbitrary pieces, with arbitrary flushes and output sizes, then decompresses it in arbitrary pieces with base-deflate and zlib-ng.
- `decompress` decompresses arbitrary input in arbitrary pieces, and compares every call with zlib-ng's.
- `messages` compresses arbitrary messages in arbitrary pieces with every message ending, with and without context takeover, decompresses them from arbitrary fragments into arbitrary output sizes under an arbitrary size limit, and checks that zlib-ng reads the same messages. It also decompresses arbitrary bytes as a message, which must fail cleanly or stay within the limit.

cargo-fuzz sets `cfg(fuzzing)`, under which the decompressor doesn't check checksums, so arbitrary input reaches the rest of the stream; upstream's `__internal-fuzz-disable-checksum` feature did the same. CI runs each target for 30 seconds, so that they keep building and an easy regression shows. Longer runs are local, with the pinned nightly:

```sh
cargo +nightly-2026-12-01 fuzz run round_trip -- -max_total_time=3600
```

## Continuous integration

`.github/workflows/test.yml` runs on pull requests, in the merge queue, on each push to `main`, daily at 05:37 UTC, and by hand:

| Job | What |
|---|---|
| `test` | Formatting, clippy, the interface documentation and its examples, then the test binaries under Intel's Software Development Emulator with `-future`, a CPU model with every x86-64 feature, and the doctests natively, with the coverage gate of 100% of source regions. |
| `platforms` | clippy and the tests natively on Linux x86-64, macOS and Windows, `tests/splits.rs` with every split. |
| `architectures` | clippy and the tests for aarch64 and i686 natively, for s390x, powerpc64le, powerpc64, loongarch64 and big-endian aarch64 under qemu, and for wasm32-wasip1 with SIMD under wasmtime. |
| `miri` | The unit tests, again with every x86-64 SIMD feature enabled at compile time, and the integration tests below, under Stacked Borrows in one job and Tree Borrows in three ([above](#miri)). |
| `fuzz` | Each fuzz target for 30 seconds. |
| `minimum-rust`, `license`, `releases` | The declared Rust version builds; the licence files and headers; the release notes aren't edited by hand. |
| `test-result` | The required check: every job above succeeded, except that a macOS job GitHub cancelled without ever giving it a runner doesn't block. A macOS job that got a runner and then failed, was cancelled or timed out still fails it. When this attempt's macOS job never got a runner, one that ran and didn't succeed in an earlier attempt of the same run fails it too, so re-running until macOS gets no runner can't hide a failure. |
| `macos-on-main` | On pushes to `main` and the daily run, when a macOS job didn't succeed: one that never got a runner only warns, and one that ran and failed opens or comments on the issue "macOS fails on main" and fails. |

**macOS runners.** macOS runners are sometimes too scarce for a job to get one before GitHub cancels it, so a pull request can merge when its macOS job never got a runner. Its macOS tests, the full property of `tests/splits.rs` among them, then run on `main` afterwards, after the merge and again daily, and `macos-on-main` reports any that ran and failed.

**Inlining into generic code.** Coverage sometimes loses the counts of a function that is always inlined into a generic function's instantiations compiled in another crate: with `MessageDecompressor::read` generic over the fragments, the 22 regions of `feed`, which it inlined, were counted as never run, though the tests run them. Which builds lose them changes with unrelated edits elsewhere in the crate and with the toolchain: at one commit Rust 1.101.0 lost them and `nightly-2026-12-01` counted them, and after edits that didn't touch `feed`, the reverse. It shows only with every target built, not with one test binary alone. The dev profile's `opt-level = 1`, which inflate's tail calls need, isn't the cause: `opt-level = 0` lost the same regions and took 475 seconds instead of about 330.

So a function that a generic function, or an `#[inline]` one, reaches through `#[inline(always)]` is inlined only outside coverage builds:

```text
#[cfg_attr(not(coverage), inline(always))]
#[cfg_attr(coverage, inline(never))]
fn feed(/* ... */) { /* ... */ }
```

cargo-llvm-cov, which `cargo bake test:coverage` runs, sets `cfg(coverage)`, and `Cargo.toml` declares it to `check-cfg`. In a coverage build the function is then compiled once, in the crate, and counted there; every other build keeps the inlining, so the code that is measured and shipped is unchanged, no region is excluded, and every branch must still run. Today `feed` is the only such function: the message types' generic functions call nothing else marked for inlining, and the engine's `#[inline(always)]` functions are reached only from code compiled in the crate.

**Why the emulator.** The SIMD paths are chosen at run time from the CPU, so without it the coverage of the x86-64 paths would depend on the runner's CPU, and GitHub's runners don't all have AVX-512 or VPCLMULQDQ (see [SIMD](simd.md)). Using the emulator means accepting Intel's licence, and the user decided to try it: "Sure at least lets try it" (29 December 2026). It is a trial: if it is too slow for every pull request, the coverage job moves to the merge queue, and if it proves impractical otherwise, through flaky downloads or a problem in its licence, the decision goes back to the coordinator.

**The doctests run natively.** Under the emulator they stopped in every run, while the test binaries ran. Of the ways past that, the user chose to run the test binaries under the emulator and the doctests natively (30 December 2026). Cargo gives its runner, `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER`, the doctests too, so the job's runner is a script that runs a binary under the emulator when it is under `target/`, where cargo builds the test binaries, natively when it is under rustdoc's temporary directories, `rustdoctest*` in `${TMPDIR:-/tmp}`, or is bake's own launcher, `target/debug/base-deflate-bake`, which `cargo bake` starts through the same runner, and stops the job with the binary's path otherwise, so that no test binary can run natively unnoticed, even on a runner with AVX-512. Bake's coverage task runs the doctests with `cargo test --doc`, without coverage, since cargo-llvm-cov can't measure them on stable Rust, so where they run doesn't change the gate. The job prints the runner's CPU model and whether it has AVX-512, which shows the gate counting the AVX-512 paths on a CPU without them.

## Test data

`tests/data/` has the upstream files the tests use, with upstream's names; `paper-100k.pdf` is read from `src/deflate/test-data/`, where the engine's tests already have it.

| File | Size (bytes) |
|---|---|
| `blow_up_the_stack_1.gz` | 974117 |
| `blow_up_the_stack_2.gz` | 821267 |
| `compression-corpus/The fastest WASM zlib.md.gzip-0.gz` | 5952 |
| `compression-corpus/The fastest WASM zlib.md.gzip-9.gz` | 2715 |
| `compression-corpus/The fastest WASM zlib.md.gzip-filtered-9.gz` | 2835 |
| `compression-corpus/The fastest WASM zlib.md.gzip-fixed-9.gz` | 3270 |
| `compression-corpus/The fastest WASM zlib.md.gzip-huffman-9.gz` | 3934 |
| `compression-corpus/The fastest WASM zlib.md.gzip-rle-9.gz` | 3928 |
| `fireworks.jpg` | 123093 |
| `issue-109.gz` | 42537 |
| `issue-169.js` | 2115 |
| `lcet10.txt` | 419233 |
| `op-len-edge-case.zraw` | 633 |
| `read_buf_window_uninitialized.txt` | 10119 |
| `window-match-bug.zraw` | 304 |
| `zlib-ng/CVE-2018-25032/default.txt` | 48192 |
| `zlib-ng/CVE-2018-25032/fixed.txt` | 32768 |
| `zlib-ng/GH-382/defneg3.dat` | 463 |

In all, 2497475 bytes, of which the two `blow_up_the_stack` files are 1795384. Not copied: `issue-109-small.gz` and `text.gz`, used only by `gz.rs`, and `gix-blame-readme.bin` and `op-len-edge-case.dat`, used by no test.
