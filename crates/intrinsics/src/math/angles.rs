//! Radian reduction for the entire finite binary64 range.
use super::sqrt;
use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

// floor(2^1344 * 2/pi), least significant limb first. Generated from
// pi = 16 atan(1/5) - 4 atan(1/239) at 460 and 540 decimal digits.
const INV_HALF_PI: [u64; 21] = [
    0xa9e391615ee61b08,
    0xf0cfbc209af4361d,
    0x56033046fc7b6bab,
    0x6bfb5fb11f8d5d08,
    0x3d0739f78a5292ea,
    0x7527bac7ebe5f17b,
    0x4f463f669e5fea2d,
    0x6d367ecf27cb09b7,
    0xef2f118b5a0a6d1f,
    0x1ff897ffde05980f,
    0x9c845f8bbdf9283b,
    0x3991d639835339f4,
    0xe99c7026b45f7e41,
    0xe88235f52ebb4484,
    0xfe1deb1cb129a73e,
    0x06492eea09d1921c,
    0xb7246e3a424dd2e0,
    0xfe5163abdebbc561,
    0xdb6295993c439041,
    0xfc2757d1f534ddc0,
    0xa2f9836e4e441529,
];

fn reduce(a: f64) -> (u8, f64) {
    if a <= FRAC_PI_4 {
        return (0, a);
    }
    let b = a.to_bits();
    let m = (b & ((1 << 52) - 1)) | (1 << 52);
    let mut product = [0u64; 23];
    let mut carry = 0u128;
    for (i, digit) in INV_HALF_PI.iter().enumerate() {
        let term = u128::from(m) * u128::from(*digit) + carry;
        product[i] = term as u64;
        carry = term >> 64;
    }
    product[21] = carry as u64;
    // Bits around the binary point select the nearest quadrant and
    // the signed distance to it. Complement before floating conversion
    // so values very close to the next quadrant retain their precision.
    let point = 1344 + 52 + 1023 - (b >> 52) as usize;
    let extract = |offset: usize| {
        let i = offset / 64;
        let shift = offset % 64;
        let pair = (u128::from(product[i + 1]) << 64) | u128::from(product[i]);
        (pair >> shift) as u64
    };
    let f = (u128::from(extract(point - 64)) << 64) | u128::from(extract(point - 128));
    let up = f >> 127 != 0;
    let quadrant = ((extract(point) & 3) as u8 + u8::from(up)) & 3;
    let magnitude = if up { !f } else { f };
    let fraction = (magnitude as f64) * f64::from_bits((1023 - 128) << 52);
    (quadrant, if up { -fraction } else { fraction } * FRAC_PI_2)
}

pub fn sin_cos(x: f64) -> (f64, f64) {
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    if x.abs() < 1e-9 {
        return (x, 1.0);
    }
    let (quadrant, r) = reduce(x.abs());
    let z = -r * r;
    let (mut s, mut c) = (1.0, 1.0);
    for i in (1..=9).rev() {
        let n = 2 * i;
        s = 1. + s * z / f64::from(n * (n + 1));
        c = 1. + c * z / f64::from(n * (n - 1));
    }
    s *= r;
    let (s, c) = match quadrant {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    };
    (if x.is_sign_negative() { -s } else { s }, c)
}

/// First octant. A pi/4 shift bounds the series argument by sqrt(2)-1.
fn first_octant(z: f64) -> f64 {
    let shift = z > core::f64::consts::SQRT_2 - 1.;
    let t = if shift { (z - 1.) / (z + 1.) } else { z };
    let mut p = 0.;
    for i in (1..=23).rev() {
        p = 1. / f64::from(2 * i + 1) - t * t * p;
    }
    let angle = t - t * t * t * p;
    if shift { FRAC_PI_4 + angle } else { angle }
}

pub fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    let (a, b) = (y.abs(), x.abs());
    let theta = if a == 0. {
        0.
    } else if a == b {
        FRAC_PI_4
    } else if a > b {
        FRAC_PI_2 - first_octant(b / a)
    } else {
        first_octant(a / b)
    };
    let result = if x.is_sign_negative() {
        PI - theta
    } else {
        theta
    };
    result.copysign(y)
}

pub fn asin(x: f64) -> f64 {
    atan2(x, sqrt((1. - x) * (1. + x)))
}
pub fn acos(x: f64) -> f64 {
    atan2(sqrt((1. - x) * (1. + x)), x)
}
