// Released under the zlib License.
// Copyright, 2024, by Ameer Ghani.
// Copyright, 2024, by Bram Tweedegolf.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2025, by Brian Pane.
// Copyright, 2026, by Aelin Reidel.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! The adler32 checksum algorithm.

#[cfg(target_arch = "x86_64")]
mod avx2;
#[cfg(feature = "avx512")]
#[cfg(target_arch = "x86_64")]
mod avx512;
#[cfg(feature = "avx512")]
#[cfg(target_arch = "x86_64")]
mod avx512_vnni;
mod generic;
#[cfg(all(target_arch = "loongarch64", feature = "lsx"))]
#[allow(
    clippy::incompatible_msrv,
    reason = "the `lsx` feature needs Rust 1.101, which made LoongArch's intrinsics stable"
)]
mod lsx;
#[cfg(target_arch = "aarch64")]
mod neon;
#[cfg(any(target_arch = "wasm32", target_arch = "wasm64"))]
mod wasm;

pub fn adler32(start_checksum: u32, data: &[u8]) -> u32 {
    #[cfg(feature = "avx512")]
    #[cfg(target_arch = "x86_64")]
    if crate::cpu_features::is_enabled_avx512_vnni() {
        // SAFETY: `is_enabled_avx512_vnni()` checked the avx512bw and avx512vnni target features.
        return unsafe { avx512_vnni::adler32_avx512(start_checksum, data) };
    }

    #[cfg(feature = "avx512")]
    #[cfg(target_arch = "x86_64")]
    if crate::cpu_features::is_enabled_avx512() {
        // SAFETY: `is_enabled_avx512()` checked the avx512f and avx512bw target features.
        return unsafe { avx512::adler32_avx512(start_checksum, data) };
    }

    #[cfg(target_arch = "x86_64")]
    if crate::cpu_features::is_enabled_avx2_and_bmi2() {
        return avx2::adler32_avx2(start_checksum, data);
    }

    #[cfg(target_arch = "aarch64")]
    if crate::cpu_features::is_enabled_neon() {
        return self::neon::adler32_neon(start_checksum, data);
    }

    #[cfg(any(target_arch = "wasm32", target_arch = "wasm64"))]
    if crate::cpu_features::is_enabled_simd128() {
        return self::wasm::adler32_wasm(start_checksum, data);
    }

    #[cfg(all(target_arch = "loongarch64", feature = "lsx"))]
    if crate::cpu_features::is_enabled_lsx() {
        return self::lsx::adler32_lsx(start_checksum, data);
    }

    generic::adler32_rust(start_checksum, data)
}

pub(crate) fn adler32_fold_copy(start_checksum: u32, dst: &mut [u8], src: &[u8]) -> u32 {
    debug_assert!(dst.len() >= src.len(), "{} < {}", dst.len(), src.len());

    // integrating the memcpy into the adler32 function did not have any benefits, and in fact was
    // a bit slower for very small chunk sizes.
    dst[..src.len()].copy_from_slice(src);
    adler32(start_checksum, src)
}

// inefficient but correct, useful for testing
#[cfg(test)]
fn naive_adler32(start_checksum: u32, data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521; // Largest prime smaller than 2^16

    let mut a = start_checksum & 0xFFFF;
    let mut b = (start_checksum >> 16) & 0xFFFF;

    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }

    (b << 16) | a
}

const BASE: u32 = 65521; /* largest prime smaller than 65536 */
const NMAX: u32 = 5552;

#[cfg(test)]
mod test {
    use super::*;

    /// Bytes from a xorshift generator, with runs so that matches and literals both occur.
    fn bytes(size: usize, mut state: u64) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(size);
        while bytes.len() < size {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let run = (state >> 60) as usize;
            bytes.extend(core::iter::repeat_n(state as u8, run.max(1)));
        }
        bytes.truncate(size);
        bytes
    }

    /// Each implementation the CPU runs, through the dispatch, against the generic one, at every
    /// alignment and at sizes around each implementation's block sizes.
    #[test]
    #[cfg_attr(miri, ignore = "slow")]
    fn every_level_matches_generic() {
        let data = bytes(70_000, 0x9e37_79b9_7f4a_7c15);
        crate::cpu_features::test::for_each_level(|| {
            for offset in 0..64 {
                for size in [
                    0, 1, 15, 16, 31, 32, 63, 64, 65, 127, 128, 129, 1000, 5552, 5553, 66_000,
                ] {
                    let data = &data[offset..][..size];
                    for start in [1, 0x1234_5678] {
                        assert_eq!(
                            adler32(start, data),
                            generic::adler32_rust(start, data),
                            "{offset} {size}"
                        );
                    }
                }
            }
            let mut copy = vec![0; 1000];
            assert_eq!(
                adler32_fold_copy(1, &mut copy, &data[..1000]),
                generic::adler32_rust(1, &data[..1000])
            );
            assert_eq!(copy, &data[..1000]);
        });
    }

    #[test]
    fn naive_is_fancy_small_inputs() {
        for i in 0..128 {
            let v = (0u8..i).collect::<Vec<_>>();
            assert_eq!(naive_adler32(1, &v), generic::adler32_rust(1, &v));
        }
    }

    #[test]
    fn test_adler32_combine() {
        ::quickcheck::quickcheck(test as fn(_) -> _);

        fn test(data: Vec<u8>) -> bool {
            // The first byte picks the chunk size; empty data has no chunks.
            let buf_size = Ord::max(data.first().copied().unwrap_or(1), 1) as usize;

            let mut adler1 = 1;
            let mut adler2 = 1;

            for chunk in data.chunks(buf_size) {
                adler1 = adler32(adler1, chunk);
            }

            adler2 = adler32(adler2, &data);

            assert_eq!(adler1, adler2);

            true
        }
    }
}
