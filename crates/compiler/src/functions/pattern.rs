//! Emit binding patterns into the same physical register file as expressions.
//! Each nested source stays in a temporary until all its keys have run.
use super::*;
use crate::objects::SavedWrite;
use control::{close_iterator, marker};
use ruvex_syntax::Pattern;

#[derive(Clone, Copy)]
enum Reference {
    Direct,
    Property { write: u32, width: u16 },
    Member(Option<SavedWrite>),
    Saved(SavedWrite),
}

impl Reference {
    fn width(self) -> u16 {
        match self {
            Self::Property { width, .. } => width,
            Self::Direct => 0,
            _ => 2,
        }
    }
}

enum Tape<'a> {
    Declarations(&'a [Statement]),
    Parameters(&'a [Statement]),
    Assignments(&'a [Node]),
}

struct Steps<'a> {
    tape: Tape<'a>,
    at: usize,
    area: Span,
}

impl Steps<'_> {
    fn get(&self, i: usize) -> Statement {
        match self.tape {
            Tape::Declarations(list) | Tape::Parameters(list) => list[i],
            Tape::Assignments(nodes) => {
                let Form::PatternStep(step) = nodes[i].form else {
                    unreachable!("assignment marker")
                };
                Statement::Pattern(step)
            }
        }
    }
    fn advance(&self, plan: &mut Plan<'_>, at: usize) {
        if let Tape::Declarations(list) = self.tape {
            plan.advance(at, list[at]);
        }
    }
    fn next(&mut self) -> Statement {
        let stmt = self.get(self.at);
        self.at += 1;
        stmt
    }
    fn step(&mut self) -> Pattern {
        let Statement::Pattern(step) = self.next() else {
            unreachable!("binding step")
        };
        step
    }
    fn patch(&self, words: &mut [u32], at: usize, op: Op, reg: u8) -> Result<(), Error> {
        control::patch(self.area, words, at, op, reg)
    }
}

impl Emitter<'_> {
    /// The raw inputs occupy the call prefix. Bindings are initialized
    /// left to right, including nested defaults and computed property keys.
    #[inline(always)]
    pub(super) fn unpack_parameters(&mut self, f: &Function, depth: u16) -> Result<(), Error> {
        // The source of a pattern is saved before its first binding. Move
        // only the unconsumed suffix, high to low for overlapping ranges.
        let first = f.patterns.first().map_or(f.arity(), |p| p.position);
        let shift = self.plan.input_shift;
        if shift != 0 {
            for pos in (first + 1..f.arity() - usize::from(f.rest)).rev() {
                let src = 2 + pos as u8;
                self.words.push(Op::Copy.abc(src + shift, src, 0));
            }
        }
        let mut patterns = f.patterns.iter().peekable();
        let out = depth as u8;
        self.plan.initializing = Some(0);
        for (position, default) in f.defaults.iter().enumerate() {
            let input = 2 + position as u8 + if position > first { shift } else { 0 };
            let pattern = patterns.next_if(|p| p.position == position);
            if f.rest && position + 1 == f.arity() {
                self.words.push(Op::Rest.abc(input, position as u8, 0));
            }
            if let Some(expr) = *default {
                let name = self.plan.initializing.expect("parameter index");
                let area = pattern.map_or_else(|| f.bindings[name], |p| p.span);
                self.words.push(Op::Empty.abc(out, 0, 0));
                self.words.push(Op::StrictEq.abc(out, input, out));
                let skip = marker(&mut self.words);
                if pattern.is_some() {
                    self.emit(expr, depth)?;
                } else {
                    self.initializer(expr, depth, area)?;
                }
                self.words.push(Op::Copy.abc(input, out, 0));
                control::patch(area, &mut self.words, skip, Op::IfFalse, out)?;
            }
            if let Some(p) = pattern {
                self.words.push(Op::Copy.abc(out, input, 0));
                let mut steps = Steps {
                    tape: Tape::Parameters(&p.steps),
                    at: 0,
                    area: p.span,
                };
                self.pattern(&mut steps, depth)?;
                debug_assert_eq!(steps.at, p.steps.len());
            } else {
                self.plan.bind_parameter(&mut self.words, input);
            }
        }
        debug_assert!(patterns.next().is_none());
        debug_assert_eq!(self.plan.initializing, Some(f.bindings.len()));
        self.plan.initializing = None;
        Ok(())
    }

    #[inline(never)]
    pub(super) fn unpack(
        &mut self,
        body: &[Statement],
        range: core::ops::Range<usize>,
        depth: u16,
        area: Span,
    ) -> Result<(), Error> {
        let mut steps = Steps {
            tape: Tape::Declarations(body),
            at: range.start,
            area,
        };
        self.pattern(&mut steps, depth)?;
        debug_assert_eq!(steps.at, range.end);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn assign_pattern(
        &mut self,
        range: core::ops::Range<usize>,
        depth: u16,
        area: Span,
    ) -> Result<(), Error> {
        let mut steps = Steps {
            tape: Tape::Assignments(self.nodes),
            at: range.start,
            area,
        };
        self.pattern(&mut steps, depth)?;
        debug_assert_eq!(steps.at, range.end);
        Ok(())
    }

    // Evaluate the reference before IteratorStep or GetV. The receiver and
    // key stay live across getters, defaults, and arbitrary resumptions.
    fn object_target(&self, steps: &Steps<'_>) -> Option<Span> {
        if (self.objects.is_empty() && self.plan.objects.is_empty())
            || matches!(steps.tape, Tape::Parameters(_))
        {
            return None;
        }
        match steps.get(steps.at + 1) {
            Statement::Declare {
                kind: Kind::Var,
                name,
                ..
            } => Some(name),
            Statement::Pattern(Pattern::WriteName { target, .. }) => Some(target),
            _ => None,
        }
    }
    fn prepare_reference(&mut self, steps: &Steps<'_>, depth: u16) -> Result<Reference, Error> {
        if let Statement::Pattern(Pattern::WriteProperty { base, key }) = steps.get(steps.at + 1) {
            let target = self.reference(base, key, depth + 1)?;
            return Ok(Reference::Property {
                write: target.set(depth as u8, self.plan.strict),
                width: target.width,
            });
        }
        if let Some(name) = self.object_target(steps)
            && let Some(place) = self.object_lookup(name, depth)?
        {
            let fallback = if matches!(
                steps.get(steps.at + 1),
                Statement::Pattern(Pattern::WriteName { .. })
            ) {
                self.with_fallback(name, place, false)?
            } else {
                None
            };
            return Ok(Reference::Member(fallback));
        }
        if let Statement::Pattern(Pattern::WriteName { target, .. }) = steps.get(steps.at + 1) {
            let access = self
                .plan
                .resolve(target.spelling(self.source).expect("name"), target)?;
            if matches!(access, Access::Global | Access::ScriptName)
                || matches!(access, Access::Cell(cell) if self.plan.scoped_access(cell))
            {
                let slot = self.scope_reg(depth + 1, target)?;
                if let Some((resolve, write)) = self.save_write(target, slot, false, access)? {
                    if matches!(write, SavedWrite::Pair(_)) {
                        self.scope_reg(depth + 2, target)?;
                    }
                    self.words.push(resolve);
                    return Ok(Reference::Saved(write));
                }
            }
        }
        Ok(Reference::Direct)
    }

    fn pattern(&mut self, steps: &mut Steps<'_>, depth: u16) -> Result<(), Error> {
        match steps.step() {
            Pattern::Object { rest } => self.object_binding(steps, depth, rest),
            Pattern::Array => self.array_binding(steps, depth),
            _ => unreachable!("pattern start"),
        }
    }

    // A default observes preceding bindings but its own name is still in TDZ.
    // Nested targets do not contribute an inferred name to the default.
    fn binding_target(
        &mut self,
        steps: &mut Steps<'_>,
        depth: u16,
        reference: Reference,
    ) -> Result<(), Error> {
        let saved = !matches!(reference, Reference::Direct);
        let Pattern::Target(default) = steps.step() else {
            unreachable!("binding target")
        };
        let stmt = steps.get(steps.at);
        steps.advance(&mut self.plan, steps.at);
        let value = depth as u8;
        if let Some(expr) = default {
            let temp = if saved {
                depth + 1 + reference.width()
            } else {
                depth
            };
            let test = self
                .region
                .name(temp + u16::from(!saved), steps.area)
                .ok_or(Error::Limit(steps.area))?
                .register;
            self.words.push(Op::Empty.abc(test, 0, 0));
            self.words.push(Op::StrictEq.abc(test, value, test));
            let skip = marker(&mut self.words);
            let result = match stmt {
                Statement::Declare { name, .. }
                | Statement::Pattern(Pattern::WriteName {
                    target: name,
                    infer: true,
                }) => self.initializer(expr, temp, name)?,
                _ => self.emit(expr, temp)?,
            };
            if result != value {
                self.words.push(Op::Copy.abc(value, result, 0));
            }
            steps.patch(&mut self.words, skip, Op::IfFalse, test)?;
        }
        match stmt {
            Statement::Declare { kind, name, .. } => {
                steps.next();
                if matches!(steps.tape, Tape::Parameters(_)) {
                    self.plan.bind_parameter(&mut self.words, value);
                    Ok(())
                } else if saved {
                    self.write_scoped_var(name, value, (value + 1, value + 2))
                } else {
                    self.assign_declared(name, value, kind)
                }
            }
            Statement::Pattern(Pattern::WriteName { target, .. }) => {
                steps.next();
                match reference {
                    Reference::Member(fallback) => {
                        self.write_reference(target, value, (value + 1, value + 2), fallback)
                    }
                    Reference::Saved(write) => self.commit_write(target, value + 1, value, write),
                    Reference::Direct => self.store(target, value),
                    Reference::Property { .. } => unreachable!("name target"),
                }
            }
            Statement::Pattern(Pattern::WriteProperty { .. }) => {
                steps.next();
                let Reference::Property { write, .. } = reference else {
                    unreachable!("property target")
                };
                self.words.push(write);
                Ok(())
            }
            _ => self.pattern(steps, depth),
        }
    }

    fn object_binding(
        &mut self,
        steps: &mut Steps<'_>,
        depth: u16,
        rest: bool,
    ) -> Result<(), Error> {
        let source = depth as u8;
        let tmp = self
            .region
            .name(depth + 1, steps.area)
            .ok_or(Error::Limit(steps.area))?
            .register;
        // RequireObjectCoercible precedes even the first computed key.
        self.words.push(Op::IsNullish.abc(tmp, source, 0));
        self.words
            .push(Op::IfFalse.branch(tmp, 1).expect("non-nullish"));
        self.words.push(Exception::TypeError.raise());
        // An object with only a rest binding has no exclusions.
        let exclude = rest
            && matches!(
                steps.get(steps.at),
                Statement::Pattern(Pattern::Property(_))
            );
        let field_depth = depth + 1 + u16::from(exclude);
        let field = self
            .region
            .name(field_depth, steps.area)
            .ok_or(Error::Limit(steps.area))?
            .register;
        if exclude {
            self.words.push(Op::NewObject.abc(tmp, 0, 0));
        }
        loop {
            let mut saved = Reference::Direct;
            match steps.step() {
                Pattern::End => break,
                Pattern::Property(key) => {
                    steps.advance(&mut self.plan, steps.at - 1);
                    let explicit_key = exclude
                        || self.object_target(steps).is_some()
                        || matches!(
                            steps.get(steps.at + 1),
                            Statement::Pattern(
                                Pattern::WriteProperty { .. } | Pattern::WriteName { .. }
                            )
                        );
                    if !explicit_key
                        && let Some(word) = self.literal_read(self.nodes[key], field, source)?
                    {
                        self.words.push(word);
                    } else {
                        self.emit(key, field_depth)?;
                        if explicit_key {
                            // Coerce exactly once, before Get. Store only own keys,
                            // including symbols and the ordinary "__proto__" name.
                            self.words.push(Op::ToKey.abc(field, field, 0));
                            if exclude {
                                self.words.push(Op::Define.abc(tmp, field, field));
                            }
                        }
                        saved = self.prepare_reference(steps, field_depth)?;
                        self.words.push(Op::Get.abc(field, source, field));
                    }
                }
                Pattern::Rest => {
                    saved = self.prepare_reference(steps, field_depth)?;
                    self.words.push(Op::NewObject.abc(field, 0, 0));
                    self.words.push(if exclude {
                        Op::SpreadExcept.abc(field, source, tmp)
                    } else {
                        Op::Spread.abc(field, source, 0)
                    });
                }
                _ => unreachable!("object binding step"),
            }
            self.binding_target(steps, field_depth, saved)?;
        }
        Ok(())
    }

    // Only flat declarations and parameters can finish without invoking
    // guest code between the first element read and IteratorClose.
    fn prefix_count(&self, steps: &Steps<'_>) -> Option<u8> {
        if cfg!(feature = "disable-array-prefix") || matches!(steps.tape, Tape::Assignments(_)) {
            return None;
        }
        let mut i = steps.at;
        let mut count = 0;
        loop {
            match steps.get(i) {
                Statement::Pattern(Pattern::End) => return (count > 0).then_some(count),
                Statement::Pattern(Pattern::Elision) => i += 1,
                Statement::Pattern(Pattern::Target(None)) => {
                    let Statement::Declare { kind, name, .. } = steps.get(i + 1) else {
                        return None;
                    };
                    if matches!(steps.tape, Tape::Declarations(_)) && kind == Kind::Var {
                        let key = name.spelling(self.source)?;
                        if !self.objects.is_empty()
                            || !self.plan.objects.is_empty()
                            || self.plan.shared_binding(key)
                            || self.plan.restricted(key)
                        {
                            return None;
                        }
                    }
                    i += 2;
                }
                _ => return None,
            }
            count += 1;
            if count > ruvex_bytecode::MAX_ARRAY_PREFIX {
                return None;
            }
        }
    }

    fn array_binding(&mut self, steps: &mut Steps<'_>, depth: u16) -> Result<(), Error> {
        let Some(count) = self.prefix_count(steps) else {
            return self.iterator_binding(steps, depth);
        };
        let source = depth as u8;
        let value = self
            .region
            .name(depth + 1, steps.area)
            .ok_or(Error::Limit(steps.area))?
            .register;
        self.words.push(Op::ArrayPrefix.abc(value, source, count));
        let miss = marker(&mut self.words);
        let start = steps.at;
        let initializing = self.plan.initializing;
        for index in 0..count {
            if matches!(steps.get(steps.at), Statement::Pattern(Pattern::Elision)) {
                steps.next();
                continue;
            }
            self.words.push(Op::GetIndex.abc(value, source, index));
            self.binding_target(steps, depth + 1, Reference::Direct)?;
        }
        let done = marker(&mut self.words);
        steps.patch(&mut self.words, miss, Op::IfFalse, value)?;
        // The two paths initialize identical names. No scope transitions
        // occur in a flat pattern. Replay the original declaration positions.
        steps.at = start;
        self.plan.initializing = initializing;
        self.iterator_binding(steps, depth)?;
        steps.patch(&mut self.words, done, Op::Jump, 0)
    }

    fn iterator_binding(&mut self, steps: &mut Steps<'_>, depth: u16) -> Result<(), Error> {
        let area = steps.area;
        let saved = self
            .region
            .name(depth + 5, area)
            .ok_or(Error::Limit(area))?
            .register;
        let method = depth as u8;
        let active = method + 2;
        let test = method + 3;
        let value = method + 4;
        // The input may be overwritten once its receiver is copied.
        self.acquire_iterator(area, method, test, method)?;
        let done = self.text_word(area, Op::Text, test, "done")?;
        let field = self.text_word(area, Op::Text, test, "value")?;
        let close = self.text_word(area, Op::Text, test, "return")?;
        self.words.push(Op::True.abc(active, 0, 0));
        let guard = marker(&mut self.words);
        self.control.protect_pattern(guard, saved)?;
        loop {
            let step = steps.get(steps.at);
            if matches!(step, Statement::Pattern(Pattern::End)) {
                steps.next();
                break;
            }
            let rest = matches!(step, Statement::Pattern(Pattern::Rest));
            let skip = matches!(step, Statement::Pattern(Pattern::Elision));
            if rest || skip {
                steps.next();
            }
            // The exception register is free on the ordinary path. Keep
            // the undefined fallback or rest array intact when done is true.
            let member = if skip {
                Reference::Direct
            } else {
                self.prepare_reference(steps, depth + 4)?
            };
            let result = if !matches!(member, Reference::Direct) {
                self.region
                    .name(depth + 5 + member.width(), area)
                    .ok_or(Error::Limit(area))?
                    .register
            } else {
                saved
            };
            if !skip {
                self.words
                    .push(if rest { Op::NewArray } else { Op::Empty }.abc(value, 0, 0));
            }
            let exhausted = marker(&mut self.words);
            let again = self.words.len();
            // IteratorStepValue marks the record done on abrupt completion.
            // Reactivate only after done and (except for holes) value succeed.
            self.words.push(Op::False.abc(active, 0, 0));
            self.words.push(Op::Call.abc(result, method, 0));
            self.words.push(Op::RequireObject.abc(result, 0, 0));
            self.words.push(done);
            self.words.push(Op::Get.abc(test, result, test));
            let finish = marker(&mut self.words);
            if !skip {
                self.words.push(field);
                self.words
                    .push(Op::Get.abc(if rest { result } else { value }, result, test));
            }
            self.words.push(Op::True.abc(active, 0, 0));
            if rest {
                self.words.push(Op::Append.abc(value, result, 0));
                let back = (self.words.len() + 1 - again) as i32;
                self.words
                    .push(Op::Jump.branch(0, -back).ok_or(Error::Limit(area))?);
            }
            steps.patch(&mut self.words, finish, Op::IfTrue, test)?;
            steps.patch(&mut self.words, exhausted, Op::IfFalse, active)?;
            if !skip {
                self.binding_target(steps, depth + 4, member)?;
            }
        }
        let normal = marker(&mut self.words);
        steps.patch(&mut self.words, guard, Op::Guard, saved)?;
        let rethrow = marker(&mut self.words);
        let ignore = marker(&mut self.words);
        close_iterator(&mut self.words, method, test, close, true);
        steps.patch(&mut self.words, ignore, Op::Guard, test)?;
        steps.patch(&mut self.words, rethrow, Op::IfFalse, active)?;
        self.words.push(Op::Throw.abc(saved, 0, 0));
        self.control
            .return_from_pattern(&mut self.words, method, close)?;
        steps.patch(&mut self.words, normal, Op::Jump, 0)?;
        let finished = marker(&mut self.words);
        close_iterator(&mut self.words, method, test, close, false);
        steps.patch(&mut self.words, finished, Op::IfFalse, active)
    }
}
