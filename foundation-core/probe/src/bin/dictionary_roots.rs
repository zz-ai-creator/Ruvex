//! Serial root tracing under different live and historical occupancy.
//! `dictionary_roots SEED [wide|packed|mixed|all] [forward|reverse] [none|compact|trim]`
//!
//! Check the full root multiset before and after timing. The visitor inside
//! the clock computes a cheap order-independent digest on every traversal.
//! Compare ns / reps, not ns. Repetition counts are calibrated per table.
use foundation_probe::shuffle;
use ruvex_kernel::{
    identity::{Domain, Heap, Local, with_domain},
    object::{
        Key, Root,
        dictionary::{Dictionary, Limits},
    },
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const PEAK: usize = 8192;
const LIVE: usize = 128;
const NAN_BITS: u64 = u64::MAX;
const CASES: [&str; 9] = [
    "empty",
    "drop-tail",
    "drop-head",
    "scatter",
    "empty-rows",
    "removed-rows",
    "rebuild",
    "dense",
    "interleaved",
];

struct Oracle<'d> {
    atoms: Heap<'d, u32>,
    symbols: Heap<'d, u32>,
    repeated: Local<'d>,
    roots: Vec<u32>,
    digest: u64,
}

// No heap access inside the timed visitor. Atom, symbol and value roots
// have distinct weights. Exact identities are checked outside the clock.
#[inline]
fn weight(root: Root<'_>) -> u64 {
    match root {
        Root::Key(k) if k.is_symbol() => 0x1f2e_3d4c,
        Root::Key(_) => 0x12b5_35a1,
        Root::Value(_) => 0x756c_ef81,
    }
}

impl<'d> Oracle<'d> {
    fn token(&self, root: Root<'d>) -> u32 {
        match root {
            Root::Key(k) if k.is_symbol() => *self.symbols.get(k.handle()).expect("invalid symbol"),
            Root::Key(k) => *self.atoms.get(k.handle()).expect("invalid atom"),
            Root::Value(Scalar::Object(id)) if id == self.repeated => PEAK as u32,
            _ => panic!("unexpected reference"),
        }
    }

    fn expect(&mut self, root: Root<'d>) {
        self.roots.push(self.token(root));
        self.digest = self.digest.wrapping_add(weight(root));
    }

    fn verify<L: Layout<'d>>(&self, store: &Dictionary<'d, L>) -> u64 {
        let mut seen = Vec::with_capacity(self.roots.len());
        let count = store.visit_roots(|r| seen.push(self.token(r))).unwrap();
        assert_eq!(count, seen.len());
        seen.sort_unstable();
        assert_eq!(seen, self.roots);
        seen.into_iter().fold(1u64, |acc, token| {
            acc.wrapping_mul(0x100_0000_01b3)
                .wrapping_add(u64::from(token))
        })
    }
}

#[inline(never)]
fn time<'d, L: Layout<'d>>(store: &Dictionary<'d, L>, check: &Oracle<'d>, reps: u64) -> u128 {
    let mut mismatch = 0u64;
    let start = Instant::now();
    for _ in 0..reps {
        let mut digest = 0u64;
        let count = black_box(store)
            .visit_roots(|r| digest = digest.wrapping_add(weight(black_box(r))))
            .unwrap();
        mismatch |= black_box(digest) ^ check.digest;
        mismatch |= (black_box(count) ^ check.roots.len()) as u64;
    }
    let ns = start.elapsed().as_nanos();
    assert_eq!(mismatch, 0);
    ns
}

fn sample<'d, L: Layout<'d>>(store: &Dictionary<'d, L>, check: &Oracle<'d>) -> (u64, u128) {
    let mut reps = 1u64;
    loop {
        let ns = time(store, check, reps);
        if ns >= 250_000 || reps >= 1_000_000 {
            let target = (2_000_000 * u128::from(reps) / ns.max(1)).clamp(1, 2_000_000);
            let reps = target as u64;
            return (reps, time(store, check, reps));
        }
        reps *= 2;
    }
}

fn run<'d, L: Layout<'d>>(
    d: &mut Domain<'d>,
    seed: u64,
    layout: &str,
    case: &str,
    maintenance: &str,
) {
    let mut state = seed;
    let mut refs = d.heap(2).unwrap();
    let mut check = Oracle {
        atoms: d.heap(PEAK as u32).unwrap(),
        symbols: d.heap(PEAK as u32).unwrap(),
        repeated: refs.insert(()).unwrap(),
        roots: Vec::new(),
        digest: 0,
    };
    // The other live reference must never be reported after deletion.
    let stale = refs.insert(()).unwrap();
    let mut keys: Vec<_> = (0..PEAK as u32)
        .map(|i| {
            if i % 3 == 0 {
                Key::symbol(check.symbols.insert(i).unwrap())
            } else {
                Key::atom(check.atoms.insert(i).unwrap())
            }
        })
        .collect();
    shuffle(&mut keys, &mut state);
    let receivers = match case {
        "empty-rows" | "removed-rows" => PEAK,
        "interleaved" => 64,
        _ => 1,
    };
    let mut store = Dictionary::<L>::new(
        d,
        Limits {
            objects: PEAK as u32,
            properties: PEAK as u32,
            escapes: 1,
        },
    )
    .unwrap();
    let rows: Vec<_> = (0..receivers).map(|_| store.create().unwrap()).collect();
    let mut scatter: Vec<_> = (0..PEAK).collect();
    shuffle(&mut scatter, &mut state);
    let mut keep = vec![false; PEAK];
    match case {
        "empty" | "rebuild" => {}
        "drop-tail" => keep[..LIVE].fill(true),
        "drop-head" => keep[PEAK - LIVE..].fill(true),
        "scatter" | "empty-rows" | "removed-rows" => {
            for &i in &scatter[..LIVE] {
                keep[i] = true;
            }
        }
        "dense" | "interleaved" => keep.fill(true),
        _ => unreachable!(),
    }
    // Interleaved rows share key identities, with distinct field slots.
    let field = |i: usize| {
        let k = if case == "interleaved" {
            i / receivers
        } else {
            i
        };
        (rows[i % receivers], keys[k])
    };
    let mut conflict = None;
    let mut live = 0usize;
    let mut retained = |row: Local<'d>, key: Key<'d>| {
        let value = match live {
            0 => {
                conflict = Some((row, key));
                Scalar::Number(f64::from_bits(NAN_BITS))
            }
            n if n % 4 == 1 => Scalar::Object(check.repeated),
            n => Scalar::Number(n as f64 + 0.25),
        };
        check.expect(Root::Key(key));
        if value.reference().is_some() {
            check.expect(Root::Value(value));
        }
        live += 1;
        value
    };
    for (i, &survives) in keep.iter().enumerate() {
        let (row, key) = field(i);
        let value = if survives {
            retained(row, key)
        } else if case == "rebuild" && i == 0 {
            Scalar::Number(f64::from_bits(NAN_BITS))
        } else {
            Scalar::Object(stale)
        };
        store.set(row, key, value).unwrap();
    }
    assert_eq!(store.property_count(), PEAK);
    for (i, &survives) in keep.iter().enumerate() {
        if !survives {
            let (row, key) = field(i);
            if case == "removed-rows" {
                store.remove(row).unwrap();
            } else {
                assert!(store.delete(row, key).unwrap());
            }
        }
    }
    if case == "rebuild" {
        assert_eq!(store.visit_roots(|_| panic!("stale root")), Ok(0));
        assert_eq!(store.escapes(), 0);
        for &key in keys.iter().rev().take(LIVE) {
            let value = retained(rows[0], key);
            store.set(rows[0], key, value).unwrap();
        }
    }
    assert_eq!(live, store.property_count());
    assert_eq!(store.escapes(), usize::from(layout != "wide" && live != 0));
    check.roots.sort_unstable();
    let expected = check.verify(&store);
    let before = store.retained_bytes();
    let start = Instant::now();
    match maintenance {
        "none" => {}
        "compact" => {
            black_box(store.compact());
        }
        "trim" => store.trim().unwrap(),
        _ => unreachable!(),
    }
    let setup_ns = start.elapsed().as_nanos();
    if let Some((row, key)) = conflict {
        let Some(Scalar::Number(value)) = store.get(row, key).unwrap() else {
            panic!("missing numeric payload");
        };
        assert_eq!(value.to_bits(), NAN_BITS);
    }
    let checksum = check.verify(&store);
    assert_eq!(checksum, expected);
    let (reps, ns) = sample(&store, &check);
    assert_eq!(check.verify(&store), checksum);
    let receivers = store.len();
    let roots = check.roots.len();
    let escapes = store.escapes();
    let bytes = store.retained_bytes();
    println!(
        "{seed},{layout},{case},{receivers},{PEAK},{live},{roots},{escapes},{bytes},{reps},{checksum},{ns},{maintenance},{before},{setup_ns}"
    );
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str =
        "dictionary_roots SEED [wide|packed|mixed|all] [forward|reverse] [none|compact|trim]";
    let mut args = std::env::args().skip(1);
    let seed = args
        .next()
        .ok_or(USAGE)?
        .parse::<u64>()
        .map_err(|_| USAGE)?;
    let layout = args.next().unwrap_or_else(|| "all".into());
    let order = args.next().unwrap_or_else(|| "forward".into());
    let maintenance = args.next().unwrap_or_else(|| "none".into());
    if !matches!(maintenance.as_str(), "none" | "compact" | "trim") {
        return Err(USAGE);
    }
    let mut cases = CASES;
    let mut layouts = ["wide", "packed", "mixed"];
    if args.next().is_some() || (layout != "all" && !layouts.contains(&layout.as_str())) {
        return Err(USAGE);
    }
    match order.as_str() {
        "forward" => {}
        "reverse" => {
            cases.reverse();
            layouts.reverse();
        }
        _ => return Err(USAGE),
    }
    println!(
        "seed,layout,case,receivers,peak,live,roots,escapes,bytes,reps,checksum,ns,maintenance,before,setup_ns"
    );
    for arm in layouts {
        if layout == "all" || arm == layout {
            for case in cases {
                with_domain(NonZeroU64::MIN, |d| match arm {
                    "wide" => run::<Wide>(d, seed, arm, case, &maintenance),
                    "packed" => run::<Packed>(d, seed, arm, case, &maintenance),
                    "mixed" => run::<Mixed>(d, seed, arm, case, &maintenance),
                    _ => unreachable!(),
                });
            }
        }
    }
    Ok(())
}
