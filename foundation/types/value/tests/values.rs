use Scalar::*;
use core::num::NonZeroU64;
use ruvex_identity::{Domain, Error, SLOTS, with_domain};
use ruvex_value::{Boxed, Column, Layout, Mixed, Packed, Scalar, Wide};

fn bits(value: Scalar<'_>) -> u64 {
    let Number(number) = value else {
        panic!("expected a number, got {value:?}");
    };
    number.to_bits()
}

fn exercise<'d, L: Layout<'d>>(domain: &mut Domain<'d>, widths: (usize, usize)) {
    assert_eq!((size_of::<L::Cell>(), size_of::<L::Register>()), widths);
    let mut c = Column::<L>::new(domain, 257, 3, 3).unwrap();
    assert_eq!((c.len(), c.register_count()), (257, 3));
    assert_eq!(c.get(0), Ok(Undefined));
    assert_eq!(c.register(2), Ok(Undefined));
    assert!(c.retained_bytes() >= 257 * widths.0 + 3 * widths.1);
    for slot in 0..c.len() {
        c.set(slot, Number(slot as f64 / 4.0)).unwrap();
    }
    c.set_register(1, Number(0.5)).unwrap();
    for _ in 0..9 {
        for slot in 0..c.len() {
            c.load(0, slot).unwrap();
            c.add(0, 0, 1).unwrap();
            c.store(slot, 0).unwrap();
        }
    }
    for slot in 0..c.len() {
        assert_eq!(c.get(slot), Ok(Number(slot as f64 / 4.0 + 4.5)));
    }
    c.set_register(1, Number(-0.0)).unwrap();
    c.add(1, 1, 1).unwrap();
    c.store(1, 1).unwrap();
    assert_eq!(bits(c.get(1).unwrap()), (-0.0f64).to_bits());
    c.set_register(0, Bool(false)).unwrap();
    assert_eq!(c.add(1, 0, 1), Err(Error::Invalid));
    assert_eq!(c.add(1, 1, 0), Err(Error::Invalid));
    assert_eq!(c.add(1, 1, 3), Err(Error::Invalid));
    assert_eq!(c.load(1, 257), Err(Error::Invalid));
    assert_eq!(c.store(1, 3), Err(Error::Invalid));
    assert_eq!(c.copy(1, usize::MAX), Err(Error::Invalid));
    assert_eq!(c.copy(usize::MAX, 1), Err(Error::Invalid));
    assert_eq!(bits(c.register(1).unwrap()), (-0.0f64).to_bits());
    assert_eq!(bits(c.get(1).unwrap()), (-0.0f64).to_bits());
    assert_eq!(c.escapes(), 0);

    let empty = Column::<L>::new(domain, 0, 0, 0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.retained_bytes(), 0);
    assert_eq!(empty.get(0), Err(Error::Invalid));
    for (cells, regs, limit) in [(usize::MAX, 0, 0), (0, usize::MAX, 0), (0, 0, SLOTS + 1)] {
        assert!(matches!(
            Column::<L>::new(domain, cells, regs, limit),
            Err(Error::Limit)
        ));
    }
}

#[test]
fn all_layouts_execute_the_same_register_operations() {
    assert_eq!(size_of::<Option<Boxed>>(), 8);
    with_domain(NonZeroU64::MIN, |d| {
        exercise::<Wide>(d, (16, 16));
        exercise::<Packed>(d, (8, 8));
        exercise::<Mixed>(d, (8, 16));
    });
}

fn trace<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut objects = d.heap(1).unwrap();
    let mut strings = d.heap(1).unwrap();
    let mut symbols = d.heap(1).unwrap();
    let mut words = d.heap(1).unwrap();
    let object = objects.insert(27).unwrap();
    let string = strings.insert("sample").unwrap();
    let symbol = symbols.insert(()).unwrap();
    let integer = words.insert([97u32]).unwrap();
    let references = [
        Object(object),
        String(string),
        Symbol(symbol),
        BigInt {
            words: integer,
            negative: true,
        },
        BigInt {
            words: integer,
            negative: false,
        },
    ];
    let mut c = Column::<L>::new(d, 13, 2, 8).unwrap();
    for (slot, value) in references.into_iter().enumerate() {
        c.set(slot, value).unwrap();
    }
    // Include a would-be valid object key in every reserved numeric prefix.
    for (i, tag) in (0xfff9u64..=0xffff).enumerate() {
        let raw = (tag << 48) | (1 << 36) | (1 << 20);
        c.set(i + 5, Number(f64::from_bits(raw))).unwrap();
    }
    c.set(12, Bool(false)).unwrap();
    c.load(0, 0).unwrap();
    c.load(1, 7).unwrap();
    let mut roots = Vec::new();
    assert_eq!(
        c.trace_typed(&objects, &strings, &symbols, &words, |v| roots.push(v)),
        Ok(6)
    );
    assert_eq!(&roots[..5], &references);
    assert_eq!(roots[5], Object(object));
    assert_eq!(
        c.trace_typed(&strings, &objects, &symbols, &words, |_| panic!()),
        Err(Error::Invalid)
    );
    c.set(0, String(object)).unwrap();
    assert_eq!(
        c.trace_typed(&objects, &strings, &symbols, &words, |_| panic!()),
        Err(Error::Invalid)
    );
    for slot in 0..5 {
        c.set(slot, Null).unwrap();
    }
    c.store(0, 0).unwrap();
    assert_eq!(
        c.trace(&objects, |key, value| {
            assert_eq!(key, object);
            assert_eq!(*value, 27);
        }),
        Ok(2)
    );
    assert_eq!(c.trace(&strings, |_, _| panic!()), Err(Error::Invalid));
    objects.remove(object).unwrap();
    let replacement = objects.insert(42).unwrap();
    assert_ne!(object, replacement);
    assert_eq!(c.trace(&objects, |_, _| panic!()), Err(Error::Invalid));
    c.set(0, Undefined).unwrap();
    assert_eq!(c.trace(&objects, |_, _| panic!()), Err(Error::Invalid));
    c.set_register(0, Undefined).unwrap();
    assert_eq!(c.trace(&objects, |_, _| panic!()), Ok(0));
}

#[test]
fn scans_validate_owner_generation_and_reference_family_including_registers() {
    with_domain(NonZeroU64::MIN, |domain| {
        trace::<Wide>(domain);
        trace::<Packed>(domain);
        trace::<Mixed>(domain);
    });
}

const FIRST: u64 = 0xfffa_0000_0000_0042;
const SECOND: u64 = 0xffff_ffff_ffff_ffff;

#[test]
fn repeated_packed_transfers_share_and_release_roots() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut c = Column::<Packed>::new(d, 3, 1, 1).unwrap();
        c.set(0, Number(f64::from_bits(FIRST))).unwrap();
        let retained = c.retained_bytes();
        for _ in 0..4096 {
            c.copy(0, 0).unwrap();
            c.copy(1, 0).unwrap();
            c.load(0, 1).unwrap();
            c.store(2, 0).unwrap();
            assert_eq!(c.escapes(), 1);
        }
        assert_eq!(c.retained_bytes(), retained);
        let replacement = Number(f64::from_bits(SECOND));
        assert_eq!(c.set(1, replacement), Err(Error::Limit));
        assert_eq!(c.set_register(0, replacement), Err(Error::Limit));
        for slot in 0..3 {
            assert_eq!(bits(c.get(slot).unwrap()), FIRST);
            c.set(slot, Null).unwrap();
        }
        assert_eq!(c.escapes(), 1);
        assert_eq!(bits(c.register(0).unwrap()), FIRST);
        c.set_register(0, replacement).unwrap();
        assert_eq!(bits(c.register(0).unwrap()), SECOND);
        c.set_register(0, Undefined).unwrap();
        assert_eq!(c.escapes(), 0);
        assert_eq!(c.retained_bytes(), retained);
    });
}

#[test]
fn mixed_loads_are_independent_of_the_packed_source() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut c = Column::<Mixed>::new(d, 2, 1, 1).unwrap();
        c.set(0, Number(f64::from_bits(FIRST))).unwrap();
        c.load(0, 0).unwrap();
        c.set(0, Number(f64::from_bits(SECOND))).unwrap();
        assert_eq!(c.store(1, 0), Err(Error::Limit));
        assert_eq!(c.get(1), Ok(Undefined));
        assert_eq!(bits(c.get(0).unwrap()), SECOND);
        assert_eq!(bits(c.register(0).unwrap()), FIRST);
        c.set(0, Null).unwrap();
        assert_eq!(c.escapes(), 0);
        c.store(1, 0).unwrap();
        assert_eq!(bits(c.get(1).unwrap()), FIRST);
        c.set(1, Null).unwrap();
        assert_eq!(c.escapes(), 0);
    });
}

#[test]
fn packed_bounds_do_not_apply_to_decoded_values() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut wide = Column::<Wide>::new(d, 1, 1, 0).unwrap();
        let mut packed = Column::<Packed>::new(d, 1, 1, 0).unwrap();
        let mut mixed = Column::<Mixed>::new(d, 1, 1, 0).unwrap();
        let n = Number(f64::from_bits(FIRST));
        wide.set(0, n).unwrap();
        wide.load(0, 0).unwrap();
        assert_eq!(bits(wide.register(0).unwrap()), FIRST);
        assert_eq!(wide.escapes(), 0);
        assert_eq!(packed.set(0, n), Err(Error::Limit));
        assert_eq!(packed.set_register(0, n), Err(Error::Limit));
        mixed.set_register(0, n).unwrap();
        assert_eq!(mixed.store(0, 0), Err(Error::Limit));
        assert_eq!(bits(mixed.register(0).unwrap()), FIRST);
        assert_eq!(mixed.get(0), Ok(Undefined));
    });
}

#[test]
fn exhausted_generations_keep_the_old_payload_or_move_to_another_row() {
    with_domain(NonZeroU64::MIN, |d| {
        for capacity in [1, 2] {
            let mut c = Column::<Packed>::new(d, 1, 0, capacity).unwrap();
            for i in 1..=u16::MAX {
                c.set(0, Number(f64::from_bits(FIRST + u64::from(i))))
                    .unwrap();
            }
            let result = c.set(0, Number(f64::from_bits(SECOND)));
            if capacity == 1 {
                assert_eq!(result, Err(Error::Limit));
                assert_eq!(bits(c.get(0).unwrap()), FIRST + u64::from(u16::MAX));
            } else {
                result.unwrap();
                assert_eq!(bits(c.get(0).unwrap()), SECOND);
            }
            assert_eq!(c.escapes(), 1);
            c.set(0, Null).unwrap();
            assert_eq!(c.escapes(), 0);
        }
    });
}

fn replay<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut c = Column::<L>::new(d, 24, 4, 28).unwrap();
    let mut memory = [0u64; 24];
    let mut regs = [0u64; 4];
    for i in 0..memory.len() {
        c.set(i, Number(0.0)).unwrap();
    }
    for i in 0..regs.len() {
        c.set_register(i, Number(0.0)).unwrap();
    }
    let mut state = 17u64;
    for _ in 0..12000 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a = (state >> 16) as usize % memory.len();
        let b = (state >> 32) as usize % memory.len();
        let r = (state >> 48) as usize % regs.len();
        let raw = if state & 1 == 0 { state } else { state | FIRST };
        match (state >> 1) % 5 {
            0 => {
                c.set(a, Number(f64::from_bits(raw))).unwrap();
                memory[a] = raw;
            }
            1 => {
                c.set_register(r, Number(f64::from_bits(raw))).unwrap();
                regs[r] = raw;
            }
            2 => {
                c.copy(a, b).unwrap();
                memory[a] = memory[b];
            }
            3 => {
                c.load(r, b).unwrap();
                regs[r] = memory[b];
            }
            _ => {
                c.store(a, r).unwrap();
                memory[a] = regs[r];
            }
        }
        assert_eq!(bits(c.get(a).unwrap()), memory[a]);
        assert_eq!(bits(c.get(b).unwrap()), memory[b]);
        assert_eq!(bits(c.register(r).unwrap()), regs[r]);
    }
    for (i, raw) in memory.into_iter().enumerate() {
        assert_eq!(bits(c.get(i).unwrap()), raw);
        c.set(i, Null).unwrap();
    }
    for (i, raw) in regs.into_iter().enumerate() {
        assert_eq!(bits(c.register(i).unwrap()), raw);
        c.set_register(i, Null).unwrap();
    }
    assert_eq!(c.escapes(), 0);
}

#[test]
fn overlapping_transfers_match_a_raw_bit_model() {
    with_domain(NonZeroU64::MIN, |d| {
        replay::<Wide>(d);
        replay::<Packed>(d);
        replay::<Mixed>(d);
    });
}

fn grow<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut v = Column::<L>::new(d, 2, 1, 1).unwrap();
    let mut heap = d.heap(1).unwrap();
    let id = heap.insert(7u8).unwrap();
    let raw = 0xfffa12345678ffff;
    v.set(0, Number(f64::from_bits(raw))).unwrap();
    v.set(1, Object(id)).unwrap();
    v.load(0, 1).unwrap();
    v.grow(4096).unwrap();
    v.grow(0).unwrap();
    assert_eq!(v.len(), 4096);
    assert_eq!(v.swap(0, 4096), Err(Error::Invalid));
    v.swap(0, 4095).unwrap();
    assert_eq!(v.grow(usize::MAX), Err(Error::Limit));
    assert_eq!(bits(v.get(4095).unwrap()), raw);
    assert_eq!(v.get(0), Ok(Undefined));
    assert_eq!(v.visit_roots(|v| assert_eq!(v, Object(id))), Ok(2));
    heap.retain(|_, _| false);
    assert_eq!(v.trace(&heap, |_, _| unreachable!()), Err(Error::Invalid));
}
#[test]
fn growth_preserves_all_roots() {
    with_domain(NonZeroU64::MIN, |domain| {
        grow::<Wide>(domain);
        grow::<Packed>(domain);
        grow::<Mixed>(domain);
    });
}

fn projection<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
    let mut c = Column::<L>::new(d, 1, 0, 16).unwrap();
    let mut h = d.heap(1).unwrap();
    let k = h.insert(100u8).unwrap();
    let values = [
        Undefined,
        Null,
        Bool(false),
        Bool(true),
        Number(0.0),
        Number(-0.0),
        Number(f64::INFINITY),
        Object(k),
        String(k),
        Symbol(k),
        BigInt {
            negative: true,
            words: k,
        },
        BigInt {
            negative: false,
            words: k,
        },
    ];
    for x in values
        .into_iter()
        .chain((0..=u16::MAX).map(|h| Number(f64::from_bits(((h as u64) << 48) | 0x13579))))
    {
        c.set(0, x).unwrap();
        assert_eq!(
            c.number_at(0).unwrap().map(f64::to_bits),
            ruvex_value::numeric::number(x).map(f64::to_bits)
        );
        assert_eq!(c.nullish_at(0).unwrap(), ruvex_value::numeric::nullish(x));
        assert_eq!(
            c.trace(&h, |key, v| {
                assert_eq!(*v, 100);
                assert_eq!(key, k);
            })
            .unwrap(),
            usize::from(x.reference().is_some())
        );
    }
    assert_eq!(c.number_at(1), Err(Error::Invalid));
    assert_eq!(c.nullish_at(1), Err(Error::Invalid));
}
#[test]
fn projections_preserve_all_input_kinds() {
    with_domain(NonZeroU64::MIN, |d| {
        projection::<Wide>(d);
        projection::<Packed>(d);
        projection::<Mixed>(d);
    });
}

#[test]
fn empty_escape_table_can_be_rekeyed_without_rebuilding_the_column() {
    with_domain(NonZeroU64::MIN, |d| {
        let mut c = Column::<Packed>::new(d, 3, 0, 2).unwrap();
        let base = 0xffff_0000_0000_0000;
        let payload = |i| Number(f64::from_bits(base + i));
        let initial = d.remaining_owners();
        assert_eq!(c.reclaim_escapes(d), Ok(0));
        c.set(1, payload(5)).unwrap();
        c.set(2, Number(-0.0)).unwrap();
        for i in 0..65535 {
            c.set(0, payload(i)).unwrap();
        }
        c.set(0, Null).unwrap();
        assert_eq!(c.set(0, payload(7)), Err(Error::Limit));
        assert_eq!(c.reclaim_escapes(d), Err(Error::Invalid));
        assert_eq!(bits(c.get(1).unwrap()), base + 5);
        assert_eq!(d.remaining_owners(), initial);
        c.set(1, Null).unwrap();
        assert_eq!(c.reclaim_escapes(d), Ok(1));
        assert_eq!(d.remaining_owners(), initial - 1);
        c.set(0, payload(7)).unwrap();
        assert_eq!(bits(c.get(0).unwrap()), base + 7);
        assert_eq!(bits(c.get(2).unwrap()), (-0.0f64).to_bits());
    })
}

#[test]
fn ordered_numbers_validate_ranges_and_escape_state() {
    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut c = Column::<L>::new(d, 6, 1, 2).unwrap();
        for (i, x) in [
            Null,
            Number(1e100),
            Bool(true),
            Number(-1e100),
            Number(3.),
            Undefined,
        ]
        .into_iter()
        .enumerate()
        {
            c.set(i, x).unwrap();
        }
        let packed = core::mem::size_of::<L::Cell>() == 8;
        assert_eq!(c.direct_numbers().is_some(), packed);
        if let Some(read) = c.direct_numbers() {
            for i in 0..6 {
                assert_eq!(
                    read(i).unwrap().map(f64::to_bits),
                    c.number_at(i).unwrap().map(f64::to_bits)
                );
            }
            assert_eq!(read(6), Err(Error::Invalid));
        }
        assert_eq!(c.sum_numbers(0..6, 0.), Ok(3.));
        assert_eq!(
            c.sum_numbers(0..1, -0.).unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert_eq!(c.sum_numbers(6..6, 4.), Ok(4.));
        assert_eq!(c.sum_numbers(0..7, 0.), Err(Error::Invalid));
        let nan = f64::from_bits(0xfffa000000000001);
        c.set(5, Number(nan)).unwrap();
        assert!(c.direct_numbers().is_none());
        assert!(c.sum_numbers(0..6, 0.).unwrap().is_nan());
        assert_eq!(c.sum_numbers(0..5, 0.), Ok(3.));
        assert_eq!(bits(c.get(5).unwrap()), nan.to_bits());
        c.set(5, Number(1.)).unwrap();
        assert_eq!(c.direct_numbers().is_some(), packed);
        assert_eq!(c.sum_numbers(0..6, 0.), Ok(4.));
    }
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Packed>(d);
        check::<Mixed>(d);
    });
}

#[test]
fn ordered_numbers_match_each_step_across_block_boundaries() {
    fn verify<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut c = Column::<L>::new(d, 132, 0, 2).unwrap();
        for density in [0, 1, 3, 4, 7, 8] {
            let mut state = 783673u32;
            for i in 0..132 {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let item = if (state >> 29) < density {
                    Number([1e100, 1., -1e100, -0., -3.][i % 5])
                } else {
                    Bool(i % 2 == 0)
                };
                c.set(i, item).unwrap();
            }
            for escaped in [false, true] {
                if escaped {
                    c.set(131, Number(f64::from_bits(0xfffe000000000001)))
                        .unwrap();
                }
                for start in [0, 1, 3] {
                    let mut expected = -0.0f64;
                    for end in start..=131 {
                        assert_eq!(
                            c.sum_numbers(start..end, -0.).unwrap().to_bits(),
                            expected.to_bits()
                        );
                        if let Some(x) = c.number_at(end).unwrap() {
                            expected += x;
                        }
                    }
                }
            }
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        verify::<Wide>(d);
        verify::<Packed>(d);
        verify::<Mixed>(d);
    });
}

#[test]
fn count_nullish_matches_point_reads_including_escaped_nan() {
    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut c = Column::<L>::new(d, 131, 0, 2).unwrap();
        for i in 0..131 {
            c.set(
                i,
                match i % 5 {
                    0 => Null,
                    1 => Undefined,
                    2 => Bool(false),
                    _ => Number(-0.0),
                },
            )
            .unwrap();
        }
        c.set(16, Number(f64::from_bits(0xfffa000000000001)))
            .unwrap();
        for start in 0..=131 {
            let mut n = 0;
            for end in start..=131 {
                assert_eq!(c.count_nullish(start..end), Ok(n));
                if end < 131 {
                    n += usize::from(c.nullish_at(end).unwrap());
                }
            }
        }
        assert_eq!(c.count_nullish(0..132), Err(Error::Invalid));
        assert_eq!(c.count_nullish(131..usize::MAX), Err(Error::Invalid));
    }
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Mixed>(d);
        check::<Packed>(d);
    });
}

#[test]
fn column_ranges_preserve_bits_and_release_overlapping_roots() {
    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut c = Column::<L>::new(d, 7, 1, 2).unwrap();
        for raw in [0, 0xffff_0000_0000_0012u64] {
            for start in 0..=7 {
                for end in start..=7 {
                    for dst in 0..=7 - (end - start) {
                        let mut expected = [1, raw, 3, (-0.0f64).to_bits(), raw + 1, 6, 7];
                        for (i, b) in expected.iter().enumerate() {
                            c.set(i, Number(f64::from_bits(*b))).unwrap();
                        }
                        expected.copy_within(start..end, dst);
                        c.copy_within(start..end, dst).unwrap();
                        for (range, to) in [
                            (end..start, 8),
                            (0..8, 0),
                            (2..5, 5),
                            (0..0, usize::MAX),
                            (0..usize::MAX, 0),
                        ] {
                            assert_eq!(c.copy_within(range, to), Err(Error::Invalid));
                        }
                        for (i, b) in expected.iter().enumerate() {
                            assert_eq!(bits(c.get(i).unwrap()), *b);
                            c.set(i, Undefined).unwrap();
                        }
                        assert_eq!(c.escapes(), 0);
                    }
                }
            }
        }
    }
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Packed>(d);
        check::<Mixed>(d);
    });
}

#[test]
fn escaped_sums_cover_first_and_last_slots_of_adjacent_blocks() {
    fn check<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut c = Column::<L>::new(d, 97, 0, 1).unwrap();
        let raw = 0xfffe_0000_0000_0137;
        for i in [0, 1, 30, 31, 32, 33, 63, 64, 95, 96] {
            c.set(i, Number(f64::from_bits(raw))).unwrap();
            for start in [0, 1] {
                for end in [31, 32, 33, 63, 64, 65, 96, 97] {
                    let got = c.sum_numbers(start..end, -0.0).unwrap();
                    if (start..end).contains(&i) {
                        assert!(got.is_nan());
                    } else {
                        assert_eq!(got.to_bits(), (-0.0f64).to_bits());
                    }
                }
            }
            assert_eq!(c.number_at(i).unwrap().unwrap().to_bits(), raw);
            c.set(i, Bool(false)).unwrap();
        }
        let signaling = f64::from_bits(0x7ff0_0000_0000_0123);
        assert_eq!(
            c.sum_numbers(0..97, signaling).unwrap().to_bits(),
            signaling.to_bits()
        );
    }
    with_domain(NonZeroU64::MIN, |d| {
        check::<Wide>(d);
        check::<Packed>(d);
        check::<Mixed>(d);
    });
}

#[test]
fn packed_decoding_preserves_every_high_word_and_singleton_boundary() {
    with_domain(NonZeroU64::MIN, |domain| {
        let mut values = Column::<Packed>::new(domain, 1, 0, 1).unwrap();
        for tag in 0..=u16::MAX {
            for low in [0, 1, 2, 3, 4, 0x100, (1u64 << 48) - 1] {
                let raw = (u64::from(tag) << 48) | low;
                values.set(0, Number(f64::from_bits(raw))).unwrap();
                let slot = values.get_ref(0).unwrap();
                assert_eq!(bits(slot.value().unwrap()), raw);
                assert_eq!(slot.number().unwrap().unwrap().to_bits(), raw);
                assert!(!slot.nullish());
            }
        }
        for item in [Undefined, Null, Bool(false), Bool(true)] {
            values.set(0, item).unwrap();
            assert_eq!(values.get(0), Ok(item));
            assert_eq!(values.get_ref(0).unwrap().number(), Ok(None));
        }
    });
}
