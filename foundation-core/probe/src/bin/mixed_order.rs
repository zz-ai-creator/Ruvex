//! Separate owner access, view dispatch and known-width ordering costs.
use ruvex_text::{
    View,
    pooled::{Budget, with_pool},
};
use std::{cmp::Ordering, hint::black_box, time::Instant};

const COUNT: usize = 128;

fn timed<T>(rows: &[T], passes: usize, compare: impl Fn(&T) -> Ordering) -> (u64, u128) {
    let mut digest = 0u64;
    let start = Instant::now();
    for _ in 0..passes {
        for row in black_box(rows) {
            let code = match compare(row) {
                Ordering::Less => 0,
                Ordering::Equal => 1,
                Ordering::Greater => 2,
            };
            digest = digest.wrapping_mul(31).wrapping_add(code);
        }
    }
    (black_box(digest), start.elapsed().as_nanos())
}

fn main() {
    let mut seed = std::env::args().nth(1).unwrap().parse::<u32>().unwrap();
    let offset = seed as usize % 3;
    for n in [7, 8, 11, 12, 15, 16, 17, 22, 23, 32, 64, 257, 1024] {
        let passes = 16 + 16384 / n;
        let budget = Budget {
            max_len: n,
            latin1_bytes: n * COUNT,
            utf16_bytes: 2 * n * COUNT,
            live_per_width: COUNT,
            idle_per_width: COUNT,
        };
        for kind in ["first", "middle", "last", "equal", "prefix"] {
            with_pool(budget, |mut pool| {
                let mut owners = Vec::with_capacity(COUNT);
                let mut expected = Vec::with_capacity(COUNT);
                for i in 0..COUNT {
                    let bytes: Vec<_> = (0..n)
                        .map(|_| {
                            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            ((seed >> 24) as u8).max(1)
                        })
                        .collect();
                    let mut words: Vec<_> = bytes.iter().copied().map(u16::from).collect();
                    match kind {
                        "prefix" => {
                            words.pop();
                        }
                        "equal" => {}
                        _ => {
                            let j = match kind {
                                "first" => 0,
                                "middle" => n / 2,
                                _ => n - 1,
                            };
                            words[j] = if i % 2 == 0 { 0 } else { 0xd800 };
                        }
                    }
                    expected.push(
                        bytes
                            .iter()
                            .copied()
                            .map(u16::from)
                            .cmp(words.iter().copied()),
                    );
                    owners.push((
                        pool.copy_preserving_width(View::Latin1(&bytes)).unwrap(),
                        pool.copy_preserving_width(View::Utf16(&words)).unwrap(),
                    ));
                }
                let views: Vec<_> = owners.iter().map(|(a, b)| (a.view(), b.view())).collect();
                let slices: Vec<_> = views
                    .iter()
                    .map(|&(a, b)| {
                        let (View::Latin1(x), View::Utf16(y)) = (a, b) else {
                            panic!("width changed")
                        };
                        (x, y)
                    })
                    .collect();
                for (&(a, b), &order) in views.iter().zip(&expected) {
                    assert_eq!(a.cmp(&b), order);
                    assert_eq!(b.cmp(&a), order.reverse());
                }
                let mut times = [0; 3];
                let reference = timed(&expected, passes, |x| *x).0;
                for k in 0..3 {
                    let arm = (offset + k) % 3;
                    let (sum, ns) = match arm {
                        0 => timed(&owners, passes, |(a, b)| a.view().cmp(&b.view())),
                        1 => timed(&views, passes, |(a, b)| a.cmp(b)),
                        _ => timed(&slices, passes, |&(a, b)| {
                            View::Latin1(a).cmp(&View::Utf16(b))
                        }),
                    };
                    assert_eq!(sum, reference);
                    times[arm] = ns;
                }
                println!(
                    "{n} {kind} {} {reference} {} {} {}",
                    passes * COUNT,
                    times[0],
                    times[1],
                    times[2]
                );
                for (a, b) in owners {
                    pool.recycle(a);
                    pool.recycle(b);
                }
                assert_eq!(pool.active(), 0);
            })
            .unwrap();
        }
    }
}
