//! Compile the small source entry to checked register words.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
mod bindings;
mod control;
mod functions;
mod leaf;
use bindings::{Access, Plan};
pub use functions::compile_scripts;
use functions::lower;
use ruvex_bytecode::{Exception, Invalid, Op, Program};
use ruvex_ir::Region;
use ruvex_source::Span;
use ruvex_syntax::{Form, Kind, Node, Statement};
use ruvex_syntax::{Function, FunctionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Syntax(ruvex_syntax::Error),
    Unsupported(Span),
    Limit(Span),
    Allocation,
    Invalid(Invalid),
}

pub fn compile(source: &str) -> Result<Program, Error> {
    let tree = ruvex_syntax::parse(source).map_err(Error::Syntax)?;
    lower(
        source,
        &tree.nodes,
        &[Statement::Expression(tree.root)],
        false,
        &tree.functions,
        tree.enumerates,
    )
}

/// Compile all supported script statements before executing any of them.
pub fn compile_script(source: &str) -> Result<Program, Error> {
    let script = ruvex_syntax::parse_script(source).map_err(Error::Syntax)?;
    lower(
        source,
        &script.nodes,
        &script.statements,
        script.strict,
        &script.functions,
        script.enumerates,
    )
}

struct Emitter<'a> {
    plan: Plan<'a>,
    first_child: usize,
    source: &'a str,
    nodes: &'a [Node],
    children: &'a [Function],
    region: Region,
    reverse: Vec<usize>,
    words: Vec<u32>,
    pool: Vec<f64>,
    strings: Vec<Vec<u16>>,
    integers: Vec<Vec<u32>>,
    work: u64,
}
fn literal_op(source: &str, span: Span) -> Result<Op, Error> {
    Ok(
        match span.in_text(source).ok_or(Error::Unsupported(span))? {
            "null" => Op::Null,
            "true" => Op::True,
            "false" => Op::False,
            _ => return Err(Error::Unsupported(span)),
        },
    )
}

fn unary_op(token: &str, span: Span) -> Result<Op, Error> {
    Ok(match token {
        "-" => Op::Negate,
        "+" => Op::Positive,
        "!" => Op::Not,
        "~" => Op::BitNot,
        _ => return Err(Error::Unsupported(span)),
    })
}

fn binary_op(token: &str, span: Span) -> Result<Op, Error> {
    Ok(match token {
        "in" => Op::Has,
        "instanceof" => Op::InstanceOf,
        "+" => Op::Plus,
        "-" => Op::Minus,
        "*" => Op::Times,
        "**" => Op::Power,
        "/" => Op::Quotient,
        "%" => Op::Rem,
        "<" => Op::Less,
        ">" => Op::Greater,
        "<=" => Op::AtMost,
        ">=" => Op::AtLeast,
        "&" => Op::BitAnd,
        "|" => Op::BitOr,
        "^" => Op::BitXor,
        "<<" => Op::ShiftLeft,
        ">>" => Op::ShiftRight,
        ">>>" => Op::LogicalRight,
        "==" => Op::Equal,
        "!=" => Op::NotEqual,
        "===" => Op::StrictEq,
        "!==" => Op::StrictNe,
        _ => return Err(Error::Unsupported(span)),
    })
}

impl Emitter<'_> {
    fn constant(&mut self, span: Span, dst: u8, n: f64) -> Result<u32, Error> {
        let index = u16::try_from(self.pool.len()).map_err(|_| Error::Limit(span))?;
        self.pool.try_reserve(1).map_err(|_| Error::Allocation)?;
        self.pool.push(n);
        Ok(Op::Constant.indexed(dst, index))
    }
    fn global(&mut self, span: Span, op: Op, register: u8) -> Result<u32, Error> {
        let name = span.in_text(self.source).ok_or(Error::Unsupported(span))?;
        let index = u16::try_from(self.strings.len()).map_err(|_| Error::Limit(span))?;
        let mut units = Vec::new();
        units
            .try_reserve_exact(name.len())
            .map_err(|_| Error::Allocation)?;
        units.extend(name.encode_utf16());
        self.strings.try_reserve(1).map_err(|_| Error::Allocation)?;
        self.strings.push(units);
        Ok(op.indexed(register, index))
    }
    fn load(&mut self, span: Span, dst: u8) -> Result<u32, Error> {
        let name = span.in_text(self.source).expect("name");
        Ok(match self.plan.resolve(name, span)? {
            Access::Cell(c) => Op::LoadCell.abc(dst, c.depth, c.index),
            Access::Global => self.global(span, Op::LoadGlobal, dst)?,
            Access::ScriptName => self.global(span, Op::LoadName, dst)?,
            Access::Identity => Op::Copy.abc(dst, 0, 0),
            Access::Local(r) | Access::Constant(r) => Op::Copy.abc(dst, r, 0),
            Access::BeforeInit | Access::Missing => Exception::ReferenceError.raise(),
            Access::Implicit { value, absent } => {
                self.words
                    .push(Op::IfFalse.branch(absent, 1).expect("skip"));
                self.words.push(Exception::ReferenceError.raise());
                Op::Copy.abc(dst, value, 0)
            }
            Access::Immutable => match name {
                "undefined" => Op::Empty.abc(dst, 0, 0),
                "Infinity" => self.constant(span, dst, f64::INFINITY)?,
                "NaN" => self.constant(span, dst, f64::NAN)?,
                _ => unreachable!(),
            },
        })
    }
    fn store(&mut self, span: Span, src: u8) -> Result<(), Error> {
        let name = span.in_text(self.source).expect("name");
        let word = match self.plan.resolve(name, span)? {
            Access::Cell(c) if c.identity && !self.plan.strict => return Ok(()),
            Access::Cell(c) if c.constant => {
                self.words.push(Op::LoadCell.abc(src, c.depth, c.index));
                Exception::TypeError.raise()
            }
            Access::Cell(c) => Op::StoreCell.abc(src, c.depth, c.index),
            Access::Global => self.global(span, Op::StoreGlobal, src)?,
            Access::ScriptName => self.global(
                span,
                if self.plan.strict {
                    Op::StoreName
                } else {
                    Op::StoreLoose
                },
                src,
            )?,
            Access::Identity if self.plan.strict => Exception::TypeError.raise(),
            Access::Identity => return Ok(()),
            Access::Local(r) => Op::Copy.abc(r, src, 0),
            Access::Constant(_) => Exception::TypeError.raise(),
            Access::Immutable if self.plan.strict => Exception::TypeError.raise(),
            Access::Immutable => return Ok(()),
            Access::BeforeInit | Access::Missing => Exception::ReferenceError.raise(),
            Access::Implicit { value, absent } => {
                self.words.push(Op::Copy.abc(value, src, 0));
                Op::False.abc(absent, 0, 0)
            }
        };
        self.words.push(word);
        Ok(())
    }
    // Borrow the current register only for an immediate read. Cells, globals
    // and uninitialized bindings retain their observable load instructions.
    fn operand(&mut self, index: usize, depth: u16) -> Result<u8, Error> {
        let node = self.nodes[index];
        if matches!(node.form, Form::Name) {
            let name = node.span.in_text(self.source).expect("name");
            match self.plan.resolve(name, node.span)? {
                Access::Local(r) | Access::Constant(r) => return Ok(r),
                Access::Identity => return Ok(0),
                _ => {}
            }
        }
        self.emit(index, depth)
    }

    // Calls can reach captures and globals. They cannot reach an uncaptured
    // register unless evaluating the expression itself writes the binding.
    fn before(&mut self, first: usize, second: usize, depth: u16) -> Result<u8, Error> {
        if self.nodes[second].writes_binding {
            self.emit(first, depth)
        } else {
            self.operand(first, depth)
        }
    }

    /// An uncaptured mutable binding is itself the update destination.
    /// Only an observed postfix result needs the converted old value.
    fn update_local(
        &mut self,
        place: usize,
        op: Op,
        prefix: bool,
        output: Option<u8>,
    ) -> Result<bool, Error> {
        let node = self.nodes[place];
        if !matches!(node.form, Form::Name) {
            return Ok(false);
        }
        let name = node.span.in_text(self.source).expect("name");
        let Access::Local(r) = self.plan.resolve(name, node.span)? else {
            return Ok(false);
        };
        match output {
            Some(dst) if !prefix => {
                self.words.push(Op::ToNumeric.abc(dst, r, 0));
                self.words.push(op.abc(r, dst, 0));
            }
            other => {
                self.words.push(op.abc(r, r, 0));
                if let Some(dst) = other {
                    self.words.push(Op::Copy.abc(dst, r, 0))
                }
            }
        }
        Ok(true)
    }

    fn combine_local(
        &mut self,
        target: Span,
        token: &str,
        rhs: usize,
        depth: u16,
        output: Option<u8>,
    ) -> Result<bool, Error> {
        if self.nodes[rhs].writes_binding {
            return Ok(false);
        }
        let name = target.in_text(self.source).expect("name");
        let Access::Local(r) = self.plan.resolve(name, target)? else {
            return Ok(false);
        };
        let second = self.operand(rhs, depth)?;
        self.words.push(binary_op(token, target)?.abc(r, r, second));
        if let Some(dst) = output {
            self.words.push(Op::Copy.abc(dst, r, 0));
        }
        Ok(true)
    }

    fn discard(&mut self, index: usize, depth: u16) -> Result<(), Error> {
        if let Form::Assign {
            target,
            compound: Some(op),
            rhs,
        } = self.nodes[index].form
        {
            if self.combine_local(target, op, rhs, depth, None)? {
                return Ok(());
            }
        }
        if let Form::Update {
            place,
            increment,
            prefix,
        } = self.nodes[index].form
        {
            let op = if increment {
                Op::Increment
            } else {
                Op::Decrement
            };
            if self.update_local(place, op, prefix, None)? {
                return Ok(());
            }
        }
        self.emit(index, depth)?;
        Ok(())
    }

    fn emit(&mut self, index: usize, depth: u16) -> Result<u8, Error> {
        let node = self.nodes[index];
        let span = node.span;
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let word = match node.form {
            Form::Name => self.load(span, dst)?,
            Form::Array { mut last } => {
                let base = self.reverse.len();
                while let Some(i) = last {
                    let Form::Element { previous, .. } = self.nodes[i].form else {
                        unreachable!()
                    };
                    self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
                    self.reverse.push(i);
                    last = previous;
                }
                self.elements(base, depth, dst)?;
                return Ok(dst);
            }
            Form::Element { .. } => unreachable!("element compiled with literal"),
            Form::Object { mut last, .. } => {
                let base = self.reverse.len();
                while let Some(i) = last {
                    let (Form::Field { previous, .. } | Form::Spread { previous, .. }) =
                        self.nodes[i].form
                    else {
                        unreachable!()
                    };
                    self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
                    self.reverse.push(i);
                    last = previous;
                }
                self.words.push(Op::NewObject.abc(dst, 0, 0));
                while self.reverse.len() > base {
                    let i = self.reverse.pop().expect("property");
                    if let Form::Spread { value, .. } = self.nodes[i].form {
                        let src = self.emit(value, depth + 1)?;
                        self.words.push(Op::Spread.abc(dst, src, 0));
                        continue;
                    }
                    let Form::Field {
                        key, value, kind, ..
                    } = self.nodes[i].form
                    else {
                        unreachable!()
                    };
                    use ruvex_syntax::FieldKind;
                    if kind == FieldKind::Prototype {
                        let p = self.emit(value, depth + 1)?;
                        self.words.push(Op::SetPrototype.abc(dst, p, 0));
                    } else {
                        let key = self.emit(key, depth + 1)?;
                        if matches!(
                            kind,
                            FieldKind::Computed | FieldKind::Getter | FieldKind::Setter
                        ) {
                            self.words.push(Op::ToKey.abc(key, key, 0));
                        }
                        let value = match self.nodes[value].form {
                            Form::Function(child) if self.children[child].name.is_none() => {
                                let r = self
                                    .region
                                    .name(depth + 2, span)
                                    .ok_or(Error::Limit(span))?
                                    .register;
                                // The key register remains live for the property definition.
                                // Computed keys were already converted before evaluating the value.
                                let input = if kind == FieldKind::Named {
                                    Op::ToKey
                                } else {
                                    Op::Copy
                                };
                                self.words.push(input.abc(r, key, 0));
                                let make = match kind {
                                    FieldKind::Getter => Op::GetterClosure,
                                    FieldKind::Setter => Op::SetterClosure,
                                    _ => Op::NamedClosure,
                                };
                                self.words
                                    .push(make.indexed(r, (self.first_child + child) as u16));
                                r
                            }
                            _ => self.emit(value, depth + 2)?,
                        };
                        let op = match kind {
                            FieldKind::Getter => Op::Getter,
                            FieldKind::Setter => Op::Setter,
                            _ => Op::Define,
                        };
                        self.words.push(op.abc(dst, key, value));
                    }
                }
                return Ok(dst);
            }
            Form::Field { .. } | Form::Spread { .. } => {
                unreachable!("field compiled with its literal")
            }
            Form::Update {
                place,
                increment,
                prefix,
            } => {
                let op = if increment {
                    Op::Increment
                } else {
                    Op::Decrement
                };
                if self.update_local(place, op, prefix, Some(dst))? {
                    return Ok(dst);
                }
                let target = self.nodes[place];
                let saved = match target.form {
                    Form::Name => {
                        let word = self.load(target.span, dst)?;
                        self.words.push(word);
                        None
                    }
                    Form::Property { base, key } => {
                        let receiver = self.emit(base, depth + 1)?;
                        let k = self.emit(key, depth + 2)?;
                        let check = if matches!(
                            self.nodes[key].form,
                            Form::String | Form::Key | Form::Literal | Form::Numeric { .. }
                        ) {
                            Op::ToKey.abc(k, k, 0)
                        } else {
                            Op::ReferenceKey.abc(k, k, receiver)
                        };
                        self.words.push(check);
                        self.words.push(Op::Get.abc(dst, receiver, k));
                        Some((receiver, k))
                    }
                    _ => return Err(Error::Unsupported(target.span)),
                };
                self.words.push(Op::ToNumeric.abc(dst, dst, 0));
                let out = if prefix {
                    dst
                } else {
                    self.region
                        .name(depth + if saved.is_some() { 3 } else { 1 }, span)
                        .ok_or(Error::Limit(span))?
                        .register
                };
                self.words.push(op.abc(out, dst, 0));
                if let Some((receiver, key)) = saved {
                    let set = if self.plan.strict {
                        Op::StrictSet
                    } else {
                        Op::Set
                    };
                    self.words.push(set.abc(receiver, key, out))
                } else {
                    self.store(target.span, out)?;
                }
                return Ok(dst);
            }
            Form::Store {
                place,
                rhs,
                compound,
            } => {
                let Form::Property { base, key } = self.nodes[place].form else {
                    unreachable!()
                };
                // Preserve the evaluated receiver and key across RHS effects.
                let receiver = self.emit(base, depth)?;
                let literal = matches!(
                    self.nodes[key].form,
                    Form::String | Form::Key | Form::Literal | Form::Numeric { .. }
                );
                let key = self.emit(key, depth + 1)?;
                let value = if let Some(token) = compound {
                    self.words.push(if literal {
                        Op::ToKey.abc(key, key, 0)
                    } else {
                        Op::ReferenceKey.abc(key, key, receiver)
                    });
                    let tmp = self
                        .region
                        .name(depth + 2, span)
                        .ok_or(Error::Limit(span))?
                        .register;
                    self.words.push(Op::Get.abc(tmp, receiver, key));
                    let rhs = self.emit(rhs, depth + 3)?;
                    self.words.push(binary_op(token, span)?.abc(tmp, tmp, rhs));
                    tmp
                } else {
                    self.emit(rhs, depth + 2)?
                };
                let op = if self.plan.strict {
                    Op::StrictSet
                } else {
                    Op::Set
                };
                self.words.push(op.abc(receiver, key, value));
                Op::Copy.abc(dst, value, 0)
            }
            Form::Call { callee, last } => self.call(callee, last, depth, dst, span, Op::Call)?,
            Form::Construct { callee, last } => {
                self.call(callee, last, depth, dst, span, Op::Construct)?
            }
            Form::Argument { .. } => unreachable!("argument lowered with call"),
            Form::Function(id) => {
                if let Some(name) = self.children[id].name {
                    return self.named_closure(id, dst, name);
                }
                Op::Closure.indexed(dst, (self.first_child + id) as u16)
            }
            Form::This => match self.plan.receiver {
                Some(c) => Op::LoadCell.abc(dst, c.depth, c.index),
                None => Op::Receiver.abc(dst, 0, 0),
            },
            Form::Property { base, key } => {
                let x = self.before(base, key, depth)?;
                let y = self.operand(key, depth + u16::from(x == dst))?;
                Op::Get.abc(dst, x, y)
            }
            Form::Assign {
                target,
                rhs,
                compound,
            } => {
                if let Some(token) = compound {
                    if self.combine_local(target, token, rhs, depth, Some(dst))? {
                        return Ok(dst);
                    }
                    let word = self.load(target, dst)?;
                    self.words.push(word);
                    let r = self.emit(rhs, depth + 1)?;
                    self.words.push(binary_op(token, span)?.abc(dst, dst, r));
                } else if span.start == target.start {
                    self.initializer(rhs, depth, target)?;
                } else {
                    // A parenthesized assignment target is a reference,
                    // but is not an IdentifierRef for NamedEvaluation.
                    self.emit(rhs, depth)?;
                }
                self.store(target, dst)?;
                return Ok(dst);
            }
            Form::String | Form::Key => {
                let index = u16::try_from(self.strings.len()).map_err(|_| Error::Limit(span))?;
                let text = span.in_text(self.source).ok_or(Error::Unsupported(span))?;
                let units = if matches!(node.form, Form::Key) {
                    let mut units = Vec::new();
                    units
                        .try_reserve_exact(text.len())
                        .map_err(|_| Error::Allocation)?;
                    units.extend(text.encode_utf16());
                    units
                } else {
                    ruvex_syntax::string_units(text).map_err(Error::Syntax)?
                };
                self.strings.try_reserve(1).map_err(|_| Error::Allocation)?;
                self.strings.push(units);
                Op::Text.indexed(dst, index)
            }
            Form::Literal => literal_op(self.source, span)?.abc(dst, 0, 0),
            Form::Numeric { radix, bigint } => {
                let literal = span.in_text(self.source).ok_or(Error::Unsupported(span))?;
                let mut cleaned = alloc::string::String::new();
                let token = if literal.contains('_') {
                    cleaned
                        .try_reserve_exact(literal.len())
                        .map_err(|_| Error::Allocation)?;
                    cleaned.extend(literal.chars().filter(|c| *c != '_'));
                    &cleaned[..]
                } else {
                    literal
                };
                let n = if bigint || radix != 10 {
                    let begin = if radix == 10 { 0 } else { 2 };
                    let end = token.len() - usize::from(bigint);
                    let digits = &token.as_bytes()[begin..end];
                    let parsed = ruvex_integer::Integer::parse(
                        digits,
                        radix,
                        false,
                        &mut ruvex_integer::Budget::new(&mut self.work, 1 << 20),
                    )
                    .map_err(|error| match error {
                        ruvex_integer::Error::Allocation => Error::Allocation,
                        ruvex_integer::Error::Syntax => Error::Unsupported(span),
                        _ => Error::Limit(span),
                    })?;
                    if bigint {
                        let id =
                            u16::try_from(self.integers.len()).map_err(|_| Error::Limit(span))?;
                        self.integers
                            .try_reserve(1)
                            .map_err(|_| Error::Allocation)?;
                        self.integers.push(parsed.words);
                        self.words.push(Op::BigInt.indexed(dst, id));
                        return Ok(dst);
                    }
                    parsed.borrow().as_number()
                } else {
                    token.parse::<f64>().map_err(|_| Error::Unsupported(span))?
                };
                self.constant(span, dst, n)?
            }
            Form::Unary("delete", arg) => match self.nodes[arg].form {
                Form::Property { base, key } => {
                    let base = self.emit(base, depth)?;
                    let index = self.emit(key, depth + 1)?;
                    let op = if self.plan.strict {
                        Op::StrictDelete
                    } else {
                        Op::Delete
                    };
                    op.abc(dst, base, index)
                }
                Form::Name => return Err(Error::Unsupported(span)),
                _ => {
                    self.emit(arg, depth)?;
                    Op::True.abc(dst, 0, 0)
                }
            },
            Form::Unary("typeof", arg) => {
                let item = self.nodes[arg];
                let x = if matches!(item.form, Form::Name) {
                    let name = item
                        .span
                        .in_text(self.source)
                        .ok_or(Error::Unsupported(item.span))?;
                    match self.plan.resolve(name, item.span)? {
                        Access::Missing => {
                            self.words.push(Op::Empty.abc(dst, 0, 0));
                            dst
                        }
                        Access::Implicit { value, .. } => value,
                        Access::ScriptName => {
                            let instruction = self.global(item.span, Op::ProbeName, dst)?;
                            self.words.push(instruction);
                            dst
                        }
                        _ => self.emit(arg, depth)?,
                    }
                } else {
                    self.emit(arg, depth)?
                };
                Op::TypeOf.abc(dst, x, 0)
            }
            Form::Unary(token, arg) => {
                let x = self.operand(arg, depth)?;
                let op = unary_op(token, span)?;
                op.abc(dst, x, 0)
            }
            Form::Binary(..) => {
                // Walk to the first operand, then emit each right operand
                // and its operator in order. Nested regions share scratch.
                let base = self.reverse.len();
                let mut first = index;
                while let Form::Binary(_, left, _) = self.nodes[first].form {
                    self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
                    self.reverse.push(first);
                    first = left;
                }
                let Form::Binary(token, _, rhs) =
                    self.nodes[*self.reverse.last().expect("operator")].form
                else {
                    unreachable!()
                };
                let mut left = if matches!(token, "," | "&&" | "||") {
                    self.emit(first, depth)?
                } else {
                    self.before(first, rhs, depth)?
                };
                while self.reverse.len() > base {
                    let i = self.reverse.pop().expect("binary node");
                    let Form::Binary(token, _, right) = self.nodes[i].form else {
                        unreachable!()
                    };
                    if token == "," {
                        self.emit(right, depth)?;
                        continue;
                    }
                    if matches!(token, "&&" | "||") {
                        // Reuse the left operand as the result on a short
                        // circuit, preserving identity and avoiding coercion.
                        let op = if token == "&&" {
                            Op::IfFalse
                        } else {
                            self.words.push(Op::IfFalse.branch(dst, 1).expect("skip"));
                            Op::Jump
                        };
                        let pc = self.words.len();
                        self.words.push(0);
                        self.emit(right, depth)?;
                        let test = if op == Op::Jump { 0 } else { dst };
                        self.words[pc] = op
                            .branch(test, (self.words.len() - pc - 1) as i32)
                            .ok_or(Error::Limit(span))?;
                        continue;
                    }
                    let b = self.operand(right, depth + u16::from(left == dst))?;
                    let op = binary_op(token, span)?;
                    self.words.push(op.abc(dst, left, b));
                    left = dst;
                }
                return Ok(dst);
            }
            Form::Choice { condition, yes, no } => {
                let test = self.operand(condition, depth)?;
                let branch = self.words.len();
                self.words.push(0);
                self.emit(yes, depth)?;
                let jump = self.words.len();
                self.words.push(0);
                self.words[branch] = Op::IfFalse
                    .branch(test, (jump - branch) as i32)
                    .ok_or(Error::Limit(span))?;
                self.emit(no, depth)?;
                self.words[jump] = Op::Jump
                    .branch(0, (self.words.len() - jump - 1) as i32)
                    .ok_or(Error::Limit(span))?;
                return Ok(dst);
            }
        };
        self.words.push(word);
        Ok(dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integer_constants_reach_verified_instructions() {
        let p = compile("0x1_FFFF_FFFF_FFFF_FFFFn + 0b1011n").unwrap();
        assert_eq!(p.at(0).unwrap().op, Op::BigInt);
        assert_eq!(p.integer(0).unwrap(), [u32::MAX, u32::MAX, 1]);
        assert_eq!(p.integer(1).unwrap(), [11]);
        assert_eq!(p.at(2).unwrap().op, Op::Plus);
        assert_eq!(p.words().len(), 4);
    }
    #[test]
    fn temporaries_follow_lifetime() {
        assert_eq!(compile("1+2+3+4").unwrap().slots(), 2);
        assert_eq!(compile("1+(2+(3+4))").unwrap().slots(), 4);
        let folded = compile("8 + (true ? 3 : 5)").unwrap();
        assert_eq!(folded.slots(), 2);
        assert!(!(0..folded.words().len()).any(|i| folded.at(i).unwrap().op == Op::IfFalse));
        let p = compile("8 + (this ? 3 : 5)").unwrap();
        assert_eq!(p.slots(), 2);
        assert_eq!(p.at(2).unwrap().displacement(), 2);
        assert_eq!(p.at(4).unwrap().displacement(), 1);
        assert_eq!(p.at(6).unwrap().op, Op::Plus);
    }
}
