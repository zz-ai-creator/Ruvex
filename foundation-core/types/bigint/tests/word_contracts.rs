use ruvex_bigint::{BigInt, Binary, Block, BlockStorage, Error, Limits, Unary};
use std::cell::RefCell;

const LIMITS: Limits = Limits {
    words: 16,
    work: 128,
};

thread_local! {
    static IDLE: RefCell<Option<Block>> = const { RefCell::new(None) };
}

struct Host;

impl BlockStorage for Host {
    fn take(_: usize) -> Option<Block> {
        IDLE.take()
    }

    fn recycle(block: Block) {
        IDLE.set(Some(block));
    }
}

fn digits(x: i128) -> Vec<u32> {
    let mut magnitude = x.unsigned_abs();
    let mut words = Vec::new();
    while magnitude != 0 {
        words.push(magnitude as u32);
        magnitude >>= 32;
    }
    words
}

fn integer(x: i128) -> BigInt {
    BigInt::from_words(x < 0, &digits(x), LIMITS).unwrap()
}

fn inline(value: BigInt, expected: i128) {
    assert_eq!(value.is_negative(), expected < 0);
    assert_eq!(
        value.magnitude_words().unwrap().as_slice(),
        digits(expected)
    );
    assert_eq!(value.retained_bytes(), 0);
}

fn apply(x: &BigInt, op: Binary, y: &BigInt) -> BigInt {
    x.binary_with::<Host>(op, y, LIMITS).unwrap()
}

#[test]
fn signed_counts_reverse_direction_across_word_boundaries() {
    let pattern = 0x3210_fedc_ba98_7655_i128;
    for x in [0, 1, -1, pattern, -pattern, i128::MIN, i128::MAX] {
        let value = integer(x);
        for n in [0, 1, 7, 31, 32, 33, 63, 64, 65, 95, 96, 97, 127] {
            let count = integer(n);
            let reverse = integer(-n);
            inline(apply(&value, Binary::Right, &count), x >> n);
            inline(apply(&value, Binary::Left, &reverse), x >> n);
            let shifted = x << n;
            if shifted >> n == x {
                inline(apply(&value, Binary::Left, &count), shifted);
                inline(apply(&value, Binary::Right, &reverse), shifted);
            }
        }
    }
}

#[test]
fn oversized_counts_saturate_only_in_the_effective_right_direction() {
    for n in [128_i128, 1 << 32, 1 << 96] {
        for (left, right, count) in [
            (Binary::Left, Binary::Right, integer(n)),
            (Binary::Right, Binary::Left, integer(-n)),
        ] {
            inline(apply(&integer(0), left, &count), 0);
            for x in [i128::MIN, i128::MAX] {
                let value = integer(x);
                inline(apply(&value, right, &count), x >> 127);
                let limits = Limits { words: 4, ..LIMITS };
                let result = value.binary_with::<Host>(left, &count, limits);
                assert_eq!(result.err(), Some(Error::Limit));
            }
        }
    }
}

#[test]
fn bitwise_results_match_signed_arithmetic_for_unequal_widths() {
    let pattern = 0x1234_5678_90ab_cdef_7654_3210_fedc_ba98_i128;
    for wide in [pattern, -pattern, i128::MIN] {
        for short in [0x8765_4321, -0x8765_4321, 1 << 64, -1_i128 << 64] {
            for (a, b) in [(wide, short), (short, wide)] {
                let (x, y) = (integer(a), integer(b));
                inline(apply(&x, Binary::And, &y), a & b);
                inline(apply(&x, Binary::Or, &y), a | b);
                inline(apply(&x, Binary::Xor, &y), a ^ b);
            }
        }
    }
}

#[test]
fn dirty_shift_padding_and_cancellation_at_the_signed_inline_boundary() {
    let poison = BigInt::from_words(false, &[0x5555_5555; 8], LIMITS).unwrap();
    drop(poison.unary_with::<Host>(Unary::Negate, LIMITS).unwrap());
    assert!(IDLE.with_borrow(Option::is_some));

    // x = 2^192 and y = -(2^192 + 2^127). Their XOR is exactly -2^127.
    let x = apply(&integer(1), Binary::Left, &integer(192));
    assert!(IDLE.with_borrow(Option::is_none));
    assert_eq!(
        x.magnitude_words().unwrap().as_slice(),
        [0, 0, 0, 0, 0, 0, 1]
    );
    let y = BigInt::from_words(true, &[0, 0, 0, 1 << 31, 0, 0, 1], LIMITS).unwrap();
    let min = apply(&x, Binary::Xor, &y);
    let positive = min.unary_with::<Host>(Unary::Negate, LIMITS).unwrap();
    inline(min, i128::MIN);
    assert!(!positive.is_negative());
    assert_eq!(
        positive.magnitude_words().unwrap().as_slice(),
        [0, 0, 0, 1 << 31]
    );
    assert!(positive.retained_bytes() > 0);
    let restored = positive.unary_with::<Host>(Unary::Negate, LIMITS).unwrap();
    inline(restored, i128::MIN);
    let shifted = apply(&y, Binary::Right, &integer(66));
    inline(shifted, (-1_i128 << 126) - (1 << 61));
}
