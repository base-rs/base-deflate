// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2025-2026, by Folkert de Vries.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

//! Polynomial arithmetic modulo the crc32 polynomial, with which the aarch64 and loongarch64
//! implementations combine the checksums of interleaved batches.

use super::braid::CRC32_LSB_POLY;

const X2N_TABLE: [u32; 32] = [
    0x40000000, 0x20000000, 0x08000000, 0x00800000, 0x00008000, 0xedb88320, 0xb1e6b092, 0xa06a2517,
    0xed627dae, 0x88d14467, 0xd7bbfe6a, 0xec447f11, 0x8e7ea170, 0x6427800e, 0x4d47bae0, 0x09fe548f,
    0x83852d0f, 0x30362f1a, 0x7b5a9cc3, 0x31fec169, 0x9fec022a, 0x6c8dedc4, 0x15d6874d, 0x5fde7a4e,
    0xbad90e37, 0x2e4e5eef, 0x4eaba214, 0xa8a472c0, 0x429a969e, 0x148d302a, 0xc40ba6d0, 0xc4e22c3c,
];

// Return a(x) multiplied by b(x) modulo p(x), where p(x) is the CRC polynomial,
// reflected. For speed, this requires that a not be zero.
pub(crate) const fn multmodp(a: u32, mut b: u32) -> u32 {
    let mut m = 1 << 31;
    let mut p = 0;

    loop {
        if (a & m) != 0 {
            p ^= b;
            if (a & (m - 1)) == 0 {
                break;
            }
        }
        m >>= 1;
        b = if (b & 1) != 0 {
            (b >> 1) ^ CRC32_LSB_POLY as u32
        } else {
            b >> 1
        };
    }

    p
}

// Return x^(n * 2^k) modulo p(x).
pub(crate) const fn x2nmodp(mut n: u64, mut k: u32) -> u32 {
    let mut p: u32 = 1 << 31; /* x^0 == 1 */

    while n > 0 {
        if (n & 1) != 0 {
            p = multmodp(X2N_TABLE[k as usize & 31], p);
        }
        n >>= 1;
        k += 1;
    }

    p
}

#[cfg(test)]
mod test {
    use super::*;

    use crate::crc32::crc32;

    /// The checksum of `a` followed by `b` is the checksum of `a` shifted past `b`'s bytes,
    /// combined with `b`'s.
    #[test]
    fn combines_checksums() {
        ::quickcheck::quickcheck(test as fn(_, _) -> _);

        fn test(a: Vec<u8>, b: Vec<u8>) -> bool {
            let whole = crc32(0, &[a.as_slice(), b.as_slice()].concat());
            let shift = x2nmodp(b.len() as u64, 3);
            whole == multmodp(shift, crc32(0, &a)) ^ crc32(0, &b)
        }
    }
}
