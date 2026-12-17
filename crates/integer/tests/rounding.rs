//! Binary64 rounding checks independent of source parsing and VM dispatch.
use ruvex_integer::Ref;

fn set(words: &mut [u32], bit: usize) {
    words[bit / 32] |= 1 << (bit % 32);
}

fn check(words: &[u32], expected: f64) {
    for negative in [false, true] {
        let result = Ref::new(negative, words).as_number();
        let signed = if negative && expected != 0.0 {
            -expected
        } else {
            expected
        };
        assert_eq!(
            result.to_bits(),
            signed.to_bits(),
            "negative={negative}, words={words:x?}"
        );
    }
}

#[test]
fn midpoint_rounding_at_every_binary64_integer_spacing() {
    for exponent in 53..=1023 {
        let base = (exponent as u64 + 1023) << 52;
        let halfway = exponent - 53;
        for odd in [false, true] {
            let mut words = [0_u32; 32];
            set(&mut words, exponent);
            if odd {
                set(&mut words, halfway + 1);
            }
            let lower = base + u64::from(odd);
            check(&words, f64::from_bits(lower));
            set(&mut words, halfway);
            check(&words, f64::from_bits(lower + u64::from(odd)));
            if halfway != 0 {
                // A single nonzero bit far below the midpoint breaks a tie.
                set(&mut words, 0);
                check(&words, f64::from_bits(lower + 1));
            }
        }
    }
}

#[test]
fn rounding_can_carry_into_the_next_exponent_or_infinity() {
    for exponent in 53..=1023 {
        let mut words = [0_u32; 32];
        for i in exponent - 52..=exponent {
            set(&mut words, i);
        }
        let next = (exponent as u64 + 1024) << 52;
        check(&words, f64::from_bits(next - 1));
        set(&mut words, exponent - 53);
        check(&words, f64::from_bits(next));
    }
    let mut words = [0_u32; 33];
    set(&mut words, 1024);
    check(&words, f64::INFINITY);
}

#[test]
fn exact_small_inputs_preserve_value_and_canonical_zero() {
    check(&[], 0.0);
    check(&[0; 33], 0.0);
    for bit in 0..=53 {
        let n = 1_u64 << bit;
        for m in [n - 1, n, n + 1] {
            check(&[m as u32, (m >> 32) as u32], m as f64);
        }
    }
}
