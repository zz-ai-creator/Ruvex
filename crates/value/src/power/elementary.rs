//! Related operations share the reduced logarithm and exponential used by
//! Number exponentiation. Their domains and signed-zero rules are distinct.
use super::{LOG_TWO, Pair, exp, log, sum};

const LOG_TEN: Pair = Pair(core::f64::consts::LN_10, -2.1707562233822494e-16);

pub fn ln(x: f64) -> f64 {
    if x == 0. {
        f64::NEG_INFINITY
    } else if x < 0. {
        f64::NAN
    } else if !x.is_finite() {
        x
    } else {
        log(x).0
    }
}

pub fn log2(x: f64) -> f64 {
    if x > 0. && x.is_finite() {
        log(x).over(LOG_TWO).0
    } else {
        ln(x)
    }
}

pub fn log10(x: f64) -> f64 {
    if x > 0. && x.is_finite() {
        log(x).over(LOG_TEN).0
    } else {
        ln(x)
    }
}

pub fn log1p(x: f64) -> f64 {
    if x.abs() < 1e-16 || x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x <= -1. {
        return ln(1. + x);
    }
    let Pair(a, b) = sum(1., x);
    // b/a is at most one rounding error. Its square is negligible.
    log(a).add(Pair(b / a, 0.)).0
}

pub fn exponential(x: f64) -> f64 {
    if x.is_nan() { x } else { exp(Pair(x, 0.)) }
}

pub fn expm1(x: f64) -> f64 {
    if x.abs() < 1e-16 {
        return x;
    }
    if x.abs() > 1. || x.is_nan() {
        return exponential(x) - 1.;
    }
    // Factor out x so that the leading 1 never obscures the result.
    let mut acc = 1.;
    for i in (2..=24).rev() {
        acc = 1. + acc * x / f64::from(i);
    }
    acc * x
}

pub fn cbrt(x: f64) -> f64 {
    if !x.is_finite() || x == 0. {
        return x;
    }
    exp(log(x.abs()).over(Pair(3., 0.))).copysign(x)
}

fn half_exp(x: f64) -> f64 {
    if x > 711. {
        return f64::INFINITY;
    }
    exp(Pair(x, 0.).add(Pair(-LOG_TWO.0, -LOG_TWO.1)))
}

pub fn sinh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-16 {
        return x;
    }
    if a > 20. {
        return half_exp(a).copysign(x);
    }
    let e = expm1(a);
    (0.5 * (e + e / (1. + e))).copysign(x)
}

pub fn cosh(x: f64) -> f64 {
    let a = x.abs();
    if a > 20. {
        return half_exp(a);
    }
    let e = exponential(a);
    (e + 1. / e) * 0.5
}

pub fn tanh(x: f64) -> f64 {
    let a = x.abs();
    if a > 20. {
        return 1.0_f64.copysign(x);
    }
    if a < 1e-16 {
        return x;
    }
    let e = expm1(2. * a);
    (e / (e + 2.)).copysign(x)
}

pub fn atanh(x: f64) -> f64 {
    let a = x.abs();
    if a > 1. {
        return f64::NAN;
    }
    if a == 1. {
        return f64::INFINITY.copysign(x);
    }
    if a < 1e-16 {
        return x;
    }
    (0.5 * log1p(2. * a / (1. - a))).copysign(x)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[track_caller]
    fn close(x: f64, y: f64) {
        if x.is_nan() && y.is_nan() {
            return;
        }
        assert!(x.to_bits().abs_diff(y.to_bits()) <= 4, "{x} vs {y}");
    }

    #[test]
    fn normalized_values_extremes_and_near_zero() {
        for x in [
            -0.,
            0.,
            -1.,
            1.,
            -2.,
            2.,
            f64::NAN,
            f64::MAX,
            -f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
        ] {
            compare(x);
        }
        for i in -768..=768 {
            compare(f64::from(i) * 0.9375);
            compare(f64::from(i) / 769.);
        }
        for i in 0..=2046 {
            let n = f64::from_bits(i << 52);
            compare(n.next_up());
            compare(n.next_down());
        }
    }

    #[test]
    fn negative_atanh_near_the_endpoint() {
        // Rounded from ln((1+x)/(1-x))/2 at 72 decimal digits, with x
        // set to the exact binary64 representation of -768/769.
        close(atanh(-768.0 / 769.0), -3.6687938717693065);
    }

    fn compare(x: f64) {
        close(ln(x), x.ln());
        close(log2(x), x.log2());
        close(log10(x), x.log10());
        close(log1p(x), x.ln_1p());
        close(exponential(x), x.exp());
        close(expm1(x), x.exp_m1());
        close(cbrt(x), x.cbrt());
        close(sinh(x), x.sinh());
        close(cosh(x), x.cosh());
        close(tanh(x), x.tanh());
        // Some host implementations lose precision near -1. Use the odd
        // symmetry and verify a negative endpoint independently below.
        close(atanh(x), x.abs().atanh().copysign(x));
    }
}
