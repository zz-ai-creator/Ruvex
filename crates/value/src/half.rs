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
        let up = tail > 0.5 || (tail == 0.5 && !n.is_multiple_of(2));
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
