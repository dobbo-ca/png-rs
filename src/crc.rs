//! CRC-32 (IEEE, the PNG chunk CRC): carry-less multiply (x86_64) or the CRC instructions
//! (aarch64) when the CPU has them, else slicing-by-8.

// Const-evaluated: an out-of-range index would fail the build, not run.
#[allow(clippy::indexing_slicing)]
const TABLES: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut j = 1;
    while j < 8 {
        let mut i = 0;
        while i < 256 {
            let p = t[j - 1][i];
            t[j][i] = t[0][(p & 0xFF) as usize] ^ (p >> 8);
            i += 1;
        }
        j += 1;
    }
    t
};

/// One table entry. `i` is a byte, so the index is always inside the 256 entries.
#[allow(clippy::indexing_slicing)]
#[inline(always)]
fn tab(k: usize, i: u32) -> u32 {
    TABLES[k & 7][(i & 0xFF) as usize]
}

/// The CRC of `p` continued from `crc` (0 to start): Go's `crc32.Update(crc, IEEETable, p)`.
#[must_use]
pub(crate) fn update(crc: u32, p: &[u8]) -> u32 {
    !simd(!crc, p).unwrap_or_else(|| table(!crc, p))
}

/// The CRC register after `p`, with the CPU's instructions; `None` if the tier has none for this
/// input. Follows the filter tier, so `PNG_SIMD=scalar` keeps the tables.
#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
fn simd(c: u32, p: &[u8]) -> Option<u32> {
    let (blocks, rest) = p.as_chunks::<64>();
    let (first, blocks) = blocks.split_first()?;
    if crate::filter::tier() != "avx2" || !is_x86_feature_detected!("pclmulqdq") {
        return None;
    }
    // SAFETY: `is_x86_feature_detected!("pclmulqdq")` returned true just above.
    let folded = unsafe { fold(c, first, blocks) };
    Some(table(table(0, &folded), rest))
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
fn simd(c: u32, p: &[u8]) -> Option<u32> {
    if crate::filter::tier() != "neon" || !std::arch::is_aarch64_feature_detected!("crc") {
        return None;
    }
    // SAFETY: `is_aarch64_feature_detected!("crc")` returned true just above.
    Some(unsafe { crc_insn(c, p) })
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn simd(_: u32, _: &[u8]) -> Option<u32> {
    None
}

/// Folds the 64-byte blocks into 16 bytes that have the same CRC from a zero register (Gopal et
/// al., "Fast CRC Computation Using PCLMULQDQ", with the reflected IEEE constants).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "pclmulqdq")]
fn fold(c: u32, first: &[u8; 64], blocks: &[[u8; 64]]) -> [u8; 16] {
    use std::arch::x86_64::*;
    #[target_feature(enable = "pclmulqdq")]
    fn lanes(b: &[u8; 64]) -> [__m128i; 4] {
        let mut v = [_mm_setzero_si128(); 4];
        for (v, a) in v.iter_mut().zip(b.as_chunks::<16>().0) {
            let n = u128::from_le_bytes(*a);
            *v = _mm_set_epi64x((n >> 64) as i64, n as i64);
        }
        v
    }
    /// `x` moved ahead by the distance of the constants `k`, plus `next`.
    #[target_feature(enable = "pclmulqdq")]
    fn step(x: __m128i, k: __m128i, next: __m128i) -> __m128i {
        let lo = _mm_clmulepi64_si128::<0x00>(x, k);
        let hi = _mm_clmulepi64_si128::<0x11>(x, k);
        _mm_xor_si128(_mm_xor_si128(lo, hi), next)
    }
    // By 512 bits, then by 128.
    let k512 = _mm_set_epi64x(0x1_c6e4_1596, 0x1_5444_2bd4);
    let k128 = _mm_set_epi64x(0x0_ccaa_009e, 0x1_7519_97d0);
    let mut x = lanes(first);
    x[0] = _mm_xor_si128(x[0], _mm_cvtsi32_si128(c.cast_signed()));
    for blk in blocks {
        for (x, next) in x.iter_mut().zip(lanes(blk)) {
            *x = step(*x, k512, next);
        }
    }
    let [a, b, c, d] = x;
    let r = step(step(step(a, k128, b), k128, c), k128, d);
    let lo = _mm_cvtsi128_si64(r).cast_unsigned();
    let hi = _mm_cvtsi128_si64(_mm_unpackhi_epi64(r, r)).cast_unsigned();
    (u128::from(lo) | u128::from(hi) << 64).to_le_bytes()
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "crc")]
fn crc_insn(mut c: u32, p: &[u8]) -> u32 {
    use std::arch::aarch64::{__crc32b, __crc32d};
    let (words, rest) = p.as_chunks::<8>();
    for w in words {
        c = __crc32d(c, u64::from_le_bytes(*w));
    }
    for &b in rest {
        c = __crc32b(c, b);
    }
    c
}

/// The CRC register after `p`, by slicing-by-8: the reference.
fn table(mut c: u32, p: &[u8]) -> u32 {
    let (blocks, rest) = p.as_chunks::<8>();
    for &[b0, b1, b2, b3, b4, b5, b6, b7] in blocks {
        let lo = c ^ u32::from_le_bytes([b0, b1, b2, b3]);
        c = tab(7, lo)
            ^ tab(6, lo >> 8)
            ^ tab(5, lo >> 16)
            ^ tab(4, lo >> 24)
            ^ tab(3, u32::from(b4))
            ^ tab(2, u32::from(b5))
            ^ tab(1, u32::from(b6))
            ^ tab(0, u32::from(b7));
    }
    for &b in rest {
        c = tab(0, c ^ u32::from(b)) ^ (c >> 8);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytewise(p: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in p {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xEDB8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    }

    #[test]
    fn crc_matches_the_ieee_check_value() {
        assert_eq!(update(0, b"123456789"), 0xcbf4_3926);
        assert_eq!(update(update(0, b"1234"), b"56789"), 0xcbf4_3926);
        assert_eq!(update(0, b""), 0);
    }

    #[test]
    fn slicing_equals_bytewise() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 + 7) as u8).collect();
        for n in [0, 1, 7, 8, 9, 63, 64, 65, 1000] {
            assert_eq!(update(0, &data[..n]), bytewise(&data[..n]), "n = {n}");
        }
    }

    /// Every length and register value agrees with the tables, on the CPU's tier.
    #[test]
    fn tier_equals_table() {
        let data: Vec<u8> = (0..1100u32).map(|i| (i * 197 + (i >> 3)) as u8).collect();
        for n in 0..1024 {
            for (start, crc) in [(0, 0), (1, 0xffff_ffff), (7, 0x1234_5678)] {
                let p = &data[start..start + n];
                assert_eq!(update(crc, p), !table(!crc, p), "n = {n} start = {start}");
            }
        }
    }
}
