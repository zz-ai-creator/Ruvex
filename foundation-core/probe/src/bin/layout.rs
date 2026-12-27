//! Measure complete column operations. No input is predecoded for any layout.
//! Original rows report retained column and referenced heap capacities only.
//! The paired raw-nan rows include their permutation and an equally sized
//! second input bank in both variants. The external verification oracle is
//! excluded. The two passes per sample have independent read and write ranges.
//! Validation outside the clock starts with deliberately incorrect outputs.
//! Original copy and transfer checksums remain counts for historical readers.
use foundation_probe::{measure, next, shuffle};
use ruvex_kernel::{
    identity::{Domain, with_domain},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box as bb, num::NonZeroU64};

fn bits(v: Scalar<'_>) -> u64 {
    let Scalar::Number(v) = v else {
        panic!("number expected")
    };
    v.to_bits()
}

fn assert_same<'d>(actual: Scalar<'d>, expected: Scalar<'d>) {
    match expected {
        Scalar::Number(n) => assert_eq!(bits(actual), n.to_bits(), "numeric payload changed"),
        _ => assert_eq!(actual, expected),
    }
}

fn poison(value: Scalar<'_>) -> Scalar<'_> {
    if matches!(value, Scalar::Null) {
        Scalar::Undefined
    } else {
        Scalar::Null
    }
}

fn check_moves<'d, L: Layout<'d>>(
    c: &Column<'d, L>,
    perm: &[usize],
    inputs: &[Scalar<'d>],
    registers: [Scalar<'d>; 3],
) {
    let n = inputs.len();
    for (i, &j) in perm.iter().enumerate() {
        assert_same(c.get(i).unwrap(), inputs[i]);
        assert_same(c.get(n + i).unwrap(), inputs[j]);
    }
    for (i, value) in registers.into_iter().enumerate() {
        assert_same(c.register(i).unwrap(), value);
    }
}

// Both source banks use the same permutation. The second has a distinct
// low bit in every payload, preserving the location of every escaped NaN.
fn transfer<'d, L: Layout<'d>>(cells: &mut Column<'d, L>, perm: &[usize], source: usize) -> u64 {
    let c = bb(cells);
    let dst = 2 * perm.len();
    for (i, &j) in bb(perm).iter().enumerate() {
        c.load(0, source + j).unwrap();
        c.store(dst + i, 0).unwrap();
    }
    bits(bb(c).get(dst + perm.len() - 1).unwrap())
}

fn verify<'d, L: Layout<'d>>(cells: &Column<'d, L>, perm: &[usize], input: &[u64], second: bool) {
    let n = input.len();
    for (i, &j) in perm.iter().enumerate() {
        assert_eq!(bits(cells.get(i).unwrap()), input[i]);
        assert_eq!(bits(cells.get(n + i).unwrap()), input[i] ^ 1);
        assert_eq!(
            bits(cells.get(2 * n + i).unwrap()),
            input[j] ^ u64::from(second)
        );
    }
    assert_eq!(
        bits(cells.register(0).unwrap()),
        input[perm[n - 1]] ^ u64::from(second)
    );
    for reg in 1..cells.register_count() {
        assert_eq!(cells.register(reg).unwrap(), Scalar::Undefined);
    }
}

// Check each bank alone, then B→A and the exact A→A or A→B end state.
// In particular a faulty A pass cannot hide behind a correct B pass.
fn check_pair<'d, L: Layout<'d>>(
    cells: &mut Column<'d, L>,
    perm: &[usize],
    input: &[u64],
    alternating: bool,
) {
    let n = input.len();
    for (second, clear) in [
        (false, true),
        (true, true),
        (false, false),
        (alternating, false),
    ] {
        if clear {
            for i in (2 * n..3 * n).rev() {
                cells.set(i, Scalar::Null).unwrap();
            }
            cells.set_register(0, Scalar::Null).unwrap();
        }
        let last = transfer(cells, perm, usize::from(second) * n);
        assert_eq!(last, input[perm[n - 1]] ^ u64::from(second));
        verify(cells, perm, input, second);
    }
}

fn paired_transfers<'d, L: Layout<'d>>(
    d: &mut Domain<'d>,
    arm: &str,
    perm: Vec<usize>,
    input: &[u64],
    reps: usize,
) {
    let n = input.len();
    let escaped = n.div_ceil(32);
    let pairs = reps.div_ceil(2);
    // Four checks on either side, two warmup pairs and all measured pairs. Mixed
    // rewrites at most one unique destination escape per slot per pass.
    assert!(8 + 2 * (pairs + 2) < u16::MAX as usize);
    for (name, alternating) in [("disjoint", false), ("alternating", true)] {
        let mut c = Column::<L>::new(d, 3 * n, 3, (3 * n + 3) as u32).unwrap();
        for (i, &raw) in input.iter().enumerate() {
            c.set(i, Scalar::Number(f64::from_bits(raw))).unwrap();
            c.set(n + i, Scalar::Number(f64::from_bits(raw ^ 1)))
                .unwrap();
            assert_eq!(c.get(2 * n + i).unwrap(), Scalar::Undefined);
        }
        let second = usize::from(alternating) * n;
        check_pair(&mut c, &perm, input, alternating);
        let expected = match arm {
            "wide" => 0,
            "packed" => 2 * escaped,
            "mixed" => 3 * escaped,
            _ => unreachable!(),
        };
        assert_eq!(c.escapes(), expected);
        let retained = c.retained_bytes();
        measure(
            &format!("raw-nan-{name}/{n}"),
            arm,
            2 * n,
            retained + perm.capacity() * size_of::<usize>(),
            pairs,
            || {
                let a = transfer(&mut c, &perm, 0);
                let b = transfer(&mut c, &perm, second);
                a.rotate_left(11) ^ b
            },
        );
        verify(&c, &perm, input, alternating);
        assert_eq!(c.escapes(), expected);
        check_pair(&mut c, &perm, input, alternating);
        assert_eq!(c.escapes(), expected);
        assert_eq!(c.retained_bytes(), retained);
        // Each source still owns its original escape after the destination
        // and the last register alias are released.
        c.set_register(0, Scalar::Undefined).unwrap();
        for i in 2 * n..3 * n {
            c.set(i, Scalar::Null).unwrap();
        }
        assert_eq!(c.escapes(), if arm == "wide" { 0 } else { 2 * escaped });
        for i in 0..2 * n {
            c.set(i, Scalar::Undefined).unwrap();
        }
        assert_eq!(c.escapes(), 0);
    }
}

fn run<'d, L: Layout<'d>>(d: &mut Domain<'d>, arm: &str, mut seed: u64, n: usize) {
    let reps = (262144 / n).max(2);
    let mut perm: Vec<_> = (0..n).collect();
    shuffle(&mut perm, &mut seed);
    let mut v = Column::<L>::new(d, n * 2, 3, (n * 2 + 3) as u32).unwrap();
    let data: Vec<_> = (0..n)
        .map(|i| {
            if i == 0 {
                -0.0
            } else {
                (next(&mut seed) as i32) as f64 * 0.25
            }
        })
        .collect();
    for (i, &x) in data.iter().enumerate() {
        v.set(i, Scalar::Number(x)).unwrap();
    }
    let bytes = v.retained_bytes();
    for (pattern, random) in [("sequential", false), ("scatter", true)] {
        let add = |v: &mut Column<'d, L>| {
            let c = bb(v);
            let order = bb(&perm);
            for (i, &j) in order.iter().enumerate() {
                let k = if random { j } else { i };
                c.load(0, k).unwrap();
                c.load(1, (k + 1) & (n - 1)).unwrap();
                c.add(2, 0, 1).unwrap();
                c.store(n + i, 2).unwrap();
            }
            bits(bb(c).get(2 * n - 1).unwrap())
        };
        let check = |v: &Column<'d, L>| {
            for (i, &j) in perm.iter().enumerate() {
                let k = if random { j } else { i };
                assert_eq!(bits(v.get(i).unwrap()), data[i].to_bits());
                assert_eq!(
                    bits(v.get(n + i).unwrap()),
                    (data[k] + data[(k + 1) % n]).to_bits()
                );
            }
            let k = if random { perm[n - 1] } else { n - 1 };
            let (a, b) = (data[k], data[(k + 1) % n]);
            for (i, x) in [a, b, a + b].into_iter().enumerate() {
                assert_eq!(bits(v.register(i).unwrap()), x.to_bits());
            }
        };
        for i in n..2 * n {
            v.set(i, Scalar::Null).unwrap();
        }
        for reg in 0..3 {
            v.set_register(reg, Scalar::Null).unwrap();
        }
        add(&mut v);
        check(&v);
        measure(&format!("{pattern}/add/{n}"), arm, n, bytes, reps, || {
            add(&mut v)
        });
        check(&v);
    }
    let mut heap = d.heap(n as u32).unwrap();
    let inputs: Vec<_> = (0..n)
        .map(|i| match next(&mut seed) & 7 {
            0 => Scalar::Null,
            1 => Scalar::Undefined,
            2 => Scalar::Bool(i & 1 == 0),
            3 | 4 => Scalar::Object(heap.insert(next(&mut seed)).unwrap()),
            _ => Scalar::Number(data[i]),
        })
        .collect();
    for (i, &x) in inputs.iter().enumerate() {
        v.set(i, x).unwrap();
    }
    for mode in ["copy", "transfer"] {
        let pass = |v: &mut Column<'d, L>| {
            let c = bb(v);
            for (i, &j) in bb(&perm).iter().enumerate() {
                if mode == "copy" {
                    c.copy(n + i, j).unwrap();
                } else {
                    c.load(0, j).unwrap();
                    c.store(n + i, 0).unwrap();
                }
            }
            bb(c);
            n as u64
        };
        // A no-op transfer used to inherit a correct destination from copy.
        let last = inputs[perm[n - 1]];
        let untouched = poison(last);
        let expected = [
            if mode == "copy" { untouched } else { last },
            v.register(1).unwrap(),
            v.register(2).unwrap(),
        ];
        let check_fresh = |v: &mut Column<'d, L>| {
            for (i, &j) in perm.iter().enumerate() {
                v.set(n + i, poison(inputs[j])).unwrap();
            }
            v.set_register(0, untouched).unwrap();
            pass(v);
            check_moves(v, &perm, &inputs, expected);
        };
        check_fresh(&mut v);
        measure(
            &format!("{mode}/{n}"),
            arm,
            n,
            v.retained_bytes() + heap.retained_bytes(),
            reps,
            || pass(&mut v),
        );
        check_moves(&v, &perm, &inputs, expected);
        check_fresh(&mut v);
    }
    v.set_register(0, Scalar::Undefined).unwrap();
    let expected = inputs
        .iter()
        .filter_map(|v| v.reference())
        .fold(0u64, |a, k| a.wrapping_add(*heap.get(k).unwrap()))
        .wrapping_mul(2);
    let trace = || {
        let mut total = 0u64;
        bb(&v)
            .trace(bb(&heap), |_, x| total = total.wrapping_add(*x))
            .unwrap();
        total
    };
    assert_eq!(trace(), expected);
    measure(
        &format!("trace/{}", 2 * n),
        arm,
        n * 2,
        v.retained_bytes() + heap.retained_bytes(),
        reps,
        trace,
    );
    assert_eq!(trace(), expected);
    let edge: Vec<_> = (0..n)
        .map(|i| {
            if i % 32 == 0 {
                0xfffa_0000_0000_0000 | next(&mut seed) & 0x0000_ffff_ffff_ffff
            } else {
                data[i].to_bits()
            }
        })
        .collect();
    for (i, &x) in edge.iter().enumerate() {
        v.set(i, Scalar::Number(f64::from_bits(x))).unwrap();
    }
    let escaped = |v: &mut Column<'d, L>| {
        let c = bb(v);
        for (i, &j) in bb(&perm).iter().enumerate() {
            c.load(0, j).unwrap();
            c.store(n + i, 0).unwrap();
        }
        bits(bb(c).get(2 * n - 1).unwrap())
    };
    let untouched = [v.register(1).unwrap(), v.register(2).unwrap()];
    let check_raw = |v: &Column<'d, L>| {
        for (i, &j) in perm.iter().enumerate() {
            assert_eq!(bits(v.get(i).unwrap()), edge[i]);
            assert_eq!(bits(v.get(n + i).unwrap()), edge[j]);
        }
        assert_eq!(bits(v.register(0).unwrap()), edge[perm[n - 1]]);
        for (i, &value) in untouched.iter().enumerate() {
            assert_same(v.register(i + 1).unwrap(), value);
        }
        let escaped = n.div_ceil(32);
        let expected = match arm {
            "wide" => 0,
            "packed" => escaped,
            "mixed" => 2 * escaped,
            _ => unreachable!(),
        };
        assert_eq!(v.escapes(), expected);
    };
    for i in n..2 * n {
        v.set(i, Scalar::Null).unwrap();
    }
    v.set_register(0, Scalar::Null).unwrap();
    assert_eq!(escaped(&mut v), edge[perm[n - 1]]);
    check_raw(&v);
    let bytes = v.retained_bytes();
    measure(&format!("raw-nan/{n}"), arm, n, bytes, reps, || {
        escaped(&mut v)
    });
    check_raw(&v);
    assert_eq!(v.retained_bytes(), bytes);
    drop((v, heap, inputs, data));
    paired_transfers::<L>(d, arm, perm, &edge, reps);
}
fn main() {
    let mut args = std::env::args().skip(1);
    let seed: u64 = args.next().unwrap().parse().unwrap();
    let which: usize = args.next().unwrap().parse().unwrap();
    let orders = [
        [0, 1, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
        [0, 2, 1],
        [1, 0, 2],
    ];
    for n in [256, 16384, 262144] {
        for i in orders[which] {
            with_domain(NonZeroU64::MIN, |d| match i {
                0 => run::<Wide>(d, "wide", seed, n),
                1 => run::<Packed>(d, "packed", seed, n),
                _ => run::<Mixed>(d, "mixed", seed, n),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvex_kernel::identity::Error;

    #[test]
    fn both_bank_orders_preserve_negative_zero_and_escaped_payloads() {
        fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
            let zero = (-0.0f64).to_bits();
            let input = [0xfffa_0000_0000_0042, zero, zero ^ 1];
            let mut c = Column::<L>::new(d, 9, 3, 3).unwrap();
            for (i, &raw) in input.iter().enumerate() {
                c.set(i, Scalar::Number(f64::from_bits(raw))).unwrap();
                c.set(3 + i, Scalar::Number(f64::from_bits(raw ^ 1)))
                    .unwrap();
            }
            check_pair(&mut c, &[2, 0, 1], &input, false);
            assert_eq!(bits(c.register(0).unwrap()), zero);
            check_pair(&mut c, &[1, 0, 2], &input, true);
            assert_eq!(bits(c.register(0).unwrap()), zero);
        }
        with_domain(NonZeroU64::MIN, |d| {
            check::<Wide>(d);
            check::<Packed>(d);
            check::<Mixed>(d);
        });
    }

    #[test]
    #[should_panic(expected = "numeric payload changed")]
    fn validation_rejects_a_matching_destination_with_a_stale_register() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut c = Column::<Mixed>::new(d, 2, 3, 0).unwrap();
            let value = Scalar::Number(-0.0);
            c.set(0, value).unwrap();
            c.copy(1, 0).unwrap();
            c.set_register(0, Scalar::Number(0.0)).unwrap();
            check_moves(
                &c,
                &[0],
                &[value],
                [value, Scalar::Undefined, Scalar::Undefined],
            );
        });
    }

    fn transitions<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut objects = d.heap(1).unwrap();
        let key = objects.insert(1).unwrap();
        let mut c = Column::<L>::new(d, 6, 1, 4).unwrap();
        let raw = 0xfffa_0000_0000_0001u64;
        for (i, value) in [
            Scalar::Number(f64::from_bits(raw)),
            Scalar::Object(key),
            Scalar::Null,
        ]
        .into_iter()
        .enumerate()
        {
            c.set(i, value).unwrap();
            c.load(0, i).unwrap();
            c.store(3 + i, 0).unwrap();
        }
        assert_eq!(c.trace(&objects, |_, _| {}).unwrap(), 2);
        c.set(0, Scalar::Null).unwrap();
        assert_eq!(bits(c.get(3).unwrap()), raw);
        c.load(0, 3).unwrap();
        c.store(3, 0).unwrap();
        c.set(3, Scalar::Undefined).unwrap();
        assert_eq!(bits(c.register(0).unwrap()), raw);
        c.load(0, 5).unwrap();
        assert_eq!(c.register(0).unwrap(), Scalar::Null);
        assert_eq!(c.escapes(), 0);
        c.set(1, Scalar::Null).unwrap();
        objects.remove(key).unwrap();
        let fresh = objects.insert(2).unwrap();
        assert_ne!(fresh, key);
        assert_eq!(c.trace(&objects, |_, _| panic!()), Err(Error::Invalid));
        c.store(4, 0).unwrap();
        assert_eq!(c.trace(&objects, |_, _| panic!()), Ok(0));
    }

    #[test]
    fn alias_release_null_and_stale_identity_match_across_layouts() {
        with_domain(NonZeroU64::MIN, |d| {
            transitions::<Wide>(d);
            transitions::<Packed>(d);
            transitions::<Mixed>(d);
        });
    }
}
