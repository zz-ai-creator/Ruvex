use ruvex_kernel::{
    bigint::{
        Arithmetic, BigInt, Block, BlockCache, BlockStorage, Blocks, Buffers, Destination, Error,
        Limits, Logic,
    },
    primitive::{Binary, Unary},
};
use std::{cell::RefCell, thread};

const FULL: Limits = Limits {
    words: 128,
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

fn clear() {
    IDLE.with(|cell| cell.borrow_mut().clear());
}

fn block_bytes() -> usize {
    // Payload header with function pointer, length and eight limbs.
    #[repr(C)]
    struct Header {
        release: fn(Block),
        used: u32,
        limbs: [u32; 8],
    }
    size_of::<Header>()
}

fn expect_idle(count: usize) {
    IDLE.with(|cell| assert_eq!(cell.borrow().retained_bytes(), count * block_bytes()));
}

fn cached(x: &BigInt, n: i64) -> BigInt {
    x.power_with::<Host>(&BigInt::from_i64(n), FULL).unwrap()
}

fn sample() -> BigInt {
    BigInt::from_words(true, &[7, 0, 9, 1], FULL).unwrap()
}

#[test]
fn live_values_are_independent_when_released_out_of_order() {
    clear();
    let x = sample();
    let first = cached(&x, 1);
    let middle = cached(&first, 1);
    let last = cached(&x, 2);
    assert_eq!(first.retained_bytes(), block_bytes());
    assert_ne!(first.words().as_ptr(), x.words().as_ptr());
    assert_ne!(first.words().as_ptr(), middle.words().as_ptr());
    expect_idle(0);
    let slot = middle.words().as_ptr();
    drop(middle);
    expect_idle(1);
    let replacement = cached(&x, 2);
    assert_eq!(replacement.words().as_ptr(), slot);
    expect_idle(0);
    assert_eq!(first, x);
    assert_eq!(last, x.binary(Binary::Multiply, &x, FULL).unwrap());
    assert_eq!(replacement, last);
    drop(last);
    drop(first);
    expect_idle(2);
    drop(replacement);
    expect_idle(3);
    let held = cached(&x, 1);
    expect_idle(2);
    clear();
    assert_eq!(held, x);
    drop(held);
    expect_idle(1);
}

#[test]
fn release_runs_on_the_dropping_thread_without_borrowing_the_creator() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<BigInt>();
    #[cfg(target_pointer_width = "64")]
    assert_eq!(std::mem::size_of::<BigInt>(), 32);
    clear();
    let value = cached(&sample(), 1);
    let moved_back = thread::spawn(move || {
        expect_idle(0);
        assert_eq!(value, sample());
        let slot = value.words().as_ptr();
        drop(value);
        expect_idle(1);
        let next = cached(&sample(), 2);
        assert_eq!(next.words().as_ptr(), slot);
        expect_idle(0);
        next
    })
    .join()
    .unwrap();
    expect_idle(0);
    assert_eq!(
        moved_back,
        sample().binary(Binary::Multiply, &sample(), FULL).unwrap()
    );
    drop(moved_back);
    expect_idle(1);
}

#[test]
fn reentry_releases_without_panicking_or_returning_a_live_block() {
    clear();
    drop(cached(&sample(), 1));
    IDLE.with(|cell| {
        let held = cell.borrow_mut();
        let nested = cached(&sample(), 1);
        assert_eq!(nested, sample());
        drop(nested);
        assert_eq!(held.retained_bytes(), block_bytes());
    });
    expect_idle(1);
}

#[test]
fn oversized_inline_and_shared_values_bypass_the_block_pool() {
    clear();
    drop(cached(&sample(), 1));
    let wide = BigInt::from_words(false, &[u32::MAX; 65], FULL).unwrap();
    let copy = cached(&wide, 1);
    assert_eq!(copy, wide);
    expect_idle(1);
    let small = cached(&BigInt::from_i64(3), 2);
    let shared = cached(&BigInt::from_i64(-2), 95);
    assert_eq!(small, BigInt::from_i64(9));
    assert_eq!(shared.words(), &[0, 0, 1 << 31]);
    assert!(shared.is_negative());
    assert_eq!(small.retained_bytes() + shared.retained_bytes(), 0);
    drop((copy, small, shared));
    expect_idle(1);
}

#[test]
fn failed_validation_preserves_inputs_and_idle_capacity() {
    clear();
    let x = BigInt::from_i64(3);
    let held = cached(&x, 64);
    drop(cached(&sample(), 1));
    let exact = Limits { words: 4, work: 32 };
    for (n, limits, reason) in [
        (-1, FULL, Error::NegativeExponent),
        (-1, Limits { work: 2, ..FULL }, Error::Limit),
        (64, Limits { work: 31, ..exact }, Error::Limit),
        (64, Limits { words: 3, ..exact }, Error::Limit),
    ] {
        let exponent = BigInt::from_i64(n);
        assert_eq!(x.power_with::<Host>(&exponent, limits), Err(reason));
        assert_eq!(exponent, BigInt::from_i64(n));
        assert_eq!(x, BigInt::from_i64(3));
        expect_idle(1);
    }
    let n = BigInt::from_i64(64);
    assert_eq!(held, x.binary(Binary::Pow, &n, exact).unwrap());
    let next = x.power_with::<Host>(&n, exact).unwrap();
    assert_eq!(next, held);
    expect_idle(0);
}

#[test]
fn reused_payload_exposes_only_written_limbs_including_uncertain_carry() {
    clear();
    let poison = BigInt::from_words(true, &[0xdead_beef; 8], FULL).unwrap();
    let full = cached(&poison, 1);
    let slot = full.words().as_ptr();
    drop(full);
    expect_idle(1);
    let narrow = cached(&sample(), 1);
    assert_eq!(narrow.words().as_ptr(), slot);
    assert_eq!(narrow.words(), sample().words());
    assert!(!format!("{narrow:?}").contains("3735928559"));
    drop(narrow);
    // Both cubes reserve a possible fifth word. Only the first needs it.
    for (low, width) in [(0x8000_0000, 5), (0x4000_0000, 4)] {
        let x = BigInt::from_words(true, &[low, 1625], FULL).unwrap();
        let square = x.binary(Binary::Multiply, &x, FULL).unwrap();
        let expected = square.binary(Binary::Multiply, &x, FULL).unwrap();
        assert_eq!(expected.words().len(), width);
        let cube = cached(&x, 3);
        assert_eq!(cube.words().as_ptr(), slot);
        assert_eq!(cube.words(), expected.words());
        assert_eq!(cube, expected);
        drop(cube);
    }
    expect_idle(1);
}

#[test]
fn conversions_and_followup_operations_read_the_normalized_magnitude() {
    clear();
    let x = sample();
    let value = cached(&x, 1);
    assert_eq!(value.to_f64().to_bits(), x.to_f64().to_bits());
    assert_eq!(value.cmp(&x), std::cmp::Ordering::Equal);
    assert_eq!(
        value.unary(Unary::Negate, FULL),
        x.unary(Unary::Negate, FULL)
    );
    let rhs = BigInt::from_i64(7);
    for op in [
        Binary::Add,
        Binary::Multiply,
        Binary::Xor,
        Binary::Left,
        Binary::Divide,
    ] {
        assert_eq!(
            value.binary(op, &rhs, FULL).unwrap(),
            x.binary(op, &rhs, FULL).unwrap()
        );
    }
    let square = cached(&value, 2);
    assert_eq!(square, x.binary(Binary::Multiply, &x, FULL).unwrap());
    assert_eq!(value, x);
    expect_idle(0);
}

#[test]
fn explicit_buffers_and_destinations_keep_their_own_storage() {
    clear();
    let x = sample();
    let leased = cached(&x, 1);
    let one = BigInt::from_i64(1);
    let mut pool = Buffers::<1>::new(16);
    let plain = leased
        .binary_in(Binary::Pow, &one, FULL, &mut pool)
        .unwrap();
    assert_eq!(plain, x);
    assert_ne!(plain.words().as_ptr(), leased.words().as_ptr());
    let bytes = plain.retained_bytes();
    pool.recycle(plain);
    assert_eq!(pool.retained_words() * std::mem::size_of::<u32>(), bytes);
    let mut dst = Destination::<1>::new(16);
    let ptr = dst
        .binary(Binary::Pow, &leased, &one, FULL)
        .unwrap()
        .words()
        .as_ptr();
    assert_ne!(ptr, leased.words().as_ptr());
    let before = dst.retained_bytes();
    assert_eq!(
        dst.binary(Binary::Pow, &x, &one, FULL)
            .unwrap()
            .words()
            .as_ptr(),
        ptr
    );
    assert_eq!(dst.binary(Binary::Pow, &one, &one, FULL), Ok(&one));
    assert_eq!(dst.retained_bytes(), before);
    expect_idle(0);
    pool.recycle(leased);
    expect_idle(1);
    assert_eq!(pool.retained_words() * std::mem::size_of::<u32>(), bytes);
    dst.clear();
    pool.clear();
    expect_idle(1);
}

#[test]
fn replacing_a_leased_destination_returns_it_only_after_success() {
    clear();
    let x = sample();
    let one = BigInt::from_i64(1);
    let mut dst = cached(&x, 1);
    let mut spare = Buffers::<1>::new(16);
    let short = Limits { words: 3, ..FULL };
    assert_eq!(
        x.arithmetic_into(Arithmetic::Add, &one, &mut dst, &mut spare, short),
        Err(Error::Limit)
    );
    assert_eq!(dst, x);
    expect_idle(0);
    x.arithmetic_into(Arithmetic::Add, &one, &mut dst, &mut spare, FULL)
        .unwrap();
    assert_eq!(dst, x.binary(Binary::Add, &one, FULL).unwrap());
    expect_idle(1);
    dst = cached(&x, 1);
    expect_idle(0);
    x.logic_into(Logic::Xor, &one, &mut dst, &mut spare, FULL)
        .unwrap();
    assert_eq!(dst, x.binary(Binary::Xor, &one, FULL).unwrap());
    expect_idle(1);
}

#[test]
fn bounded_idle_bins_survive_arbitrary_release_order_and_clear() {
    clear();
    let mut keep = Vec::new();
    let mut expected = 0;
    for (words, count) in [(8, 24), (16, 12), (32, 8), (64, 3)] {
        let x = BigInt::from_words(false, &vec![u32::MAX; words], FULL).unwrap();
        let live: Vec<_> = (0..count + 6).map(|_| cached(&x, 1)).collect();
        let size = live[0].retained_bytes();
        assert!(size >= words * size_of::<u32>());
        expected += count * size;
        for (i, v) in live.into_iter().enumerate() {
            if i % 7 == 0 {
                keep.push((v, words));
            }
        }
        assert_eq!(IDLE.with_borrow(Blocks::retained_bytes), expected);
    }
    assert!(expected <= 4096);
    while !keep.is_empty() {
        let (x, width) = keep.swap_remove(keep.len() / 2);
        assert_eq!(x.words(), &vec![u32::MAX; width]);
        drop(x);
        assert_eq!(IDLE.with_borrow(Blocks::retained_bytes), expected);
    }
    clear();
    expect_idle(0);
}

#[test]
fn mismatched_provider_capacity_cannot_expose_or_overwrite_a_small_block() {
    struct Mismatch;
    impl BlockStorage for Mismatch {
        fn take(_: usize) -> Option<Block> {
            Host::take(3)
        }
        fn recycle(block: Block) {
            Host::recycle(block);
        }
    }
    clear();
    drop(cached(&sample(), 1));
    let x = BigInt::from_words(true, &[7; 64], FULL).unwrap();
    let y = x
        .power_with::<Mismatch>(&BigInt::from_i64(1), FULL)
        .unwrap();
    assert_eq!(x, y);
    expect_idle(0);
    let bytes = y.retained_bytes();
    drop(y);
    assert_eq!(IDLE.with_borrow(Blocks::retained_bytes), bytes);
}

#[test]
fn signed_powers_compare_every_limb_across_classes_and_spill() {
    clear();
    let mut live = Vec::new();
    for n in [2, 3, 5, 7, 9] {
        let exponent = BigInt::from_i64(n);
        for width in 1..=40 {
            let mut words = vec![u32::MAX; width];
            words[width - 1] >>= width % 32;
            let base = BigInt::from_words(width % 2 == 0, &words, FULL).unwrap();
            let owned = base.binary(Binary::Pow, &exponent, FULL);
            let cached = base.power_with::<Host>(&exponent, FULL);
            assert_eq!(cached, owned);
            if let (Ok(x), Ok(y)) = (cached, owned) {
                live.push((x, y));
            }
            if live.len() > 19 {
                let (x, y) = live.swap_remove(width % 19);
                assert_eq!(x, y);
            }
        }
    }
    clear();
    for (x, y) in live {
        assert_eq!(x, y);
    }
}

#[test]
fn selected_class_counts_bound_idle_storage_and_can_be_zero() {
    clear();
    let mut cache = BlockCache::<1, 0, 0, 0>::new();
    let a = cached(&sample(), 1);
    let b = cached(&sample(), 2);
    let c = cached(&sample(), 3);
    drop((a, b, c));
    IDLE.with_borrow_mut(|idle| {
        for size in [4, 8, 10] {
            cache.recycle(idle.take(size).unwrap());
        }
    });
    assert_eq!(cache.retained_bytes(), block_bytes());
    assert!(cache.take(10).is_none());
    assert!(cache.take(3).is_some());
    assert!(cache.take(4).is_none());
    assert_eq!(cache.retained_bytes(), 0);
}

#[test]
fn larger_block_rebinds_to_the_recipient_and_keeps_its_class() {
    thread_local! {
        static OTHER: RefCell<Blocks> = const { RefCell::new(Blocks::new()) };
    }
    struct Recipient;
    impl BlockStorage for Recipient {
        fn take(_: usize) -> Option<Block> {
            Host::take(64)
        }
        fn recycle(block: Block) {
            OTHER.with_borrow_mut(|cache| cache.recycle(block));
        }
    }
    clear();
    let large = BigInt::from_words(true, &[u32::MAX; 64], FULL).unwrap();
    let original = cached(&large, 1);
    let slot = original.words().as_ptr();
    let bytes = original.retained_bytes();
    drop(original);
    let result = sample()
        .power_with::<Recipient>(&BigInt::from_i64(1), FULL)
        .unwrap();
    assert_eq!(result.words().as_ptr(), slot);
    assert_eq!(result.words(), sample().words());
    assert_eq!(result.retained_bytes(), bytes);
    drop(result);
    expect_idle(0);
    OTHER.with_borrow_mut(|cache| {
        assert_eq!(cache.retained_bytes(), bytes);
        assert!(cache.take(4).is_none());
        assert!(cache.take(64).is_some());
    });
}
