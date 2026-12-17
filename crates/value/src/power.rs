//! Binary64 exponentiation without a host math library.
//! Special cases follow Number::exponentiate. The positive, finite path is
//! an approximation. Keep a residual through log, multiplication and exp,
//! especially for bases one ulp away from one and very large exponents.
pub mod elementary;
use core::f64::consts::{LN_2, SQRT_2};

#[derive(Clone, Copy)]
struct Pair(f64, f64);
const LOG_TWO: Pair = Pair(LN_2, 2.3190468138462996e-17);
const ONE: Pair = Pair(1., 0.);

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
    fn times(self, b: Self) -> Self {
        let h = self.0 * b.0;
        let (a1, a2) = split(self.0);
        let (b1, b2) = split(b.0);
        let low = (((a1 * b1 - h) + a1 * b2) + a2 * b1) + a2 * b2;
        sum(h, low + (self.0 * b.1 + self.1 * b.0))
    }
    fn over(self, b: Self) -> Self {
        let h = self.0 / b.0;
        let r = self.add(b.times(Pair(-h, 0.)));
        sum(h, r.0 / b.0)
    }
}
fn log(mut base: f64) -> Pair {
    let mut k = 0;
    if base < f64::MIN_POSITIVE {
        base *= 18014398509481984.;
        k -= 54;
    }
    k += (base.to_bits() >> 52) as i32 - 1023;
    let mut m = f64::from_bits((base.to_bits() & ((1 << 52) - 1)) | 1f64.to_bits());
    if m > SQRT_2 {
        m *= 0.5;
        k += 1;
    }
    // log(m) = 2 atanh((m-1)/(m+1)), with |z| < 0.172.
    let z = Pair(m - 1., 0.).over(sum(m, 1.));
    let zz = z.times(z);
    let mut term = z;
    let mut series = z;
    for d in (3..=41).step_by(2) {
        term = term.times(zz);
        series = series.add(term.over(Pair(f64::from(d), 0.)));
    }
    LOG_TWO
        .times(Pair(f64::from(k), 0.))
        .add(series.times(Pair(2., 0.)))
}
fn exp(v: Pair) -> f64 {
    if v.0 > 710. {
        return f64::INFINITY;
    }
    if v.0 < -746. {
        return 0.;
    }
    let k = (v.0 / LN_2 + if v.0 < 0. { -0.5 } else { 0.5 }) as i32;
    let x = v.add(LOG_TWO.times(Pair(-f64::from(k), 0.)));
    // Reduce to |x| <= ln(2)/2 before expanding exp(x).
    let mut result = ONE;
    for d in (1..=24).rev() {
        result = ONE.add(result.times(x).over(Pair(f64::from(d), 0.)));
    }
    let scale = |n: i32| f64::from_bits(((n + 1023) as u64) << 52);
    if k > 1023 {
        return (result.0 * scale(k - 1023)) * scale(1023);
    }
    if k < -1022 {
        // Round in units of the minimum subnormal before scaling back.
        let units = result.times(Pair(scale(k + 1074), 0.));
        let whole = units.0 as u64;
        let rem = (units.0 - whole as f64) - 0.5;
        let above = rem + units.1;
        let up = above > 0. || (above == 0. && whole & 1 == 1);
        return f64::from_bits(whole + u64::from(up));
    }
    result.0 * scale(k)
}

pub fn exponentiate(base: f64, exponent: f64) -> f64 {
    if exponent == 0. {
        return 1.;
    }
    if exponent.is_nan() || base.is_nan() {
        return f64::NAN;
    }
    let mag = base.abs();
    let n = exponent.abs();
    let negative = base.is_sign_negative() && n % 2. == 1.;
    let sign = |v: f64| if negative { -v } else { v };
    if mag == 0. || mag.is_infinite() {
        return sign(if (exponent > 0.) == (mag == 0.) {
            0.
        } else {
            f64::INFINITY
        });
    }
    if n.is_infinite() {
        if mag == 1. {
            return f64::NAN;
        }
        return if (mag > 1.) == (exponent > 0.) {
            f64::INFINITY
        } else {
            0.
        };
    }
    if base < 0. && n % 1. != 0. {
        return f64::NAN;
    }
    if mag == 1. {
        return sign(1.);
    }
    if exponent == 1. {
        return base;
    }
    if exponent == 2. {
        return base * base;
    }
    if exponent == -1. {
        return 1. / base;
    }
    if n >= 18446744073709551616. {
        // The closest binary64 value below 1 differs by 2^-53.
        return if (mag > 1.) == (exponent > 0.) {
            f64::INFINITY
        } else {
            0.
        };
    }
    if n < 1e-21 {
        return 1.;
    }
    sign(exp(log(mag).times(Pair(exponent, 0.))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_parity_nonfinite_and_extremes() {
        for (base, n, y) in [
            (f64::NAN, 0., 1.),
            (-0., 3., -0.),
            (-0., -3., f64::NEG_INFINITY),
            (f64::NEG_INFINITY, -3., -0.),
            (f64::NEG_INFINITY, 0.5, f64::INFINITY),
            (2., -1074., f64::from_bits(1)),
            (2., -1075., 0.),
            (2., 1024., f64::INFINITY),
            (0.5, f64::INFINITY, 0.),
            (-2., 3., -8.),
            (81., 0.5, 9.),
            (1e-300, -0.5, 1e150),
        ] {
            assert_eq!(exponentiate(base, n).to_bits(), y.to_bits(), "{base} {n}");
        }
        for (base, n) in [(-1., f64::INFINITY), (-3., 0.2), (1., f64::NAN)] {
            assert!(exponentiate(base, n).is_nan());
        }
    }
}
