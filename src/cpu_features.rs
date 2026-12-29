// Released under the zlib License.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2025, by Folkert de Vries.
// Copyright, 2025, by Fabian Grünbichler.
// Copyright, 2026, by Aelin Reidel.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Which SIMD implementations the CPU can run.
//!
//! The CPU is queried once, by [`detect`], which making a compressor or decompressor calls; the
//! answer is kept in one static. Each `is_enabled_*` function then reads that static and tests a
//! bit, the same cost as loading a cached function pointer, and never queries the CPU. A feature
//! enabled at compile time is a constant, so its checks fold away. Before [`detect`] has run,
//! only compile-time features count, so every caller is sound and falls back to the generic
//! implementations.

#![allow(dead_code)]

pub struct CpuFeatures;

impl CpuFeatures {
    pub const NONE: usize = 0;
    pub const AVX2: usize = 1;
}

/// One bit per implementation level, each standing for every target feature that level needs.
mod bit {
    pub const AVX2_AND_BMI2: u32 = 1 << 0;
    pub const AVX512: u32 = 1 << 1;
    pub const AVX512_VNNI: u32 = 1 << 2;
    pub const PCLMULQDQ: u32 = 1 << 3;
    pub const VPCLMULQDQ: u32 = 1 << 4;
    pub const NEON: u32 = 1 << 5;
    pub const CRC: u32 = 1 << 6;
    pub const LSX: u32 = 1 << 7;
    pub const ALTIVEC: u32 = 1 << 8;
    pub const POWER9_VECTOR: u32 = 1 << 9;
    /// Set once detection has run, so that a CPU with none of the features isn't queried again.
    pub const DETECTED: u32 = 1 << 31;
}

/// The levels enabled at compile time.
const COMPILED: u32 = {
    let mut bits = 0;
    if cfg!(all(
        target_feature = "avx2",
        target_feature = "bmi1",
        target_feature = "bmi2"
    )) {
        bits |= bit::AVX2_AND_BMI2;
    }
    if cfg!(all(
        target_feature = "avx512f",
        target_feature = "avx512bw",
        target_feature = "avx512vl"
    )) {
        bits |= bit::AVX512;
        if cfg!(target_feature = "avx512vnni") {
            bits |= bit::AVX512_VNNI;
        }
    }
    if cfg!(all(target_feature = "pclmulqdq", target_feature = "sse4.1")) {
        bits |= bit::PCLMULQDQ;
        if cfg!(all(
            target_feature = "vpclmulqdq",
            target_feature = "avx512f"
        )) {
            bits |= bit::VPCLMULQDQ;
        }
    }
    if cfg!(target_feature = "neon") {
        bits |= bit::NEON;
    }
    if cfg!(target_feature = "crc") {
        bits |= bit::CRC;
    }
    if cfg!(target_feature = "lsx") {
        bits |= bit::LSX;
    }
    if cfg!(target_feature = "altivec") {
        bits |= bit::ALTIVEC;
    }
    if cfg!(target_feature = "power9-vector") {
        bits |= bit::POWER9_VECTOR;
    }
    bits
};

#[cfg(feature = "std")]
static DETECTED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Queries the CPU, once per process; later calls only read whether it has been.
///
/// Every thread reads either nothing, and so the generic implementations, or the whole answer,
/// since it is stored in one write.
pub fn detect() {
    #[cfg(feature = "std")]
    if DETECTED.load(core::sync::atomic::Ordering::Relaxed) == 0 {
        DETECTED.store(
            bit::DETECTED | query(),
            core::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// The levels the CPU has.
#[cfg(feature = "std")]
#[cold]
fn query() -> u32 {
    let mut bits = 0;

    #[cfg(target_arch = "x86_64")]
    {
        use std::is_x86_feature_detected as has;
        if has!("avx2") && has!("bmi1") && has!("bmi2") {
            bits |= bit::AVX2_AND_BMI2;
        }
        if has!("avx512f") && has!("avx512bw") && has!("avx512vl") {
            bits |= bit::AVX512;
            if has!("avx512vnni") {
                bits |= bit::AVX512_VNNI;
            }
        }
        if has!("pclmulqdq") && has!("sse4.1") {
            bits |= bit::PCLMULQDQ;
            if has!("vpclmulqdq") && has!("avx512f") {
                bits |= bit::VPCLMULQDQ;
            }
        }
    }

    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            bits |= bit::NEON;
        }
        if std::arch::is_aarch64_feature_detected!("crc") {
            bits |= bit::CRC;
        }
    }

    // FIXME: Remove lsx feature guard once MSRV is 1.89.0 or higher
    #[cfg(all(target_arch = "loongarch64", feature = "lsx"))]
    if std::arch::is_loongarch_feature_detected!("lsx") {
        bits |= bit::LSX;
    }

    #[cfg(all(target_arch = "powerpc64", feature = "altivec"))]
    {
        if std::arch::is_powerpc_feature_detected!("altivec") {
            bits |= bit::ALTIVEC;
        }
        if std::arch::is_powerpc_feature_detected!("power9-vector") {
            bits |= bit::POWER9_VECTOR;
        }
    }

    bits
}

/// The levels detected at run time, which a unit test may narrow on its own thread.
#[inline(always)]
fn detected() -> u32 {
    // Unit tests call the implementations without making a compressor first.
    #[cfg(all(test, feature = "std"))]
    detect();

    #[cfg(feature = "std")]
    let bits = DETECTED.load(core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "std"))]
    let bits = 0;

    #[cfg(all(test, feature = "std"))]
    let bits = bits & test::MASK.with(core::cell::Cell::get);

    bits
}

#[inline(always)]
fn has(bits: u32) -> bool {
    COMPILED & bits == bits || detected() & bits == bits
}

#[inline(always)]
pub fn is_enabled_sse() -> bool {
    cfg!(target_feature = "sse")
}

#[inline(always)]
pub fn is_enabled_avx2_and_bmi2() -> bool {
    cfg!(target_arch = "x86_64") && has(bit::AVX2_AND_BMI2)
}

/// AVX-512 F, BW and VL, which every CPU with AVX-512 BW has.
#[inline(always)]
pub fn is_enabled_avx512() -> bool {
    cfg!(target_arch = "x86_64") && has(bit::AVX512)
}

/// AVX-512 F, BW, VL and VNNI.
#[inline(always)]
pub fn is_enabled_avx512_vnni() -> bool {
    cfg!(target_arch = "x86_64") && has(bit::AVX512 | bit::AVX512_VNNI)
}

/// PCLMULQDQ and SSE 4.1.
#[inline(always)]
pub fn is_enabled_pclmulqdq() -> bool {
    cfg!(target_arch = "x86_64") && has(bit::PCLMULQDQ)
}

/// VPCLMULQDQ and AVX-512 F, as well as PCLMULQDQ and SSE 4.1.
#[inline(always)]
pub fn is_enabled_vpclmulqdq() -> bool {
    cfg!(target_arch = "x86_64") && has(bit::PCLMULQDQ | bit::VPCLMULQDQ)
}

#[inline(always)]
pub fn is_enabled_neon() -> bool {
    cfg!(target_arch = "aarch64") && has(bit::NEON)
}

#[inline(always)]
pub fn is_enabled_crc() -> bool {
    cfg!(target_arch = "aarch64") && has(bit::CRC)
}

#[inline(always)]
pub fn is_enabled_lsx() -> bool {
    cfg!(all(target_arch = "loongarch64", feature = "lsx")) && has(bit::LSX)
}

#[inline(always)]
pub fn is_enabled_altivec() -> bool {
    cfg!(all(target_arch = "powerpc64", feature = "altivec")) && has(bit::ALTIVEC)
}

#[inline(always)]
pub fn is_enabled_power9_vector() -> bool {
    cfg!(all(target_arch = "powerpc64", feature = "altivec")) && has(bit::POWER9_VECTOR)
}

#[inline(always)]
pub fn is_enabled_simd128() -> bool {
    cfg!(all(target_arch = "wasm32", target_feature = "simd128"))
}

#[cfg(all(test, feature = "std"))]
pub mod test {
    use core::cell::Cell;

    std::thread_local! {
        /// The run-time levels this thread may use.
        pub(super) static MASK: Cell<u32> = const { Cell::new(u32::MAX) };
    }

    /// Runs `f` once for each run-time level the CPU has, with that level and those above it
    /// hidden, and once with all of them, so that each dispatch reaches every implementation
    /// the CPU can run, its generic one included. Levels enabled at compile time stay enabled.
    pub fn for_each_level(mut f: impl FnMut()) {
        super::detect();
        let detected = super::detected() & !super::bit::DETECTED;
        let levels = (0..31)
            .map(|index| 1 << index)
            .filter(|bit| detected & bit != 0);
        for level in levels.chain([u32::MAX]) {
            // Every level below this one, so that each run differs by one.
            let mask = super::bit::DETECTED | detected & (level - 1);
            let mask = if level == u32::MAX { u32::MAX } else { mask };
            let previous = MASK.with(|cell| cell.replace(mask));
            f();
            MASK.with(|cell| cell.set(previous));
        }
    }

    /// Every level compresses to the same bytes and decompresses them, in each format, with a
    /// window small enough that the hash table slides.
    #[test]
    #[cfg_attr(miri, ignore = "slow")]
    fn every_level_compresses_alike() {
        use crate::{
            Compressor, CompressorOptions, Decompressor, DecompressorOptions, Flush, Format,
        };

        let mut data = Vec::new();
        let mut state = 0x853c_49e6_748f_ea9bu64;
        while data.len() < 200_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let word = [b"alpha ", b"beta  ", b"gamma ", b"delta "][(state >> 62) as usize];
            data.extend_from_slice(word);
            data.push(state as u8);
        }

        for format in [Format::Raw, Format::Zlib, Format::Gzip] {
            for (level, window_bits) in [(1, 9), (6, 9), (9, 15), (0, 15)] {
                let options = CompressorOptions {
                    format,
                    level,
                    window_bits,
                    ..CompressorOptions::default()
                };
                let mut expected = None;
                for_each_level(|| {
                    let mut compressor = Compressor::new(options).unwrap();
                    let mut compressed = vec![0; compressor.bound(data.len())];
                    let progress = compressor
                        .compress(&data, &mut compressed, Flush::Finish)
                        .unwrap();
                    assert!(progress.finished);
                    compressed.truncate(progress.written_size);
                    match &expected {
                        None => expected = Some(compressed.clone()),
                        Some(expected) => assert_eq!(&compressed, expected, "{options:?}"),
                    }

                    let mut decompressor = Decompressor::new(DecompressorOptions {
                        format,
                        window_bits,
                        size_limit: None,
                    })
                    .unwrap();
                    // Small outputs, so that matches are copied in every way the writer has.
                    let mut output = Vec::new();
                    let mut input = &compressed[..];
                    let mut room = [0; 1000];
                    loop {
                        let progress = decompressor.decompress(input, &mut room).unwrap();
                        input = &input[progress.read_size..];
                        output.extend_from_slice(&room[..progress.written_size]);
                        if progress.finished {
                            break;
                        }
                    }
                    assert!(output == data, "{options:?}");
                });
            }
        }
    }

    #[test]
    fn detects_once() {
        super::detect();
        let first = super::detected();
        assert_ne!(first & super::bit::DETECTED, 0);
        super::detect();
        assert_eq!(super::detected(), first);
    }

    #[test]
    fn levels_hide_features() {
        let mut runs = 0;
        let mut generic = false;
        for_each_level(|| {
            runs += 1;
            generic |= !super::is_enabled_avx2_and_bmi2()
                && !super::is_enabled_pclmulqdq()
                && !super::is_enabled_neon();
        });
        assert!(runs >= 1);
        // The first run hides every run-time level.
        assert!(generic || super::COMPILED != 0);
    }
}
