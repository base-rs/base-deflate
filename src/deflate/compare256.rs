// Released under the zlib License.
// Copyright, 2024, by Ameer Ghani.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2025, by Zachary Dremann.
// Copyright, 2026, by Aadharsh Pannirselvam.
// Copyright, 2026, by Aelin Reidel.
// Copyright, 2026, by Samuel Williams.
// Copyright, 2026, by Sergey "Shnatsel" Davidoff.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

#[cfg(test)]
const MAX_COMPARE_SIZE: usize = 256;

pub fn compare256_slice(src0: &[u8], src1: &[u8]) -> usize {
    let src0 = src0.first_chunk::<256>().unwrap();
    let src1 = src1.first_chunk::<256>().unwrap();

    compare256(src0, src1)
}

/// On aarch64, we compare 64 bytes to start, whereas on other targets, it's
/// 16 (WASM, LoongArch, x86_64 with AVX512) or 32 (x86_64 with AVX2), which
/// makes the optimization here redundant or not worth it.
#[cfg(not(target_arch = "aarch64"))]
pub use compare256_slice as compare256_quick_slice;

/// `compare256_slice` optimized for `deflate_quick`, which finds many short matches.
#[cfg(target_arch = "aarch64")]
#[inline]
pub fn compare256_quick_slice(src0: &[u8], src1: &[u8]) -> usize {
    let src0 = src0.first_chunk::<256>().unwrap();
    let src1 = src1.first_chunk::<256>().unwrap();

    // `neon::compare256` only returns after comparing 64 bytes, so check the first 16 here.
    // Little-endian, so the lowest set bit of the difference is in the first differing byte on
    // either byte order. Upstream reads them native-endian, which is wrong on big-endian aarch64:
    // https://github.com/trifectatechfoundation/zlib-rs/issues/660.
    let a = u128::from_le_bytes(*src0.first_chunk().unwrap());
    let b = u128::from_le_bytes(*src1.first_chunk().unwrap());

    let diff = a ^ b;
    if diff != 0 {
        return (diff.trailing_zeros() / 8) as usize;
    }

    compare256(src0, src1)
}

fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
    #[cfg(feature = "avx512")]
    #[cfg(target_arch = "x86_64")]
    if crate::cpu_features::is_enabled_avx512() {
        // SAFETY: `is_enabled_avx512()` checked the avx512vl and avx512bw target features.
        return unsafe { avx512::compare256(src0, src1) };
    }

    #[cfg(target_arch = "x86_64")]
    if crate::cpu_features::is_enabled_avx2_and_bmi2() {
        // SAFETY: `is_enabled_avx2_and_bmi2()` checked the avx2, bmi1 and bmi2 target features.
        return unsafe { avx2::compare256(src0, src1) };
    }

    #[cfg(target_arch = "aarch64")]
    if crate::cpu_features::is_enabled_neon() {
        // SAFETY: `is_enabled_neon()` checked the neon target feature.
        return unsafe { neon::compare256(src0, src1) };
    }

    #[cfg(all(target_arch = "loongarch64", feature = "lsx"))]
    if crate::cpu_features::is_enabled_lsx() {
        // SAFETY: `is_enabled_lsx()` checked the lsx target feature at run time.
        return unsafe { lsx::compare256(src0, src1) };
    }

    #[cfg(all(target_arch = "powerpc64", feature = "altivec"))]
    if crate::cpu_features::is_enabled_power9_vector() {
        // SAFETY: `is_enabled_power9_vector()` checked the power9-vector target feature at run
        // time.
        return unsafe { power9::compare256(src0, src1) };
    }

    #[cfg(target_arch = "wasm32")]
    if crate::cpu_features::is_enabled_simd128() {
        return wasm32::compare256(src0, src1);
    }

    rust::compare256(src0, src1)
}

/// Each implementation the CPU runs, through the dispatch, against the generic one, with the
/// first difference at every position.
#[test]
#[cfg_attr(miri, ignore = "slow")]
fn every_level_matches_generic() {
    let a: [u8; 256] = core::array::from_fn(|index| (index * 31) as u8);
    crate::cpu_features::test::for_each_level(|| {
        for position in 0..=256 {
            let mut b = a;
            if position < 256 {
                b[position] ^= 0x80;
            }
            assert_eq!(compare256(&a, &b), rust::compare256(&a, &b), "{position}");
            assert_eq!(compare256(&a, &b), position);
            let mut longer = [0; 300];
            longer[..256].copy_from_slice(&b);
            assert_eq!(compare256_quick_slice(&a, &longer), position);
        }
    });
}

/// The first 16 bytes, which `compare256_quick_slice` checks itself on aarch64, and a byte after
/// them. Quick enough for Miri, which is how the big-endian targets run it.
#[test]
fn quick_slice_finds_the_first_difference() {
    let a: [u8; 300] = core::array::from_fn(|index| (index * 31) as u8);
    for position in [0, 1, 7, 8, 15, 16, 255] {
        let mut b = a;
        b[position] ^= 0x80;
        b[position + 1] ^= 0x80;
        assert_eq!(compare256_quick_slice(&a, &b), position, "{position}");
    }
    assert_eq!(compare256_quick_slice(&a, &a), 256);
}

pub fn compare256_rle_slice(byte: u8, src: &[u8]) -> usize {
    rust::compare256_rle(byte, src)
}

mod rust {

    pub fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        // only unrolls 4 iterations; zlib-ng unrolls 8
        src0.iter().zip(src1).take_while(|(x, y)| x == y).count()
    }

    // run-length encoding
    pub fn compare256_rle(byte: u8, src: &[u8]) -> usize {
        assert!(src.len() >= 256, "too short {}", src.len());

        let sv = u64::from_ne_bytes([byte; 8]);
        let mut len = 0;

        // this optimizes well because we statically limit the slice to 256 bytes.
        // the loop gets unrolled 4 times automatically.
        for chunk in src[..256].chunks_exact(8) {
            let mv = u64::from_le_bytes(chunk.try_into().unwrap());

            let diff = sv ^ mv;

            if diff > 0 {
                let match_byte = diff.trailing_zeros() / 8;
                return len + match_byte as usize;
            }

            len += 8
        }

        256
    }

    #[test]
    fn test_compare256() {
        let str1 = [b'a'; super::MAX_COMPARE_SIZE];
        let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

        for i in 0..str1.len() {
            str2[i] = 0;

            let match_len = compare256(&str1, &str2);
            assert_eq!(match_len, i);
            assert_eq!(super::compare256_quick_slice(&str1, &str2), i);

            str2[i] = b'a';
        }
    }

    #[test]
    fn test_compare256_rle() {
        let mut string = [b'a'; super::MAX_COMPARE_SIZE];

        for i in 0..string.len() {
            string[i] = 0;

            let match_len = compare256_rle(b'a', &string);
            assert_eq!(match_len, i);

            string[i] = b'a';
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use core::arch::aarch64::{
        uint8x16x4_t, vceqq_u8, vget_lane_u64, vld4q_u8, vreinterpret_u64_u8, vreinterpretq_u16_u8,
        vrev16q_u8, vshrn_n_u16, vsriq_n_u8,
    };

    /// # Safety
    ///
    /// Behavior is undefined if the `neon` target feature is not enabled
    #[target_feature(enable = "neon")]
    pub unsafe fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        type Chunk = uint8x16x4_t;
        let src0 = src0.chunks_exact(core::mem::size_of::<Chunk>());
        let src1 = src1.chunks_exact(core::mem::size_of::<Chunk>());

        let mut len = 0;

        for (a, b) in src0.zip(src1) {
            // SAFETY: `a` and `b` are 64-byte chunks, which `vld4q_u8` reads without alignment
            // requirements, and the caller guarantees the neon target feature.
            unsafe {
                // Load 4 vectors *deinterleaved* from the two slices
                // e.g. the first vector contains the 0, 4, 8, ... bytes of the input, the
                // second vector contains the 1, 5, 9, ... bytes of the input, etc.
                let a: Chunk = vld4q_u8(a.as_ptr());
                let b: Chunk = vld4q_u8(b.as_ptr());

                // Compare each vector element-wise, each resulting vector will contain
                // 0xFF for equal bytes, and 0x00 for unequal bytes.
                let cmp0 = vceqq_u8(a.0, b.0);
                let cmp1 = vceqq_u8(a.1, b.1);
                let cmp2 = vceqq_u8(a.2, b.2);
                let cmp3 = vceqq_u8(a.3, b.3);

                // Pack bits from the 4 vectors into a single vector to convert to a 64-bit integer.

                // shift the second vector right by one, insert the top bit from the first vector
                // The top two bits each element of the result are from the first and second vector
                let first_two_bits = vsriq_n_u8::<1>(cmp1, cmp0);

                // shift the fourth vector right by one, insert the top bit from the third vector
                // The top two bits each element of the result are from the third and fourth vector
                let last_two_bits = vsriq_n_u8::<1>(cmp3, cmp2);

                // shift last_two_bits (the top two bits of which are from the third and fourth
                // vector) right by 2, insert the top two bits from first_two_bits (the top two
                // bits of which are from the first and second vector).
                // The top four bits of each element of the result are from the
                // first, second, third, and fourth vector
                let first_four_bits = vsriq_n_u8::<2>(last_two_bits, first_two_bits);

                // duplicate the top 4 bits into the bottom 4 bits of each element.
                let bitmask_vector = vsriq_n_u8::<4>(first_four_bits, first_four_bits);

                // Reinterpret as 16-bit integers, and shift right by 4 bits narrowing:
                // shifting right by 4 bits means the top 4 bits of each 16 bit element contains the
                // low 4 bits of the 0th 8-bit element and the high 4 bits of the 1nth 8-bit
                // element. Narrowing takes the top 8 bits of each (16-bit) element.
                let bitmask_vector = if cfg!(target_endian = "big") {
                    // We interpret this as u16 below; on BE swap the bytes around.
                    vrev16q_u8(bitmask_vector)
                } else {
                    bitmask_vector
                };

                let result_vector = vshrn_n_u16::<4>(vreinterpretq_u16_u8(bitmask_vector));

                // Convert the vector to a 64-bit integer, where each bit represents whether
                // the corresponding byte in the original vectors was equal.
                let bitmask = vget_lane_u64::<0>(vreinterpret_u64_u8(result_vector));

                // We reinterpreted the vector as a 64-bit integer, so endianness matters.
                // We want things to be in little-endian (where the least significant bit is in the
                // first byte), but in big-endian, the first vector element will be the most
                // significant byte, so we need to convert to little-endian.
                let bitmask = bitmask.to_le();
                if bitmask != u64::MAX {
                    // Find the first byte that is not equal, which is the first bit that is not set
                    let match_byte = bitmask.trailing_ones();
                    return len + match_byte as usize;
                }

                len += core::mem::size_of::<Chunk>();
            }
        }

        256
    }

    #[test]
    fn test_compare256() {
        if crate::cpu_features::is_enabled_neon() {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                // SAFETY: `is_enabled_neon()` checked the neon target feature.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use core::arch::x86_64::{
        __m256i, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8,
    };

    /// # Safety
    ///
    /// Behavior is undefined if the `avx2`, `bmi1` and `bmi2` target features are not enabled
    #[target_feature(enable = "avx2")]
    #[target_feature(enable = "bmi2")]
    #[target_feature(enable = "bmi1")]
    pub unsafe fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        let src0 = src0.chunks_exact(32);
        let src1 = src1.chunks_exact(32);

        let mut len = 0;

        // SAFETY: each chunk has 32 bytes, which `_mm256_loadu_si256` reads without alignment
        // requirements, and the caller guarantees the avx2 target feature.
        unsafe {
            for (chunk0, chunk1) in src0.zip(src1) {
                let ymm_src0 = _mm256_loadu_si256(chunk0.as_ptr() as *const __m256i);
                let ymm_src1 = _mm256_loadu_si256(chunk1.as_ptr() as *const __m256i);

                // element-wise compare of the 8-bit elements
                let ymm_cmp = _mm256_cmpeq_epi8(ymm_src0, ymm_src1);

                // turn an 32 * 8-bit vector into a 32-bit integer.
                // a bit in the output is one if the corresponding element is non-zero.
                let mask = _mm256_movemask_epi8(ymm_cmp) as u32;

                if mask != 0xFFFFFFFF {
                    let match_byte = mask.trailing_ones();
                    return len + match_byte as usize;
                }

                len += 32;
            }
        }

        256
    }

    #[test]
    fn test_compare256() {
        crate::cpu_features::is_enabled_avx2_and_bmi2().then(|| {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                // SAFETY: `is_enabled_avx2_and_bmi2()` checked the target features at run time.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        });
    }
}

#[cfg(feature = "avx512")]
#[cfg(target_arch = "x86_64")]
mod avx512 {
    use core::arch::x86_64::{
        _mm_cmpeq_epu8_mask, _mm_loadu_si128, _mm512_cmpeq_epu8_mask, _mm512_loadu_si512,
    };

    /// # Safety
    ///
    /// Behavior is undefined if the `avx512vl` and `avx512bw` target features are not enabled
    #[target_feature(enable = "avx512vl")]
    #[target_feature(enable = "avx512bw")]
    pub unsafe fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        // First do a 16byte round before increasing to 64bytes, this reduces the
        // penalty for the short matches, and those are usually the most common ones.
        // This requires us to overlap on the last round, giving a small penalty
        // on matches of 192+ bytes (Still faster than AVX2 though).

        // SAFETY: the loads read 16 bytes at offset 0 and 64 bytes at offsets 16, 80, 144 and
        // 192 of the 256-byte arrays, without alignment requirements, and the caller guarantees
        // the avx512vl and avx512bw target features.
        unsafe {
            // 16 bytes
            let xmm_src0_0 = _mm_loadu_si128(src0.as_ptr().cast());
            let xmm_src1_0 = _mm_loadu_si128(src1.as_ptr().cast());
            let mask_0 = u32::from(_mm_cmpeq_epu8_mask(xmm_src0_0, xmm_src1_0)); // zero-extended to use __builtin_ctz
            if mask_0 != 0x0000FFFF {
                // There is potential for using __builtin_ctzg/__builtin_ctzs/_tzcnt_u16/__tzcnt_u16 here
                let match_byte = mask_0.trailing_ones();
                return match_byte as usize;
            }

            // 64 bytes
            let zmm_src0_1 = _mm512_loadu_si512(src0[16..].as_ptr().cast());
            let zmm_src1_1 = _mm512_loadu_si512(src1[16..].as_ptr().cast());
            let mask_1 = _mm512_cmpeq_epu8_mask(zmm_src0_1, zmm_src1_1);
            if mask_1 != 0xFFFFFFFFFFFFFFFF {
                let match_byte = mask_1.trailing_ones();
                return 16 + match_byte as usize;
            }

            // 64 bytes
            let zmm_src0_2 = _mm512_loadu_si512(src0[80..].as_ptr().cast());
            let zmm_src1_2 = _mm512_loadu_si512(src1[80..].as_ptr().cast());
            let mask_2 = _mm512_cmpeq_epu8_mask(zmm_src0_2, zmm_src1_2);
            if mask_2 != 0xFFFFFFFFFFFFFFFF {
                let match_byte = mask_2.trailing_ones();
                return 80 + match_byte as usize;
            }

            // 64 bytes
            let zmm_src0_3 = _mm512_loadu_si512(src0[144..].as_ptr().cast());
            let zmm_src1_3 = _mm512_loadu_si512(src1[144..].as_ptr().cast());
            let mask_3 = _mm512_cmpeq_epu8_mask(zmm_src0_3, zmm_src1_3);
            if mask_3 != 0xFFFFFFFFFFFFFFFF {
                let match_byte = mask_3.trailing_ones();
                return 144 + match_byte as usize;
            }

            // 64 bytes (overlaps the previous 16 bytes for fast tail processing)
            let zmm_src0_4 = _mm512_loadu_si512(src0[192..].as_ptr().cast());
            let zmm_src1_4 = _mm512_loadu_si512(src1[192..].as_ptr().cast());
            let mask_4 = _mm512_cmpeq_epu8_mask(zmm_src0_4, zmm_src1_4);
            if mask_4 != 0xFFFFFFFFFFFFFFFF {
                let match_byte = mask_4.trailing_ones();
                return 192 + match_byte as usize;
            }
        }

        256
    }

    #[test]
    fn test_compare256() {
        crate::cpu_features::is_enabled_avx512().then(|| {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                // SAFETY: `is_enabled_avx512()` checked the target features at run time.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        });
    }
}

#[cfg(all(target_arch = "loongarch64", feature = "lsx"))]
#[allow(
    clippy::incompatible_msrv,
    reason = "the `lsx` feature needs Rust 1.101, which made LoongArch's intrinsics stable"
)]
mod lsx {
    use core::arch::loongarch64::{lsx_vld, lsx_vmskltz_b, lsx_vpickve2gr_w, lsx_vseq_b};

    #[target_feature(enable = "lsx")]
    pub fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        let src0 = src0.chunks_exact(16);
        let src1 = src1.chunks_exact(16);

        let mut len = 0;

        // SAFETY: each chunk has 16 bytes, which `lsx_vld` reads without alignment requirements,
        // and this function's target feature enables lsx.
        unsafe {
            for (chunk0, chunk1) in src0.zip(src1) {
                let a = lsx_vld::<0>(chunk0.as_ptr() as *const i8);
                let b = lsx_vld::<0>(chunk1.as_ptr() as *const i8);

                // element-wise compare of the 8-bit elements
                // 0xff if equal, otherwise 0
                let v = lsx_vseq_b(a, b);

                // bootleg movemask implementation
                let mask = lsx_vpickve2gr_w::<0>(lsx_vmskltz_b(v));

                if mask != 0xFFFF {
                    let match_byte = mask.trailing_ones();
                    return len + match_byte as usize;
                }

                len += 16;
            }
        }

        256
    }

    #[test]
    fn test_compare256() {
        if crate::cpu_features::is_enabled_lsx() {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                // SAFETY: `is_enabled_lsx()` checked the lsx target feature at run time.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        }
    }
}

#[cfg(all(target_arch = "powerpc64", feature = "altivec"))]
mod power9 {
    use core::arch::powerpc64::{
        vec_cmpne, vec_cntlz_lsbb, vec_xl, vector_bool_char, vector_unsigned_char,
    };
    use core::mem::transmute;

    #[target_feature(enable = "power9-vector")]
    pub fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        let src0 = src0.chunks_exact(16);
        let src1 = src1.chunks_exact(16);

        let mut len = 0;

        // SAFETY: each chunk has 16 bytes, which `vec_xl` reads without alignment requirements,
        // and this function's target feature enables power9-vector. The transmute is between
        // two 16-byte vector types for which every bit pattern is valid.
        unsafe {
            for (chunk0, chunk1) in src0.zip(src1) {
                // AltiVec requires aligned loads and will silently round down
                // the address, so use the unaligned VSX loads.
                let a = vec_xl(0, chunk0.as_ptr());
                let b = vec_xl(0, chunk1.as_ptr());

                // Every byte in vc will either be all ones or all zeroes
                // Ones if the elements are not equal, zero if they are equal
                let vc = vec_cmpne(a, b);

                // ...therefore the number of consecutive bytes where the LSB
                // is zero is the length of the match
                let match_len =
                    vec_cntlz_lsbb(transmute::<vector_bool_char, vector_unsigned_char>(vc))
                        as usize;

                if match_len != 16 {
                    return len + match_len;
                }

                len += 16;
            }
        }

        256
    }

    #[test]
    fn test_compare256() {
        if crate::cpu_features::is_enabled_power9_vector() {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                // SAFETY: `is_enabled_power9_vector()` checked the target feature at run time.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm32 {
    use core::arch::wasm32::{u8x16_bitmask, u8x16_eq, v128, v128_load};

    #[target_feature(enable = "simd128")]
    pub fn compare256(src0: &[u8; 256], src1: &[u8; 256]) -> usize {
        let src0 = src0.chunks_exact(16);
        let src1 = src1.chunks_exact(16);

        let mut len = 0;

        for (chunk0, chunk1) in src0.zip(src1) {
            // SAFETY: these are valid pointers to slice data, 16 bytes each, and `v128_load` reads
            // without alignment requirements.
            let v128_src0 = unsafe { v128_load(chunk0.as_ptr() as *const v128) };
            // SAFETY: as above.
            let v128_src1 = unsafe { v128_load(chunk1.as_ptr() as *const v128) };

            let v128_cmp = u8x16_eq(v128_src0, v128_src1);
            let mask = u8x16_bitmask(v128_cmp);

            if mask != 0xFFFF {
                let match_byte = mask.trailing_ones();
                return len + match_byte as usize;
            }

            len += 16;
        }

        256
    }

    #[test]
    fn test_compare256() {
        if crate::cpu_features::is_enabled_simd128() {
            let str1 = [b'a'; super::MAX_COMPARE_SIZE];
            let mut str2 = [b'a'; super::MAX_COMPARE_SIZE];

            for i in 0..str1.len() {
                str2[i] = 0;

                #[allow(
                    unused_unsafe,
                    reason = "the call is safe when simd128 is enabled at compile time"
                )]
                // SAFETY: `is_enabled_simd128()` checked the simd128 target feature.
                let match_len = unsafe { compare256(&str1, &str2) };
                assert_eq!(match_len, i);

                str2[i] = b'a';
            }
        }
    }
}
