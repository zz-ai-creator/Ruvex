//! A borrowed list of typed binary operations for comparing operand delivery.
//! Validation inspects the entire list without touching any column. The same
//! list and callback can then be used with either literal policy. No operand
//! type is inferred, coerced or cached here.
use ruvex_kernel::identity::Error;
pub use ruvex_kernel::primitive::Binary;
use ruvex_kernel::value::{Column, Layout, Scalar};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Cell(usize),
    Literal(i8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    pub op: Binary,
    pub dst: usize,
    pub left: Source,
    pub right: Source,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Materialized,
    Direct,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invalid {
    TooLong { count: usize, limit: usize },
    ScratchOutOfBounds { scratch: usize },
    CellOutOfBounds { index: usize, cell: usize },
    ScratchAlias { index: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// Indices are zero-based. An operation error is returned unchanged inside
/// the variant. A write error means the callback already ran. Repeating it
/// could repeat observable effects.
#[derive(Debug, Eq, PartialEq)]
pub enum Failure<E> {
    Width {
        expected: usize,
        actual: usize,
    },
    ScratchRead(Error),
    ScratchOccupied,
    Read {
        index: usize,
        side: Side,
        error: Error,
    },
    Operation {
        index: usize,
        error: E,
    },
    Write {
        index: usize,
        error: Error,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct List<'a> {
    steps: &'a [Step],
    slots: usize,
    scratch: usize,
}

impl<'a> List<'a> {
    /// Slots include one reserved scratch cell in both modes. Ordinary
    /// destinations may coincide with either source or with each other.
    pub fn new(
        steps: &'a [Step],
        slots: usize,
        scratch: usize,
        max_steps: usize,
    ) -> Result<Self, Invalid> {
        if steps.len() > max_steps {
            return Err(Invalid::TooLong {
                count: steps.len(),
                limit: max_steps,
            });
        }
        if scratch >= slots {
            return Err(Invalid::ScratchOutOfBounds { scratch });
        }
        for (index, step) in steps.iter().enumerate() {
            for source in [step.left, step.right, Source::Cell(step.dst)] {
                if let Source::Cell(cell) = source {
                    if cell >= slots {
                        return Err(Invalid::CellOutOfBounds { index, cell });
                    }
                    if cell == scratch {
                        return Err(Invalid::ScratchAlias { index });
                    }
                }
            }
        }
        Ok(Self {
            steps,
            slots,
            scratch,
        })
    }

    pub fn steps(&self) -> &'a [Step] {
        self.steps
    }

    /// Resolve operands from left to right, then invoke the supplied operator
    /// exactly once before committing its result. Earlier writes survive
    /// failure. The failing destination and later steps remain untouched.
    pub fn apply<'d, L: Layout<'d>, E>(
        &self,
        column: &mut Column<'d, L>,
        mode: Mode,
        operator: impl FnMut(Binary, Scalar<'d>, Scalar<'d>) -> Result<Scalar<'d>, E>,
    ) -> Result<(), Failure<E>> {
        if column.len() != self.slots {
            return Err(Failure::Width {
                expected: self.slots,
                actual: column.len(),
            });
        }
        if !matches!(
            column.get(self.scratch).map_err(Failure::ScratchRead)?,
            Scalar::Undefined
        ) {
            return Err(Failure::ScratchOccupied);
        }
        match mode {
            Mode::Materialized => self.run::<L, E, false>(column, operator),
            Mode::Direct => self.run::<L, E, true>(column, operator),
        }
    }

    fn run<'d, L: Layout<'d>, E, const DIRECT: bool>(
        &self,
        column: &mut Column<'d, L>,
        mut operator: impl FnMut(Binary, Scalar<'d>, Scalar<'d>) -> Result<Scalar<'d>, E>,
    ) -> Result<(), Failure<E>> {
        let mode = if DIRECT {
            Mode::Direct
        } else {
            Mode::Materialized
        };
        self.steps.iter().enumerate().try_for_each(|(index, step)| {
            let mut read = |source, side| {
                resolve(column, source, mode, self.scratch).map_err(|error| Failure::Read {
                    index,
                    side,
                    error,
                })
            };
            let left = read(step.left, Side::Left)?;
            let right = read(step.right, Side::Right)?;
            let output = operator(step.op, left, right)
                .map_err(|error| Failure::Operation { index, error })?;
            column
                .set(step.dst, output)
                .map_err(|error| Failure::Write { index, error })
        })
    }
}

#[inline]
fn resolve<'d, L: Layout<'d>>(
    column: &mut Column<'d, L>,
    source: Source,
    mode: Mode,
    scratch: usize,
) -> Result<Scalar<'d>, Error> {
    match source {
        Source::Cell(slot) => column.get(slot),
        Source::Literal(n) => {
            let value = Scalar::Number(f64::from(n));
            if mode == Mode::Direct {
                return Ok(value);
            }
            column.set(scratch, value)?;
            let decoded = column.get(scratch);
            // Release before the next operand or any fallible callback.
            column.set(scratch, Scalar::Undefined)?;
            decoded
        }
    }
}
