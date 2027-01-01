//! Lower a class definition inline. The class and its prototype remain
//! live across computed keys, including suspended calls and exceptions.
use super::*;
use ruvex_syntax::FieldKind;

pub(super) enum Name {
    Binding(Span),
    Register(u8),
}

/// A super reference has an extra, adjacent receiver register. Keep the
/// pair and key live until the last read or write using this reference.
pub(super) struct Reference {
    pub base: u8,
    pub key: u8,
    pub width: u16,
    private: bool,
}
impl Reference {
    pub(super) fn ordinary(base: u8, key: u8) -> Self {
        Self {
            base,
            key,
            width: 2,
            private: false,
        }
    }

    pub fn get(&self, dst: u8) -> u32 {
        let op = if self.private {
            Op::PrivateGet
        } else if self.width == 3 {
            Op::GetSuper
        } else {
            Op::Get
        };
        op.abc(dst, self.base, self.key)
    }
    pub fn set(&self, value: u8, strict: bool) -> u32 {
        let op = match (self.width, strict) {
            _ if self.private => Op::PrivateSet,
            (3, true) => Op::StrictSetSuper,
            (3, false) => Op::SetSuper,
            (_, true) => Op::StrictSet,
            (_, false) => Op::Set,
        };
        op.abc(self.base, self.key, value)
    }
}
impl Emitter<'_> {
    pub(super) fn initialize_instance(
        &mut self,
        depth: u16,
        this: Option<u8>,
        span: Span,
    ) -> Result<(), Error> {
        let Some(c) = self.plan.outer("[[fields]]") else {
            return Ok(());
        };
        let method = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let receiver = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::LoadCell.abc(method, c.depth, c.index));
        self.words.push(match this {
            Some(r) => Op::Copy.abc(receiver, r, 0),
            None => Op::Receiver.abc(receiver, 0, 0),
        });
        self.words.push(Op::Call.abc(method, method, 0));
        Ok(())
    }

    // Large classes use a hidden indexed record in one lexical cell.
    // Every read targets an own entry defined before the record can be used.
    // No key or container becomes visible through the public class object.
    fn store_key(
        &mut self,
        group: bindings::FieldLayout,
        offset: u16,
        value: u8,
        temp: u16,
        span: Span,
    ) -> Result<(), Error> {
        let cell = group.key(offset);
        if !group.packed {
            self.words.push(Op::InitCell.abc(value, 0, cell));
            return Ok(());
        }
        let table = self
            .region
            .name(temp, span)
            .ok_or(Error::Limit(span))?
            .register;
        let ix = self
            .region
            .name(temp + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::LoadCell.abc(table, 0, cell));
        let word = self.constant(span, ix, f64::from(offset))?;
        self.words.push(word);
        self.words.push(Op::Define.abc(table, ix, value));
        Ok(())
    }

    pub(super) fn load_key(
        &mut self,
        c: bindings::Cell,
        offset: u16,
        dst: u8,
        temp: u16,
        span: Span,
    ) -> Result<(), Error> {
        if let Some(start) = c.element {
            self.words.push(Op::LoadCell.abc(dst, c.depth, c.index));
            let n = start.checked_add(offset).ok_or(Error::Limit(span))?;
            if let Ok(i) = u8::try_from(n) {
                self.words.push(Op::GetIndex.abc(dst, dst, i));
            } else {
                let r = self
                    .region
                    .name(temp, span)
                    .ok_or(Error::Limit(span))?
                    .register;
                let word = self.constant(span, r, f64::from(n))?;
                self.words.push(word);
                self.words.push(Op::Get.abc(dst, dst, r));
            }
        } else {
            let slot = u8::try_from(u16::from(c.index) + offset).map_err(|_| Error::Limit(span))?;
            self.words.push(Op::LoadCell.abc(dst, c.depth, slot));
        }
        Ok(())
    }

    pub(super) fn initialize_field(
        &mut self,
        name: ruvex_syntax::FieldKey,
        value: Option<usize>,
        depth: u16,
        span: Span,
    ) -> Result<u8, Error> {
        use ruvex_syntax::FieldKey;
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let key = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        let rhs = self
            .region
            .name(depth + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::Receiver.abc(dst, 0, 0));
        match name {
            FieldKey::Private(i) => {
                self.emit(i as usize, depth + 1)?;
            }
            FieldKey::Literal(i) => {
                let node = self.nodes[i as usize];
                self.emit(i as usize, depth + 1)?;
                if !matches!(node.form, Form::Key | Form::String) {
                    self.words.push(Op::ToKey.abc(key, key, 0));
                }
            }
            FieldKey::Auto(offset) | FieldKey::Computed(offset) => {
                let c = self
                    .plan
                    .outer("[[keys]]")
                    .ok_or(Error::Unsupported(span))?;
                self.load_key(c, offset, key, depth + 2, span)?;
            }
        }
        if let Some(i) = value {
            let anonymous = match self.nodes[i].form {
                Form::Function(id) => self.children[id].name.is_none(),
                Form::Class { name: None, .. } => true,
                _ => false,
            };
            if anonymous {
                if let FieldKey::Auto(offset) = name {
                    let c = self
                        .plan
                        .outer("[[keys]]")
                        .ok_or(Error::Unsupported(span))?;
                    self.load_key(c, offset + 1, rhs, depth + 3, span)?;
                } else {
                    let word = if let FieldKey::Private(i) = name {
                        self.global(self.nodes[i as usize].span, Op::Text, rhs)?
                    } else {
                        Op::Copy.abc(rhs, key, 0)
                    };
                    self.words.push(word);
                }
            }
            match self.nodes[i].form {
                Form::Function(id) if anonymous => {
                    self.words
                        .push(Op::NamedClosure.indexed(rhs, (self.first_child + id) as u16));
                }
                Form::Class { name: None, .. } => {
                    self.class(i, depth + 2, Some(Name::Register(rhs)))?;
                }
                _ => {
                    self.emit(i, depth + 2)?;
                }
            }
        } else {
            self.words.push(Op::Empty.abc(rhs, 0, 0));
        }
        let op = if matches!(name, FieldKey::Private(_) | FieldKey::Auto(_)) {
            Op::PrivateField
        } else {
            Op::Define
        };
        self.words.push(op.abc(dst, key, rhs));
        Ok(dst)
    }

    pub(super) fn install_private(
        &mut self,
        key: u16,
        slot: u16,
        kind: FieldKind,
        depth: u16,
        span: Span,
    ) -> Result<u8, Error> {
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let method = self
            .region
            .name(depth + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::Receiver.abc(dst, 0, 0));
        let key = self.emit(key as usize, depth + 1)?;
        let c = self
            .plan
            .outer("[[keys]]")
            .ok_or(Error::Unsupported(span))?;
        self.load_key(c, slot, method, depth + 3, span)?;
        let op = match kind {
            FieldKind::Getter => Op::PrivateGetter,
            FieldKind::Setter => Op::PrivateSetter,
            _ => Op::PrivateMethod,
        };
        self.words.push(op.abc(dst, key, method));
        Ok(dst)
    }

    pub(super) fn static_block(
        &mut self,
        body: usize,
        depth: u16,
        span: Span,
    ) -> Result<u8, Error> {
        let Form::Function(id) = self.nodes[body].form else {
            unreachable!()
        };
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let receiver = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(Op::Receiver.abc(receiver, 0, 0));
        self.method_home(id, receiver);
        self.words
            .push(Op::Closure.indexed(dst, (self.first_child + id) as u16));
        self.words.push(Op::Call.abc(dst, dst, 0));
        Ok(dst)
    }

    pub(super) fn reference(
        &mut self,
        base: usize,
        key: usize,
        depth: u16,
    ) -> Result<Reference, Error> {
        let span = self.nodes[base].span;
        if !matches!(self.nodes[base].form, Form::Super) {
            return Ok(Reference {
                base: self.emit(base, depth)?,
                key: self.emit(key, depth + 1)?,
                width: 2,
                private: matches!(self.nodes[key].form, Form::Private),
            });
        }
        // GetThisBinding can throw before the key expression. That expression
        // can change the prototype. Conversion of its result happens later.
        let base = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let receiver = self
            .region
            .name(depth + 1, span)
            .ok_or(Error::Limit(span))?
            .register;
        self.words.push(match self.plan.receiver {
            Some(c) => Op::LoadCell.abc(receiver, c.depth, c.index),
            None => Op::Receiver.abc(receiver, 0, 0),
        });
        let key = self.emit(key, depth + 2)?;
        let home = self.plan.outer("super").ok_or(Error::Unsupported(span))?;
        self.words
            .push(Op::LoadCell.abc(base, home.depth, home.index));
        self.words.push(Op::HomePrototype.abc(base, 0, 0));
        Ok(Reference {
            base,
            key,
            width: 3,
            private: false,
        })
    }

    pub(super) fn method_home(&mut self, id: usize, target: u8) {
        let f = &self.children[id];
        if f.kind == FunctionKind::Method && f.uses_home {
            let cell = self.plan.home_slot.expect("method home");
            self.words.push(Op::FreshCells.abc(0, cell, cell));
            self.words.push(Op::InitCell.abc(target, 0, cell));
        }
    }

    pub(super) fn class(
        &mut self,
        index: usize,
        depth: u16,
        inferred: Option<Name>,
    ) -> Result<u8, Error> {
        let Node {
            form:
                Form::Class {
                    name,
                    constructor,
                    heritage,
                    last,
                    instance: fields,
                    statics,
                    private,
                    ..
                },
            span,
            ..
        } = self.nodes[index]
        else {
            unreachable!()
        };
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let layout = self.plan.field_layout(constructor);
        if let Some(group) = layout {
            self.words
                .push(Op::FreshCells.abc(0, group.first, group.last));
        }
        let mut last = last.map(usize::from);
        let constructor = usize::from(constructor);
        let cell = name.and_then(|n| self.plan.class_cell(n));
        if let Some(c) = cell {
            self.words.push(Op::FreshCells.abc(0, c, c));
        }
        let strict = self.plan.strict;
        self.plan.strict = true;
        // Get the parent prototype exactly once, after IsConstructor and
        // before any computed keys. A null heritage skips property access.
        if let Some(expr) = heritage {
            let parent = self.emit(usize::from(expr), depth + 1)?;
            let proto = self
                .region
                .name(depth + 2, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.words.push(Op::CheckHeritage.abc(parent, 0, 0));
            self.words.push(Op::Null.abc(proto, 0, 0));
            self.words
                .push(Op::IfFalse.branch(parent, 2).expect("skip get"));
            let word = self.text_word(span, Op::Text, proto, "prototype")?;
            self.words.push(word);
            self.words.push(Op::Get.abc(proto, parent, proto));
        }
        // The constructor must capture the cell before its prototype exists.
        let home = self
            .plan
            .home_slot
            .filter(|_| self.children[constructor].uses_home);
        if let Some(c) = home {
            self.words.push(Op::FreshCells.abc(0, c, c));
        }
        match name.map(Name::Binding).or(inferred) {
            Some(Name::Binding(n)) => {
                self.named_closure(constructor, dst, n)?;
            }
            Some(Name::Register(r)) => {
                debug_assert_eq!(dst, r);
                self.words
                    .push(Op::NamedClosure.indexed(dst, (self.first_child + constructor) as u16));
            }
            None => self
                .words
                .push(Op::Closure.indexed(dst, (self.first_child + constructor) as u16)),
        }
        if heritage.is_some() {
            self.words.push(Op::Inherit.abc(dst, dst + 1, dst + 2));
        }
        // Allocate fresh keys for this definition before any computed
        // member expression, leaving the outer private scope in heritage.
        let mut next = private;
        if let Some(group) = layout.filter(|g| g.packed) {
            let table = self
                .region
                .name(depth + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.words.push(Op::NewArray.abc(table, 0, 0));
            self.words.push(Op::InitCell.abc(table, 0, group.key(0)));
            // Emit private names in ascending slot order. Skip intervening
            // computed keys and methods until their expressions are ready.
            let base = self.reverse.len();
            while let Some(i) = next {
                let Form::PrivateDecl { previous, slot, .. } = self.nodes[usize::from(i)].form
                else {
                    unreachable!()
                };
                self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
                self.reverse.push(usize::from(slot));
                next = previous;
            }
            let mut current = 0;
            while self.reverse.len() > base {
                let slot = self.reverse.pop().expect("private slot");
                let value = self
                    .region
                    .name(depth + 2, span)
                    .ok_or(Error::Limit(span))?
                    .register;
                for _ in current..slot {
                    self.words.push(Op::Elide.abc(table, 0, 0));
                }
                self.words.push(Op::PrivateName.abc(value, 0, 0));
                self.words.push(Op::Append.abc(table, value, 0));
                current = slot + 1;
            }
        }
        while let Some(i) = next {
            let Form::PrivateDecl { previous, slot, .. } = self.nodes[i as usize].form else {
                unreachable!()
            };
            let r = self
                .region
                .name(depth + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.words.push(Op::PrivateName.abc(r, 0, 0));
            self.store_key(layout.expect("private layout"), slot, r, depth + 2, span)?;
            next = previous;
        }
        let base = self.reverse.len();
        let mut instance =
            home.is_some() || fields.is_some_and(|id| self.children[id as usize].uses_home);
        while let Some(i) = last {
            let previous = match self.nodes[i].form {
                Form::ClassElement {
                    previous,
                    is_static,
                    ..
                } => {
                    instance |= !is_static;
                    previous
                }
                Form::FieldName { previous, .. } => previous,
                _ => unreachable!(),
            };
            self.reverse.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.reverse.push(i);
            last = previous;
        }
        if instance {
            let proto = self
                .region
                .name(depth + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            let word = self.text_word(span, Op::Text, proto, "prototype")?;
            self.words.push(word);
            self.words.push(Op::Get.abc(proto, dst, proto));
            if let Some(c) = home {
                self.words.push(Op::InitCell.abc(proto, 0, c));
            }
        }
        let scratch = depth + 1 + u16::from(instance);
        while self.reverse.len() > base {
            let i = self.reverse.pop().expect("element");
            if let Form::FieldName { key, index, .. } = self.nodes[i].form {
                let key = self.emit(key, scratch)?;
                self.words.push(Op::ToKey.abc(key, key, 0));
                self.store_key(layout.expect("computed key"), index, key, scratch + 1, span)?;
                continue;
            }
            let Form::ClassElement {
                backing,
                key,
                value,
                kind,
                is_static,
                ..
            } = self.nodes[i].form
            else {
                unreachable!()
            };
            let Form::Function(id) = self.nodes[value].form else {
                unreachable!()
            };
            let private_slot = match self.nodes[key].form {
                Form::PrivateMethod { slot } => Some(slot),
                _ => None,
            };
            let key = self.emit(key, scratch)?;
            self.words.push(Op::ToKey.abc(key, key, 0));
            let method = self
                .region
                .name(scratch + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            if let Some(slot) = backing {
                let group = layout.expect("auto-accessor layout");
                self.words.push(Op::PrivateName.abc(method, 0, 0));
                self.store_key(group, slot, method, scratch + 2, span)?;
                self.store_key(group, slot + 1, key, scratch + 2, span)?;
            }
            // A single ToPropertyKey supplies both methods and any inferred name.
            for offset in 0..=u16::from(backing.is_some()) {
                let id = id + usize::from(offset);
                let kind = if offset == 0 { kind } else { FieldKind::Setter };
                self.words.push(Op::Copy.abc(method, key, 0));
                let (make, install) = match kind {
                    FieldKind::Getter => (Op::GetterClosure, Op::ClassGetter),
                    FieldKind::Setter => (Op::SetterClosure, Op::ClassSetter),
                    _ => (Op::NamedClosure, Op::ClassMethod),
                };
                let target = if is_static { dst } else { dst + 1 };
                self.method_home(id, target);
                self.words
                    .push(make.indexed(method, (self.first_child + id) as u16));
                if let Some(slot) = private_slot {
                    self.store_key(
                        layout.expect("private method"),
                        slot + offset,
                        method,
                        scratch + 2,
                        span,
                    )?;
                } else {
                    self.words.push(install.abc(target, key, method));
                }
            }
        }
        if let Some(c) = cell {
            self.words.push(Op::InitCell.abc(dst, 0, c));
        }
        if let Some(id) = fields {
            let r = self
                .region
                .name(scratch, span)
                .ok_or(Error::Limit(span))?
                .register;
            if self.children[id as usize].uses_home {
                self.method_home(id as usize, dst + 1);
            }
            self.words
                .push(Op::Closure.indexed(r, (self.first_child + id as usize) as u16));
            self.words
                .push(Op::InitCell.abc(r, 0, layout.expect("instance fields").first));
        }
        if let Some(id) = statics {
            let r = self
                .region
                .name(depth + 1, span)
                .ok_or(Error::Limit(span))?
                .register;
            let receiver = self
                .region
                .name(depth + 2, span)
                .ok_or(Error::Limit(span))?
                .register;
            self.method_home(id as usize, dst);
            self.words
                .push(Op::Closure.indexed(r, (self.first_child + id as usize) as u16));
            self.words.push(Op::Copy.abc(receiver, dst, 0));
            self.words.push(Op::Call.abc(r, r, 0));
        }
        self.plan.strict = strict;
        Ok(dst)
    }
}
