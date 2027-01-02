//! Schubfach (Giulietti, The Schubfach way to render doubles).
//! Each cached multiplier is floor(10^-k * 2^(127-floor(log2(10^-k)))) + 1.
const POWERS: [u128; 617] = include!("powers.in");

// Round the scaled boundary to odd. The middle word supplies the sticky
// bit, ignoring a possible one-unit excess from rounding the multiplier up.
fn odd(g: u128, x: u64) -> u64 {
    let x = u128::from(x);
    let product = x * (g >> 64) + ((x * u128::from(g as u64)) >> 64);
    (product >> 64) as u64 | u64::from(product as u64 > 1)
}

/// For a positive finite magnitude return (digits, decimal exponent).
/// The coefficient may contain trailing zeros.
pub(super) fn shortest(bits: u64) -> (u64, i32) {
    let biased = (bits >> 52) as i32;
    let fraction = bits & ((1 << 52) - 1);
    let c = fraction | (u64::from(biased != 0) << 52);
    let q = biased.max(1) - 1075;
    // At binade boundaries the predecessor can be half as far away.
    let asymmetric = u64::from(fraction == 0 && biased > 1);
    // Floor log10 of the rounding interval width, then scale its
    // endpoints in quarter units. Fixed-point logs are exact on this range.
    let k = (q * 1262611 - asymmetric as i32 * 524031) >> 22;
    let h = q + ((-k * 1741647) >> 19) + 1;
    let g = POWERS[(k + 324) as usize];
    let center = 4 * c;
    let open = c & 1;
    let left = odd(g, (center - 2 + asymmetric) << h) + open;
    let right = odd(g, (center + 2) << h) - open;
    let v = odd(g, center << h);
    let s = v / 4;
    // An interval of width below ten can contain at most one multiple
    // of ten. Otherwise choose the nearest legal integer, ties to even.
    let t = s / 10;
    if left <= 40 * t {
        return (t, k + 1);
    }
    if 40 * (t + 1) <= right {
        return (t + 1, k + 1);
    }
    let up = left > 4 * s || (4 * (s + 1) <= right && v > 4 * s + 2 - (s & 1));
    (s + u64::from(up), k)
}
