//! VM-owned, immutable execution contracts. Only the VM decodes instructions
//! into write descriptors. A backend can suggest sites, never descriptors.
use super::*;
use alloc::vec::Vec;

#[derive(Default, Clone, Copy)]
pub struct Options {
    pub verify: bool,
    pub coalesce: bool,
    pub batch: bool,
    pub prefix: bool,
    pub exits: bool,
}
#[derive(Clone, Copy)]
struct Write {
    reg: u8,
    boolean: bool,
    literal: Option<bool>,
    superseded: usize,
}
struct Contract {
    branch: Option<Decoded>,
    pc: usize,
    inputs: Vec<(u8, usize)>,
    writes: Vec<Write>,
}
impl Contract {
    fn build(p: &Program, pc: usize, options: Options) -> Option<Self> {
        use Op::*;
        let mut inputs = Vec::new();
        let mut writes: Vec<Write> = Vec::new();
        let mut last = [None::<usize>; 256];
        let mut read = [false; 256];
        let mut branch = None;
        for i in 0..WINDOW {
            let Some(d) = p.at(pc.checked_add(i)?) else {
                break;
            };
            if options.exits && matches!(d.op, Jump | IfTrue | IfFalse) {
                branch = Some(d);
                break;
            }
            if !(eligible(d.op) || matches!(d.op, True | False | Equal | NotEqual | ToNumeric)) {
                break;
            }
            let mut valid = true;
            for r in d.register_effects()?.0 {
                let index = r as usize;
                if let Some(j) = last[index] {
                    if writes[j].boolean {
                        valid = false;
                        break;
                    }
                } else if !read[index] {
                    inputs.push((r, i));
                    read[index] = true;
                }
            }
            if !valid {
                break;
            }
            if let Some(j) = last[d.a as usize].replace(i)
                && options.coalesce
            {
                writes[j].superseded = i;
            }
            let boolean = matches!(
                d.op,
                True | False
                    | Less
                    | Greater
                    | AtMost
                    | AtLeast
                    | StrictEq
                    | StrictNe
                    | Equal
                    | NotEqual
            );
            writes.push(Write {
                reg: d.a,
                boolean,
                literal: matches!(d.op, True | False).then_some(d.op == True),
                superseded: WINDOW,
            });
        }
        (!writes.is_empty()).then_some(Self {
            pc,
            inputs,
            writes,
            branch,
        })
    }
}
pub(crate) struct Contracts {
    options: Options,
    table: Vec<Option<Contract>>,
}
impl Contracts {
    pub(super) fn metadata(&self) -> usize {
        self.table.capacity() * size_of::<Option<Contract>>()
            + self
                .table
                .iter()
                .flatten()
                .map(|c| {
                    c.inputs.capacity() * size_of::<(u8, usize)>()
                        + c.writes.capacity() * size_of::<Write>()
                })
                .sum::<usize>()
    }
    pub(super) fn new(p: &Program, backend: &dyn Accelerator) -> Option<Self> {
        let options = backend.options()?;
        let mut table = Vec::new();
        table.try_reserve_exact(256).ok()?;
        table.resize_with(256, || None);
        backend.sites(&mut |pc| {
            let cell = &mut table[pc % 256];
            if cell.is_none() && pc < p.words().len() {
                *cell = Contract::build(p, pc, options);
            }
        });
        Some(Self { options, table })
    }
}
impl Task<'_> {
    pub(super) fn commit_region(&mut self, out: &[f64]) -> Option<usize> {
        let contracts = self.contracts.as_ref()?;
        let c = contracts.table[self.pc % 256].as_ref()?;
        // Only a terminal edge is eligible. Internal edges still replay in VM.
        let mut successor = None;
        let total = out.len();
        let out = if total == c.writes.len() + 1 && c.pc == self.pc {
            let d = c.branch?;
            let taken = if d.op == Op::Jump {
                true
            } else {
                let cond = if let Some(i) = c.writes.iter().rposition(|w| w.reg == d.a) {
                    if !c.writes[i].boolean {
                        return None;
                    }
                    c.writes[i].literal.unwrap_or(out[i] != 0.)
                } else if let Some(Value::Boolean(b)) = self.frame.slots().get(d.a as usize) {
                    *b
                } else {
                    return None;
                };
                cond == (d.op == Op::IfTrue)
            };
            if taken != (out[total - 1] != 0.) {
                return None;
            }
            let end = self.pc + total;
            let target = if taken {
                end.checked_add_signed(d.displacement() as isize)?
            } else {
                end
            };
            successor = Some((end, target));
            &out[..total - 1]
        } else {
            out
        };
        let n = out.len();
        let opt = contracts.options;
        if c.pc != self.pc || n > c.writes.len() || (!opt.prefix && n != c.writes.len()) {
            return None;
        }
        let slots = self.frame.slots();
        if !opt.verify
            || !c
                .inputs
                .iter()
                .take_while(|(_, at)| *at < n)
                .all(|&(r, _)| matches!(slots.get(r as usize), Some(Value::Number(_))))
        {
            return None;
        }
        // A managed destination may have observable VM recycling effects.
        // Revert to ordered writes before changing any frame state.
        if c.writes[..n].iter().any(|w| {
            !matches!(
                slots.get(w.reg as usize),
                Some(Value::Number(_) | Value::Boolean(_) | Value::Undefined | Value::Null)
            )
        }) {
            return None;
        }
        #[cfg(debug_assertions)]
        {
            let mut shadow = slots.to_vec();
            for (i, &v) in out.iter().enumerate() {
                let d = self.program.at(self.pc + i).unwrap();
                let expected = scalar::evaluate(d, &shadow, &self.program, &self.strings)
                    .expect("proven numeric");
                debug_assert!(match expected {
                    Value::Number(x) => x.to_bits() == v.to_bits() || x.is_nan() && v.is_nan(),
                    Value::Boolean(x) => x == (v != 0.),
                    _ => false,
                });
                shadow[d.a as usize] = expected;
            }
        }
        for (w, &v) in c.writes.iter().zip(out) {
            if w.superseded >= n {
                let value = if w.boolean {
                    Value::Boolean(w.literal.unwrap_or(v != 0.))
                } else {
                    Value::Number(v)
                };
                slots[w.reg as usize] = value;
            }
            if !opt.batch {
                self.pc += 1;
            }
        }
        if opt.batch {
            self.pc += n;
        }
        self.jit_entry = None;
        if let Some((end, target)) = successor {
            self.pc = target;
            self.jit_entry = (target < end).then_some(Entry::Backedge { branch: end - 1 });
        }
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Key;
    #[derive(Default)]
    struct Sites;
    impl Accelerator for Sites {
        fn options(&self) -> Option<Options> {
            Some(Options {
                verify: true,
                batch: true,
                coalesce: true,
                prefix: true,
                exits: true,
            })
        }
        fn sites(&self, f: &mut dyn FnMut(usize)) {
            f(0);
            f(256);
        }
        fn execute(&mut self, _: &Program, _: NumericStep<'_>, _: &mut [f64; BURST]) -> usize {
            0
        }
        fn committed(&mut self, _: usize, _: usize, _: Option<Entry>) {}
        fn freeze(&mut self) {}
        fn stats(&self) -> Stats {
            Stats::default()
        }
    }
    #[test]
    fn guarded_exit_rejects_before_writing() {
        use Op::*;
        let mut words = alloc::vec![
            False.abc(0, 0, 0),
            True.abc(0, 0, 0),
            IfTrue.branch(0, 1).unwrap()
        ];
        words.resize(257, False.abc(0, 0, 0));
        words.push(Return.abc(0, 0, 0));
        let p = Program::verify(1, words, alloc::vec![]).unwrap();
        let mut t = Task::start(&p, 4096).unwrap();
        t.install_accelerator::<Sites>();
        t.freeze_accelerator();
        let original = t.frame.slots()[0];
        assert_eq!(t.commit_region(&[0., 1., 0.]), None);
        assert_eq!(t.commit_region(&[0., 0., 0.]), None);
        assert_eq!(t.pc, 0);
        assert_eq!(t.frame.slots()[0], original);
        t.frame.slots()[0] = Value::String(Key::Literal(0));
        assert_eq!(t.commit_region(&[0., 1., 1.]), None);
        assert!(matches!(t.frame.slots()[0], Value::String(_)));
        t.frame.slots()[0] = original;
        assert_eq!(t.commit_region(&[0., 1., 1.]), Some(3));
        assert_eq!(t.pc, 4);
        t.pc = 256;
        assert_eq!(t.commit_region(&[0.]), None);
        t.install_accelerator::<Sites>();
        assert!(t.contracts.is_none());
    }
}
