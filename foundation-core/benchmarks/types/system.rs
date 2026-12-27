//! Independent layout comparison. Each process owns one layout. Construction
//! and input generation precede measurement. Retained bytes cover the whole
//! resident dataset including the permutation, across every row of a group.
//! Stack locals, transient results and allocator metadata are excluded.
//! The pressure denominator refers to the raw numeric field of a record.
//! The original transfer follows a packed copy, so destination escapes
//! may already alias source escapes. The two additional transfer rows use
//! freshly initialized cells, with identical resident source banks A and B
//! in both rows. Disjoint repeats A twice, alternating reads A then B.
//! Both include the extra input bank in the reported retained capacity.
//! Temporary validation columns and expected values are dropped before
//! measurement. Validation also checks the register before its final clear.
use foundation_probe::{measure, next, shuffle};
use ruvex_kernel::{
    array::{self, Array},
    bigint::{self, BigInt},
    collection::{self, Context, Map, Set},
    identity::{Domain, with_domain},
    object::{self, Key, Root},
    primitive::{Binary, Equality, Kind},
    typed::{Buffer, Endian, Kind as Lane, Value},
    value::{Column, Layout, Mixed, Packed, Scalar, Wide},
};
use ruvex_ops::{
    Fault, Limits, Values,
    stream::{
        List, Mode,
        Source::{Cell, Literal},
        Step,
    },
};
use ruvex_text::{View, store::Budget};
use std::{hint::black_box, num::NonZeroU64};

const FIELDS: usize = 8;
const OPERAND_ESCAPES: u32 = 4;
const INTEGER: bigint::Limits = bigint::Limits {
    words: 8,
    work: 4096,
};

struct Data<'d, L: Layout<'d>> {
    values: Values<'d, L>,
    source: Key<'d>,
    output: Key<'d>,
    records: Array<'d, L>,
    labels: Map<'d, L>,
    members: Set<'d, L>,
    cells: Column<'d, L>,
    operands: Column<'d, L>,
    lanes: Buffer,
    order: Vec<usize>,
}

fn mix(h: u64, word: u64) -> u64 {
    (h.rotate_left(11) ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

fn scalar_bits(value: Scalar<'_>) -> u64 {
    match value {
        Scalar::Number(n) => n.to_bits(),
        Scalar::Bool(b) => 32 + u64::from(b),
        other => Kind::of(other) as u64,
    }
}

fn assert_same<'d>(a: Scalar<'d>, b: Scalar<'d>) {
    match (a, b) {
        (Scalar::Number(x), Scalar::Number(y)) => {
            assert_eq!(x.to_bits(), y.to_bits(), "numeric payload changed");
        }
        _ => assert_eq!(a, b),
    }
}

// Vary every numeric payload without changing its sign, exponent or escape
// class. Keep duplicate reference identities intact across both banks.
fn alternate(value: Scalar<'_>) -> Scalar<'_> {
    match value {
        Scalar::Number(n) => Scalar::Number(f64::from_bits(n.to_bits() ^ 1)),
        Scalar::Bool(b) => Scalar::Bool(!b),
        other => other,
    }
}

// The input records contain neither Null nor Undefined. A missing write
// must be distinguishable even when two consecutive passes use the same bank.
fn invalidate<'d, L: Layout<'d>>(cells: &mut Column<'d, L>, dst: usize, width: usize) {
    // Release in reverse order so reusing a free list preserves lane order.
    for i in (dst..dst + width).rev() {
        cells.set(i, Scalar::Null).unwrap();
    }
    cells.set_register(0, Scalar::Null).unwrap();
}

impl<'d, L: Layout<'d>> Data<'d, L> {
    fn new(d: &mut Domain<'d>, n: usize, mut seed: u64, pressure: usize) -> Self {
        let count = n as u32;
        let limits = Limits {
            strings: Budget {
                nodes: count * 2 + 2,
                units_per_string: 64,
                payload_bytes: n * 128,
                atoms: 2,
            },
            integers: count,
            integer: INTEGER,
            symbols: 1,
            objects: object::Limits {
                objects: count,
                shapes: 5,
                shape_keys: 10,
                properties: 4 * count,
                escapes: count,
            },
        };
        let mut values = Values::<L>::new(d, limits, seed).unwrap();
        let source = Key::atom(values.text.atom(View::Latin1(b"source")).unwrap());
        let output = Key::atom(values.text.atom(View::Latin1(b"output")).unwrap());
        let symbol = values.symbol().unwrap();
        let Scalar::Symbol(token) = symbol else {
            unreachable!()
        };
        let mut records = Array::<L>::new(
            d,
            array::Limits {
                dense: count,
                sparse: 0,
                escapes: 0,
            },
        )
        .unwrap();
        let limits = collection::Limits {
            entries: count,
            escapes: 0,
        };
        let mut labels = Map::<L>::new(d, limits).unwrap();
        let mut members = Set::<L>::new(d, limits).unwrap();
        let mut cells = Column::<L>::new(d, 2 * n * FIELDS, 1, 2 * count + 1).unwrap();
        let mut order: Vec<usize> = (0..n).collect();
        shuffle(&mut order, &mut seed);
        for i in 0..n {
            let x = next(&mut seed);
            let bits = next(&mut seed);
            let raw = if pressure != 0 && i % pressure == 0 {
                f64::from_bits(0xfffa_0000_0000_0000 | (bits & 0x0000_ffff_ffff_ffff))
            } else {
                f64::from(bits as i32) / 128.0
            };
            let scalar = Scalar::Number(f64::from(x as i32) / 256.0);
            let text = format!("record-{i}-{x:016x}");
            let label = Scalar::String(values.text.insert(View::Latin1(text.as_bytes())).unwrap());
            let digits = format!("{}", (x >> 32) as i16);
            let numeric =
                Scalar::String(values.text.insert(View::Latin1(digits.as_bytes())).unwrap());
            let limbs = [i as u32, x as u32, (x >> 32) as u32];
            let integer = BigInt::from_words(x & 1 != 0, &limbs, INTEGER).unwrap();
            let big = values.integer(integer).unwrap();
            let id = values.objects.create().unwrap();
            let object = Scalar::Object(id);
            values.objects.set(id, source, scalar).unwrap();
            values
                .objects
                .set(id, Key::symbol(token), Scalar::Number(raw))
                .unwrap();
            values.objects.set(id, output, Scalar::Undefined).unwrap();
            records.push(object).unwrap();
            assert!(labels.set(&values, label, object).unwrap());
            assert!(members.add(&values, big).unwrap());
            let row = [
                object,
                scalar,
                label,
                numeric,
                big,
                symbol,
                Scalar::Bool(bits & 1 != 0),
                Scalar::Number(raw),
            ];
            for (j, value) in row.into_iter().enumerate() {
                cells.set(i * FIELDS + j, value).unwrap();
            }
        }
        Self {
            values,
            source,
            output,
            records,
            labels,
            members,
            cells,
            order,
            // Leave room for retired generations during repeated transfers.
            operands: Column::new(d, 7, 0, OPERAND_ESCAPES).unwrap(),
            lanes: Buffer::new(8 * (n + 1), 8 * (n + 1)).unwrap(),
        }
    }

    fn retained(&self) -> usize {
        self.values.retained_bytes()
            + self.records.retained_bytes()
            + self.labels.retained_bytes()
            + self.members.retained_bytes()
            + self.cells.retained_bytes()
            + self.operands.retained_bytes()
            + self.lanes.retained_bytes()
            + self.order.capacity() * size_of::<usize>()
    }

    fn copy(&mut self, registers: bool) -> u64 {
        let width = self.cells.len() / 2;
        self.transfer(0, width, registers)
    }

    fn transfer(&mut self, source: usize, dst: usize, registers: bool) -> u64 {
        let width = self.order.len() * FIELDS;
        let hash = Self::write_cells(&mut self.cells, source, dst, width, registers);
        self.cells.set_register(0, Scalar::Undefined).unwrap();
        hash
    }

    #[inline]
    fn write_cells(
        cells: &mut Column<'d, L>,
        source: usize,
        dst: usize,
        width: usize,
        registers: bool,
    ) -> u64 {
        let cells = black_box(cells);
        let mut hash = 0u64;
        for i in 0..width {
            if registers {
                cells.load(0, source + i).unwrap();
                cells.store(dst + i, 0).unwrap();
            } else {
                cells.copy(dst + i, source + i).unwrap();
            }
            hash = mix(hash, scalar_bits(cells.get(dst + i).unwrap()));
        }
        hash
    }

    // The legacy measured copy aliases escaped NaNs before the transfer.
    // Validate the same loop independently without growing its escape table.
    fn check_fresh(&self, d: &mut Domain<'d>, registers: bool) -> u64 {
        let n = self.order.len();
        let width = n * FIELDS;
        let mut scratch = Column::<L>::new(d, 2 * width, 1, (2 * n + 1) as u32).unwrap();
        let mut expected = 0;
        for i in 0..width {
            let input = self.cells.get(i).unwrap();
            assert!(!matches!(input, Scalar::Null | Scalar::Undefined));
            scratch.set(i, input).unwrap();
            expected = mix(expected, scalar_bits(input));
        }
        invalidate(&mut scratch, width, width);
        let hash = Self::write_cells(&mut scratch, 0, width, width, registers);
        assert_eq!(hash, expected);
        let last = if registers {
            self.cells.get(width - 1).unwrap()
        } else {
            Scalar::Null
        };
        assert_same(scratch.register(0).unwrap(), last);
        for i in 0..width {
            let expected = self.cells.get(i).unwrap();
            assert_same(scratch.get(i).unwrap(), expected);
            assert_same(scratch.get(width + i).unwrap(), expected);
            self.values.validate(expected).unwrap();
        }
        hash
    }

    fn verify_copy(&self) {
        let width = self.cells.len() / 2;
        assert_eq!(self.cells.register(0).unwrap(), Scalar::Undefined);
        for i in 0..width {
            let a = self.cells.get(i).unwrap();
            let b = self.cells.get(width + i).unwrap();
            assert_same(a, b);
        }
    }

    fn prepare_banks(&mut self, d: &mut Domain<'d>) {
        let n = self.order.len();
        let width = n * FIELDS;
        let mut cells = Column::new(d, width * 3, 1, (3 * n + 1) as u32).unwrap();
        for i in 0..width {
            let source = self.cells.get(i).unwrap();
            cells.set(i, source).unwrap();
            cells.set(width + i, alternate(source)).unwrap();
            assert_eq!(cells.get(2 * width + i).unwrap(), Scalar::Undefined);
        }
        // The earlier column and its escape allocation are dropped before
        // inspecting retained bytes. Never seed the destination with copy().
        self.cells = cells;
    }

    fn verify_banks(&self, second: bool) {
        let width = self.order.len() * FIELDS;
        assert_eq!(self.cells.register(0).unwrap(), Scalar::Undefined);
        for i in 0..width {
            let first = self.cells.get(i).unwrap();
            let other = self.cells.get(width + i).unwrap();
            let observed = self.cells.get(2 * width + i).unwrap();
            assert_same(other, alternate(first));
            assert_same(observed, if second { other } else { first });
            self.values.validate(observed).unwrap();
        }
    }

    // Invalidate the destination before reading each bank independently.
    // Then check B→A and finish with the measured pair, A→A or A→B.
    fn check_pair(&mut self, alternating: bool) {
        let width = self.order.len() * FIELDS;
        let dst = width * 2;
        let first: Vec<_> = (0..width).map(|i| self.cells.get(i).unwrap()).collect();
        for (second, clear) in [
            (false, true),
            (true, true),
            (false, false),
            (alternating, false),
        ] {
            if clear {
                invalidate(&mut self.cells, dst, width);
            }
            let source = usize::from(second) * width;
            let actual = Self::write_cells(&mut self.cells, source, dst, width, true);
            let mut expected = 0;
            for (i, &a) in first.iter().enumerate() {
                assert!(!matches!(a, Scalar::Null | Scalar::Undefined));
                assert_same(self.cells.get(i).unwrap(), a);
                let value = if second { alternate(a) } else { a };
                expected = mix(expected, scalar_bits(value));
            }
            assert_eq!(actual, expected);
            let last = first[width - 1];
            assert_same(
                self.cells.register(0).unwrap(),
                if second { alternate(last) } else { last },
            );
            self.cells.set_register(0, Scalar::Undefined).unwrap();
            self.verify_banks(second);
        }
    }

    fn paired_transfers(
        &mut self,
        d: &mut Domain<'d>,
        arm: &str,
        group: &str,
        pressure: usize,
        reps: usize,
    ) {
        let n = self.order.len();
        let width = n * FIELDS;
        let dst = width * 2;
        let pairs = reps.div_ceil(2);
        // The disjoint and alternating rows each have their own escape
        // table. Four checks on either side, two warmup pairs and measured
        // pairs cannot exhaust a destination row even at one record.
        assert!(8 + 2 * (pairs + 2) < u16::MAX as usize);
        let escaped = if pressure == 0 {
            0
        } else {
            n.div_ceil(pressure)
        };
        let expected = match arm {
            "wide" => 0,
            "packed" => 2 * escaped,
            "mixed" => 3 * escaped,
            _ => unreachable!(),
        };
        for (name, alternating) in [("disjoint", false), ("alternating", true)] {
            self.prepare_banks(d);
            let second = usize::from(alternating) * width;
            self.check_pair(alternating);
            assert_eq!(self.cells.escapes(), expected);
            let retained = self.retained();
            measure(
                &format!("system/transfer-{name}/{group}"),
                arm,
                2 * width,
                retained,
                pairs,
                || {
                    let a = self.transfer(0, dst, true);
                    let b = self.transfer(second, dst, true);
                    mix(a, b)
                },
            );
            self.verify_banks(alternating);
            assert_eq!(self.cells.escapes(), expected);
            self.check_pair(alternating);
            assert_eq!(self.cells.escapes(), expected);
            assert_eq!(self.retained(), retained);
            for i in dst..dst + width {
                self.cells.set(i, Scalar::Null).unwrap();
            }
            assert_eq!(
                self.cells.escapes(),
                if arm == "wide" { 0 } else { 2 * escaped }
            );
        }
    }

    // The timed checksum only distinguishes reference kinds. Check the
    // identity and position of each root outside the timer, including
    // duplicates in the two banks and in the shared object layouts.
    fn verify_roots(&self) {
        let n = self.order.len();
        let at = |i: usize, j: usize| self.cells.get(i * FIELDS + j).unwrap();
        let banks = (0..2 * n).flat_map(|i| [0, 2, 3, 4, 5].map(|j| at(i % n, j)));
        let operand = at(*self.order.last().unwrap(), 0);
        let array = (0..n).map(|i| at(i, 0));
        let labels = (0..n).flat_map(|i| [at(i, 2), at(i, 0)]);
        let set = (0..n).map(|i| at(i, 4));
        let mut expected = banks.chain([operand]).chain(array).chain(labels).chain(set);
        let mut check = |value| assert_eq!(expected.next(), Some(value));
        assert_eq!(self.cells.visit_roots(&mut check).unwrap(), 10 * n);
        assert_eq!(self.operands.visit_roots(&mut check).unwrap(), 1);
        assert_eq!(self.records.visit_roots(&mut check).unwrap(), n);
        assert_eq!(self.labels.visit_roots(&mut check).unwrap(), 2 * n);
        assert_eq!(self.members.visit_roots(&mut check).unwrap(), n);
        assert_eq!(expected.next(), None);
        let Scalar::Symbol(token) = at(0, 5) else {
            panic!("expected symbol key")
        };
        let sym = Key::symbol(token);
        let mut keys = [self.source, self.source, sym, self.source, sym, self.output].into_iter();
        let count = self
            .values
            .objects
            .visit_roots(|root| {
                let Root::Key(key) = root else {
                    panic!("expected only layout keys")
                };
                assert_eq!(keys.next(), Some(key));
            })
            .unwrap();
        assert_eq!(count, 6);
        assert_eq!(keys.next(), None);
    }

    fn roots(&self) -> u64 {
        let mut hash = 0;
        let mut visit = |value| {
            self.values.validate(value).unwrap();
            hash = mix(hash, scalar_bits(value));
        };
        let mut count = self.cells.visit_roots(&mut visit).unwrap();
        count += self.operands.visit_roots(&mut visit).unwrap();
        count += self.records.visit_roots(&mut visit).unwrap();
        count += self.labels.visit_roots(&mut visit).unwrap();
        count += self.members.visit_roots(&mut visit).unwrap();
        count += self
            .values
            .objects
            .visit_roots(|r| {
                visit(match r {
                    Root::Value(v) => v,
                    Root::Key(key) => key.as_scalar(),
                })
            })
            .unwrap();
        mix(hash, count as u64)
    }

    // Each shuffled record contributes to the next one through the typed
    // accumulator. Every pass starts at the same input state. All output
    // fields are overwritten before they can be observed.
    fn workflow(&mut self, list: &List<'_>, mode: Mode) -> u64 {
        let n = self.order.len();
        let mut lanes = self
            .lanes
            .view_mut(Lane::Float64, Endian::Little, 0, n + 1)
            .unwrap();
        lanes.set(0, Value::Number(0.0)).unwrap();
        let mut hash = 0;
        for (j, &i) in black_box(&self.order).iter().enumerate() {
            let base = i * FIELDS;
            let object = self.records.get(i as u32).unwrap().unwrap();
            let Scalar::Object(id) = object else {
                panic!("expected record")
            };
            let label = self.cells.get(base + 2).unwrap();
            let found = self.labels.get(&self.values, label).unwrap().unwrap();
            assert!(self.values.equals(Equality::Strict, object, found).unwrap());
            let big = self.cells.get(base + 4).unwrap();
            assert!(self.members.has(&self.values, big).unwrap());
            let Scalar::Symbol(token) = self.cells.get(base + 5).unwrap() else {
                panic!("expected key")
            };
            let raw = self
                .values
                .objects
                .get(id, Key::symbol(token))
                .unwrap()
                .unwrap();
            let Value::Number(last) = lanes.get(j).unwrap() else {
                unreachable!()
            };
            let args = &mut self.operands;
            args.set(0, found).unwrap();
            args.set(1, self.cells.get(base + 3).unwrap()).unwrap();
            args.set(2, Scalar::Number(last)).unwrap();
            args.set(3, raw).unwrap();
            args.set(4, self.cells.get(base + 6).unwrap()).unwrap();
            let source = self.source;
            list.apply(args, mode, |op, x, y| {
                self.values.binary_with(op, x, y, |v, k, _| {
                    v.objects.get(k, source)?.ok_or(Fault::ConversionRequired)
                })
            })
            .unwrap();
            let result = args.get(5).unwrap();
            self.values.objects.set(id, self.output, result).unwrap();
            let Scalar::Number(score) = self.values.objects.get(id, self.output).unwrap().unwrap()
            else {
                panic!("expected numeric output")
            };
            lanes.set(j + 1, Value::Number(score)).unwrap();
            lanes.binary(j + 1, j + 1, Binary::Xor, j).unwrap();
            let Value::Number(delta) = lanes.get(j + 1).unwrap() else {
                unreachable!()
            };
            let adjusted = self
                .values
                .resolve(big)
                .unwrap()
                .binary(Binary::Add, &BigInt::from_i64(delta as i64), INTEGER)
                .unwrap();
            hash = mix(mix(hash, scalar_bits(raw)), score.to_bits());
            hash = mix(hash, u64::from(adjusted.is_negative()));
            for &word in adjusted.words() {
                hash = mix(hash, u64::from(word));
            }
        }
        mix(hash, self.roots())
    }
}

fn run<'d, L: Layout<'d>>(
    domain: &mut Domain<'d>,
    arm: &str,
    seed: u64,
    n: usize,
    pressure: usize,
) {
    let mut data = Data::<L>::new(domain, n, seed, pressure);
    let steps = [
        Step {
            op: Binary::Add,
            dst: 5,
            left: Cell(0),
            right: Cell(2),
        },
        Step {
            op: Binary::Multiply,
            dst: 1,
            left: Cell(1),
            right: Literal(-3),
        },
        Step {
            op: Binary::Subtract,
            dst: 5,
            left: Cell(5),
            right: Cell(1),
        },
        Step {
            op: Binary::Xor,
            dst: 3,
            left: Cell(3),
            right: Literal(7),
        },
        Step {
            op: Binary::Add,
            dst: 5,
            left: Cell(5),
            right: Cell(3),
        },
        Step {
            op: Binary::Add,
            dst: 5,
            left: Cell(5),
            right: Cell(4),
        },
    ];
    let list = List::new(&steps, data.operands.len(), 6, steps.len()).unwrap();
    let copy = data.check_fresh(domain, false);
    assert_eq!(data.check_fresh(domain, true), copy);
    assert_eq!(data.copy(false), copy);
    data.verify_copy();
    assert_eq!(data.copy(true), copy);
    data.verify_copy();
    let aliases = if pressure == 0 || arm == "wide" {
        0
    } else {
        n.div_ceil(pressure)
    };
    assert_eq!(data.cells.escapes(), aliases);
    let workflow = data.workflow(&list, Mode::Materialized);
    data.verify_roots();
    assert_eq!(data.workflow(&list, Mode::Direct), workflow);
    data.verify_roots();
    let retained = data.retained();
    let group = format!("{n}/nan-stride-{pressure}");
    let reps = (16_384 / n).max(2);
    if pressure != 0 && arm != "wide" {
        // Each workflow writes a raw NaN once per affected record, then
        // XOR replaces it with an ordinary number. The largest group can
        // retire a row. Both modes start with a fresh scratch column.
        let writes = n.div_ceil(pressure) * (2 + reps);
        assert!(writes <= OPERAND_ESCAPES as usize * u16::MAX as usize);
    }
    for (name, registers) in [("copy", false), ("transfer", true)] {
        measure(
            &format!("system/{name}/{group}"),
            arm,
            n * FIELDS,
            retained,
            reps,
            || data.copy(registers),
        );
        data.verify_copy();
        assert_eq!(data.cells.escapes(), aliases);
        assert_eq!(data.check_fresh(domain, registers), copy);
    }
    measure(
        &format!("system/roots/{group}"),
        arm,
        n,
        retained,
        reps,
        || black_box(&data).roots(),
    );
    for (name, mode) in [
        ("materialized", Mode::Materialized),
        ("direct", Mode::Direct),
    ] {
        // Balance scratch ownership and generation pressure between modes.
        // Both untimed warmups run on the same scratch as the timed work.
        data.operands = Column::new(domain, 7, 0, OPERAND_ESCAPES).unwrap();
        measure(
            &format!("system/{name}/{group}"),
            arm,
            n,
            retained,
            reps,
            || data.workflow(black_box(&list), mode),
        );
        data.verify_roots();
        assert_eq!(data.retained(), retained);
    }
    assert_eq!(data.retained(), retained);
    assert_eq!(data.operands.escapes(), 0);
    data.paired_transfers(domain, arm, &group, pressure, reps);
}

fn main() -> Result<(), &'static str> {
    const USAGE: &str = "system SEED wide|packed|mixed [RECORDS]";
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, arm, rest @ ..] = args.as_slice() else {
        return Err(USAGE);
    };
    let seed = seed.parse::<u64>().map_err(|_| USAGE)?;
    let n = rest
        .first()
        .map_or(Ok(2048), |n| n.parse::<usize>())
        .map_err(|_| USAGE)?;
    if rest.len() > 1
        || !(1..=32_768).contains(&n)
        || !matches!(arm.as_str(), "wide" | "packed" | "mixed")
    {
        return Err(USAGE);
    }
    for pressure in [0, 64, 4] {
        with_domain(NonZeroU64::MIN, |domain| match arm.as_str() {
            "wide" => run::<Wide>(domain, arm, seed, n, pressure),
            "packed" => run::<Packed>(domain, arm, seed, n, pressure),
            "mixed" => run::<Mixed>(domain, arm, seed, n, pressure),
            _ => unreachable!(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut data = Data::<L>::new(d, 2, 73, 4);
        let width = 2 * FIELDS;
        let zero = (-0.0f64).to_bits();
        let low = Scalar::Number(f64::from_bits(zero ^ 1));
        data.cells.set(1, low).unwrap();
        data.cells.set(width - 1, Scalar::Number(-0.0)).unwrap();
        let copy = data.check_fresh(d, false);
        assert_eq!(data.check_fresh(d, true), copy);
        assert_eq!(data.copy(false), copy);
        let aliases = data.cells.escapes();
        assert_eq!(data.copy(true), copy);
        assert_eq!(data.cells.escapes(), aliases);
        data.verify_copy();
        data.prepare_banks(d);
        data.check_pair(false);
        assert_eq!(scalar_bits(data.cells.get(3 * width - 1).unwrap()), zero);
        data.check_pair(true);
        assert_eq!(scalar_bits(data.cells.get(2 * width + 1).unwrap()), zero);
        assert_eq!(
            scalar_bits(data.cells.get(3 * width - 1).unwrap()),
            zero ^ 1
        );
    }

    #[test]
    fn alias_and_independent_banks_validate_both_zero_signs_and_raw_numbers() {
        with_domain(NonZeroU64::MIN, |d| {
            check::<Wide>(d);
            check::<Packed>(d);
            check::<Mixed>(d);
        });
    }

    #[test]
    #[should_panic(expected = "numeric payload changed")]
    fn validation_rejects_an_unchanged_destination_after_bank_switch() {
        with_domain(NonZeroU64::MIN, |d| {
            let mut data = Data::<Packed>::new(d, 1, 73, 0);
            data.prepare_banks(d);
            data.transfer(0, FIELDS * 2, true);
            data.verify_banks(true);
        });
    }
}
