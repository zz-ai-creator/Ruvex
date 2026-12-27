use ruvex_magnitude::{BigInt, Block, BlockStorage, Blocks, Error, Limits};
use ruvex_number::primitive::{Binary, Binary::*, Unary};
use std::cell::RefCell;

const FULL: Limits = Limits {
    words: 256,
    work: 1_000_000,
};

thread_local! {
    static IDLE: RefCell<Blocks> = const { RefCell::new(Blocks::new()) };
}

struct Host;

impl BlockStorage for Host {
    fn take(words: usize) -> Option<Block> {
        IDLE.try_with(|cell| cell.try_borrow_mut().ok()?.take(words))
            .ok()
            .flatten()
    }

    fn recycle(block: Block) {
        let _ = IDLE.try_with(|cell| {
            if let Ok(mut idle) = cell.try_borrow_mut() {
                idle.recycle(block);
            }
        });
    }
}

fn idle_bytes() -> usize {
    IDLE.with_borrow(Blocks::retained_bytes)
}

fn integer(negative: bool, words: &[u32]) -> BigInt {
    BigInt::from_words(negative, words, FULL).unwrap()
}

fn operands() -> (BigInt, BigInt) {
    // Both the quotient and the nonzero remainder have four limbs.
    (
        integer(true, &[13, 0, 0, 3, 23, 0, 5]),
        integer(true, &[1, 0, 0, 3]),
    )
}

fn check_reuse(
    op: impl std::fmt::Debug,
    words: usize,
    work: u64,
    owned: impl Fn(Limits) -> Result<BigInt, Error>,
    cached: impl Fn(Limits) -> Result<BigInt, Error>,
) {
    let exact = Limits { words, work };
    let expected = owned(exact).unwrap();
    assert!((4..=7).contains(&expected.words().len()), "{op:?}");
    for short in [
        Limits {
            words: words - 1,
            work,
        },
        Limits {
            words,
            work: work - 1,
        },
    ] {
        assert_eq!(owned(short), Err(Error::Limit), "{op:?} {short:?}");
        assert_eq!(cached(short), Err(Error::Limit), "{op:?} {short:?}");
    }

    // Leave exactly one dirty block available, including a nonzero high tail.
    IDLE.with_borrow_mut(Blocks::clear);
    let dirty = integer(false, &[0xdead_beef; 8])
        .power_with::<Host>(&BigInt::from_i64(1), FULL)
        .unwrap();
    let slot = dirty.words().as_ptr();
    let bytes = dirty.retained_bytes();
    drop(dirty);
    assert_eq!(idle_bytes(), bytes);
    let result = cached(exact).unwrap();
    assert_eq!(result.words().as_ptr(), slot, "{op:?}");
    assert_eq!(idle_bytes(), 0, "{op:?}");
    assert_eq!(result, expected, "{op:?}");
    drop(result);
    assert_eq!(idle_bytes(), bytes, "{op:?}");
}

#[test]
fn binary_results_reuse_a_dirty_block_at_the_exact_budget() {
    let (x, y) = operands();
    let forward = BigInt::from_i64(33);
    let reverse = BigInt::from_i64(-33);
    let two = BigInt::from_i64(2);
    for (a, op, b, words, work) in [
        (&x, Add, &y, 7, 12),
        (&x, Subtract, &y, 7, 12),
        (&y, Multiply, &y, 7, 25),
        (&y, Pow, &two, 7, 31),
        (&x, Divide, &y, 7, 12 + 96 * 7 * 4),
        (&x, Remainder, &y, 7, 12 + 96 * 7 * 4),
        (&x, And, &y, 7, 12),
        (&x, Or, &y, 7, 12),
        (&x, Xor, &y, 7, 12),
        (&y, Left, &forward, 5, 7),
        (&x, Right, &forward, 7, 9),
        (&x, Left, &reverse, 7, 9),
        (&y, Right, &reverse, 5, 7),
    ] {
        check_reuse(
            op,
            words,
            work,
            |limits| a.binary(op, b, limits),
            |limits| a.binary_with::<Host>(op, b, limits),
        );
    }
}

#[test]
fn unary_results_reuse_a_dirty_block_at_the_exact_budget() {
    let (x, _) = operands();
    for (op, work) in [
        (Unary::Negate, 8),
        (Unary::BitNot, 9),
        (Unary::Increment, 9),
        (Unary::Decrement, 9),
    ] {
        check_reuse(
            op,
            7,
            work,
            |limits| x.unary(op, limits),
            |limits| x.unary_with::<Host>(op, limits),
        );
    }
}

#[test]
fn signed_operations_match_owned_results_across_block_boundaries() {
    for n in [2, 3, 8, 9, 16, 17, 32, 33, 64, 65, 97] {
        let mut sparse = vec![0; n];
        sparse[n - 1] = 1;
        for negative in [false, true] {
            let x = integer(negative, &vec![u32::MAX; n]);
            let power = integer(negative, &sparse);
            for a in [&x, &power] {
                for op in [
                    Unary::Negate,
                    Unary::BitNot,
                    Unary::Increment,
                    Unary::Decrement,
                ] {
                    assert_eq!(
                        a.unary_with::<Host>(op, FULL).unwrap(),
                        a.unary(op, FULL).unwrap(),
                        "{a:?} {op:?}"
                    );
                }
                for sign in [false, true] {
                    for b in [
                        integer(sign, &[1]),
                        integer(sign, &vec![0xa5a5_5a5a; n / 2 + 1]),
                        integer(sign, &sparse),
                        integer(sign, &vec![u32::MAX; n]),
                    ] {
                        for op in [Add, Subtract, Multiply, Divide, Remainder, And, Or, Xor] {
                            assert_eq!(
                                a.binary_with::<Host>(op, &b, FULL).unwrap(),
                                a.binary(op, &b, FULL).unwrap(),
                                "{a:?} {op:?} {b:?}"
                            );
                        }
                    }
                }
                for distance in [-65, -32, -31, -1, 0, 1, 31, 32, 33, 64, 65] {
                    let count = BigInt::from_i64(distance);
                    for op in [Left, Right] {
                        assert_eq!(
                            a.binary_with::<Host>(op, &count, FULL).unwrap(),
                            a.binary(op, &count, FULL).unwrap(),
                            "{a:?} {op:?} {distance}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn carry_crosses_each_class_only_when_the_extra_limb_is_allowed() {
    let minus_one = BigInt::from_i64(-1);
    for n in [2, 8, 16, 32, 64] {
        let x = integer(false, &vec![u32::MAX; n]);
        let mut words = vec![0; n + 1];
        words[n] = 1;
        let exact = Limits {
            words: n + 1,
            work: n as u64 + 2,
        };
        let short = Limits { words: n, ..exact };
        assert_eq!(
            x.unary_with::<Host>(Unary::BitNot, short),
            Err(Error::Limit)
        );
        assert_eq!(
            x.binary_with::<Host>(Xor, &minus_one, short),
            Err(Error::Limit)
        );
        let complement = x.unary_with::<Host>(Unary::BitNot, exact).unwrap();
        assert_eq!(complement, integer(true, &words));
        assert_eq!(
            x.binary_with::<Host>(Xor, &minus_one, exact),
            Ok(complement)
        );
        assert_eq!(
            x.binary_with::<Host>(Subtract, &minus_one, exact),
            Ok(integer(false, &words))
        );
    }
}

#[test]
fn overlapping_results_return_only_the_released_storage() {
    IDLE.with_borrow_mut(Blocks::clear);
    let (x, y) = operands();
    let q = x.binary_with::<Host>(Divide, &y, FULL).unwrap();
    let r = x.binary_with::<Host>(Remainder, &y, FULL).unwrap();
    let product = q.binary_with::<Host>(Multiply, &y, FULL).unwrap();
    let bytes = q.retained_bytes();
    let slot = q.words().as_ptr();
    assert_ne!(slot, r.words().as_ptr());
    assert_ne!(slot, product.words().as_ptr());
    assert_ne!(r.words().as_ptr(), product.words().as_ptr());
    assert_eq!(idle_bytes(), 0);
    drop(q);
    assert_eq!(idle_bytes(), bytes);

    let restored = product.binary_with::<Host>(Add, &r, FULL).unwrap();
    assert_eq!(restored.words().as_ptr(), slot);
    assert_eq!(restored, x);
    assert_eq!(idle_bytes(), 0);
    drop((product, r));
    assert_eq!(idle_bytes(), 2 * bytes);
    assert_eq!(restored.to_f64().to_bits(), x.to_f64().to_bits());
    assert_eq!(
        restored.unary_with::<Host>(Unary::BitNot, FULL),
        x.unary(Unary::BitNot, FULL)
    );
    drop(restored);
    assert_eq!(idle_bytes(), 3 * bytes);
}

#[test]
fn rejected_operations_preserve_error_precedence_and_live_inputs() {
    let (original, _) = operands();
    let x = original.unary_with::<Host>(Unary::Negate, FULL).unwrap();
    let zero = BigInt::from_i64(0);
    let huge = integer(true, &[0, 0, 1]);
    let short = Limits { words: 0, work: 0 };
    for limits in [short, FULL] {
        for (op, rhs) in [
            (Divide, &zero),
            (Remainder, &zero),
            (LogicalRight, &zero),
            (Left, &huge),
            (Right, &huge),
            (Pow, &huge),
        ] {
            assert_eq!(
                x.binary_with::<Host>(op, rhs, limits),
                x.binary(op, rhs, limits),
                "{op:?} {limits:?}"
            );
        }
        assert_eq!(
            x.unary_with::<Host>(Unary::Plus, limits),
            Err(Error::UnaryPlus)
        );
    }
    assert_eq!(x.unary_with::<Host>(Unary::Negate, FULL), Ok(original));
}

#[test]
fn paired_division_recycles_the_quotient_and_remainder_independently() {
    IDLE.with_borrow_mut(Blocks::clear);
    let (x, y) = operands();
    let exact = Limits {
        words: 7,
        work: 12 + 96 * 7 * 4,
    };
    let expected = x.div_rem(&y, exact).unwrap();
    let (q, r) = x.div_rem_with::<Host>(&y, exact).unwrap();
    let q_slot = q.words().as_ptr();
    let r_slot = r.words().as_ptr();
    let bytes = q.retained_bytes();
    assert_ne!(q_slot, r_slot);
    assert_eq!(q, expected.0);
    assert_eq!(r, expected.1);
    assert_eq!(idle_bytes(), 0);

    // Exchange the two blocks while one result is always live.
    drop(r);
    assert_eq!(idle_bytes(), bytes);
    let next_q = x.binary_with::<Host>(Divide, &y, exact).unwrap();
    assert_eq!(next_q.words().as_ptr(), r_slot);
    assert_eq!(q, expected.0);
    drop(q);
    assert_eq!(idle_bytes(), bytes);
    let next_r = x.binary_with::<Host>(Remainder, &y, exact).unwrap();
    assert_eq!(next_r.words().as_ptr(), q_slot);
    assert_eq!(idle_bytes(), 0);
    assert_eq!(next_q, expected.0);
    assert_eq!(next_r, expected.1);
    drop(next_q);
    assert_eq!(next_r, expected.1);
    drop(next_r);
    assert_eq!(idle_bytes(), 2 * bytes);

    let pair = x.div_rem_with::<Host>(&y, exact).unwrap();
    assert_eq!(idle_bytes(), 0);
    assert_eq!(pair, expected);
    drop(pair);
    assert_eq!(idle_bytes(), 2 * bytes);
}

#[test]
fn increment_and_decrement_cross_the_largest_block_boundary_in_both_directions() {
    let mut high = [0; 65];
    high[64] = 1;
    for (negative, shrink, grow) in [
        (false, Unary::Decrement, Unary::Increment),
        (true, Unary::Increment, Unary::Decrement),
    ] {
        let x = integer(negative, &high);
        let narrow = x.unary_with::<Host>(shrink, FULL).unwrap();
        assert_eq!(narrow, integer(negative, &[u32::MAX; 64]));
        let short = Limits { words: 64, ..FULL };
        assert_eq!(narrow.unary_with::<Host>(grow, short), Err(Error::Limit));
        assert_eq!(narrow.unary_with::<Host>(grow, FULL), Ok(x));
    }
    for (n, op) in [(-1, Unary::Increment), (1, Unary::Decrement)] {
        assert_eq!(
            BigInt::from_i64(n).unary_with::<Host>(op, FULL),
            Ok(BigInt::from_i64(0))
        );
    }
}

#[test]
fn wide_intermediates_normalize_to_the_exact_signed_magnitude() {
    let mut high = [0; 65];
    high[64] = 1;
    let mut dividend = high;
    dividend[3] = 1;
    let mut half = [0; 64];
    half[63] = 1 << 31;
    for negative in [false, true] {
        let x = integer(negative, &dividend);
        let y = integer(negative, &high);
        let expected = integer(negative, &[0, 0, 0, 1]);
        let (q, r) = x.div_rem_with::<Host>(&y, FULL).unwrap();
        assert_eq!(q, BigInt::from_i64(1));
        assert_eq!(r, expected);
        assert_eq!(x.binary_with::<Host>(Remainder, &y, FULL), Ok(expected));
        assert_eq!(
            y.binary_with::<Host>(Right, &BigInt::from_i64(1), FULL),
            Ok(integer(negative, &half))
        );
    }
}

fn check_binary(a: &BigInt, op: Binary, b: &BigInt, expected: &BigInt, work: u64) {
    let words = a
        .words()
        .len()
        .max(b.words().len())
        .max(expected.words().len());
    let exact = Limits { words, work };
    for run in [BigInt::binary, BigInt::binary_with::<Host>] {
        let result = run(a, op, b, exact).unwrap();
        assert_eq!(&result, expected, "{a:?} {op:?} {b:?}");
        if expected.words().len() <= 2 {
            assert_eq!(result.retained_bytes(), 0);
        }
        for short in [
            Limits {
                words: words - 1,
                work,
            },
            Limits {
                words,
                work: work - 1,
            },
        ] {
            assert_eq!(run(a, op, b, short), Err(Error::Limit), "{op:?} {short:?}");
        }
    }
}

#[test]
fn negative_right_shifts_round_only_when_discarding_nonzero_bits() {
    const M: u32 = u32::MAX;
    for (input, magnitude) in [
        (&[1, M, M][..], &[0, 0, 1][..]),
        (&[0, M, M], &[M, M]),
        (&[1, M], &[0, 1]),
    ] {
        let x = integer(true, input);
        let expected = integer(true, magnitude);
        let work = input.len() as u64 + 2;
        check_binary(&x, Right, &BigInt::from_i64(32), &expected, work);
        check_binary(&x, Left, &BigInt::from_i64(-32), &expected, work);
        let mut dst = BigInt::from_i64(71);
        let short = Limits {
            words: 3,
            work: work - 1,
        };
        assert_eq!(
            x.shift_into(&BigInt::from_i64(32), false, &mut dst, short),
            Err(Error::Limit)
        );
        assert_eq!(dst, BigInt::from_i64(71));
    }
    for (input, distance, magnitude) in [
        ([0, 0, 0, 1], 63, &[0, 2][..]),
        ([0, 1 << 30, 0, 1], 63, &[1, 2]),
        ([0, 0, M, M], 64, &[M, M]),
        ([1, 0, M, M], 64, &[0, 0, 1]),
        ([0, M, M, 1], 33, &[0, 0, 1]),
        ([0, 0, 2, 2], 65, &[1, 1]),
        ([0, 0, 3, 2], 65, &[2, 1]),
        ([1, 0, 0, 1], 96, &[2]),
        ([0, 0, 0, 1], 128, &[1]),
    ] {
        let x = integer(true, &input);
        let expected = integer(true, magnitude);
        check_binary(&x, Right, &BigInt::from_i64(distance), &expected, 6);
        check_binary(&x, Left, &BigInt::from_i64(-distance), &expected, 6);
    }
}

#[test]
fn signed_word_runs_cross_the_block_limit_and_trim_to_inline_results() {
    for n in [63, 64, 65] {
        let mut words = vec![0; n + 1];
        words[n] = 1;
        let high = integer(false, &words);
        let neg_high = integer(true, &words);
        words[n] = 0;
        words[17] = 1;
        let low = integer(false, &words);
        let neg_low = integer(true, &words);
        words[17..n].fill(u32::MAX);
        let gap = integer(false, &words);
        let neg_gap = integer(true, &words);
        words[0] = 1;
        let next = integer(false, &words);
        let zero = BigInt::from_i64(0);
        let one = BigInt::from_i64(1);
        for (a, op, b, expected) in [
            (&high, Subtract, &low, &gap),
            (&gap, Add, &low, &high),
            (&neg_high, And, &neg_low, &neg_high),
            (&neg_low, Or, &neg_high, &neg_low),
            (&neg_high, Xor, &neg_low, &gap),
            (&neg_low, Xor, &gap, &neg_high),
            (&gap, And, &neg_high, &zero),
            (&low, Or, &neg_high, &neg_gap),
            (&gap, Xor, &next, &one),
        ] {
            let work = (1 + a.words().len() + b.words().len()) as u64;
            check_binary(a, op, b, expected, work);
        }
        let mut half = vec![0; n];
        half[n - 1] = 1 << 31;
        let half = integer(true, &half);
        check_binary(&neg_high, Right, &one, &half, n as u64 + 3);
        let reverse = BigInt::from_i64(-1);
        check_binary(&half, Right, &reverse, &neg_high, n as u64 + 2);
    }
}

#[test]
fn multiplication_checks_the_last_carry_for_even_and_odd_widths() {
    for n in 2..=5 {
        let x = integer(true, &vec![u32::MAX; n]);
        for k in 1..n {
            // In base B = 2^32, (B^n - 1) * B^k fits n + k words.
            // Adding one to the multiplier forces a carry past the top pair.
            let mut factor = vec![0; k + 1];
            factor[k] = 1;
            let mut product = vec![u32::MAX; n + k];
            product[..k].fill(0);
            let work = ((n + 1) * (k + 2)) as u64;
            let y = integer(false, &factor);
            check_binary(&x, Multiply, &y, &integer(true, &product), work);
            factor[0] = 1;
            product[..k].fill(u32::MAX);
            product[k] -= 1;
            product[n..].fill(0);
            product.push(1);
            let y = integer(true, &factor);
            check_binary(&y, Multiply, &x, &integer(false, &product), work);
        }
    }
}

#[test]
fn short_logic_preserves_sign_extension_and_extra_carry() {
    let minus_one = BigInt::from_i64(-1);
    for n in 1..=2 {
        let full = integer(false, &vec![u32::MAX; n]);
        let mut high = vec![0; n + 1];
        high[n] = 1;
        let rounded = integer(true, &high);
        check_binary(&full, Xor, &minus_one, &rounded, n as u64 + 2);
        let mut top = vec![0; n];
        top[n - 1] = 1 << 31;
        let pos = integer(false, &top);
        let neg = integer(true, &top);
        check_binary(&pos, Xor, &neg, &rounded, 1 + 2 * n as u64);

        // When the higher words are sign extension, the longer operand
        // may have all its low words cleared and still be negative.
        let mut distant = vec![0; n + 4];
        distant[n + 3] = 1;
        let negative = integer(true, &distant);
        let work = (n + distant.len() + 1) as u64;
        check_binary(&negative, And, &full, &BigInt::from_i64(0), work);
        check_binary(&negative, Or, &neg, &neg, work);
    }
}
