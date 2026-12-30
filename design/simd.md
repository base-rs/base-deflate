# SIMD

base-deflate keeps every SIMD implementation zlib-rs has: AVX2, AVX-512, AVX-512 VNNI, PCLMULQDQ and VPCLMULQDQ on x86-64, NEON and the CRC instructions on aarch64, LSX on loongarch64, AltiVec on powerpc64, and SIMD128 on wasm32. Each has a generic implementation beside it, which every other architecture uses.

## Choosing an implementation

zlib-rs chose AVX-512 and VPCLMULQDQ when the crate was compiled, with `cfg!(target_feature = …)`, because their intrinsics were unstable before Rust 1.89, and AVX2 and PCLMULQDQ when it ran. base-deflate, whose minimum Rust version is 1.89, chooses all of them at run time, as zlib-rs did AVX2. AVX-512 and VPCLMULQDQ are compiled in only with the `avx512` and `vpclmulqdq` features, which are off by default; with them, a binary built for any x86-64 uses them on a CPU that has them.

The choice must not cost anything per call: the 16-byte message, where the fixed costs dominate, is already 25–32% slower than C's zlib-ng. So the CPU is queried once, when the first compressor or decompressor is made, and the answer is kept in one static (`src/cpu_features.rs`). A call that dispatches reads that static and tests a bit, the same cost as loading a cached function pointer, while keeping each implementation inlined where zlib-rs inlined it; it never queries the CPU. A feature enabled at compile time is a constant, so its checks fold away. Before the first compressor or decompressor exists only compile-time features count, which is sound, since every implementation it would choose needs nothing else.

Measured with `perf stat -e instructions:u` (valgrind isn't installed on the benchmark hosts), the instructions per message for 16-byte and 1 KiB messages, raw with context takeover and zlib and gzip one-shot, are within 0.2% of zlib-rs's way of choosing, and up to 1.9% fewer; with the `avx512` feature, 1 KiB gzip and zlib messages decompress in 0.7–1.4% fewer. The pull request that made the change gives the table.

## Testing

Every implementation is tested directly against the generic one, on the same inputs, by a test that skips itself when the CPU lacks the feature. Unit tests can also hide levels on their own thread: `cpu_features::test::for_each_level` runs a test once per level the CPU has, each time with that level and those above it hidden, so the `every_level_*` tests reach each implementation through its dispatch, generic fallbacks included, and `every_level_compresses_alike` checks that every level compresses to the same bytes. So one run on a CPU with every feature reaches every path, and coverage doesn't depend on which implementation dispatch picks.

In CI:

- The x86-64 coverage job runs the tests under Intel's Software Development Emulator, with a CPU model that has every feature, so that one run of `cargo bake test:coverage` reaches every x86-64 path and the 100% rule covers them. If SDE makes the job too slow for every pull request, it runs in the merge queue, with a normal coverage run on pull requests; the rule still applies to everything that merges.
- The paths of other architectures are compiled out on x86-64 and don't count against its coverage. Their tests run on aarch64 runners and, for loongarch64 (LSX), powerpc64 (AltiVec), powerpc64le and s390x, under qemu, as zlib-rs's `checks.yaml` at `ead6f42` does; wasm32 runs under wasmtime with SIMD128.

The coordinator decided this plan, including the condition on fixed costs, on 2026-12-29. Running the coverage job under SDE is the user's decision, as a trial: "Sure at least lets try it" (29 December 2026).
