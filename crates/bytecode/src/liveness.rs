//! Backward liveness for verified instructions. A compact bitset at every
//! instruction boundary also covers arbitrary fuel pauses and backedges.
use crate::{Decoded, Fault, Invalid, Op, Program};
use alloc::vec::Vec;

const NONE: u32 = u32::MAX;
const ALLOC: Invalid = Invalid {
    pc: 0,
    fault: Fault::Allocation,
};
const MAX_VISITS: usize = 4_000_000;

impl Decoded {
    /// Static reads and normal write for a compiler pass prior to verification.
    /// Invalid windows cannot wrap the register index during enumeration.
    #[inline]
    pub fn register_effects(self) -> Option<(impl Iterator<Item = u8>, Option<u8>)> {
        let count = match self.op {
            Op::Call | Op::EvalCall | Op::StrictEvalCall | Op::Construct | Op::SuperCall => {
                u16::from(self.c) + 2
            }
            Op::CallList
            | Op::EvalList
            | Op::StrictEvalList
            | Op::ConstructList
            | Op::SuperList
            | Op::GetSuper => 2,
            Op::SetSuper | Op::StrictSetSuper if self.a == u8::MAX => return None,
            _ => 0,
        };
        if u16::from(self.b) + count > crate::MAX_SLOTS {
            return None;
        }
        Some(self.use_def())
    }
    #[inline]
    pub(crate) fn use_def(self) -> (impl Iterator<Item = u8>, Option<u8>) {
        use Op::*;
        let write = Some(self.a);
        let mut range = 0u16..0;
        let (inputs, dest) = match self.op {
            Call | EvalCall | StrictEvalCall | Construct | SuperCall => {
                range = u16::from(self.b)..u16::from(self.b) + 2 + u16::from(self.c);
                ([None; 3], write)
            }
            ModuleAwait | Yield | YieldResult | HomePrototype => {
                ([Some(self.a), None, None], write)
            }
            SetSuper | StrictSetSuper => {
                range = u16::from(self.a)..u16::from(self.a) + 2;
                ([Some(self.b), Some(self.c), None], None)
            }
            CallList | EvalList | StrictEvalList | ConstructList | SuperList | GetSuper => {
                ([Some(self.b), Some(self.b + 1), Some(self.c)], write)
            }
            GeneratorStart => ([Some(0), None, None], None),
            ResumeKind => ([None; 3], write),
            Arguments => ([Some(0), None, None], write),
            NamedClosure | GetterClosure | SetterClosure => ([Some(self.a), None, None], write),
            BindImport | BindExport => ([Some(self.a), Some(self.b), None], None),
            RegisterModule | SealNamespace | BindThis | CheckHeritage | Elide | MapArgument
            | InitCell | StoreCell | StoreGlobal | StrictStoreGlobal | InitName | StoreName
            | ScopedStore | StoreLoose => ([Some(self.a), None, None], None),
            ProbeScope => ([self.a.checked_add(1), None, None], write),
            ScopedPut | PutLoose => ([Some(self.a), self.a.checked_add(1), None], None),
            Constant | Text | RegExpLiteral | TemplateObject | BigInt | Empty | Null | True
            | False | NewObject | NewArray | PrivateName | NewTarget | SuperBase | Rest
            | Closure | LoadCell | Receiver | IteratorKey | UnscopablesKey | AsyncIteratorKey
            | TextModule | BytesModule | NewNamespace | ImportMeta | RegisterResource
            | ModuleJoin | ImportFunction | SyncContinuation | LoadGlobal | ProbeGlobal
            | MissingGlobal | LoadName | DeleteName | ScopedLoad | ScopedDelete | ScopedResolve
            | ShadowsScope | CaptureLoose | ResolveLoose | MissingName | ProbeName => {
                ([None; 3], write)
            }
            BoxScope | ObjectFlag | IsNullish | Copy | Negate | Positive | Not | TypeOf
            | BitNot | ToKey | ToText | ToNumeric | Increment | Decrement | Enumerate | NextKey
            | ArrayPrefix | GetIndex | GetLiteral => ([Some(self.b), None, None], write),
            Plus | Minus | Times | Power | Quotient | Rem | Less | Greater | AtMost | AtLeast
            | StrictEq | StrictNe | Equal | NotEqual | BitAnd | BitOr | BitXor | ShiftLeft
            | ShiftRight | LogicalRight | Get | Has | ReferenceKey | InstanceOf | Delete
            | StrictDelete | PrivateGet | PrivateHas => ([Some(self.b), Some(self.c), None], write),
            PrivateField | PrivateMethod | PrivateGetter | PrivateSetter | PrivateSet | Inherit
            | ClassMethod | ClassGetter | ClassSetter | Getter | Setter | Define | Set
            | StrictSet | SpreadExcept => ([Some(self.a), Some(self.b), Some(self.c)], None),
            SetPrototype | Spread | Append | Extend => ([Some(self.a), Some(self.b), None], None),
            OpenVars | EvalScope | BeginModule | PublishModule | BeginScript | DeclareName
            | FreshCells | NextCells | Guard | Jump | Raise => ([None; 3], None),
            Throw | IfTrue | IfFalse | Return | RequireObject => ([Some(self.a), None, None], None),
        };
        (
            inputs.into_iter().flatten().chain(range.map(|x| x as u8)),
            dest,
        )
    }
    fn branch_to(self, pc: usize) -> usize {
        (pc as i64 + 1 + i64::from(self.displacement())) as usize
    }
    pub(super) fn falls_through(self) -> bool {
        !matches!(self.op, Op::Jump | Op::Return | Op::Throw | Op::Raise)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LiveIn<'a>(&'a [u8]);
impl LiveIn<'_> {
    pub fn contains(&self, index: usize) -> bool {
        self.0
            .get(index / 8)
            .is_some_and(|b| b & (1 << (index % 8)) != 0)
    }
}

#[derive(Clone, Copy)]
struct Reverse {
    first: u32,
    next: u32,
    queued: bool,
}

impl Program {
    pub fn live_in(&self, pc: usize) -> Option<LiveIn<'_>> {
        if pc >= self.words.len() {
            return None;
        }
        let w = self.slots().div_ceil(8);
        Some(LiveIn(&self.live[pc * w..(pc + 1) * w]))
    }
    pub fn map_bytes(&self) -> usize {
        self.live.len()
    }
    fn update_live(&mut self, pc: usize, width: usize) -> bool {
        let ins = self.at(pc).expect("validated");
        let mut scratch = [0u8; 32];
        let before = &mut scratch[..width];
        if ins.falls_through() {
            before.copy_from_slice(self.live_in(pc + 1).expect("validated").0);
        }
        if matches!(ins.op, Op::Jump | Op::IfFalse | Op::IfTrue) {
            let target = self.live_in(ins.branch_to(pc)).expect("validated");
            for (a, b) in before.iter_mut().zip(target.0) {
                *a |= *b
            }
        }
        let (reads, write) = ins.use_def();
        // Kill the new value before generating uses (e.g. r0 = r0 + r1).
        if let Some(r) = write {
            before[(r / 8) as usize] &= !(1 << (r % 8));
        }
        for r in reads {
            before[(r / 8) as usize] |= 1 << (r % 8);
        }
        // An abrupt completion commits no normal destination. Only the
        // value delivered to the handler replaces a pre-instruction slot.
        if let Some((target, r)) = self.handler(pc) {
            for (i, (a, b)) in before
                .iter_mut()
                .zip(self.live_in(target).expect("handler").0)
                .enumerate()
            {
                *a |= if i == usize::from(r / 8) {
                    *b & !(1 << (r % 8))
                } else {
                    *b
                };
            }
        }
        let old = &mut self.live[pc * width..(pc + 1) * width];
        if old == before {
            return false;
        }
        old.copy_from_slice(before);
        true
    }
    pub(crate) fn analyze(&mut self, forward: bool) -> Result<(), Invalid> {
        let n = self.words.len();
        let width = self.slots().div_ceil(8);
        let bytes = n.checked_mul(width).ok_or(ALLOC)?;
        self.live.try_reserve_exact(bytes).map_err(|_| ALLOC)?;
        self.live.resize(bytes, 0);
        // Guard targets always follow the protected words. With no
        // backedges, reverse PC order already visits every successor first.
        if forward {
            for pc in (0..n).rev() {
                self.update_live(pc, width);
            }
            return Ok(());
        }
        let mut reverse = Vec::new();
        let mut exceptional = Vec::new();
        if !self.guards.is_empty() {
            exceptional.try_reserve_exact(n).map_err(|_| ALLOC)?;
            exceptional.resize(n, (NONE, NONE));
        }
        let mut queue = Vec::new();
        reverse.try_reserve_exact(n).map_err(|_| ALLOC)?;
        queue.try_reserve_exact(n).map_err(|_| ALLOC)?;
        reverse.resize(
            n,
            Reverse {
                first: NONE,
                next: NONE,
                queued: true,
            },
        );
        for pc in 0..n {
            let ins = self.at(pc).expect("validated");
            queue.push(pc as u32);
            if let Some((target, _)) = self.handler(pc) {
                exceptional[pc].1 = exceptional[target].0;
                exceptional[target].0 = pc as u32;
            }
            if matches!(ins.op, Op::Jump | Op::IfFalse | Op::IfTrue) {
                let dest = ins.branch_to(pc);
                reverse[pc].next = reverse[dest].first;
                reverse[dest].first = pc as u32;
            }
        }
        let mut visits = 0usize;
        while let Some(i) = queue.pop() {
            visits += 1;
            let pc = i as usize;
            if visits > MAX_VISITS {
                return Err(Invalid {
                    pc,
                    fault: Fault::Work,
                });
            }
            reverse[pc].queued = false;
            if !self.update_live(pc, width) {
                continue;
            }
            let mut enqueue = |pred: usize, state: &mut Reverse| {
                if !state.queued {
                    queue.push(pred as u32);
                    state.queued = true;
                }
            };
            if pc > 0 && self.at(pc - 1).expect("validated").falls_through() {
                enqueue(pc - 1, &mut reverse[pc - 1]);
            }
            if !exceptional.is_empty() {
                let mut link = exceptional[pc].0;
                while link != NONE {
                    visits += 1;
                    if visits > MAX_VISITS {
                        return Err(Invalid {
                            pc,
                            fault: Fault::Work,
                        });
                    }
                    let pred = link as usize;
                    enqueue(pred, &mut reverse[pred]);
                    link = exceptional[pred].1;
                }
            }
            let mut link = reverse[pc].first;
            while link != NONE {
                visits += 1;
                if visits > MAX_VISITS {
                    return Err(Invalid {
                        pc,
                        fault: Fault::Work,
                    });
                }
                let pred = link as usize;
                enqueue(pred, &mut reverse[pred]);
                link = reverse[pred].next;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Op::*;
    use alloc::vec;

    #[test]
    fn branch_join_and_overwritten_inputs() {
        let p = Program::verify(
            256,
            vec![
                True.abc(0, 0, 0),
                True.abc(255, 0, 0),
                True.abc(64, 0, 0),
                IfFalse.branch(0, 2).unwrap(),
                Copy.abc(1, 255, 0),
                Jump.branch(0, 1).unwrap(),
                Copy.abc(1, 64, 0),
                Return.abc(1, 0, 0),
            ],
            vec![],
        )
        .unwrap();
        for (pc, expected) in [
            (0, &[][..]),
            (3, &[0, 64, 255][..]),
            (4, &[255][..]),
            (5, &[1][..]),
            (6, &[64][..]),
            (7, &[1][..]),
        ] {
            let m = p.live_in(pc).unwrap();
            assert_eq!(
                (0..256).filter(|&i| m.contains(i)).collect::<Vec<_>>(),
                expected
            );
            assert!(!m.contains(usize::MAX));
        }
        assert_eq!(p.map_bytes(), 8 * 32);
        assert!(p.live_in(8).is_none());
    }

    #[test]
    fn backedge_revisits_earlier_values() {
        let p = Program::verify(
            4,
            vec![
                True.abc(0, 0, 0),
                True.abc(1, 0, 0),
                True.abc(2, 0, 0),
                True.abc(3, 0, 0),
                Plus.abc(0, 0, 1),
                IfFalse.branch(2, 1).unwrap(),
                Jump.branch(0, -3).unwrap(),
                Return.abc(0, 0, 0),
            ],
            vec![],
        )
        .unwrap();
        for pc in 4..=6 {
            let m = p.live_in(pc).unwrap();
            assert!(m.contains(0) && m.contains(1) && m.contains(2));
            assert!(!m.contains(3));
        }
        assert_eq!(p.map_bytes(), 8);
    }
}
