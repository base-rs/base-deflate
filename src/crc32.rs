// Released under the zlib License.
// Copyright, 2024, by Ameer Ghani.
// Copyright, 2024, by Andrei Homescu.
// Copyright, 2024, by Bram Tweedegolf.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2025, by Brian Pane.
// Copyright, 2025, by Jeff Vander Stoep.
// Copyright, 2026, by Aelin Reidel.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! The crc32 checksum algorithm.

use crate::CRC32_INITIAL_VALUE;

#[cfg(target_arch = "aarch64")]
pub(crate) mod acle;
mod braid;
#[cfg(any(target_arch = "aarch64", target_arch = "loongarch64", test))]
mod combine;
#[cfg(target_arch = "loongarch64")]
mod loongarch;
#[cfg(target_arch = "x86_64")]
mod pclmulqdq;
#[cfg(target_arch = "x86_64")]
#[cfg(feature = "vpclmulqdq")]
mod vpclmulqdq;

pub fn crc32(start: u32, buf: &[u8]) -> u32 {
    /* For lens < 64, crc32_braid method is faster. The CRC32 instruction for
     * these short lengths might also prove to be effective */
    if buf.len() < 64 {
        return crc32_braid(start, buf);
    }

    let mut crc_state = Crc32Fold::new_with_initial(start);
    crc_state.fold(buf, start);
    crc_state.finish()
}

fn crc32_braid(start: u32, buf: &[u8]) -> u32 {
    braid::crc32_braid::<5>(start, buf)
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub struct Crc32Fold {
    #[cfg(target_arch = "x86_64")]
    fold: pclmulqdq::Accumulator,
    value: u32,
}

#[cfg(not(test))]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Crc32Fold {
    #[cfg(target_arch = "x86_64")]
    fold: pclmulqdq::Accumulator,
    value: u32,
}

impl Default for Crc32Fold {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32Fold {
    pub const fn new() -> Self {
        Self::new_with_initial(CRC32_INITIAL_VALUE)
    }

    pub const fn new_with_initial(initial: u32) -> Self {
        Self {
            #[cfg(target_arch = "x86_64")]
            fold: pclmulqdq::Accumulator::new(),
            value: initial,
        }
    }

    pub fn fold(&mut self, src: &[u8], _start: u32) {
        crate::cfg_select! {
            target_arch = "x86_64" => {
                if crate::cpu_features::is_enabled_pclmulqdq() {
                    // SAFETY: `is_enabled_pclmulqdq()` checked the pclmulqdq and sse4.1 target
                    // features at run time, and sse2 is part of x86_64.
                    return unsafe { self.fold.fold(src, _start) };
                }
            }
            target_arch = "aarch64" => {
                if crate::cpu_features::is_enabled_crc() {
                    // SAFETY: `is_enabled_crc()` checked the crc target feature at run time.
                    self.value = unsafe { self::acle::crc32_acle_aarch64(self.value, src) };
                    return;
                }
            }
            target_arch = "loongarch64" => {
                // On loongarch64 no target feature is needed for crc instructions.
                if true {
                    // NOTE: the start value is ignored.
                    self.value = self::loongarch::crc32_loongarch64(self.value, src);
                    return;
                }
            }
            _ => { /* fall through */ }
        }

        // NOTE: the start value is ignored.
        self.value = braid::crc32_braid::<5>(self.value, src);
    }

    pub fn fold_copy(&mut self, dst: &mut [u8], src: &[u8]) {
        #[cfg(target_arch = "x86_64")]
        if crate::cpu_features::is_enabled_pclmulqdq() {
            // SAFETY: `is_enabled_pclmulqdq()` checked the pclmulqdq and sse4.1 target features
            // at run time, and sse2 is part of x86_64.
            return unsafe { self.fold.fold_copy(dst, src) };
        }

        self.fold(src, 0);
        dst[..src.len()].copy_from_slice(src);
    }

    pub fn finish(self) -> u32 {
        #[cfg(target_arch = "x86_64")]
        if crate::cpu_features::is_enabled_pclmulqdq() {
            // SAFETY: `is_enabled_pclmulqdq()` checked the pclmulqdq and sse4.1 target features
            // at run time, and sse2 is part of x86_64.
            return unsafe { self.fold.finish() };
        }

        self.value
    }
}

/// The CRC-32 the tests check against: crc32fast's.
#[cfg(test)]
#[cfg(not(all(target_arch = "aarch64", target_endian = "big")))]
pub(crate) fn reference(start: u32, data: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(start);
    hasher.update(data);
    hasher.finalize()
}

/// The CRC-32 the tests check against on big-endian aarch64, where crc32fast is wrong: it passes
/// words to `__crc32d` in native byte order. The definition, a bit at a time.
#[cfg(test)]
#[cfg(all(target_arch = "aarch64", target_endian = "big"))]
pub(crate) fn reference(start: u32, data: &[u8]) -> u32 {
    let mut crc = !start;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
mod test {
    use braid::crc32_braid;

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

    /// Each implementation the CPU runs, through the dispatch, against the braid, at every
    /// alignment and at sizes around the 16-, 64- and 256-byte folds, in one call, in pieces and
    /// while copying.
    #[test]
    #[cfg_attr(miri, ignore = "slow")]
    fn every_level_matches_braid() {
        let data = bytes(8_000, 0x2545_f491_4f6c_dd1d);
        crate::cpu_features::test::for_each_level(|| {
            for offset in 0..64 {
                for size in [
                    0, 1, 15, 16, 31, 47, 63, 64, 65, 255, 256, 257, 511, 1000, 4097,
                ] {
                    let data = &data[offset..][..size];
                    for start in [0, 0x1234_5678] {
                        let expected = crc32_braid::<5>(start, data);
                        assert_eq!(crc32(start, data), expected, "{offset} {size}");
                    }

                    // As the engine folds a stream: from the initial value, piece by piece.
                    let mut fold = Crc32Fold::new();
                    for piece in data.chunks(300) {
                        fold.fold(piece, 0);
                    }
                    assert_eq!(
                        fold.finish(),
                        crc32_braid::<5>(0, data),
                        "{offset} {size} in pieces"
                    );

                    let mut copy = vec![0; size];
                    let mut fold = Crc32Fold::new();
                    fold.fold_copy(&mut copy, data);
                    assert_eq!(
                        fold.finish(),
                        crc32_braid::<5>(0, data),
                        "{offset} {size} copied"
                    );
                    assert_eq!(copy, data);
                }
            }
        });
    }

    use super::*;

    const INPUT: [u8; 1024] = {
        let mut array = [0; 1024];
        let mut i = 0;
        while i < array.len() {
            array[i] = i as u8;
            i += 1;
        }

        array
    };

    #[test]
    fn test_crc32_fold() {
        // input large enough to trigger the SIMD
        let expected = crate::crc32::reference(CRC32_INITIAL_VALUE, &INPUT);
        assert_eq!(crc32(CRC32_INITIAL_VALUE, &INPUT), expected);
    }

    #[test]
    fn test_crc32_fold_align() {
        // SIMD algorithm is sensitive to alignment;
        for i in 0..16 {
            for start in [CRC32_INITIAL_VALUE, 42] {
                let expected = crate::crc32::reference(start, &INPUT[i..]);
                assert_eq!(
                    crc32(start, &INPUT[i..]),
                    expected,
                    "offset = {i}, start = {start}"
                );
            }
        }
    }

    quickcheck::quickcheck! {
        fn crc_fold_is_the_reference(v: Vec<u8>, start: u32) -> bool {
            let expected = crate::crc32::reference(start, &v);

            let a = crc32(start, &v) ;
            let b = expected;

            a == b
        }
    }

    #[test]
    fn chunked() {
        const INPUT: &[&[u8]] = &[
            &[116],
            &[111, 107, 105, 111, 44, 32, 97, 115],
            &[121, 110, 99, 45, 115, 116, 100, 44],
            &[32, 97, 110, 100, 32, 115, 109, 111],
            &[108, 46, 32, 89, 111, 117, 226, 128],
            &[153, 118, 101, 32, 112, 114, 111, 98],
            &[97, 98, 108, 121, 32, 117, 115, 101],
            &[100, 32, 116, 104, 101, 109, 32, 97],
            &[116, 32, 115, 111, 109, 101, 32, 112],
            &[111, 105, 110, 116, 44, 32, 101, 105],
            &[116, 104, 101, 114, 32, 100, 105, 114],
            &[101, 99, 116, 108, 121, 32, 111, 114],
            &[0],
        ];

        const START: u32 = 2380683574;

        let mut in_chunks = START;
        for chunk in INPUT {
            in_chunks = crc32(in_chunks, chunk);
        }

        let flattened: Vec<_> = INPUT.iter().copied().flatten().copied().collect();
        let flat = crc32(START, &flattened);

        assert_eq!(in_chunks, flat);
    }

    #[test]
    fn nasty_alignment() {
        const START: u32 = 2380683574;

        const FLAT: &[u8] = &[
            116, 111, 107, 105, 111, 44, 32, 97, 115, 121, 110, 99, 45, 115, 116, 100, 44, 32, 97,
            110, 100, 32, 115, 109, 111, 108, 46, 32, 89, 111, 117, 226, 128, 153, 118, 101, 32,
            112, 114, 111, 98, 97, 98, 108, 121, 32, 117, 115, 101, 100, 32, 116, 104, 101, 109,
            32, 97, 116, 32, 115, 111, 109, 101, 32, 112, 111, 105, 110, 116, 44, 32, 101, 105,
            116, 104, 101, 114, 32, 100, 105, 114, 101, 99, 116, 108, 121, 32, 111, 114, 0,
        ];

        let mut i = 0;
        let mut flat = FLAT.to_vec();
        while flat[i..].as_ptr() as usize % 16 != 15 {
            flat.insert(0, 0);
            i += 1;
        }

        let flat = &flat[i..];

        assert_eq!(crc32_braid::<5>(START, flat), crc32(START, flat));
        assert_eq!(crc32(2380683574, flat), 1175758345);
    }

    #[test]
    #[cfg_attr(
        not(target_arch = "x86_64"),
        ignore = "pclmulqdq is only used on x86_64"
    )]
    #[cfg_attr(not(miri), should_panic)]
    #[cfg_attr(miri, cfg_attr(target_feature = "pclmulqdq", should_panic))]
    fn crc32_fold_oob() {
        // Without PCLMULQDQ nothing reads past the buffer, so there is nothing to check.
        #[cfg(target_arch = "x86_64")]
        crate::cpu_features::is_enabled_pclmulqdq().then(|| {
            // At least 31 bytes, the first clause of the first of the `assert!`s in `fold_help`
            let buf = [0u8; 31 + 16];

            // Force the buffer to be unaligned, such that split_aligned would produce a 1 byte
            // prefix, so that we would hit `before.len() < 4` in `fold_help` and load an extra
            // m128. The second `assert!`, which wants 64 bytes with an initial CRC, now panics
            // first, so the extra load isn't reached.
            let base = buf.as_ptr() as usize;
            let skip = (15usize.wrapping_sub(base % 16)) & 0xF;
            let buf = &buf[skip..][..31];

            // Set initial nonzero, the second clause of the first of the `assert!`s in `fold_help`.
            let mut fold = Crc32Fold::new_with_initial(1);
            fold.fold(buf, 1);
            let _ = fold.finish();
        });
    }
}
