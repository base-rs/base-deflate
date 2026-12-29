// Released under the zlib License.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Inputs from zlib-ng's regression tests for CVE-2018-25032 and its GitHub issue 382.
//!
//! Derived from zlib-rs's `test-libz-rs-sys/src/zlib_ng_cve.rs`.

mod support;

use base_deflate::{CompressorOptions, Format};
use support::{compress, decompress, ng_compress, ng_decompress, ng_hash};

/// Compresses with memory level 1, the smallest symbol buffer, compares with zlib-ng, and checks
/// the round trip.
fn cve_test(input: &[u8]) {
    let options = CompressorOptions {
        format: Format::Zlib,
        window_bits: 15,
        memory_level: 1,
        ..CompressorOptions::default()
    };

    let compressed = compress(input, ng_hash(options));
    assert_eq!(compressed, ng_compress(input, ng_hash(options)));
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);

    // With base-deflate's own hash table, the bytes may differ; they must still round-trip.
    let compressed = compress(input, options);
    assert_eq!(decompress(&compressed, Format::Zlib, 15).unwrap(), input);
    assert_eq!(ng_decompress(&compressed, Format::Zlib, 15).unwrap(), input);
}

#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn zlib_ng_cve_2018_25032_default() {
    const DEFAULT: &str = include_str!("data/zlib-ng/CVE-2018-25032/default.txt");
    cve_test(DEFAULT.as_bytes())
}

#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn zlib_ng_cve_2018_25032_fixed() {
    const FIXED: &str = include_str!("data/zlib-ng/CVE-2018-25032/fixed.txt");
    cve_test(FIXED.as_bytes())
}

#[test]
#[cfg_attr(miri, ignore = "calls zlib-ng")]
#[cfg_attr(
    all(target_arch = "aarch64", target_endian = "big"),
    ignore = "zlib-ng is wrong on big-endian aarch64"
)]
fn zlib_ng_gh_382() {
    const DEFNEG: &[u8] = include_bytes!("data/zlib-ng/GH-382/defneg3.dat");
    cve_test(DEFNEG)
}
