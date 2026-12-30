# zlib License

Copyright, 2024, by Andrei Homescu.\
Copyright, 2024, by Bram Tweedegolf.\
Copyright, 2024, by Chandler Griscom.\
Copyright, 2024, by Folkert.\
Copyright, 2024, by Jonas Kruckenberg.\
Copyright, 2024, by Marc Schoolderman.\
Copyright, 2024, by Trifecta Tech Foundation.\
Copyright, 2024-2025, by bjorn3.\
Copyright, 2024-2026, by Ameer Ghani.\
Copyright, 2024-2026, by Brian Pane.\
Copyright, 2024-2026, by Folkert de Vries.\
Copyright, 2025, by Fabian Grünbichler.\
Copyright, 2025, by Jeff Vander Stoep.\
Copyright, 2025, by Sebastian Toro.\
Copyright, 2025, by Zachary Dremann.\
Copyright, 2025, by mat.\
Copyright, 2026, by Aadharsh Pannirselvam.\
Copyright, 2026, by Aelin Reidel.\
Copyright, 2026, by Alexander Kjäll.\
Copyright, 2026, by Alexandr Yusuk.\
Copyright, 2026, by Anton Yarkov.\
Copyright, 2026, by Anuraag Agrawal.\
Copyright, 2026, by Koi.\
Copyright, 2026, by Kyle Lippincott.\
Copyright, 2026, by Manish Goregaokar.\
Copyright, 2026, by Mike Hommey.\
Copyright, 2026, by Mrmaxmeier.\
Copyright, 2026, by Parker Loflin.\
Copyright, 2026, by Samuel Williams.\
Copyright, 2026, by Sergey "Shnatsel" Davidoff.\
Copyright, 2026, by Shenxiu Liu.\
Copyright, 2026, by Stefano Di Martino.\
Copyright, 2026, by peakoshi.

```
This software is provided 'as-is', without any express or implied
warranty. In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.

2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.
```

*End of terms and conditions*

## Files

The license above applies to these files, which come from `zlib`:

- `src/adler32.rs`
- `src/adler32/avx2.rs`
- `src/adler32/avx512.rs`
- `src/adler32/avx512_vnni.rs`
- `src/adler32/generic.rs`
- `src/adler32/lsx.rs`
- `src/adler32/neon.rs`
- `src/adler32/wasm.rs`
- `src/allocate.rs`
- `src/cpu_features.rs`
- `src/crc32.rs`
- `src/crc32/acle.rs`
- `src/crc32/braid.rs`
- `src/crc32/combine.rs`
- `src/crc32/loongarch.rs`
- `src/crc32/pclmulqdq.rs`
- `src/crc32/vpclmulqdq.rs`
- `src/deflate.rs`
- `src/deflate/algorithm/fast.rs`
- `src/deflate/algorithm/huff.rs`
- `src/deflate/algorithm/medium.rs`
- `src/deflate/algorithm/mod.rs`
- `src/deflate/algorithm/quick.rs`
- `src/deflate/algorithm/rle.rs`
- `src/deflate/algorithm/slow.rs`
- `src/deflate/algorithm/stored.rs`
- `src/deflate/compare256.rs`
- `src/deflate/hash_calc.rs`
- `src/deflate/longest_match.rs`
- `src/deflate/pending.rs`
- `src/deflate/slide_hash.rs`
- `src/deflate/sym_buf.rs`
- `src/deflate/test-data/inflate_buf_error.dat`
- `src/deflate/test-data/paper-100k.pdf`
- `src/deflate/trees_tbl.rs`
- `src/deflate/window.rs`
- `src/inflate.rs`
- `src/inflate/bitreader.rs`
- `src/inflate/inffixed_tbl.rs`
- `src/inflate/inftrees.rs`
- `src/inflate/window.rs`
- `src/inflate/writer.rs`
- `src/lib.rs`
- `src/weak_slice.rs`
- `tests/data/blow_up_the_stack_1.gz`
- `tests/data/blow_up_the_stack_2.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-0.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-9.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-filtered-9.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-fixed-9.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-huffman-9.gz`
- `tests/data/compression-corpus/The fastest WASM zlib.md.gzip-rle-9.gz`
- `tests/data/fireworks.jpg`
- `tests/data/issue-109.gz`
- `tests/data/issue-169.js`
- `tests/data/lcet10.txt`
- `tests/data/op-len-edge-case.zraw`
- `tests/data/read_buf_window_uninitialized.txt`
- `tests/data/window-match-bug.zraw`
- `tests/data/zlib-ng/CVE-2018-25032/default.txt`
- `tests/data/zlib-ng/CVE-2018-25032/fixed.txt`
- `tests/data/zlib-ng/GH-382/defneg3.dat`
- `tests/deflate.rs`
- `tests/end_to_end.rs`
- `tests/inflate.rs`
- `tests/support/mod.rs`
- `tests/zlib_ng_cve.rs`

<!-- `cargo bake license:update` writes the license above this comment, and keeps what follows it. -->

The files listed above are altered from zlib-rs 0.6.10, whose notice follows, unchanged:

```text
(C) 2024 Trifecta Tech Foundation 

This software is provided 'as-is', without any express or implied
warranty. In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.

2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.
```
