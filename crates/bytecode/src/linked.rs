//! Linked words use task-wide operand indices. Only local programs can be
//! serialized or installed again. Metadata reads use unit-local indices.
use super::{Decoded, Function, LiveIn, Op, Program};

/// An owned, task-local image. Deliberately does not expose a standalone
/// Program for serialization, verification or a second relocation.
#[derive(Debug)]
pub struct LinkedProgram(Program);
#[derive(Clone, Copy)]
/// Read-only access shared by the borrowed root and installed images.
/// Instruction addresses are local to this view. Pool indices in the
/// instruction stream address the task, while metadata indices stay local.
pub struct View<'a>(&'a Program);

#[derive(Clone, Copy)]
/// Starting indices assigned to an installed unit by the task.
pub struct Offsets {
    pub number: usize,
    pub text: usize,
    pub integer: usize,
    pub function: usize,
}

impl Program {
    pub fn view(&self) -> View<'_> {
        View(self)
    }

    /// Consume the verified allocation. Failure drops the private partial
    /// image before any relocated index becomes observable.
    pub fn link(mut self, base: Offsets) -> Option<LinkedProgram> {
        use Op::*;
        for word in &mut self.words {
            let mut d = Decoded::decode(*word)?;
            let offset = match d.op {
                Constant => base.number,
                BigInt => base.integer,
                Closure | NamedClosure | GetterClosure | SetterClosure => base.function,
                EvalScope | TextModule | BytesModule | RegisterModule | DeclareName | InitName
                | Text | RegExpLiteral | TemplateObject | LoadGlobal | StoreGlobal
                | StrictStoreGlobal | ProbeGlobal | MissingGlobal | LoadName | DeleteName
                | ScopedLoad | ScopedStore | ScopedDelete | ScopedResolve | ScopedPut
                | ProbeScope | ShadowsScope | CaptureLoose | ResolveLoose | MissingName
                | ProbeName | StoreName | PutLoose | StoreLoose => base.text,
                _ => continue,
            };
            [d.b, d.c] = d
                .bc()
                .checked_add(u16::try_from(offset).ok()?)?
                .to_le_bytes();

            *word = d.op.abc(d.a, d.b, d.c);
        }
        Some(LinkedProgram(self))
    }
}

impl LinkedProgram {
    pub fn view(&self) -> View<'_> {
        View(&self.0)
    }
}

impl<'a> View<'a> {
    #[inline]
    pub fn words(self) -> &'a [u32] {
        self.0.words()
    }
    #[inline]
    pub fn functions(self) -> &'a [Function] {
        self.0.functions()
    }
    #[inline]
    pub fn entry(self) -> Function {
        self.0.entry()
    }
    #[inline]
    pub fn numbers(self) -> &'a [f64] {
        self.0.numbers()
    }
    #[inline]
    pub fn strings(self) -> &'a [alloc::vec::Vec<u16>] {
        self.0.strings()
    }
    #[inline]
    pub fn integers(self) -> &'a [alloc::vec::Vec<u32>] {
        self.0.integers()
    }
    #[inline]
    pub fn at(self, i: usize) -> Option<Decoded> {
        self.0.at(i)
    }
    #[inline]
    pub fn handler(self, i: usize) -> Option<(usize, u8)> {
        self.0.handler(i)
    }
    #[inline]
    pub fn tail_call(self, i: usize) -> bool {
        self.0.tail_call(i)
    }
    #[inline]
    pub fn live_in(self, i: usize) -> Option<LiveIn<'a>> {
        self.0.live_in(i)
    }
    #[inline]
    pub fn function_units(self, i: u16) -> Option<impl Iterator<Item = u16> + Clone + 'a> {
        self.0.function_units(i)
    }
    #[inline]
    pub fn function_source(self, i: u16) -> Option<&'a str> {
        self.0.function_source(i)
    }
    #[inline]
    pub fn text(self, i: u16) -> Option<&'a [u16]> {
        self.0.text(i)
    }
    #[inline]
    pub fn integer(self, i: u16) -> Option<&'a [u32]> {
        self.0.integer(i)
    }
    #[inline]
    pub fn constant(self, i: u16) -> Option<f64> {
        self.0.constant(i)
    }
    #[inline]
    pub fn observes_arguments(self, i: u16) -> bool {
        self.0.observes_arguments(i)
    }
    #[inline]
    pub fn direct_result(self, i: u16) -> bool {
        self.0.direct_result(i)
    }
    #[inline]
    pub fn has_nonterminal_write(self, i: u16) -> bool {
        self.0.has_nonterminal_write(i)
    }
    #[inline]
    pub fn writes_cell(self, i: u16) -> bool {
        self.0.writes_cell(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn unit() -> Program {
        Program::verify_pools(
            2,
            vec![
                Op::Text.indexed(1, 0),
                Op::BigInt.indexed(0, 0),
                Op::Constant.indexed(1, 1),
                Op::Return.abc(1, 0, 0),
            ],
            vec![3., -0.],
            vec![vec![0xd800]],
            vec![vec![5]],
        )
        .unwrap()
    }

    #[test]
    fn relocation_reuses_words_and_preserves_local_pools() {
        let program = unit();
        let original = program.words().as_ptr();
        let linked = program
            .link(Offsets {
                text: 7,
                integer: 3,
                number: 65534,
                function: 0,
            })
            .unwrap();
        let view = linked.view();
        assert_eq!(view.words().as_ptr(), original);
        assert_eq!(
            view.words(),
            &[
                Op::Text.indexed(1, 7),
                Op::BigInt.indexed(0, 3),
                Op::Constant.indexed(1, 65535),
                Op::Return.abc(1, 0, 0)
            ]
        );
        assert_eq!(view.text(0).unwrap(), &[0xd800]);
        assert_eq!(view.integer(0).unwrap(), &[5]);
        assert_eq!(view.constant(1).unwrap().to_bits(), (-0.0f64).to_bits());
        assert_eq!(size_of::<LinkedProgram>(), size_of::<Program>());
    }

    #[test]
    fn invalid_offsets_never_publish_a_partially_linked_unit() {
        let base = Offsets {
            text: 0,
            integer: 0,
            number: 0,
            function: 0,
        };
        for offsets in [
            Offsets {
                number: 65535,
                ..base
            },
            Offsets {
                integer: 65536,
                ..base
            },
            Offsets {
                text: usize::MAX,
                ..base
            },
        ] {
            assert!(unit().link(offsets).is_none());
        }
    }
}
