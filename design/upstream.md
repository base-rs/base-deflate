# Upstream

base-deflate is a fork of [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) 0.6.10, the Trifecta Tech Foundation's Rust port of zlib-ng. It keeps zlib-rs's engine, its compression and decompression code with every SIMD path, and replaces the interface around it. This document says what came from zlib-rs, what changed, which licence covers which code, and how to bring in later zlib-rs changes.

## History

The repository keeps zlib-rs's Git history unchanged up to `ead6f42` ("release version 0.6.10"). One commit after it, `23d0eb5`, moves the `zlib-rs` crate from `zlib-rs/` to the repository root and removes the workspace's other crates (`libz-rs-sys`, `libz-rs-sys-cdylib`, the test, fuzzing and benchmark crates) and its CI, so that `git log --follow` and `git blame` trace each engine file back through zlib-rs's history. base-deflate's own work follows. zlib-rs's release tags are not pushed here; base-deflate's releases are tagged `v*` from 0.1.0.

## What changed

The engine is zlib-rs's, changed as little as the new interface needs, so that zlib-rs's later fixes apply:

- **The interface.** zlib's C interface, `z_stream` and the `c_api` and `stable` modules are gone, along with `libz-rs-sys`. `Compressor` and `Decompressor` drive the engine's `DeflateStream` and `InflateStream`, which keep zlib's `next_in`, `avail_in`, `next_out` and `avail_out` fields as raw pointers inside the crate, set from slices around each call. See [interface](interface.md) and [removed features](removed.md).
- **The state.** A stream owns its state through a `WeakRefMut`, a non-null pointer that frees the allocation when the stream drops, instead of a `&mut` reference, so that Miri's protectors don't treat the stream's own fields as aliasing the state. The allocator is the global one, with each allocation made of 64-byte aligned blocks; zlib's custom allocator hooks are gone. `init` cannot fail, since options are checked before it.
- **The hash table.** It has `1 << min(memory_level + 7, 16)` entries, or `1 << hash_bits` when the options say so, rather than always 65,536. The compression functions are compiled once for each table size from 12 to 16 bits and once for a size read at run time, for 8 to 11 bits, and each call chooses one. See [sizing](sizing.md).
- **The decompressor's window.** It has `1 << window_bits` bytes in every format, rather than always 32 KiB, and a distance beyond it is refused wherever it comes, as zlib does only with `INFLATE_STRICT`: the distance tables built for a smaller window mark the codes past it invalid. See [window](interface.md#window).
- **Message mode's tail.** A sync flush can leave out its `00 00 ff ff`, which the engine's flush writes only when asked to.
- **Soundness fixes.** `WeakSliceMut::as_slice` borrows its slice from the call rather than for `'a` ([zlib-rs#661](https://github.com/trifectatechfoundation/zlib-rs/issues/661)), and the PCLMULQDQ CRC-32 and the AVX2, NEON and LSX Adler-32 kernels split their input with `split_aligned` rather than `slice::align_to`, which doesn't promise the exact split they rely on ([zlib-rs#662](https://github.com/trifectatechfoundation/zlib-rs/issues/662)). An upstream change to those kernels or to `src/weak_slice.rs` conflicts there.
- **The symbol buffer.** Ending a block leaves the buffer as it is, and a literal writes its distance of zero itself. zlib-rs zeroes the whole buffer at every block instead, `3 << (memory_level + 6)` bytes, which is 48 KiB at memory level 8. A message flushed on its own pays that each time. For 200-byte chat messages at memory level 8 it was half of compression's instructions under callgrind, and 7% of its cycles natively. Nothing reads past the symbols a block has pushed, which `iter` stops at. An upstream change to `src/deflate/sym_buf.rs` conflicts there.
- **Smaller removals.** Gzip header fields beyond the minimal header, `data_type` detection, error message pointers, and the features `c-allocator`, `rust-allocator`, `__internal-api`, `__internal-fuzz`, `__internal-fuzz-disable-checksum` and `__internal-test`. Fuzzing turns off checksum checks with `cfg(fuzzing)`, which cargo-fuzz sets, and `ZLIB_DEBUG` tracing is `cfg(zlib_debug)`.

The SIMD features stay: `avx512` and `vpclmulqdq` on x86-64, `lsx` on LoongArch and `altivec` on PowerPC, with run-time detection under `std`.

## Licences

zlib-rs is under the zlib License, and so is every file that contains its code, changed or not: the engine under `src/deflate*`, `src/inflate*`, `src/adler32*`, `src/crc32*`, `src/allocate.rs`, `src/cpu_features.rs`, `src/weak_slice.rs` and `src/lib.rs`, its test data, and the tests ported from zlib-rs's `test-libz-rs-sys`. Each such file's header says so, followed by a note that it was altered from zlib-rs 0.6.10, as the licence's second restriction requires. `license-zlib.md` holds the licence with the authors of those files and lists them, followed by zlib-rs's own notice, unchanged.

The rest is base-deflate's own and under the MIT License, in `license.md`: the interface's files (`src/compressor.rs`, `src/decompressor.rs`, the options, flush, format, progress, strategy and error types, and the message layer), the `split_aligned` helper (`src/split_aligned.rs`), the design documents, and the tests and fuzz targets written for base-deflate. A file that mixes both stays under the zlib License. The package's licence expression is therefore `MIT AND Zlib`.

`cargo bake license:update` writes the headers and both licence files from `.contributors.toml`, where the `zlib` origin lists the zlib-licensed paths, and from the Git history; its `history` key marks `ead6f42` as the end of the imported history, so zlib-rs's commits are credited in `license-zlib.md` but not in `license.md`. A new file derived from zlib-rs, such as a ported test, is added to the origin's paths.

## Bringing in upstream changes

base-deflate takes zlib-rs's changes by cherry-picking them, one commit at a time, rather than by merging: a merge would bring back the crates and interface that were removed, and every later merge would conflict with the redesign again. Cherry-picks keep each upstream change reviewable and attributable.

To bring in upstream changes:

1. **Fetch and list.** `git fetch upstream`, then list what changed since the last commit taken, which [the end of this document](#last-upstream-commit) records.

   ```sh
   git log --oneline --no-merges <last>..upstream/main -- zlib-rs/src
   ```

   Commits outside `zlib-rs/src` (`libz-rs-sys`, the C interface, CI) are skipped, though their tests may be worth porting.

2. **Cherry-pick with the subtree option.** Upstream's files are under `zlib-rs/`, base-deflate's at the root. `-Xsubtree=zlib-rs` maps the paths even for files changed too much for rename detection, such as `deflate.rs`, and `-x` records the upstream commit in the message:

   ```sh
   git cherry-pick -x -Xsubtree=zlib-rs <commit>
   ```

   If that fails, `git format-patch -1 --relative=zlib-rs --stdout <commit> | git am -3` applies the same change, with a three-way merge from the upstream blobs the repository has; add the `(cherry picked from commit …)` line by hand.

3. **Adapt.** Conflicts are usually in code this fork changed: the `z_stream` fields, `msg` and error codes, the hash table's size (`head.bits()` and the `B` const parameter), the window's size, or the removed functions. A change to removed code is dropped; a fix to the C interface's argument checks is checked against `Compressor` and `Decompressor`, which may need the same fix in safe form.

4. **Test.** Port the commit's tests from `test-libz-rs-sys` to `tests/`, run the full suite, the zlib-ng comparisons, Miri and the fuzz targets briefly, and check coverage stays at 100%.

5. **Record and open a pull request.** Update the last upstream commit below, and open a pull request per upstream release or per group of related commits, titled after what the changes do, with the upstream commits listed in its body.

`.contributors.toml`'s `history` stays at `ead6f42`: cherry-picked commits are new commits, and count as the zlib origin's work only when they change only its files, which bake-license works out itself.

## Later

- **Before base-deflate's 0.2.0, clean up clones that track upstream.**
  - **The clash:** `git fetch upstream` brings zlib-rs's tags, `v0.2.0` to `v0.6.10`. They share names with base-deflate's own release tags from 0.2.0 on, and Git keeps a local tag rather than overwrite it with one fetched from `origin`.
  - **The effect:** a release task run in such a clone finds zlib-rs's `v0.2.0` where base-deflate's should be. It ignores that tag, which comes before `notes-since`, so it starts the next release's notes too early, and CI's `releases:verify` refuses the release pull request.
  - **The fix,** in each such clone: stop fetching upstream's tags, delete the `v*` tags, then fetch base-deflate's own again.

    ```sh
    git config remote.upstream.tagOpt --no-tags
    git tag -l 'v*' | xargs git tag -d
    git fetch origin --tags
    ```

## Last upstream commit

`ead6f425b038de4a274cc51efafa9a968c5cc6cd`, zlib-rs 0.6.10. No later upstream commit has been taken.
