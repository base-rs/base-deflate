# SIMD

base-deflate keeps every SIMD implementation zlib-rs has: AVX2, AVX-512, AVX-512 VNNI, PCLMULQDQ and VPCLMULQDQ on x86-64, NEON and the CRC instructions on aarch64, LSX on loongarch64, AltiVec on powerpc64, and SIMD128 on wasm32. Each has a generic implementation beside it, which every other architecture uses.

## Choosing an implementation

zlib-rs chose AVX-512 and VPCLMULQDQ when the crate was compiled, with `cfg!(target_feature = …)`, because their intrinsics were unstable before Rust 1.89, and AVX2 and PCLMULQDQ when it ran. base-deflate, whose minimum Rust version is 1.89, chooses all of them at run time, as zlib-rs did AVX2, so a binary built for any x86-64 uses AVX-512 on a CPU that has it.

The choice must not cost anything per call: the 16-byte message, where the fixed costs dominate, is already 25–32% slower than C's zlib-ng. So an implementation is resolved once, when a compressor or decompressor is made or through a function pointer cached on first use, never by a detection check on each call or block. [Interface](interface.md#optimisations) gives the instructions per call before and after, measured under callgrind for 16-byte and 1 KiB messages.

## Testing

Every implementation is tested directly against the generic one, on the same inputs, by a test that skips itself when the CPU lacks the feature. So one run on a CPU with every feature reaches every path, and coverage doesn't depend on which implementation dispatch picks.

In CI:

- The x86-64 coverage job runs the tests under Intel's Software Development Emulator, with a CPU model that has every feature, so that one run of `cargo bake test:coverage` reaches every x86-64 path and the 100% rule covers them. If SDE makes the job too slow for every pull request, it runs in the merge queue, with a normal coverage run on pull requests; the rule still applies to everything that merges.
- The paths of other architectures are compiled out on x86-64 and don't count against its coverage. Their tests run on aarch64 runners and, for loongarch64 (LSX), powerpc64 (AltiVec), powerpc64le and s390x, under qemu, as zlib-rs's `checks.yaml` at `ead6f42` does; wasm32 runs under wasmtime with SIMD128.

The coordinator decided this plan, including SDE for coverage and the condition on fixed costs, on 2026-12-29.
