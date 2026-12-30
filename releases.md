## v0.1.0

**Breaking changes**

- the crate is `base-deflate`, not `zlib-rs`, and is licensed `MIT AND Zlib`. ([#1](https://github.com/base-rs/base-deflate/pull/1))
- the zlib-shaped interface (`z_stream`, `c_api`, the allocators, the `deflate*`/`inflate*` functions, and the symbols `libz-rs-sys` used) is gone; use `Compressor`, `Decompressor` and the message types. ([#1](https://github.com/base-rs/base-deflate/pull/1))
- the `c-allocator`, `rust-allocator` and `__internal-*` features are gone; fuzzing builds skip checksums under `cfg(fuzzing)`, in place of `__internal-fuzz-disable-checksum`. ([#1](https://github.com/base-rs/base-deflate/pull/1))
- the minimum Rust version is 1.89, up from 1.75, and the edition is 2024. ([#1](https://github.com/base-rs/base-deflate/pull/1))

**Changes**

- Leave the history inherited from zlib-rs out of the release notes. ([#4](https://github.com/base-rs/base-deflate/pull/4))
- Stop zeroing the symbol buffer at every block, which each message flushed on its own paid for. ([#3](https://github.com/base-rs/base-deflate/pull/3))
- Fix the soundness holes and test hazards that the security audit found. ([#2](https://github.com/base-rs/base-deflate/pull/2))
- Fork zlib-rs as base-deflate, with safe stream and message interfaces. ([#1](https://github.com/base-rs/base-deflate/pull/1))
