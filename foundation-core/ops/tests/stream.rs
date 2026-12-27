use core::num::NonZeroU64;
use ruvex_kernel::identity::{Domain, Error, with_domain};
use ruvex_kernel::value::{
    Column, Layout, Mixed, Packed,
    Scalar::{Bool, Number, Object, Undefined},
    Wide,
};
use ruvex_ops::stream::{
    Binary, Failure, Invalid, List, Mode,
    Source::{self, Cell, Literal},
    Step,
};

const MODES: [Mode; 2] = [Mode::Materialized, Mode::Direct];

fn step(op: Binary, dst: usize, left: Source, right: Source) -> Step {
    Step {
        op,
        dst,
        left,
        right,
    }
}

#[test]
fn validation_rejects_even_a_late_bad_step() {
    let good = step(Binary::Add, 1, Cell(0), Literal(4));
    assert_eq!(
        List::new(&[good, good], 3, 2, 1),
        Err(Invalid::TooLong { count: 2, limit: 1 })
    );
    assert_eq!(
        List::new(&[], 0, 0, 0),
        Err(Invalid::ScratchOutOfBounds { scratch: 0 })
    );
    for cell in [2, 3, usize::MAX] {
        for bad in [
            Step { dst: cell, ..good },
            Step {
                left: Cell(cell),
                ..good
            },
            Step {
                right: Cell(cell),
                ..good
            },
        ] {
            let expected = if cell == 2 {
                Invalid::ScratchAlias { index: 1 }
            } else {
                Invalid::CellOutOfBounds { index: 1, cell }
            };
            assert_eq!(List::new(&[good, bad], 3, 2, 2), Err(expected));
        }
    }
}

#[test]
fn wrong_width_or_occupied_scratch_cannot_start_the_list() {
    let steps = [step(Binary::Add, 0, Literal(1), Literal(2))];
    let list = List::new(&steps, 3, 2, 1).unwrap();
    with_domain(NonZeroU64::MIN, |d| {
        let mut c = Column::<Packed>::new(d, 2, 0, 1).unwrap();
        c.set(0, Bool(true)).unwrap();
        for mode in MODES {
            assert_eq!(
                list.apply(&mut c, mode, |_, _, _| panic!()),
                Err(Failure::<()>::Width {
                    expected: 3,
                    actual: 2
                })
            );
        }
        c.grow(3).unwrap();
        let payload = 0xffff_0000_0000_0800;
        c.set(2, Number(f64::from_bits(payload))).unwrap();
        for mode in MODES {
            assert_eq!(
                list.apply(&mut c, mode, |_, _, _| panic!()),
                Err(Failure::<()>::ScratchOccupied)
            );
            assert_eq!(c.get(0), Ok(Bool(true)));
            assert_eq!(c.number_at(2).unwrap().unwrap().to_bits(), payload);
            assert_eq!(c.escapes(), 1);
        }
        c.set(2, Undefined).unwrap();
        List::new(&[], 3, 2, 0)
            .unwrap()
            .apply(&mut c, Mode::Direct, |_, _, _| -> Result<_, ()> {
                panic!()
            })
            .unwrap();
        assert_eq!(c.get(0), Ok(Bool(true)));
    });
}

fn signed_literals<'d, L: Layout<'d>>(domain: &mut Domain<'d>) {
    let mut steps: Vec<_> = (i8::MIN..=i8::MAX)
        .map(|n| step(Binary::Add, 0, Cell(0), Literal(n)))
        .collect();
    steps.extend([
        step(Binary::Subtract, 1, Literal(-128), Literal(127)),
        step(Binary::Subtract, 1, Cell(0), Cell(1)),
        step(Binary::Multiply, 0, Literal(0), Cell(0)),
        step(Binary::Add, 1, Cell(1), Cell(1)),
    ]);
    let original = steps.clone();
    let list = List::new(&steps, 3, 2, steps.len()).unwrap();
    for mode in MODES {
        let mut c = Column::<L>::new(domain, 3, 1, 0).unwrap();
        c.set(0, Number(0.0)).unwrap();
        c.set_register(0, Bool(true)).unwrap();
        let mut calls = 0i32;
        list.apply(&mut c, mode, |op, left, right| {
            if calls < 256 {
                assert_eq!(right, Number(f64::from(calls - 128)));
            }
            calls += 1;
            op.checked(left, right).map(Number)
        })
        .unwrap();
        assert_eq!(calls, 260);
        assert_eq!(
            c.number_at(0).unwrap().unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert_eq!(c.get(1), Ok(Number(254.0)));
        assert_eq!(c.get(2), Ok(Undefined));
        assert_eq!(c.register(0), Ok(Bool(true)));
        assert_eq!(list.steps(), original.as_slice());
    }
}

#[test]
fn signed_literals_and_overlapping_operands_match_in_all_layouts() {
    with_domain(NonZeroU64::MIN, |d| {
        signed_literals::<Wide>(d);
        signed_literals::<Packed>(d);
        signed_literals::<Mixed>(d);
    });
}

#[test]
fn callback_controls_types_and_preserves_the_original_error() {
    #[derive(Debug, PartialEq, Eq)]
    struct Fault<'a>(&'a str);

    let steps = [
        step(Binary::Or, 0, Cell(1), Literal(-3)),
        step(Binary::Add, 1, Literal(5), Cell(0)),
        step(Binary::Left, 0, Cell(0), Literal(1)),
    ];
    let list = List::new(&steps, 3, 2, 3).unwrap();
    let message = String::from("operator stopped");
    with_domain(NonZeroU64::MIN, |d| {
        let mut objects = d.heap(1).unwrap();
        let object = Object(objects.insert(7).unwrap());
        for mode in MODES {
            let mut c = Column::<Mixed>::new(d, 3, 0, 0).unwrap();
            c.set(1, object).unwrap();
            let mut events = Vec::new();
            let result = list.apply(&mut c, mode, |op, left, right| {
                events.push((op, left, right));
                match op {
                    Binary::Or => Ok(Bool(true)),
                    Binary::Add => Err(Fault(&message)),
                    _ => panic!("unexpected operation after the failure"),
                }
            });
            assert_eq!(
                result,
                Err(Failure::Operation {
                    index: 1,
                    error: Fault(&message)
                })
            );
            assert_eq!(
                events,
                [
                    (Binary::Or, object, Number(-3.0)),
                    (Binary::Add, Number(5.0), Bool(true))
                ]
            );
            assert_eq!(c.get(0), Ok(Bool(true)));
            assert_eq!(c.get(1), Ok(object));
            assert_eq!(c.get(2), Ok(Undefined));
        }
    });
}

#[test]
fn failed_result_storage_does_not_repeat_the_callback_or_destroy_a_root() {
    let steps = [
        step(Binary::Add, 1, Literal(3), Literal(4)),
        step(Binary::Or, 2, Cell(0), Literal(0)),
        step(Binary::Xor, 0, Cell(1), Cell(2)),
    ];
    let list = List::new(&steps, 4, 3, 3).unwrap();
    with_domain(NonZeroU64::MIN, |d| {
        let payload = 0xfffa_0000_0000_0001;
        for mode in MODES {
            let mut c = Column::<Packed>::new(d, 4, 0, 1).unwrap();
            c.set(0, Number(f64::from_bits(payload))).unwrap();
            c.set(2, Bool(false)).unwrap();
            let mut calls = 0;
            let result = list.apply(&mut c, mode, |op, left, right| {
                calls += 1;
                if op == Binary::Or {
                    let Number(n) = left else {
                        panic!("expected preserved NaN")
                    };
                    assert_eq!(n.to_bits(), payload);
                    return Ok(Number(f64::from_bits(payload + 1)));
                }
                op.checked(left, right).map(Number)
            });
            assert_eq!(
                result,
                Err(Failure::Write {
                    index: 1,
                    error: Error::Limit
                })
            );
            assert_eq!(calls, 2);
            assert_eq!(c.escapes(), 1);
            assert_eq!(c.number_at(0).unwrap().unwrap().to_bits(), payload);
            assert_eq!(c.get(1), Ok(Number(7.0)));
            assert_eq!(c.get(2), Ok(Bool(false)));
            assert_eq!(c.get(3), Ok(Undefined));
        }
    });
}
