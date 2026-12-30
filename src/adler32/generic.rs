// Released under the zlib License.
// Copyright, 2024, by Ameer Ghani.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Folkert de Vries.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

use super::{BASE, NMAX};

/// The bytes summed per unrolled step; zlib-rs chose between 16 and 8 with a constant, always 16.
const N: usize = 16;

// macros for loop unrolling
macro_rules! do1 {
    ($sum1:expr, $sum2:expr, $chunk:expr, $i:expr) => {
        // SAFETY: $i is bounded by either [0, 8] or [0, 16], and the caller ensures the chunk is
        // long enough, so we can omit bound checking.
        $sum1 += unsafe { *$chunk.get_unchecked($i) } as u32;
        $sum2 += $sum1;
    };
}

macro_rules! do2 {
    ($sum1:expr, $sum2:expr, $chunk:expr, $i:expr) => {
        do1!($sum1, $sum2, $chunk, $i);
        do1!($sum1, $sum2, $chunk, $i + 1);
    };
}

macro_rules! do4 {
    ($sum1:expr, $sum2:expr, $chunk:expr, $i:expr) => {
        do2!($sum1, $sum2, $chunk, $i);
        do2!($sum1, $sum2, $chunk, $i + 2);
    };
}

macro_rules! do8 {
    ($sum1:expr, $sum2:expr, $chunk:expr, $i:expr) => {
        do4!($sum1, $sum2, $chunk, $i);
        do4!($sum1, $sum2, $chunk, $i + 4);
    };
}

macro_rules! do16 {
    ($sum1:expr, $sum2:expr, $chunk:expr) => {
        do8!($sum1, $sum2, $chunk, 0);
        do8!($sum1, $sum2, $chunk, 8);
    };
}

pub fn adler32_rust(mut adler: u32, buf: &[u8]) -> u32 {
    /* split Adler-32 into component sums */
    let mut sum2 = (adler >> 16) & 0xffff;
    adler &= 0xffff;

    /* in case user likes doing a byte at a time, keep it fast */
    if buf.len() == 1 {
        return adler32_len_1(adler, buf, sum2);
    }

    /* initial Adler-32 value (deferred check for len == 1 speed) */
    if buf.is_empty() {
        return adler | (sum2 << 16);
    }

    /* in case short lengths are provided, keep it somewhat fast */
    if buf.len() < 16 {
        return adler32_len_16(adler, buf, sum2);
    }

    let mut it = buf.chunks_exact(NMAX as usize);
    for big_chunk in it.by_ref() {
        let it = big_chunk.chunks_exact(N);
        for chunk in it {
            do16!(adler, sum2, chunk);
        }

        adler %= BASE;
        sum2 %= BASE;
    }

    /* do remaining bytes (less than NMAX, still just one modulo) */
    adler32_len_64(adler, it.remainder(), sum2)
}

pub(crate) fn adler32_len_1(mut adler: u32, buf: &[u8], mut sum2: u32) -> u32 {
    adler += buf[0] as u32;
    adler %= BASE;
    sum2 += adler;
    sum2 %= BASE;
    adler | (sum2 << 16)
}

pub(crate) fn adler32_len_16(mut adler: u32, buf: &[u8], mut sum2: u32) -> u32 {
    for b in buf {
        adler += (*b) as u32;
        sum2 += adler;
    }

    adler %= BASE;
    sum2 %= BASE; /* only added so many BASE's */
    /* return recombined sums */
    adler | (sum2 << 16)
}

pub(crate) fn adler32_len_64(mut adler: u32, buf: &[u8], mut sum2: u32) -> u32 {
    let mut it = buf.chunks_exact(N);
    for chunk in it.by_ref() {
        do16!(adler, sum2, chunk);
    }

    /* Process tail (len < 16).  */
    adler32_len_16(adler, it.remainder(), sum2)
}

#[cfg(test)]
mod test {
    use super::*;

    /// Inputs longer than `NMAX` take the loop that reduces the sums once per `NMAX` bytes; the
    /// lengths around it and its multiples check the boundaries, against the naive definition.
    #[test]
    fn long_inputs_match_the_definition() {
        let data: Vec<u8> = (0..3 * NMAX as usize + 40)
            .map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[3])
            .collect();
        for len in [
            NMAX as usize - 1,
            NMAX as usize,
            NMAX as usize + 1,
            NMAX as usize + 17,
            2 * NMAX as usize,
            3 * NMAX as usize + 40,
        ] {
            for start in [1, 0x0000_fff0, 0xfff0_0001, 0x1234_5678] {
                assert_eq!(
                    adler32_rust(start, &data[..len]),
                    crate::adler32::naive_adler32(start, &data[..len]),
                    "length {len}, start {start:#x}"
                );
            }
        }
        // All bytes 0xff maximize the sums between reductions.
        let ones = vec![0xff; 2 * NMAX as usize + 5];
        assert_eq!(
            adler32_rust(0xfff0_fff0, &ones),
            crate::adler32::naive_adler32(0xfff0_fff0, &ones)
        );
    }
}
