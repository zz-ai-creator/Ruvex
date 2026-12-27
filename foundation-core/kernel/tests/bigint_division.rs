use ruvex_kernel::bigint::{BigInt, Error, Limits};
use ruvex_kernel::primitive::Binary;

const LIMITS: Limits = Limits {
    words: 128,
    work: 2_000_000,
};

fn integer(negative: bool, digits: &[u32]) -> BigInt {
    BigInt::from_words(negative, digits, LIMITS).unwrap()
}

fn native(negative: bool, n: u128) -> BigInt {
    let digits: [u32; 4] = core::array::from_fn(|i| (n >> (i * 32)) as u32);
    integer(negative, &digits)
}

fn check_native(n: u128, d: u128) {
    for neg_n in [false, true] {
        for neg_d in [false, true] {
            let a = native(neg_n, n);
            let b = native(neg_d, d);
            let q = native(neg_n ^ neg_d, n / d);
            let r = native(neg_n, n % d);
            assert_eq!(a.binary(Binary::Divide, &b, LIMITS).unwrap(), q);
            assert_eq!(a.binary(Binary::Remainder, &b, LIMITS).unwrap(), r);
            assert_eq!(a.div_rem(&b, LIMITS).unwrap(), (q, r));
        }
    }
}

#[test]
fn quotient_estimates_at_radix_boundaries() {
    const B: u128 = 1 << 32;
    const H: u128 = B / 2;
    let divisor = H * B + (B - 1);
    // The quotient digit must stay below the radix.
    check_native((divisor - 1) * B, divisor);
    // Exercise a large second divisor word near the half-radix boundary.
    check_native((H - 1) * B * B, divisor);
    // The leading two words suggest 2, but the low word forces add-back.
    let divisor = H * B * B + 1;
    check_native(2 * divisor - 1, divisor);
    for d in [1, B - 1, B, B + 1, B * B - 1, B * B, B * B + 1, u128::MAX] {
        for n in [0, d - 1, d, d.saturating_add(1), u128::MAX] {
            check_native(n, d);
        }
    }
}

#[test]
fn rounded_reciprocal_across_normalizations() {
    const B: u128 = 1 << 32;
    for shift in 0..32 {
        let high = (B / 2) >> shift;
        for h in [high, high * 2 - 1] {
            for tail in [0, 1, B - 1, B, B * B - 1] {
                let d = h * B * B + tail;
                for q in [1, 2, B / 2, B - 2, B - 1, B] {
                    for n in [q * d - 1, q * d, q * d + 1] {
                        check_native(n, d);
                    }
                }
            }
        }
    }
}

fn next(state: &mut u64) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 32) as u32
}

fn random_u128(state: &mut u64) -> u128 {
    (0..4).fold(0, |n, _| (n << 32) | u128::from(next(state)))
}

#[test]
fn random_operands_match_native_division_across_all_widths() {
    let mut state = 0x3b43_b76d_adb1_05df;
    for bits in 1..=128 {
        for _ in 0..8 {
            let n = random_u128(&mut state);
            let d = (random_u128(&mut state) >> (128 - bits)) | (1u128 << (bits - 1));
            check_native(n, d);
        }
    }
}

// Build n = q*d + r independently. Each diagonal contains at most 128
// products, so it fits in u128 before the single final carry pass.
fn compose(q: &[u32], d: &[u32], r: &[u32]) -> Vec<u32> {
    let mut sums = vec![0u128; q.len() + d.len()];
    for (i, &x) in q.iter().enumerate() {
        for (j, &y) in d.iter().enumerate() {
            sums[i + j] += u128::from(x) * u128::from(y);
        }
    }
    for (sum, &digit) in sums.iter_mut().zip(r) {
        *sum += u128::from(digit);
    }
    let mut carry = 0;
    let mut words = Vec::new();
    for sum in sums {
        let n = sum + carry;
        words.push(n as u32);
        carry = n >> 32;
    }
    assert_eq!(carry, 0);
    words
}

#[test]
fn large_known_quotients_cover_every_normalization_shift() {
    let mut state = 0xd94b_e8d2_4644_b769;
    for i in 0..1024 {
        let n = 1 + next(&mut state) as usize % 64;
        let m = 1 + next(&mut state) as usize % 64;
        let mut q = vec![0; n];
        let mut d = vec![0; m];
        let mut r = vec![0; m];
        q.fill_with(|| next(&mut state));
        d.fill_with(|| next(&mut state));
        r.fill_with(|| next(&mut state));
        q[n - 1] |= 1;
        d[m - 1] = (d[m - 1] | (1 << 31)) >> (i % 32);
        r[m - 1] %= d[m - 1];
        match (i / 32) % 4 {
            0 => q.fill(u32::MAX),
            1 => q[..n - 1].fill(0),
            2 => r.fill(0),
            _ => {}
        }
        let neg_n = i & 64 != 0;
        let neg_d = i & 128 != 0;
        let a = integer(neg_n, &compose(&q, &d, &r));
        let b = integer(neg_d, &d);
        let expected = (integer(neg_n ^ neg_d, &q), integer(neg_n, &r));
        assert_eq!(a.div_rem(&b, LIMITS).unwrap(), expected, "case {i}");
    }
}

#[test]
fn exact_word_and_work_limits_apply_before_shorter_quotients() {
    let a = integer(true, &[u32::MAX; 128]);
    for b in [
        integer(false, &[1]),
        integer(true, &[u32::MAX, 1]),
        integer(false, &[u32::MAX; 128]),
        integer(false, &[0]),
    ] {
        for (x, y) in [(&a, &b), (&b, &a)] {
            let m = x.words().len() as u64;
            let n = y.words().len() as u64;
            let work = 1 + m + n + 96 * m * n;
            let exact = Limits { words: 128, work };
            if y.is_zero() {
                let empty = Limits { words: 0, work: 0 };
                assert_eq!(x.div_rem(y, empty), Err(Error::DivisionByZero));
                continue;
            }
            assert_eq!(x.div_rem(y, exact).unwrap(), x.div_rem(y, LIMITS).unwrap());
            for short in [
                Limits { words: 127, work },
                Limits {
                    work: work - 1,
                    ..exact
                },
            ] {
                assert_eq!(x.div_rem(y, short), Err(Error::Limit));
            }
        }
    }
    assert_eq!(a.words(), &[u32::MAX; 128]);
}
