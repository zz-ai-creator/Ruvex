//! Compile this driver against each workspace. Only the bulk arm uses new APIs.
#![forbid(unsafe_code)]
use core::num::NonZeroU64;
use ruvex_kernel::{
    array::{self, Array},
    identity::{Domain, with_domain},
    object::{self, Key, Objects},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_text::{
    View,
    pooled::{Budget, with_pool},
};
use std::{hint::black_box, time::Instant};

fn measure(kind: &str, layout: &str, n: usize, mut run: impl FnMut() -> u64) {
    let expected = black_box(run());
    assert_eq!(black_box(run()), expected);
    let reps = 524288 / n;
    let start = Instant::now();
    let mut diff = 0;
    for _ in 0..reps {
        diff |= black_box(run()) ^ expected;
    }
    let nanos = start.elapsed().as_nanos();
    assert_eq!(diff, 0);
    println!("{kind} {layout} {n} {expected} {nanos}");
}
fn test<'d, L: Layout<'d>>(d: &mut Domain<'d>, layout: &str, n: usize) {
    let mut names = d.heap(n as u32).unwrap();
    let keys: Vec<_> = (0..n)
        .map(|i| Key::atom(names.insert(i).unwrap()))
        .collect();
    let mut o = Objects::<L>::new(
        d,
        object::Limits {
            objects: 2,
            shapes: 4096,
            shape_keys: (n * (n + 1) / 2) as u32,
            properties: 4096,
            escapes: 0,
        },
    )
    .unwrap();
    let mut col = Column::<L>::new(d, n, 0, 0).unwrap();
    let row = o.create().unwrap();
    let mut a = Array::<L>::new(
        d,
        array::Limits {
            dense: 2048,
            sparse: 2,
            escapes: 0,
        },
    )
    .unwrap();
    for (i, &k) in keys.iter().enumerate() {
        let x = Scalar::Number(i as f64);
        o.set(row, k, x).unwrap();
        a.push(x).unwrap();
        col.set(i, x).unwrap();
    }
    a.set(100000, Scalar::Number(33.0)).unwrap();
    let number = |s| {
        if let Scalar::Number(v) = s {
            v as u64
        } else {
            panic!()
        }
    };
    let order: Vec<_> = (0..n).map(|i| (i * 7919 + 5) % n).collect();
    measure("object", layout, n, || {
        let mut sum = 0;
        for &i in black_box(&order) {
            sum += number(o.get(row, keys[i]).unwrap().unwrap())
        }
        sum
    });
    measure("array", layout, n, || {
        let mut sum = number(a.get(100000).unwrap().unwrap());
        for &i in black_box(&order) {
            sum += number(a.get(i as u32).unwrap().unwrap())
        }
        sum
    });
    let mut dst = vec![Scalar::Undefined; n];
    measure("column", layout, n, || {
        #[cfg(bulk)]
        col.read_into(0, &mut dst).unwrap();
        #[cfg(not(bulk))]
        for (i, x) in dst.iter_mut().enumerate() {
            *x = col.get(i).unwrap();
        }
        black_box(&dst).iter().copied().map(number).sum()
    });
}
fn main() {
    for n in [8, 128, 1024] {
        with_domain(NonZeroU64::MIN, |d| {
            test::<Wide>(d, "wide", n);
            test::<Mixed>(d, "mixed", n);
            test::<Packed>(d, "packed", n);
        });
        let units: Vec<_> = (0..n)
            .map(|i| if i % 7 == 0 { 0xd800u16 } else { i as u16 })
            .collect();
        with_pool(
            Budget {
                max_len: 2048,
                latin1_bytes: 4096,
                utf16_bytes: 8192,
                live_per_width: 2,
                idle_per_width: 2,
            },
            |mut pool| {
                measure("text", "utf16", n, || {
                    let t = pool.copy(View::Utf16(black_box(&units))).unwrap();
                    let mut sum = 0;
                    for i in 0..n {
                        sum += u64::from(t.get(i).unwrap())
                    }
                    pool.recycle(t);
                    sum
                });
            },
        )
        .unwrap()
    }
}
