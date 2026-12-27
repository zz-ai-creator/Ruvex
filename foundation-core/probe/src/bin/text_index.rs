//! Indexing attribution only. Rows: width, units, accesses per owner,
//! owner ns, prepared view ns, typed slice ns, view preparation ns, checksum.
use ruvex_text::{View, pooled};
use std::{hint::black_box, time::Instant};

const COUNT: usize = 128;

fn measure<T>(
    rows: &[T],
    positions: &[usize],
    get: impl Fn(&T, usize) -> Option<u16>,
) -> (u128, u64) {
    let start = Instant::now();
    let mut sum = 0u64;
    for &pos in positions {
        for row in black_box(rows) {
            sum = sum
                .wrapping_mul(31)
                .wrapping_add(get(row, pos).unwrap().into());
        }
    }
    (start.elapsed().as_nanos(), black_box(sum))
}

fn run<T: Copy + Into<u16>>(
    data: &[T],
    n: usize,
    input: impl Fn(&[T]) -> View<'_>,
    extract: impl Fn(View<'_>) -> &[T],
    rotation: usize,
) {
    let budget = pooled::Budget {
        max_len: n,
        latin1_bytes: n * COUNT,
        utf16_bytes: 2 * n * COUNT,
        live_per_width: COUNT,
        idle_per_width: COUNT,
    };
    pooled::with_pool(budget, |mut pool| {
        let owners: Vec<_> = data
            .chunks_exact(n)
            .map(|s| pool.copy_preserving_width(input(s)).unwrap())
            .collect();
        for (owner, src) in owners.iter().zip(data.chunks_exact(n)) {
            for i in [0, n - 1, n, usize::MAX] {
                assert_eq!(owner.get(i), src.get(i).copied().map(Into::into));
            }
        }
        let mut views = Vec::with_capacity(COUNT);
        let start = Instant::now();
        for _ in 0..1024 {
            views.clear();
            views.extend(black_box(&owners).iter().map(|o| o.view()));
            black_box(&views);
        }
        let prep = start.elapsed().as_nanos() / 1024;
        let slices: Vec<_> = views.iter().copied().map(extract).collect();
        let positions: Vec<_> = (0..4096u32)
            .map(|i| i.wrapping_mul(2654435761) as usize % n)
            .collect();
        let mut times = [(0, 0); 3];
        for k in 0..3 {
            let j = (k + rotation) % 3;
            times[j] = match j {
                0 => measure(&owners, &positions, |o, i| o.get(i)),
                1 => measure(&views, &positions, |v, i| v.get(i)),
                _ => measure(&slices, &positions, |s, i| {
                    s.get(i).copied().map(Into::into)
                }),
            };
        }
        let [(a, x), (b, y), (c, z)] = times;
        assert_eq!((x, x), (y, z));
        println!(
            "{} {n} {} {a} {b} {c} {prep} {x}",
            size_of::<T>(),
            positions.len()
        );
        for owner in owners {
            pool.recycle(owner);
        }
    })
    .unwrap();
}

fn main() {
    let rotation = std::env::args()
        .nth(1)
        .unwrap_or_default()
        .parse::<usize>()
        .unwrap_or(0)
        % 3;
    for n in [8, 11, 12, 22, 23, 64, 1024, 8192] {
        let words: Vec<_> = (0..COUNT * n)
            .map(|i| (i as u16).wrapping_mul(40503))
            .collect();
        let bytes: Vec<_> = words.iter().map(|&w| w as u8).collect();
        run(
            &bytes,
            n,
            |s| View::Latin1(s),
            |v| match v {
                View::Latin1(s) => s,
                _ => unreachable!(),
            },
            rotation,
        );
        run(
            &words,
            n,
            |s| View::Utf16(s),
            |v| match v {
                View::Utf16(s) => s,
                _ => unreachable!(),
            },
            rotation,
        );
    }
}
