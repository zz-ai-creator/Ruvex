//! Fixed storage for an exact sum of at most 2^53 - 1 binary64 values.
//! All finite operands are integers in units of 2^-1074. The largest
//! magnitude needs 2098 bits, leaving 53 carry bits and a sign bit.
const WORDS: usize = 34;

#[derive(Default)]
enum State {
    #[default]
    NegativeZero,
    Finite,
    Infinite(bool),
    Nan,
}

pub struct ExactSum {
    state: State,
    count: u64,
    words: [u64; WORDS],
}

impl Default for ExactSum {
    fn default() -> Self {
        Self {
            state: State::NegativeZero,
            count: 0,
            words: [0; WORDS],
        }
    }
}

impl ExactSum {
    pub fn len(&self) -> u64 {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// A false return means that the next input would exceed the count bound.
    pub fn push(&mut self, x: f64) -> bool {
        if self.count == (1u64 << 53) - 1 {
            return false;
        }
        self.count += 1;
        if matches!(self.state, State::Nan) {
            return true;
        }
        let negative = x.is_sign_negative();
        if x.is_nan() {
            self.state = State::Nan;
        } else if x.is_infinite() {
            self.state = if matches!(self.state,State::Infinite(s) if s!=negative) {
                State::Nan
            } else {
                State::Infinite(negative)
            };
        } else if !(matches!(self.state, State::Infinite(_)) || negative && x == 0.) {
            self.state = State::Finite;
            if x != 0. {
                self.accumulate(x.abs().to_bits(), negative);
            }
        }
        true
    }

    fn accumulate(&mut self, bits: u64, subtract: bool) {
        let exp = (bits >> 52) as usize;
        let shift = exp.saturating_sub(1);
        let frac = bits & ((1u64 << 52) - 1);
        let significand = if exp == 0 { frac } else { frac | (1u64 << 52) };
        let piece = u128::from(significand) << (shift % 64);
        let mut carry = 0;
        for (i, w) in self.words[shift / 64..].iter_mut().enumerate() {
            let part = match i {
                0 => piece as u64,
                1 => (piece >> 64) as u64,
                _ => 0,
            };
            // The high piece has at most 52 bits, leaving room for a carry.
            let v = part + carry;
            let (new, overflow) = if subtract {
                w.overflowing_sub(v)
            } else {
                w.overflowing_add(v)
            };
            *w = new;
            if i >= 1 && !overflow {
                break;
            }
            carry = u64::from(overflow);
        }
    }

    pub fn result(&self) -> f64 {
        match self.state {
            State::Nan => return f64::NAN,
            State::Infinite(true) => return f64::NEG_INFINITY,
            State::Infinite(false) => return f64::INFINITY,
            State::NegativeZero => return -0.,
            State::Finite => {}
        }
        let mut magnitude = self.words;
        let sign = magnitude[WORDS - 1] & (1u64 << 63);
        if sign != 0 {
            let mut carry = 1;
            for w in &mut magnitude {
                let (n, over) = (!*w).overflowing_add(carry);
                *w = n;
                carry = u64::from(over);
            }
        }
        f64::from_bits(sign | rounded(&magnitude))
    }
}

fn rounded(m: &[u64; WORDS]) -> u64 {
    let Some(i) = m.iter().rposition(|w| *w != 0) else {
        return 0;
    };
    let top = 64 * i + 63 - m[i].leading_zeros() as usize;
    if top <= 52 {
        return m[0];
    }
    if top >= 2098 {
        return f64::INFINITY.to_bits();
    }
    let drop = top - 52;
    let (word, bit) = (drop / 64, drop % 64);
    let wide = u128::from(m[word]) | (u128::from(m[word + 1]) << 64);
    let mantissa = (wide >> bit) as u64;
    let guard = (drop - 1) / 64;
    let mask = 1u64 << ((drop - 1) % 64);
    let halfway = m[guard] & mask != 0;
    let sticky = m[guard] & (mask - 1) != 0 || m[..guard].iter().any(|w| *w != 0);
    // The implicit bit supplies the first exponent unit. Rounding may
    // carry all the way to infinity at the largest finite boundary.
    ((drop as u64) << 52) + mantissa + u64::from(halfway && (sticky || mantissa & 1 != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(xs: &[f64]) -> f64 {
        let mut acc = ExactSum::default();
        for &x in xs {
            assert!(acc.push(x));
        }
        assert_eq!(acc.len(), xs.len() as u64);
        acc.result()
    }

    #[test]
    fn specials_signed_zero_and_overflow_cancellation() {
        let tiny = f64::from_bits(1);
        let big = f64::MAX;
        for (xs, y) in [
            (&[][..], -0.0),
            (&[-0., -0.], -0.0),
            (&[-0., 0.], 0.0),
            (&[-0., -1., 1.], 0.0),
            (&[big, big, -big], big),
            (&[-big, -big, big], -big),
            (&[big, tiny, -big], tiny),
            (&[big, -tiny, -big], -tiny),
            (&[big, big], f64::INFINITY),
            (&[-big, -big], f64::NEG_INFINITY),
            (&[f64::NEG_INFINITY, big], f64::NEG_INFINITY),
            (&[f64::INFINITY, big], f64::INFINITY),
        ] {
            assert_eq!(sum(xs).to_bits(), y.to_bits());
        }
        assert!(sum(&[f64::NAN, f64::INFINITY]).is_nan());
        assert!(sum(&[f64::INFINITY, f64::NEG_INFINITY]).is_nan());
    }

    #[test]
    fn every_guard_position_keeps_the_sticky_bit_across_cancellation() {
        let tiny = f64::from_bits(1);
        for exp in 2..=2046u64 {
            let x = f64::from_bits(exp << 52);
            let half = (x.next_up() - x) * 0.5;
            assert_eq!(sum(&[x, half]), x);
            assert_eq!(sum(&[-x, -half]), -x);
            assert_eq!(sum(&[x, half, tiny]), x.next_up());
            assert_eq!(sum(&[x.next_up(), half]), x.next_up().next_up());
            assert_eq!(sum(&[x, half, -tiny]), x);
            assert_eq!(sum(&[x, -tiny, -x]), -tiny);
        }
        let max = f64::MAX;
        let h = (max - max.next_down()) * 0.5;
        assert_eq!(sum(&[max, h]), f64::INFINITY);
        assert_eq!(sum(&[max, h, -tiny]), max);
    }
}
