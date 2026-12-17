//! Portable binary64 operations without platform math services.

mod angles;
pub use angles::{acos, asin, atan2, sin_cos};

pub fn asinh(x: f64) -> f64 {
    use ruvex_value::elementary::{ln, log1p};
    let a = x.abs();
    if a < 1e-16 || !a.is_finite() {
        return x;
    }
    let y = if a > 1e16 {
        ln(a) + core::f64::consts::LN_2
    } else {
        log1p(a + a * a / (sqrt(1. + a * a) + 1.))
    };
    y.copysign(x)
}

pub fn acosh(x: f64) -> f64 {
    use ruvex_value::elementary::{ln, log1p};
    if x < 1. {
        return f64::NAN;
    }
    if x > 1e16 {
        return ln(x) + core::f64::consts::LN_2;
    }
    log1p((x - 1.) + sqrt((x - 1.) * (x + 1.)))
}

/// Convert directly from binary64 to the nearest binary16 value. Avoid
/// rounding first to binary32, which can move one side of a tie onto it.
pub fn f16round(x: f64) -> f64 {
    let a = x.abs();
    if !a.is_finite() || x == 0.0 {
        return x;
    }
    if a >= 65520.0 {
        return f64::INFINITY.copysign(x);
    }
    if a < 1.0 / 16384.0 {
        // Subnormals have a fixed spacing of 2^-24, including the
        // transition to the first normal value.
        let units = a * 16777216.0;
        let n = units as u32;
        let tail = units - f64::from(n);
        let up = tail > 0.5 || (tail == 0.5 && n % 2 != 0);
        return (f64::from(n + u32::from(up)) / 16777216.0).copysign(x);
    }
    const DROP: u32 = 52 - 10;
    let bits = a.to_bits();
    let bias = (1 << (DROP - 1)) - 1 + ((bits >> DROP) & 1);
    f64::from_bits(((bits + bias) >> DROP) << DROP).copysign(x)
}

/// Encode an already rounded magnitude with a canonical quiet NaN.
pub fn half_bits(x: f64) -> u16 {
    let rounded = f16round(x);
    let a = rounded.abs();
    let sign = (rounded.to_bits() >> 48) as u16 & 0x8000;
    if a.is_nan() {
        return 0x7e00;
    }
    if !a.is_finite() {
        return sign | 0x7c00;
    }
    if a < 1. / 16384. {
        return sign | (a * 16777216.) as u16;
    }
    sign | ((a.to_bits() >> 42) - (1008 << 10)) as u16
}

pub fn half_value(bits: u16) -> f64 {
    let sign = u64::from(bits & 0x8000) << 48;
    let magnitude = u64::from(bits & 0x7fff);
    let value = match magnitude {
        0..1024 => (magnitude as f64 / 16777216.).to_bits(),
        0x7c00 => f64::INFINITY.to_bits(),
        0x7c01.. => return f64::NAN,
        _ => (magnitude + (1008 << 10)) << 42,
    };
    f64::from_bits(value | sign)
}

/// Return the nearest binary64 square root. The normalized integer radicand
/// fits in 106 bits. Its root is normal even for the smallest positive input.
pub fn sqrt(x: f64) -> f64 {
    if x == 0.0 || x == f64::INFINITY {
        return x;
    }
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    let (bits, shift) = if x.is_subnormal() {
        ((x * ((1_u64 << 54) as f64)).to_bits(), 54)
    } else {
        (x.to_bits(), 0)
    };
    let exponent = (bits >> 52) as i32 - 1023 - shift;
    let leading = 1_u64 << 52;
    let significand = (bits & (leading - 1)) | leading;
    let n = u128::from(significand) << (52 + (exponent & 1));
    let lo = n.isqrt();
    // n cannot equal (lo + 1/2)^2. Compare the integer remainder instead.
    let rounded = lo + u128::from(n - lo * lo > lo);
    let scale = (exponent.div_euclid(2) + 1022) as u64;
    f64::from_bits((scale << 52) + rounded as u64)
}

#[derive(Clone, Copy)]
pub enum Rounding {
    Up,
    Down,
    Nearest,
    TowardZero,
}

pub fn round(x: f64, mode: Rounding) -> f64 {
    if !x.is_finite() || x.abs() >= 4503599627370496.0 {
        return x;
    }
    // A cast preserves all integral bits in this range. Restore the sign
    // of a zero result before evaluating the fractional part.
    let whole = ((x as i64) as f64).copysign(x);
    let tail = x - whole;
    match mode {
        Rounding::Up if tail > 0.0 => whole + 1.0,
        Rounding::Down if tail < 0.0 => whole - 1.0,
        Rounding::Nearest if tail >= 0.5 => whole + 1.0,
        Rounding::Nearest if tail < -0.5 => whole - 1.0,
        _ => whole,
    }
}

/// Keep a scale and a dimensionless sum of squares so that squaring a
/// representable length need not overflow or round every term to zero.
pub fn add_square(scale: f64, sum: f64, x: f64) -> (f64, f64) {
    let a = x.abs();
    if a.is_infinite() || scale.is_infinite() {
        (f64::INFINITY, 1.0)
    } else if a.is_nan() || scale.is_nan() {
        (f64::NAN, 1.0)
    } else if a == 0.0 {
        (scale, sum)
    } else if a > scale {
        let r = scale / a;
        (a, 1.0 + sum * r * r)
    } else {
        let r = a / scale;
        (scale, sum + r * r)
    }
}

/// SplitMix64 output permutation applied to a realm-specific sequence.
/// Take the high 53 bits to obtain equally spaced values strictly below 1.
pub fn random(realm: u32, position: u64) -> f64 {
    let mut x = position
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_add(u64::from(realm));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    ((x >> 11) as f64) * (1.0 / 9007199254740992.0)
}

#[cfg(test)]
mod tests;
