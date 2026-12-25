//! Average and Paeth for pixels of one or two bytes (and any width), in safe code that both SIMD
//! tiers call: there is too little per pixel to fill a vector. The left and upper-left pixels stay
//! in registers and the rows are walked as whole pixels, so there is no range check per byte.
//! Bit-exact with `scalar`.
use super::scalar;

#[inline]
pub(super) fn avg<const B: usize>(cur: &mut [u8], prev: &[u8]) {
    let mut a = [0u8; B];
    let (cs, _) = cur.as_chunks_mut::<B>();
    let (ps, _) = prev.as_chunks::<B>();
    for (x, p) in cs.iter_mut().zip(ps) {
        for ((x, &b), a) in x.iter_mut().zip(p).zip(&mut a) {
            *a = x.wrapping_add((u16::from(*a) + u16::from(b)).div_euclid(2) as u8);
            *x = *a;
        }
    }
    scalar::avg(cur, prev, B, cur.len() - cur.len() % B);
}

#[inline]
pub(super) fn paeth<const B: usize>(cur: &mut [u8], prev: &[u8]) {
    let (mut a, mut c) = ([0u8; B], [0u8; B]);
    let (cs, _) = cur.as_chunks_mut::<B>();
    let (ps, _) = prev.as_chunks::<B>();
    for (x, p) in cs.iter_mut().zip(ps) {
        for (((x, &b), a), c) in x.iter_mut().zip(p).zip(&mut a).zip(&mut c) {
            let (l, u, d) = (i16::from(*a), i16::from(b), i16::from(*c));
            let (pa, pb, pc) = ((u - d).abs(), (l - d).abs(), (l + u - 2 * d).abs());
            let (v, m) = if pb < pa { (b, pb) } else { (*a, pa) };
            *a = x.wrapping_add(if pc < m { *c } else { v });
            *x = *a;
            *c = b;
        }
    }
    scalar::paeth(cur, prev, B, cur.len() - cur.len() % B);
}
