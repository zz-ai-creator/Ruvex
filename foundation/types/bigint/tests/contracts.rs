use ruvex_bigint::{BigInt, Binary, Block, BlockCache, BlockStorage, Blocks, Error, Limits, Unary};
use std::cell::RefCell;

const FULL: Limits = Limits {
    words: 2048,
    work: 2_000_000,
};

thread_local! {
    static IDLE: RefCell<Blocks> = const { RefCell::new(Blocks::new()) };
}

struct Host;

impl BlockStorage for Host {
    fn take(words: usize) -> Option<Block> {
        IDLE.try_with(|pool| pool.try_borrow_mut().ok()?.take(words))
            .ok()
            .flatten()
    }

    fn recycle(block: Block) {
        let _ = IDLE.try_with(|pool| {
            if let Ok(mut idle) = pool.try_borrow_mut() {
                idle.recycle(block);
            }
        });
    }
}

// Input validation must finish before touching the host's idle blocks.
struct NoAccess;

impl BlockStorage for NoAccess {
    fn take(_: usize) -> Option<Block> {
        panic!("requested a block for a rejected input")
    }

    fn recycle(_: Block) {}
}

fn integer(negative: bool, digits: &[u32]) -> BigInt {
    BigInt::from_words(negative, digits, FULL).unwrap()
}

fn check(value: &BigInt, negative: bool, digits: &[u32]) {
    assert_eq!(value.is_negative(), negative);
    assert_eq!(value.low_magnitude(), digits.first().copied().unwrap_or(0));
    assert_eq!(value.magnitude_words().unwrap().as_slice(), digits);
    if digits.len() <= 2 {
        assert_eq!(value.retained_bytes(), 0);
    }
}

#[test]
fn padded_import_charges_the_entire_input_and_releases_padding() {
    let mut padded = [0; 1024];
    let exact = Limits {
        words: padded.len(),
        work: padded.len() as u64 + 1,
    };
    for negative in [false, true] {
        for digits in [&[][..], &[7, 9], &[u32::MAX; 2]] {
            padded.fill(0);
            padded[..digits.len()].copy_from_slice(digits);
            for short in [
                Limits { words: 2, ..exact },
                Limits {
                    work: exact.work - 1,
                    ..exact
                },
            ] {
                assert_eq!(
                    BigInt::from_words(negative, &padded, short).err(),
                    Some(Error::Limit)
                );
            }
            let x = BigInt::from_words(negative, &padded, exact).unwrap();
            check(&x, negative && !digits.is_empty(), digits);
        }
    }
    let zero = BigInt::from_words(true, &[], Limits { words: 0, work: 1 }).unwrap();
    check(&zero, false, &[]);
}

#[test]
fn magnitude_width_survives_sign_changes_at_every_u32_boundary() {
    for n in 1..=8 {
        let mut radix = vec![0; n + 1];
        radix[n] = 1;
        let mut next = radix.clone();
        next[0] = 1;
        let mut sign = vec![0; n];
        sign[n - 1] = 1 << 31;
        for digits in [vec![u32::MAX; n], radix, next, sign] {
            let exact = Limits {
                words: digits.len(),
                work: digits.len() as u64 + 1,
            };
            for negative in [false, true] {
                let x = BigInt::from_words(negative, &digits, exact).unwrap();
                check(&x, negative, &digits);
                let y = x.unary_with::<Host>(Unary::Negate, exact).unwrap();
                check(&y, !negative, &digits);
                for short in [
                    Limits {
                        words: digits.len() - 1,
                        ..exact
                    },
                    Limits {
                        work: exact.work - 1,
                        ..exact
                    },
                ] {
                    assert_eq!(
                        y.unary_with::<NoAccess>(Unary::Negate, short).err(),
                        Some(Error::Limit)
                    );
                }
            }
        }
    }
}

#[test]
fn complement_and_xor_charge_the_same_extra_magnitude_word() {
    let minus_one = integer(true, &[1]);
    for n in 1..=8 {
        let x = integer(false, &vec![u32::MAX; n]);
        let mut expected = vec![0; n + 1];
        expected[n] = 1;
        let exact = Limits {
            words: n + 1,
            work: n as u64 + 2,
        };
        let evaluate = |limits| {
            [
                x.unary_with::<Host>(Unary::BitNot, limits),
                x.binary_with::<Host>(Binary::Xor, &minus_one, limits),
            ]
        };
        for value in evaluate(exact) {
            check(&value.unwrap(), true, &expected);
        }
        for short in [
            Limits { words: n, ..exact },
            Limits {
                work: exact.work - 1,
                ..exact
            },
        ] {
            for value in evaluate(short) {
                assert_eq!(value.err(), Some(Error::Limit));
            }
        }
        check(&x, false, &vec![u32::MAX; n]);
    }
}

#[test]
fn work_and_input_limits_precede_host_access_and_division_by_zero() {
    use Binary::*;
    let two = integer(false, &[2]);
    let zero = integer(false, &[]);
    for n in [2, 12] {
        let x = integer(false, &vec![1; n]);
        for op in [Add, Subtract, Multiply, Divide, Remainder, And, Or, Xor] {
            let scale = match op {
                Multiply => 1,
                Divide | Remainder => 96,
                _ => 0,
            };
            let exact = Limits {
                words: n,
                work: n as u64 * (scale + 1) + 2,
            };
            for short in [
                Limits {
                    words: n - 1,
                    ..exact
                },
                Limits {
                    work: exact.work - 1,
                    ..exact
                },
            ] {
                assert_eq!(
                    x.binary_with::<NoAccess>(op, &two, short).err(),
                    Some(Error::Limit)
                );
            }
            let result = x.binary_with::<Host>(op, &two, exact).unwrap();
            if n == 2 {
                let digits: &[u32] = match op {
                    Add | Or | Xor => &[3, 1],
                    Subtract => &[u32::MAX],
                    Multiply => &[2, 2],
                    Divide => &[1 << 31],
                    Remainder => &[1],
                    And => &[],
                    _ => unreachable!(),
                };
                check(&result, false, digits);
            }
        }
        for op in [Divide, Remainder] {
            let empty = Limits { words: 0, work: 0 };
            assert_eq!(
                x.binary_with::<NoAccess>(op, &zero, empty).err(),
                Some(Error::Limit)
            );
            assert_eq!(
                x.binary_with::<NoAccess>(op, &zero, FULL).err(),
                Some(Error::DivisionByZero)
            );
        }
    }
}

#[test]
fn unequal_width_logic_preserves_both_operand_orders() {
    let one = integer(false, &[1]);
    let minus_two = integer(true, &[2]);
    for negative in [false, true] {
        let x = integer(negative, &[3; 9]);
        let mut even = [3; 9];
        even[0] = if negative { 4 } else { 2 };
        for (a, b) in [(&x, &one), (&one, &x)] {
            let and = a.binary_with::<Host>(Binary::And, b, FULL).unwrap();
            let or = a.binary_with::<Host>(Binary::Or, b, FULL).unwrap();
            check(&and, false, &[1]);
            check(&or, negative, &[3; 9]);
        }
        for (a, b) in [(&x, &minus_two), (&minus_two, &x)] {
            let and = a.binary_with::<Host>(Binary::And, b, FULL).unwrap();
            let or = a.binary_with::<Host>(Binary::Or, b, FULL).unwrap();
            check(&and, negative, &even);
            check(&or, true, &[1]);
        }
    }
}

#[test]
fn cancellation_returns_small_values_without_retaining_the_wide_allocation() {
    for n in [8, 1024] {
        let mut digits = vec![7; n];
        digits[..2].fill(u32::MAX);
        let x = integer(false, &digits);
        digits[..2].fill(0);
        let y = integer(false, &digits);
        for op in [Binary::Subtract, Binary::Xor] {
            let zero = x.binary_with::<Host>(op, &x, FULL).unwrap();
            let small = x.binary_with::<Host>(op, &y, FULL).unwrap();
            check(&zero, false, &[]);
            check(&small, false, &[u32::MAX; 2]);
        }
        let negative = y.binary_with::<Host>(Binary::Subtract, &x, FULL).unwrap();
        check(&negative, true, &[u32::MAX; 2]);
    }
}

fn owned<H: BlockStorage>(digits: &[u32]) -> BigInt {
    integer(false, digits)
        .unary_with::<H>(Unary::Negate, FULL)
        .unwrap()
}

fn idle_bytes() -> usize {
    IDLE.with_borrow(Blocks::retained_bytes)
}

#[test]
fn out_of_order_drop_reentry_and_clear_leave_live_results_intact() {
    IDLE.with_borrow_mut(Blocks::clear);
    let first = owned::<Host>(&[1; 6]);
    let middle = owned::<Host>(&[0x7654_3210; 8]);
    let last = owned::<Host>(&[3; 6]);
    assert_eq!(idle_bytes(), 0);
    drop(middle);
    assert_eq!(idle_bytes(), 32);
    IDLE.with_borrow_mut(|pool| {
        let nested = owned::<Host>(&[4; 6]);
        check(&nested, true, &[4; 6]);
        drop(nested);
        assert_eq!(pool.retained_bytes(), 32);
    });
    let reused = owned::<Host>(&[5; 6]);
    assert_eq!(idle_bytes(), 0);
    drop(last);
    assert_eq!(idle_bytes(), 32);
    IDLE.with_borrow_mut(Blocks::clear);
    check(&first, true, &[1; 6]);
    check(&reused, true, &[5; 6]);
    drop((first, reused));
    assert_eq!(idle_bytes(), 64);
}

#[test]
fn cache_caps_payload_per_class_and_excludes_live_and_oversized_results() {
    IDLE.with_borrow_mut(Blocks::clear);
    let mut expected = 0;
    for (width, capacity, slots) in [(6, 32, 24), (12, 64, 12), (24, 128, 8), (48, 256, 3)] {
        let digits = vec![3; width];
        let live: Vec<_> = (0..slots + 1).map(|_| owned::<Host>(&digits)).collect();
        assert_eq!(idle_bytes(), expected);
        assert!(live.iter().all(|x| x.retained_bytes() == capacity));
        drop(live);
        expected += capacity * slots;
        assert_eq!(idle_bytes(), expected);
    }
    drop(owned::<NoAccess>(&[3; 66]));
    assert_eq!(idle_bytes(), 3328);
    IDLE.with_borrow_mut(Blocks::clear);
    assert_eq!(idle_bytes(), 0);
}

#[test]
fn replacement_owner_checks_capacity_and_rebinds_the_release_callback() {
    use std::cell::Cell;
    thread_local! {
        static OFFER: Cell<Option<Block>> = const { Cell::new(None) };
    }

    struct Donor;
    impl BlockStorage for Donor {
        fn take(_: usize) -> Option<Block> {
            None
        }

        fn recycle(block: Block) {
            let _ = OFFER.try_with(|slot| slot.set(Some(block)));
        }
    }

    struct Recipient;
    impl BlockStorage for Recipient {
        fn take(_: usize) -> Option<Block> {
            OFFER.take()
        }

        fn recycle(block: Block) {
            Host::recycle(block);
        }
    }

    for (before, after) in [(6, 48), (48, 6)] {
        IDLE.with_borrow_mut(Blocks::clear);
        drop(owned::<Donor>(&vec![0x7654_3210; before]));
        let digits = vec![5; after];
        let result = owned::<Recipient>(&digits);
        check(&result, true, &digits);
        // An undersized offer requires a new block. An oversized offer
        // keeps its original capacity, even when only a prefix is used.
        assert_eq!(result.retained_bytes(), 256);
        assert_eq!(idle_bytes(), 0);
        drop(result);
        assert_eq!(idle_bytes(), 256);
        assert!(OFFER.take().is_none());
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn release_uses_the_dropping_threads_pool() {
    IDLE.with_borrow_mut(Blocks::clear);
    let value = owned::<Host>(&[6; 6]);
    let returned = std::thread::spawn(move || {
        assert_eq!(idle_bytes(), 0);
        check(&value, true, &[6; 6]);
        drop(value);
        assert_eq!(idle_bytes(), 32);
        let next = owned::<Host>(&[7; 6]);
        assert_eq!(idle_bytes(), 0);
        next
    })
    .join()
    .unwrap();
    assert_eq!(idle_bytes(), 0);
    check(&returned, true, &[7; 6]);
    drop(returned);
    assert_eq!(idle_bytes(), 32);
}

#[test]
fn signed_import_reserves_only_the_required_sign_space() {
    for n in [4, 8, 16, 32, 64] {
        for negative in [false, true] {
            for top in [1, i32::MAX as u32, 1 << 31, u32::MAX] {
                let mut data = vec![1; n];
                data[n - 1] = top;
                let x = integer(negative, &data);
                check(&x, negative, &data);
                if top < 1 << 31 {
                    assert_eq!(x.retained_bytes(), if n == 4 { 0 } else { n * 4 });
                }
            }
        }
    }
}

#[test]
fn equal_width_division_orders_the_low_words_and_preserves_remainder_sign() {
    for n in [1, 2, 3, 4, 7, 16, 65, 128] {
        let mut smaller = vec![u32::MAX; n];
        smaller[0] -= 1;
        let larger = vec![u32::MAX; n];
        for a in [false, true] {
            for b in [false, true] {
                let x = integer(a, &smaller);
                let y = integer(b, &larger);
                check(
                    &x.binary_with::<Host>(Binary::Divide, &y, FULL).unwrap(),
                    false,
                    &[],
                );
                check(
                    &x.binary_with::<Host>(Binary::Remainder, &y, FULL).unwrap(),
                    a,
                    &smaller,
                );
                check(
                    &y.binary_with::<Host>(Binary::Divide, &x, FULL).unwrap(),
                    a != b,
                    &[1],
                );
                check(
                    &y.binary_with::<Host>(Binary::Remainder, &x, FULL).unwrap(),
                    b,
                    &[1],
                );
            }
        }
    }
}

#[test]
fn idle_capacity_is_independent_of_live_results() {
    thread_local! {
        static BATCH: RefCell<BlockCache<64,64,64,64>> = const { RefCell::new(BlockCache::new()) };
    }
    struct Batch;
    impl BlockStorage for Batch {
        fn take(words: usize) -> Option<Block> {
            BATCH.with_borrow_mut(|cache| cache.take(words))
        }
        fn recycle(block: Block) {
            BATCH.with_borrow_mut(|cache| cache.recycle(block));
        }
    }
    let mut empty = BlockCache::<0, 0, 0, 0>::new();
    for len in [6, 12, 24, 48] {
        let digits = vec![7; len];
        let mut results: Vec<_> = (0..66).map(|_| owned::<Batch>(&digits)).collect();
        let last = results.pop().unwrap();
        drop(results);
        BATCH.with_borrow_mut(|cache| {
            assert_eq!(cache.retained_bytes(), 64 * (len * 4).next_power_of_two());
            let block = (1..=64).find_map(|size| cache.take(size)).unwrap();
            empty.recycle(block);
            assert_eq!(empty.retained_bytes(), 0);
            cache.clear();
        });
        check(&last, true, &digits);
        drop(last);
        BATCH.with_borrow_mut(BlockCache::clear);
    }
}
