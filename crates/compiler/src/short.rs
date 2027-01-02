//! Branch directly over unevaluated operands. Never coerce a value to a
//! primitive for a nullish test. Host objects can be loosely equal to null.
use super::*;

pub(super) struct Skip {
    at: usize,
    op: Op,
    test: u8,
}

pub(super) fn logical(token: &str) -> bool {
    matches!(token, "||" | "&&" | "??")
}

impl Emitter<'_> {
    fn nullish(&mut self, value: u8, free: u16, span: Span) -> Result<u8, Error> {
        let test = self
            .region
            .name(free, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::IsNullish.abc(test, value, 0));
        Ok(test)
    }

    pub(super) fn guard(
        &mut self,
        token: &str,
        value: u8,
        free: u16,
        span: Span,
    ) -> Result<Skip, Error> {
        let (op, test) = match token {
            "&&" => (Op::IfFalse, value),
            "||" => (Op::IfTrue, value),
            "??" => (Op::IfFalse, self.nullish(value, free, span)?),
            _ => unreachable!(),
        };
        let at = self.words.len();
        self.words.push(0);
        Ok(Skip { at, op, test })
    }

    pub(super) fn complete(&mut self, skip: Skip, span: Span) -> Result<(), Error> {
        // A conditional has a signed 16-bit reach. For a long OR keep the
        // wide jump, shifting the complete, internally relative RHS together.
        if skip.op == Op::IfTrue && self.words.len() - skip.at - 1 > i16::MAX as usize {
            self.words.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.words
                .insert(skip.at, Op::IfFalse.branch(skip.test, 1).expect("skip"));
            return control::patch(span, &mut self.words, skip.at + 1, Op::Jump, 0);
        }
        control::patch(span, &mut self.words, skip.at, skip.op, skip.test)
    }

    // A condition observes only truthiness. Negation changes which edge
    // is taken without requiring a materialized Boolean in a temporary.
    pub(super) fn false_edge(&mut self, mut expr: usize, depth: u16) -> Result<(Op, u8), Error> {
        let mut inverted = false;
        while let Form::Unary("!", inner) = self.nodes[expr].form {
            inverted = !inverted;
            expr = inner;
        }
        let op = if inverted { Op::IfTrue } else { Op::IfFalse };
        Ok((op, self.operand(expr, depth)?))
    }
}

use ruvex_syntax::Link;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ResultUse {
    Value,
    Callee,
    Delete,
}

impl Emitter<'_> {
    // The receiver occupies the register immediately following the callee.
    // Parentheses stop short circuiting but preserve a property reference.
    pub(super) fn call_target(
        &mut self,
        callee: usize,
        depth: u16,
        dst: u8,
        span: Span,
        op: Op,
    ) -> Result<(), Error> {
        let receiver = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        if op == Op::SuperCall {
            let scope = self.plan.receiver.ok_or(Error::Unsupported(span))?.depth;
            self.words.push(Op::SuperBase.abc(dst, scope, 0));
            self.words.push(Op::LoadCell.abc(receiver, scope, 1));
        } else if matches!(self.nodes[callee].form, Form::Name)
            && self.read_identifier(self.nodes[callee].span, depth, dst)?
        {
            // The selected object is already in the receiver slot.
        } else if let Form::Property { base, key } = self.nodes[callee].form {
            if matches!(self.nodes[base].form, Form::Super) {
                let reference = self.reference(base, key, depth)?;
                self.words.push(reference.get(dst));
            } else {
                self.emit(base, depth + 1)?;
                let get = if matches!(self.nodes[key].form, Form::Private) {
                    Op::PrivateGet
                } else {
                    Op::Get
                };
                let key = self.emit(key, depth + 2)?;
                self.words.push(get.abc(dst, receiver, key));
            }
        } else if matches!(self.nodes[callee].form, Form::Chain { .. }) {
            self.chain(callee, depth, dst, ResultUse::Callee)?;
        } else {
            self.emit(callee, depth)?;
            self.words.push(Op::Empty.abc(receiver, 0, 0));
        }
        Ok(())
    }

    pub(super) fn chain(
        &mut self,
        mut index: usize,
        depth: u16,
        dst: u8,
        usage: ResultUse,
    ) -> Result<(), Error> {
        let span = self.nodes[index].span;
        let receiver = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        let test = self
            .region
            .name(depth + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        let begin = self.reverse.len();
        // Walk only contiguous links. Nested chains own their exit edges.
        loop {
            let Form::Chain {
                base,
                link,
                continuation,
                ..
            } = self.nodes[index].form
            else {
                unreachable!()
            };
            self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.reverse.push(index);
            if !continuation {
                match link {
                    Link::Call(_) => self.call_target(base, depth, dst, span, Op::Call)?,
                    Link::Property(_) => {
                        self.emit(base, depth)?;
                    }
                }
                break;
            }
            index = base;
        }
        let end = self.reverse.len();
        let mut exits = end;
        for pos in (begin..end).rev() {
            let Form::Chain { link, optional, .. } = self.nodes[self.reverse[pos]].form else {
                unreachable!()
            };
            if optional {
                self.words.push(Op::IsNullish.abc(test, dst, 0));
                // Reuse the consumed part of the scratch list for patches.
                exits -= 1;
                self.reverse[exits] = control::marker(&mut self.words);
            }
            let last = pos == begin;
            let callee = if last {
                usage == ResultUse::Callee
            } else {
                matches!(
                    self.nodes[self.reverse[pos - 1]].form,
                    Form::Chain {
                        link: Link::Call(_),
                        ..
                    }
                )
            };
            match link {
                Link::Call(args) => {
                    let word = self.call_arguments(args, depth, dst, span, Op::Call, None)?;
                    self.words.push(word);
                    if callee {
                        self.words.push(Op::Empty.abc(receiver, 0, 0));
                    }
                    if last && usage == ResultUse::Delete {
                        self.words.push(Op::True.abc(dst, 0, 0));
                    }
                }
                Link::Property(key) => {
                    if callee {
                        self.words.push(Op::Copy.abc(receiver, dst, 0));
                    }
                    let delete = last && usage == ResultUse::Delete;
                    if !delete && let Some(word) = self.literal_read(self.nodes[key], dst, dst)? {
                        self.words.push(word);
                        continue;
                    }
                    let op = if delete {
                        if self.plan.strict {
                            Op::StrictDelete
                        } else {
                            Op::Delete
                        }
                    } else if matches!(self.nodes[key].form, Form::Private) {
                        Op::PrivateGet
                    } else {
                        Op::Get
                    };
                    let key = self.emit(key, depth + 2)?;
                    self.words.push(op.abc(dst, dst, key));
                }
            }
        }
        let done = control::marker(&mut self.words);
        for &pc in &self.reverse[exits..end] {
            control::patch(span, &mut self.words, pc, Op::IfTrue, test)?;
        }
        self.reverse.truncate(begin);
        let missing = if usage == ResultUse::Delete {
            Op::True
        } else {
            Op::Empty
        };
        self.words.push(missing.abc(dst, 0, 0));
        if usage == ResultUse::Callee {
            self.words.push(Op::Empty.abc(receiver, 0, 0));
        }
        control::patch(span, &mut self.words, done, Op::Jump, 0)
    }
}
