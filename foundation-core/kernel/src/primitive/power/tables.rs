//! Compile-time reduction tables. No platform math calls or runtime division.
//! The log entries use dyadic multipliers r/256 for m near 1+i/128.
//! Round -ln(r/256) to units of 2^-36 and store its residual separately.
//! This makes k*LN2_HI + offset and (index/128)*LN2_HI exact.
const ONE: i128 = 1 << 104;

// -ln(r/256) = 2 atanh((256-r)/(256+r)). The argument is at most
// 1/3. Each recurrence multiplies by a short rational, keeping 104
// fractional bits. Even the largest intermediate fits in i128.
const fn offset(r: i128) -> i128 {
    let (a, b) = (256 - r, 256 + r);
    let mut term = ONE * a / b;
    let mut sum = 0;
    let mut i = 1;
    while term != 0 {
        sum += term / i;
        term = term * a * a / (b * b);
        i += 2;
    }
    sum * 2
}
const LN2: i128 = offset(128);
const fn split_offset(v: i128) -> (f64, f64) {
    let hi = (v + (1 << 67)) >> 68;
    (
        hi as f64 * (1.0 / (1u64 << 36) as f64),
        (v - (hi << 68)) as f64 * (1.0 / ONE as f64),
    )
}
pub(super) const LOG: [(i64, f64, f64); 129] = {
    let mut v = [(0, 0.0, 0.0); 129];
    let mut i = 0;
    while i <= 128 {
        let d = 128 + i as i128;
        let r = (256 * 128 + d / 2) / d;
        let (h, l) = split_offset(offset(r));
        v[i] = (r as i64, h, l);
        i += 1;
    }
    v
};
pub(super) const LOG_TWO: (f64, f64) = split_offset(LN2);

// exp(j ln(2)/128) in units of 2^-80. Split the multiplication at
// 40 bits to stay within i128 when generating the table.
pub(super) const EXP: [(f64, f64); 128] = {
    let mut v = [(0., 0.); 128];
    let mut i = 0;
    while i < 128 {
        let arg = (LN2 * i as i128) >> 31;
        let mut s = 1i128 << 80;
        let mut n = 22;
        while n > 0 {
            let mask = (1 << 40) - 1;
            let hi = (arg >> 40) * (s >> 40);
            let lo = ((arg >> 40) * (s & mask) + (s >> 40) * (arg & mask)) >> 40;
            s = (1 << 80) + (hi + lo) / n;
            n -= 1;
        }
        let scale = (1i128 << 80) as f64;
        let high = s as f64;
        v[i] = (high / scale, (s - high as i128) as f64 / scale);
        i += 1;
    }
    v
};
