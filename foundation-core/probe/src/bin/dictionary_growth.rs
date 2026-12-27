//! Compare equal populations of long and short rows without telling the
//! dictionary their final lengths. This is a storage diagnostic, not a JS run.
use ruvex_kernel::{
    identity::with_domain,
    object::{
        Key,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{num::NonZeroU64, time::Instant};

const PAIRS: usize = 64;
const LONG: usize = 4096;
const SHORT: [usize; 10] = [1, 6, 12, 25, 48, 96, 192, 384, 768, 1536];

fn sample<'d, L: Layout<'d>>(
    d: &mut ruvex_kernel::identity::Domain<'d>,
    keys: &[Key<'d>],
    short: usize,
    alternate: bool,
    allowance: usize,
) -> (u128, usize, usize) {
    let mut store = Dictionary::<L>::new(
        d,
        Limits {
            objects: (2 * PAIRS) as u32,
            properties: (2 * PAIRS * LONG) as u32,
            escapes: 0,
        },
    )
    .unwrap();
    store.set_growth_allowance(allowance);
    let rows: Vec<_> = (0..2 * PAIRS)
        .map(|i| {
            let small = if alternate { i % 2 == 1 } else { i >= PAIRS };
            (store.create().unwrap(), if small { short } else { LONG })
        })
        .collect();
    let start = Instant::now();
    for &(row, n) in &rows {
        for (j, &k) in keys[..n].iter().enumerate() {
            store.set(row, k, Scalar::Number(j as f64)).unwrap();
        }
    }
    let elapsed = start.elapsed().as_nanos();
    let count = PAIRS * (LONG + short);
    assert_eq!(store.property_count(), count);
    for (row, n) in rows {
        let fields = store.fields(row).unwrap();
        assert_eq!(fields.entries().len(), n);
        for (j, item) in fields.entries().enumerate() {
            let (key, v) = item.unwrap();
            assert_eq!(key, keys[j]);
            assert_eq!(v, Scalar::Number(j as f64));
            assert_eq!(fields.get(key), Ok(Some(v)));
        }
    }
    (elapsed, count, store.retained_bytes())
}

fn run<'d, L: Layout<'d>>(
    d: &mut ruvex_kernel::identity::Domain<'d>,
    keys: &[Key<'d>],
    reverse: bool,
) {
    for short in SHORT {
        for alternate in [!reverse, reverse] {
            for allowance in [0, 512 * 1024, 2 * 1024 * 1024] {
                let (ns, count, bytes) = sample::<L>(d, keys, short, alternate, allowance);
                let pattern = if alternate { "alternating" } else { "grouped" };
                println!("{short} {LONG} {pattern} {allowance} {count} {bytes} {ns}");
            }
        }
    }
}

fn main() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let layout = args.next().ok_or("expected wide, packed or mixed")?;
    let reverse = match args.next().as_deref() {
        None => false,
        Some("--reverse") => true,
        _ => return Err("expected --reverse"),
    };
    if args.next().is_some() {
        return Err("unexpected argument");
    }
    with_domain(NonZeroU64::MIN, |d| {
        let mut names = d.heap(LONG as u32).unwrap();
        let keys: Vec<_> = (0..LONG)
            .map(|_| Key::atom(names.insert(()).unwrap()))
            .collect();
        match layout.as_str() {
            "wide" => run::<Wide>(d, &keys, reverse),
            "packed" => run::<Packed>(d, &keys, reverse),
            "mixed" => run::<Mixed>(d, &keys, reverse),
            _ => return Err("expected wide, packed or mixed"),
        }
        Ok(())
    })
}
