//! Public-API diagnostics for ordered own-property updates.
//! Run `shape_cost SEED WIDTH [EDITS] [wide|packed|mixed] [--prefix-control]`.
//! The chain uses the contiguous atom order and query generator of field_mutation.
//! In the default mode the seed affects the chain only. Churn counts
//! delete/add pairs and assignment counts individual writes.
//! Independent groups remove distinct nonterminal keys near the front, middle
//! and end. Each group compares two receivers per edit with identical inputs,
//! capped at 64 edits or one third of the nonterminal positions. Group rows
//! count individual operations. Checksums use ordinal keys and exact numbers.
//!
//! Copy rows are lower-bound controls for the key movement alone. Reserved
//! destinations are already initialized. The allocating control also keeps
//! every new buffer alive. Neither control constructs a production index.
//! All object rows are composite operations. The private index has no standalone
//! construction API. Compare fresh appends at adjacent widths (255/256/257 or
//! 2730/2731/2732) with the same edit count for evidence of index rebuild cost.
//! Each append follows a deletion, so the receiver already has slot capacity.
//! A timing difference cannot be attributed exclusively to the index.
//!
//! --prefix-control replaces the default rows with three pairs of first
//! deletions. The same WIDTH keys are visible on both receivers. Only the
//! prefix receiver shares its path with a longer layout. Even seeds run the
//! tip first, odd seeds reverse the order. Compare the matched bands for
//! evidence about index repair versus rebuild. Other bands flag an index
//! boundary. Lookup, layout interning, allocations and slot movement remain
//! part of both timings. Retained bytes include all helper paths and rows.
//!
//! Bytes are dynamic capacities retained by Objects or by the copy destinations.
//! Inputs, outer receiver and buffer lists, and temporary peaks are excluded.
//! Logical keys count entries across shapes. Physical roots count stored keys
//! across paths since all property values here are numbers. Setup, snapshots,
//! complete order and value checks and CSV output are outside the timers.
use ruvex_kernel::{
    identity::{Domain, Local, with_domain},
    object::{Key, Limits, Objects, Root},
    value::{Layout, Mixed, Packed, Scalar, Wide},
};
use std::{hint::black_box, num::NonZeroU64, time::Instant};

const QUERIES: usize = 131_072;
const GROUP_LIMIT: usize = 64;

struct Config<'a> {
    seed: u32,
    width: usize,
    edits: usize,
    layout: &'a str,
    prefix_control: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Stats {
    bytes: usize,
    shapes: usize,
    keys: usize,
    roots: usize,
    properties: usize,
}

impl Stats {
    fn capture<'d, L: Layout<'d>>(store: &Objects<'d, L>) -> Self {
        let roots = store
            .visit_storage_roots(|r| assert!(matches!(r, Root::Key(_))))
            .unwrap();
        assert_eq!(store.escapes(), 0);
        assert!(roots <= store.shape_key_count());
        Self {
            bytes: store.retained_bytes(),
            shapes: store.shape_count(),
            keys: store.shape_key_count(),
            roots,
            properties: store.property_count(),
        }
    }

    fn buffers(rows: &[Vec<Key<'_>>]) -> Self {
        Self {
            bytes: rows.iter().map(|r| r.capacity() * size_of::<Key>()).sum(),
            ..Self::default()
        }
    }
}

impl Config<'_> {
    fn report(&self, band: &str, phase: &str, ops: usize, ns: u128, sum: u64, span: [Stats; 2]) {
        let [a, b] = span;
        println!(
            "{},{},{},{band},{phase},{ops},{ns},{sum},{},{},{},{},{},{},{},{},{},{}",
            self.seed,
            self.width,
            self.layout,
            a.bytes,
            b.bytes,
            a.shapes,
            b.shapes,
            a.keys,
            b.keys,
            a.roots,
            b.roots,
            a.properties,
            b.properties
        );
    }
}

fn initial(id: usize) -> f64 {
    id as f64 + 0.5
}

fn fold(sum: u64, id: usize, value: f64) -> u64 {
    sum.wrapping_mul(31)
        .wrapping_add(id as u64)
        .wrapping_add(value.to_bits().rotate_right(24))
}

fn build<'d, L: Layout<'d>>(
    domain: &mut Domain<'d>,
    keys: &[Key<'d>],
    count: usize,
    edits: usize,
) -> (Objects<'d, L>, Vec<Local<'d>>) {
    let n = keys.len();
    let limits = Limits {
        objects: count as u32,
        shapes: (1 + n + 2 * edits) as u32,
        shape_keys: (n * (n + 1) / 2 + 2 * edits * n) as u32,
        properties: (count * n) as u32,
        escapes: 0,
    };
    let mut store = Objects::<L>::new(domain, limits).unwrap();
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let row = store.create().unwrap();
        for (i, &key) in keys.iter().enumerate() {
            store.set(row, key, Scalar::Number(initial(i))).unwrap();
        }
        rows.push(row);
    }
    assert_eq!(store.shape_count(), n + 1);
    assert_eq!(store.shape_key_count(), n * (n + 1) / 2);
    assert_eq!(store.property_count(), n * count);
    (store, rows)
}

fn check<'d, L: Layout<'d>>(
    store: &Objects<'d, L>,
    row: Local<'d>,
    keys: &[Key<'d>],
    order: impl IntoIterator<Item = usize>,
    value: impl Fn(usize) -> f64,
) -> u64 {
    let fields = store.fields(row).unwrap();
    let mut actual = fields.entries();
    let mut sum = 0;
    for id in order {
        let n = value(id);
        let expected = Scalar::Number(n);
        assert_eq!(actual.next(), Some(Ok((keys[id], expected))));
        assert_eq!(fields.get(keys[id]), Ok(Some(expected)));
        sum = fold(sum, id, n);
    }
    assert_eq!(actual.next(), None);
    sum
}

fn chain<'d, L: Layout<'d>>(cfg: &Config<'_>, domain: &mut Domain<'d>, keys: &[Key<'d>]) {
    let (mut store, rows) = build::<L>(domain, keys, 2, cfg.edits);
    let mut state = cfg.seed;
    let mut values: Vec<_> = (0..keys.len()).map(initial).collect();
    let mut edit_ids = Vec::with_capacity(cfg.edits);
    let work: Vec<_> = (0..QUERIES)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let id = ((u64::from(state) * keys.len() as u64) >> 32) as usize;
            values[id] = i as f64;
            if i < cfg.edits {
                edit_ids.push(id);
            }
            keys[id]
        })
        .collect();
    let assign = |store: &mut Objects<'d, L>, row| {
        for (i, &key) in black_box(&work).iter().enumerate() {
            store.set(row, key, Scalar::Number(i as f64)).unwrap();
        }
    };
    let before = Stats::capture(&store);
    let start = Instant::now();
    assign(&mut store, rows[0]);
    let ns = start.elapsed().as_nanos();
    let after = Stats::capture(&store);
    assert_eq!(before, after);
    let sum = check(&store, rows[0], keys, 0..keys.len(), |id| values[id]);
    cfg.report("chain", "assign", work.len(), ns, sum, [before, after]);
    assign(&mut store, rows[1]);
    assert_eq!(
        check(&store, rows[1], keys, 0..keys.len(), |id| values[id]),
        sum
    );

    let edits = &work[..cfg.edits];
    let mut order: Vec<_> = (0..keys.len()).collect();
    for (i, &id) in edit_ids.iter().enumerate() {
        let pos = order.iter().position(|&k| k == id).unwrap();
        order.remove(pos);
        order.push(id);
        values[id] = initial(i);
    }
    for (&row, phase) in rows.iter().zip(["discover", "replay"]) {
        let before = Stats::capture(&store);
        let start = Instant::now();
        for (i, &key) in black_box(edits).iter().enumerate() {
            assert!(store.delete(row, key).unwrap());
            store.set(row, key, Scalar::Number(initial(i))).unwrap();
        }
        let ns = start.elapsed().as_nanos();
        let after = Stats::capture(&store);
        assert_eq!(before.properties, after.properties);
        if row == rows[1] {
            assert_eq!(before, after);
            assert_eq!(store.shape(rows[0]), store.shape(row));
        }
        let sum = check(&store, row, keys, order.iter().copied(), |id| values[id]);
        cfg.report("chain", phase, edits.len(), ns, sum, [before, after]);
    }
}

fn without(n: usize, pos: usize) -> impl Iterator<Item = usize> {
    (0..pos).chain(pos + 1..n)
}

fn copies(cfg: &Config<'_>, band: &str, keys: &[Key<'_>], positions: &[usize]) -> u64 {
    let n = keys.len();
    let mut reference = None;
    for allocate in [false, true] {
        let mut outputs = Vec::with_capacity(positions.len());
        if !allocate {
            for _ in positions {
                let mut dest = Vec::with_capacity(n);
                dest.resize(n - 1, keys[0]);
                outputs.push(dest);
            }
        }
        let before = Stats::buffers(&outputs);
        let start = Instant::now();
        let source = black_box(keys);
        for (i, &pos) in black_box(positions).iter().enumerate() {
            if allocate {
                let mut dest = Vec::with_capacity(n);
                dest.extend_from_slice(&source[..pos]);
                dest.extend_from_slice(&source[pos + 1..]);
                outputs.push(dest);
            } else {
                outputs[i][..pos].copy_from_slice(&source[..pos]);
                outputs[i][pos..].copy_from_slice(&source[pos + 1..]);
            }
        }
        let ns = start.elapsed().as_nanos();
        let after = Stats::buffers(&outputs);
        let mut sum = 0u64;
        assert_eq!(outputs.len(), positions.len());
        for (output, &pos) in outputs.iter().zip(positions) {
            assert_eq!(output.len(), n - 1);
            let mut part = 0;
            for (&key, id) in output.iter().zip(without(n, pos)) {
                assert_eq!(key, keys[id]);
                part = fold(part, id, initial(id));
            }
            sum = sum.wrapping_mul(31).wrapping_add(part);
        }
        if let Some(previous) = reference.replace(sum) {
            assert_eq!(previous, sum);
        }
        let phase = if allocate {
            "copy_allocate"
        } else {
            "copy_reserved"
        };
        cfg.report(band, phase, positions.len(), ns, sum, [before, after]);
    }
    reference.unwrap()
}

fn group<'d, L: Layout<'d>>(
    cfg: &Config<'_>,
    domain: &mut Domain<'d>,
    keys: &[Key<'d>],
    band: &str,
    positions: &[usize],
) {
    let expected = copies(cfg, band, keys, positions);
    let count = positions.len();
    let n = keys.len();
    let (mut store, rows) = build::<L>(domain, keys, count * 2, count);
    let (first, second) = rows.split_at(count);
    // Deleting a middle key forks a path. Restoring it appends to that path.
    // Appending records the reverse edge immediately. Both known_layout
    // and cached_tail_delete follow it, even on the first tail deletion.
    for (append, phases, new_width) in [
        (false, ["fork_delete", "cached_delete"], n - 1),
        (true, ["extend", "cached_extend"], n),
        (false, ["known_layout", "cached_tail_delete"], 0),
    ] {
        let mut previous = None;
        for (arm, rows) in [first, second].into_iter().enumerate() {
            let before = Stats::capture(&store);
            let start = Instant::now();
            for (&row, &pos) in black_box(rows).iter().zip(positions) {
                if append {
                    store
                        .set(row, keys[pos], Scalar::Number(initial(pos)))
                        .unwrap();
                } else {
                    assert!(store.delete(row, keys[pos]).unwrap());
                }
            }
            let ns = start.elapsed().as_nanos();
            let after = Stats::capture(&store);
            let fresh = if arm == 0 && new_width > 0 { count } else { 0 };
            assert_eq!(after.shapes, before.shapes + fresh);
            assert_eq!(after.keys, before.keys + fresh * new_width);
            if append {
                assert_eq!(after.properties, before.properties + count);
            } else {
                assert_eq!(before.properties, after.properties + count);
            }
            let mut sum = 0u64;
            for (i, (&row, &pos)) in rows.iter().zip(positions).enumerate() {
                let order = without(n, pos).chain(append.then_some(pos));
                let part = check(&store, row, keys, order, initial);
                sum = sum.wrapping_mul(31).wrapping_add(part);
                if !append {
                    assert_eq!(store.get(row, keys[pos]), Ok(None));
                }
                if arm == 1 {
                    assert_eq!(store.shape(row), store.shape(first[i]));
                }
            }
            if !append {
                assert_eq!(sum, expected);
            }
            if let Some(prior) = previous.replace(sum) {
                assert_eq!(prior, sum);
            }
            cfg.report(band, phases[arm], count, ns, sum, [before, after]);
        }
    }
}

// Label boundaries under the current index policy. A parent boundary means
// extending the path from n to n+1 changes the prefix receiver's lookup
// table. A child boundary means going from n to n-1 rebuilds even at the tip.
// The CLI width limit keeps all positions within u16.
fn index_case(n: usize) -> &'static str {
    let capacity = |len: usize| (len + len.div_ceil(2)).next_power_of_two();
    if n == u8::MAX as usize {
        "parent_width"
    } else if n - 1 == u8::MAX as usize {
        "child_width"
    } else if capacity(n) != capacity(n + 1) {
        "parent_capacity"
    } else if capacity(n) != capacity(n - 1) {
        "child_capacity"
    } else {
        "matched"
    }
}

fn prefix_control<'d, L: Layout<'d>>(
    cfg: &Config<'_>,
    domain: &mut Domain<'d>,
    keys: &[Key<'d>],
    band: &str,
    positions: &[usize],
) {
    let n = cfg.width;
    let count = positions.len();
    let band = format!("{band}_{}", index_case(n));
    let edits: Vec<_> = positions.iter().map(|&pos| keys[pos]).collect();
    let mut previous = None;
    let prefix_first = cfg.seed & 1 != 0;
    for prefix in [prefix_first, !prefix_first] {
        // The four helpers start with A=P+a+c, B=P+b+c and two copies of
        // D=P+b+a+c+x. Deleting b or a from D yields A+x or B+x. Form one
        // target by appending first and the other by deleting first. A and
        // B thus both have an outgoing edge for x, but only one of their
        // two paths grows. The layout set, row contents and root counts
        // match across arms. Spare key capacities can differ.
        let [a, c, b, x] = [n - 2, n - 1, n, n + 1];
        let logical = n * (n + 1) / 2 + 7 * n + 4;
        let properties = count * n + 4 * n + 4;
        let limits = Limits {
            objects: (count + 4) as u32,
            shapes: (n + 8 + count) as u32,
            shape_keys: (logical + count * (n - 1)) as u32,
            properties: (properties + 1) as u32,
            escapes: 0,
        };
        let mut store = Objects::<L>::new(domain, limits).unwrap();
        let mut make = |tail: &[usize]| {
            let row = store.create().unwrap();
            for id in (0..a).chain(tail.iter().copied()) {
                store
                    .set(row, keys[id], Scalar::Number(initial(id)))
                    .unwrap();
            }
            row
        };
        let rows: Vec<_> = (0..count).map(|_| make(&[a, c])).collect();
        let left = make(&[a, c]);
        let right = make(&[b, c]);
        let to_left = make(&[b, a, c, x]);
        let to_right = make(&[b, a, c, x]);
        let mut link = |row, other, removed: usize, append_first: bool| {
            let value = Scalar::Number(initial(x));
            if append_first {
                store.set(row, keys[x], value).unwrap();
            }
            assert!(store.delete(other, keys[removed]).unwrap());
            if !append_first {
                store.set(row, keys[x], value).unwrap();
            }
            assert_eq!(store.shape(row).unwrap(), store.shape(other).unwrap());
        };
        link(left, to_left, b, prefix);
        link(right, to_right, a, !prefix);

        let check_helpers = |store: &Objects<'d, L>| {
            for row in [left, to_left] {
                check(store, row, keys, (0..a).chain([a, c, x]), initial);
                assert_eq!(store.get(row, keys[b]), Ok(None));
            }
            for row in [right, to_right] {
                check(store, row, keys, (0..a).chain([b, c, x]), initial);
                assert_eq!(store.get(row, keys[a]), Ok(None));
            }
        };
        check_helpers(&store);
        for &row in &rows {
            check(&store, row, keys, 0..n, initial);
            assert_eq!(store.get(row, keys[b]), Ok(None));
            assert_eq!(store.get(row, keys[x]), Ok(None));
        }
        let before = Stats::capture(&store);
        assert_eq!(before.shapes, n + 8);
        assert_eq!(before.keys, logical);
        assert_eq!(before.roots, 4 * n + 4);
        assert_eq!(before.properties, properties);
        let start = Instant::now();
        for (&row, &key) in black_box(&rows).iter().zip(black_box(&edits)) {
            assert!(store.delete(row, key).unwrap());
        }
        let ns = start.elapsed().as_nanos();
        let after = Stats::capture(&store);
        assert_eq!(after.shapes, before.shapes + count);
        assert_eq!(after.keys, before.keys + count * (n - 1));
        assert_eq!(after.roots, before.roots + count * (n - 1));
        assert_eq!(after.properties, before.properties - count);
        check_helpers(&store);
        let mut sum = 0u64;
        for (&row, &pos) in rows.iter().zip(positions) {
            let part = check(&store, row, keys, without(n, pos), initial);
            assert_eq!(store.get(row, keys[pos]), Ok(None));
            assert_eq!(store.get(row, keys[b]), Ok(None));
            assert_eq!(store.get(row, keys[x]), Ok(None));
            sum = sum.wrapping_mul(31).wrapping_add(part);
        }
        if let Some(prior) = previous.replace(sum) {
            assert_eq!(prior, sum);
        }
        let phase = if prefix {
            "prefix_fork_delete"
        } else {
            "tip_fork_delete"
        };
        cfg.report(&band, phase, count, ns, sum, [before, after]);
    }
}

fn run<'d, L: Layout<'d>>(cfg: &Config<'_>, domain: &mut Domain<'d>) {
    let key_count = cfg.width + if cfg.prefix_control { 2 } else { 0 };
    let mut atoms = domain.heap(key_count as u32).unwrap();
    let keys: Vec<_> = (0..key_count)
        .map(|_| Key::atom(atoms.insert(()).unwrap()))
        .collect();
    if !cfg.prefix_control {
        chain::<L>(cfg, domain, &keys);
    }
    let count = cfg.edits.min(GROUP_LIMIT).min((cfg.width - 1) / 3);
    let right = cfg.width - 1 - count;
    for (band, begin) in [("front", 0), ("middle", right / 2), ("back", right)] {
        let positions: Vec<_> = (begin..begin + count).collect();
        if cfg.prefix_control {
            prefix_control::<L>(cfg, domain, &keys, band, &positions);
        } else {
            group::<L>(cfg, domain, &keys, band, &positions);
        }
    }
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "shape_cost SEED WIDTH [EDITS] [wide|packed|mixed] [--prefix-control]";
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let prefix_control = if let Some(i) = args.iter().position(|s| s == "--prefix-control") {
        args.remove(i);
        true
    } else {
        false
    };
    let mut args = args.into_iter();
    let seed = args.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
    let width = args.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
    let mut rest = args.peekable();
    let edits = match rest.peek().map(String::as_str) {
        None | Some("wide" | "packed" | "mixed") => 512,
        _ => rest.next().unwrap().parse().map_err(|_| USAGE)?,
    };
    let layout = rest.next().unwrap_or_else(|| String::from("wide"));
    if rest.next().is_some()
        || !(4..=8192).contains(&width)
        || !(1..=512).contains(&edits)
        || !matches!(layout.as_str(), "wide" | "packed" | "mixed")
    {
        return Err(USAGE);
    }
    let cfg = Config {
        seed,
        width,
        edits,
        layout: &layout,
        prefix_control,
    };
    println!(concat!(
        "seed,width,layout,band,phase,ops,ns,checksum,bytes_before,bytes_after,",
        "shapes_before,shapes_after,keys_before,keys_after,roots_before,roots_after,",
        "properties_before,properties_after"
    ));
    with_domain(NonZeroU64::MIN, |domain| {
        match cfg.layout {
            "wide" => run::<Wide>(&cfg, domain),
            "packed" => run::<Packed>(&cfg, domain),
            "mixed" => run::<Mixed>(&cfg, domain),
            _ => unreachable!(),
        }
        Ok(())
    })
}
