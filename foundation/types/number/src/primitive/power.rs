//! ECMAScript Number::exponentiate without a host math library.
//! The normal path reduces log and exp to short polynomials. Near rounding
//! boundaries we retain the low parts through the final scaling.
mod tables;
use super::integer;
use core::f64::consts::{LN_2, LOG2_E};
use tables::{EXP, LOG, LOG_TWO};

const FRACTION: u64 = (1 << 52) - 1;
const LARGE_EXPONENT: f64 = (1u128 << 64) as f64;
const ROUND_SHIFT: f64 = (3u64 << 51) as f64;

// Keep the common constant exponents independent of the stack and
// register pressure of the general reduction and integer power loop.
#[inline]
pub(super) fn pow(x: f64, y: f64) -> f64 {
    if y == 2.0 {
        return x * x;
    }
    if y == 1.0 {
        return x;
    }
    // Even NaN ** ±0 is 1. Conversely 1 ** NaN is NaN.
    if y == 0.0 {
        return 1.0;
    }
    if y == 0.5 {
        // Unlike sqrt, exponentiation discards the sign of -0 and -infinity.
        return if x == 0.0 || x == f64::NEG_INFINITY {
            x.abs()
        } else {
            libm::sqrt(x)
        };
    }
    if y == -1.0 {
        return 1.0 / x;
    }
    let exp = ((x.to_bits() >> 52) & 2047) as i32;
    // For |unbiased exponent| <= 340, even the largest significand
    // gives a finite normal cube.
    if y == 3.0 && (683..=1363).contains(&exp) {
        return cube(x, exp - 1023);
    }
    remaining_power(x, y, exp)
}

#[inline(never)]
fn remaining_power(x: f64, y: f64, exp: i32) -> f64 {
    let frac = x.to_bits() & FRACTION;
    // More than 17 significant bits preclude the exact-product bound
    // below for n >= 3. Skip the special-value checks for positive normals.
    if frac & ((1 << 35) - 1) != 0 && (1..2047).contains(&exp) {
        // Every integer in [4,16] has at least 48 zero fraction bits.
        if y.to_bits() & ((1 << 48) - 1) == 0 && (4.0..=16.0).contains(&y) {
            let n = y as u32;
            if y == f64::from(n)
                && let Some(v) = small_power(frac, exp - 1023, n)
            {
                return if n & 1 != 0 { v.copysign(x) } else { v };
            }
        }
        if x.is_sign_positive() && y.abs() < LARGE_EXPONENT {
            return general(frac, exp - 1023, y);
        }
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    let n = y.abs();
    if y.is_infinite() {
        if a == 1.0 {
            return f64::NAN;
        }
        return extreme(a, y);
    }
    // At and above 2^53 all integral binary64 numbers are even.
    let odd = x.is_sign_negative() && integer::<true>(y) && (n as u64 & 1 != 0);
    let signed = |v: f64| if odd { -v } else { v };
    if a == 0.0 || a.is_infinite() {
        return signed(extreme(a, y));
    }
    if x < 0.0 && !integer::<false>(y) {
        return f64::NAN;
    }
    if a == 1.0 {
        return signed(1.0);
    }
    // Even the nearest representable neighbors of one saturate here.
    if n >= LARGE_EXPONENT {
        return extreme(a, y);
    }
    if n < 1e-21 {
        return 1.0;
    }

    if frac == 0 || (exp == 0 && frac.is_power_of_two()) {
        let k = if exp == 0 {
            frac.trailing_zeros() as i32 - 1074
        } else {
            exp - 1023
        };
        // k*y is integral exactly when the binary denominator of y is
        // cancelled by the trailing zeros of k. Checking the rounded
        // product instead can miss a fractional remainder near overflow.
        if integer::<false>(y * f64::from(k & -k)) {
            return signed(power_of_two((f64::from(k) * y) as i32));
        }
        return exp2(k, y);
    }
    if exp != 0 && y > 0.0 && y <= 53.0 && integer::<false>(y) {
        // If the odd significand product fits in 53 bits, binary
        // powering has no intermediate rounding in the normal range.
        let mut count = y as u32;
        if (53 - frac.trailing_zeros()) * count <= 53 {
            let mut factor = x;
            let mut result = 1.0;
            loop {
                if count & 1 != 0 {
                    result *= factor;
                }
                count >>= 1;
                if count == 0 {
                    return result;
                }
                factor *= factor;
            }
        }
    }
    if exp == 0 {
        // A nonzero subnormal becomes normal after this exact scaling.
        let bits = (a * 18014398509481984.0).to_bits();
        return signed(general(bits & FRACTION, (bits >> 52) as i32 - 1023 - 54, y));
    }
    signed(general(frac, exp - 1023, y))
}

// Form the exact 159-bit cube of the significand. Keep 61..63
// leading bits and jam all lower bits into a sticky bit before the
// sole rounding step, the i64 -> f64 conversion. In this exponent
// range the final power of two scaling is exact and stays normal.
#[inline]
fn cube(x: f64, exponent: i32) -> f64 {
    let m = (x.to_bits() & FRACTION) | (1 << 52);
    let square = u128::from(m) * u128::from(m);
    let low = u128::from(square as u64) * u128::from(m);
    let high = (square >> 64) * u128::from(m) + (low >> 64);
    let sticky = low as u64 != 0 || high as u32 != 0;
    let top = ((high >> 32) as i64 | i64::from(sticky)) as f64;
    let scale = i64::from(3 * exponent - 60) << 52;
    f64::from_bits(top.to_bits().wrapping_add_signed(scale)).copysign(x)
}

// Multiply normalized 64-bit significands, rounding down. Every
// product has relative error below 2^-63. The exact value of the
// nth power is therefore less than 2*n units above the lower bound.
#[inline]
fn product(a: u64, b: u64) -> (u64, i32) {
    let p = u128::from(a) * u128::from(b);
    let carry = (p >> 127) as i32;
    ((p >> (63 + carry)) as u64, carry)
}

#[inline(never)]
fn small_power(frac: u64, k: i32, n: u32) -> Option<f64> {
    let m = (frac << 11) | (1 << 63);
    let (mut a, mut e) = (m, k);
    for bit in (0..n.ilog2()).rev() {
        let (sq, carry) = product(a, a);
        e = 2 * e + carry;
        a = sq;
        if n & (1 << bit) != 0 {
            let (p, carry) = product(a, m);
            e += k + carry;
            a = p;
        }
    }
    // Eleven bits below the final precision. Recompute with the
    // general path if the uncertainty interval touches a midpoint.
    if !(-1022..=1023).contains(&e) || 1024_u64.wrapping_sub(a & 2047) <= 2 * u64::from(n) {
        return None;
    }
    let bits = (((e + 1022) as u64) << 52) + (a >> 11) + ((a >> 10) & 1);
    Some(f64::from_bits(bits))
}

fn extreme(a: f64, y: f64) -> f64 {
    if (a > 1.0) == (y > 0.0) {
        f64::INFINITY
    } else {
        0.0
    }
}

fn power_of_two(k: i32) -> f64 {
    match k {
        1024.. => f64::INFINITY,
        -1022.. => f64::from_bits(((k + 1023) as u64) << 52),
        -1074.. => f64::from_bits(1 << (k + 1074)),
        _ => 0.0,
    }
}

// The low part matters when a very large exponent magnifies a tiny log,
// or when reduction by k * ln(2) cancels most of the leading term.
#[derive(Clone, Copy)]
struct Pair(f64, f64);

fn sum(a: f64, b: f64) -> Pair {
    let s = a + b;
    let x = s - a;
    Pair(s, (a - (s - x)) + (b - x))
}

fn split(x: f64) -> (f64, f64) {
    let t = 134217729.0 * x;
    let hi = t - (t - x);
    (hi, x - hi)
}

impl Pair {
    fn add(self, b: Self) -> Self {
        let s = sum(self.0, b.0);
        sum(s.0, s.1 + (self.1 + b.1))
    }
    #[inline]
    fn mul(self, b: Self) -> Self {
        let h = self.0 * b.0;
        let (a1, a2) = split(self.0);
        let (b1, b2) = split(b.0);
        let low = (((a1 * b1 - h) + a1 * b2) + a2 * b1) + a2 * b2;
        sum(h, low + (self.0 * b.1 + self.1 * b.0))
    }
}

// Dropping 27 fraction bits gives a 26-bit head. The product of
// two heads is exact. Keep the low part along the reduction path.
#[inline]
fn head(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & (!0 << 27))
}

// ln(1+z) = z - z²/2 + z³ P(z). Interleave independent chains.
#[inline]
fn log_tail(z: f64, zz: f64) -> f64 {
    let even = (-0.25 - zz * (1. / 6.)) + zz * zz * (-0.125 - zz * (1. / 10.));
    let odd = (1. / 3. + zz * 0.2) + zz * zz * (1. / 7. + zz * (1. / 9.));
    zz * z * (odd + z * even)
}

fn general(frac: u64, k: i32, y: f64) -> f64 {
    let (r, h, l) = LOG[((frac + (1 << 44)) >> 45) as usize];
    // The normalized significand m and the table reciprocal have
    // 52 and 8 fractional bits. |z| = |m*r/256 - 1| < 2^-7,
    // so the integer residual fits exactly in a double.
    let raw = ((frac | (1 << 52)) as i64 * r) - (1 << 60);
    let z = raw as f64 * (1.0 / (1u64 << 60) as f64);
    let c = f64::from(k) * LOG_TWO.0 + h;
    let low = f64::from(k) * LOG_TWO.1 + l;
    let zz = z * z;
    let linear = c + z;
    let yh = head(y);
    let h = head(linear - 0.5 * zz);
    let a = h * yh;
    // With |y z²| < 0.001, terms after degree eight contribute less
    // than 0.001 * (1/128)^7 / (9 * (1-1/128)) to y*ln(x).
    // Otherwise split the quadratic term and keep two more degrees.
    // The margins below reserve space for rounding in both stages.
    let weight = y.abs() * zz;
    let (l, margin) = if weight < 0.001 {
        let even = (-0.25 - zz * (1.0 / 6.0)) - zz * zz * 0.125;
        let odd = (1.0 / 3.0 + zz * 0.2) + zz * zz * (1.0 / 7.0);
        let tail = zz * (-0.5 + z * (odd + z * even));
        (((c - h) + z) + (low + tail), 0.48 * f64::EPSILON)
    } else {
        let (quad, rest) = quadratic(raw);
        let tail = rest + log_tail(z, zz);
        let rem = ((c - linear) + z + low) + tail;
        (
            ((linear - h) + quad) + rem,
            (0.49 - 8.0 * weight * z.abs()) * f64::EPSILON,
        )
    };
    let b = h * (y - yh) + l * y;
    if a.abs() <= 707.0
        && let Some(v) = fast_exp(a, b, margin)
    {
        return v;
    }
    precise(raw, c, low, z, y)
}

#[inline]
fn quadratic(raw: i64) -> (f64, f64) {
    // Split -z²/2 at bit 65. The leading term is exact and the low
    // term survives even when y is large and x is close to one.
    let sq = i128::from(raw) * i128::from(raw);
    let quad = ((sq >> 56) as i64 as f64) * (-1. / (1u128 << 65) as f64);
    let rest = ((sq as i64 & ((1 << 56) - 1)) as f64) * (-1. / (1u128 << 121) as f64);
    (quad, rest)
}

#[cold]
fn precise(raw: i64, c: f64, low: f64, z: f64, y: f64) -> f64 {
    let (quad, rest) = quadratic(raw);
    let log = sum(c, z).add(Pair(quad, low + (rest + log_tail(z, z * z))));
    exp_product(log.mul(Pair(y, 0.0)))
}

#[inline]
fn fast_exp(a: f64, b: f64, margin: f64) -> Option<f64> {
    // In this binade spacing is exactly one. The bottom seven bits
    // give the table index, the next twelve adjust the result exponent.
    let biased = a * (128. * LOG2_E) + ROUND_SHIFT;
    let index = biased.to_bits();
    let step = (biased - ROUND_SHIFT) * (1. / 128.);
    let t = (a - step * LOG_TWO.0) + (b - step * LOG_TWO.1);
    finish(index, t, margin)
}

// A power-of-two base needs no logarithm. Form k*y with its
// multiplication residual before reducing in binary exponent units.
fn exp2(k: i32, y: f64) -> f64 {
    let k = f64::from(k);
    let a = k * y;
    if a.abs() <= 1020.0 {
        let yh = head(y);
        let b = (k * yh - a) + k * (y - yh);
        let biased = a * 128. + ROUND_SHIFT;
        let t = ((a - (biased - ROUND_SHIFT) * (1. / 128.)) + b) * LN_2;
        if let Some(v) = finish(biased.to_bits(), t, 0.49 * f64::EPSILON) {
            return v;
        }
    }
    exp_product(sum(k * LOG_TWO.0, k * LOG_TWO.1).mul(Pair(y, 0.0)))
}

#[inline]
fn finish(index: u64, t: f64, margin: f64) -> Option<f64> {
    let (scale, rem) = EXP[(index & 127) as usize];
    let delta = scale * (t + exp_tail(t)) + rem;
    let result = scale + delta;
    // The table is in [1,2), so half an ulp is EPSILON/2.
    // Fall back near that midpoint or on crossing into a lower binade.
    let err = (scale - result) + delta;
    if err.abs() >= margin || result <= 1.0 {
        return None;
    }
    Some(f64::from_bits(
        result.to_bits().wrapping_add((index >> 7) << 52),
    ))
}

#[inline]
fn exp_tail(t: f64) -> f64 {
    let t2 = t * t;
    t2 * ((0.5 + t * (1. / 6.))
        + t2 * (1. / 24. + t * (1. / 120.) + t2 * (1. / 720. + t * (1. / 5040.))))
}

// Round a positive count of ulps, retaining the low part across ties.
fn round_units(units: f64, error: f64) -> u64 {
    let whole = units as u64;
    let above = (units - whole as f64 - 0.5) + error;
    whole + u64::from(above > 0.0 || (above == 0.0 && whole & 1 != 0))
}

#[cold]
fn exp_product(v: Pair) -> f64 {
    if v.0.abs() < 16.0 * f64::EPSILON {
        // Spacing below 1 is half the spacing above. Round the distance
        // to 1 directly so v²/2 can break a tie even for very small v.
        let correction = v.1 + 0.5 * v.0 * v.0;
        let one = 1.0f64.to_bits();
        return if v.0 < 0.0 {
            let unit = (1u64 << 53) as f64;
            f64::from_bits(one - round_units(-v.0 * unit, -correction * unit))
        } else {
            let unit = (1u64 << 52) as f64;
            f64::from_bits(one + round_units(v.0 * unit, correction * unit))
        };
    }
    if v.0 > 710.0 {
        return f64::INFINITY;
    }
    if v.0 < -746.0 {
        return 0.0;
    }
    let index = (v.0 * (128. * LOG2_E) + 0.5_f64.copysign(v.0)) as i32;
    let k = index >> 7;
    let (hi, lo) = EXP[(index & 127) as usize];
    let scale = Pair(hi, lo);
    let step = f64::from(index) * (1. / 128.);
    let x = sum(v.0 - step * LOG_TWO.0, v.1 - step * LOG_TWO.1);
    let tail = scale.0 * exp_tail(x.0);
    let linear = scale.mul(x);
    let result = scale.add(Pair(linear.0, linear.1 + tail));
    if k <= -1022 {
        // Round just once at subnormal spacing, ties to even.
        let scale = power_of_two(k + 1074);
        return f64::from_bits(round_units(result.0 * scale, result.1 * scale));
    }
    if k > 1023 {
        return (result.0 * power_of_two(k - 1023)) * power_of_two(1023);
    }
    result.0 * power_of_two(k)
}
