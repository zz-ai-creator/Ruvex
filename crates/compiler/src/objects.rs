//! Object environment lookup for non-strict with statements.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum SavedWrite {
    Pair(u32),
    Strict,
}

impl Emitter<'_> {
    pub(super) fn scope_reg(&mut self, depth: u16, span: Span) -> Result<u8, Error> {
        Ok(self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register)
    }
    // A plain, unfiltered own data read needs no traps or repeated HasProperty.
    // The full path remains authoritative for misses and falsy values.
    pub(super) fn read_identifier(
        &mut self,
        span: Span,
        depth: u16,
        dst: u8,
    ) -> Result<bool, Error> {
        if self.objects.is_empty() && self.plan.objects.is_empty() {
            return Ok(false);
        }
        let name = span.spelling(self.source).ok_or(Error::Unsupported(span))?;
        // A closer direct eval can introduce a name after closure creation.
        // Do not probe inherited objects until the runtime checks that gap.
        if self.objects.is_empty() && self.plan.dynamic_chain {
            let Some(place) = self.object_lookup(span, depth)? else {
                return Ok(false);
            };
            self.object_read(span, dst, place)?;
            return Ok(true);
        }
        let source = if let Some(&(reg, scope)) = self.objects.last() {
            if self.plan.shadows_object(name, scope) {
                return Ok(false);
            }
            (Op::Copy, reg, 0)
        } else {
            let obj = &self.plan.objects[0];
            if self.plan.local_object_barrier(name) || obj.blocked.contains(&name) {
                return Ok(false);
            }
            (Op::LoadCell, obj.depth, obj.index)
        };
        let receiver = self.scope_reg(depth + 1, span)?;
        self.words.try_reserve(3).map_err(|_| Error::Allocation)?;
        self.words.push(source.0.abc(receiver, source.1, source.2));
        let probe = self.global(span, Op::ProbeScope, dst)?;
        self.words.push(probe);
        let success = self.words.len();
        self.words.push(0);
        let place = self
            .object_lookup(span, depth)?
            .ok_or(Error::Unsupported(span))?;
        self.object_read(span, dst, place)?;
        control::patch(span, &mut self.words, success, Op::IfTrue, dst)?;
        Ok(true)
    }
    pub(super) fn object_lookup(
        &mut self,
        span: Span,
        depth: u16,
    ) -> Result<Option<(u8, u8)>, Error> {
        let total = self.objects.len() + self.plan.objects.len();
        if total == 0 {
            return Ok(None);
        }
        let name = span.spelling(self.source).ok_or(Error::Unsupported(span))?;
        if self.objects.last().map_or_else(
            || self.plan.local_object_barrier(name),
            |&(_, inner)| self.plan.shadows_object(name, inner),
        ) {
            return Ok(None);
        }
        let base = self.scope_reg(depth + 1, span)?;
        let key = self.scope_reg(depth + 2, span)?;
        let test = self.scope_reg(depth + 3, span)?;
        let filter = self.scope_reg(depth + 4, span)?;
        if self.words.len() + 16 * total + 12 > ruvex_bytecode::MAX_WORDS {
            return Err(Error::Limit(span));
        }
        let mut shadowed = Vec::new();
        if self.plan.dynamic_chain {
            shadowed
                .try_reserve(self.plan.objects.len())
                .map_err(|_| Error::Allocation)?;
        }
        let mut done = Vec::new();
        done.try_reserve(total).map_err(|_| Error::Allocation)?;
        self.words
            .try_reserve(16 * total + 12)
            .map_err(|_| Error::Allocation)?;
        let text = self.global(span, Op::Text, key)?;
        self.words.push(text);
        for i in 0..total {
            let object = if i < self.objects.len() {
                let (object, scope) = self.objects[self.objects.len() - 1 - i];
                if self.plan.shadows_object(name, scope) {
                    break;
                }
                object
            } else {
                let obj = &self.plan.objects[i - self.objects.len()];
                if self.plan.local_object_barrier(name) || obj.blocked.contains(&name) {
                    break;
                }
                let (owner, index) = (obj.depth, obj.index);
                if self.plan.dynamic_chain {
                    let probe = self.scoped(
                        span,
                        Op::ShadowsScope,
                        test,
                        bindings::Cell {
                            depth: owner,
                            index,
                            constant: false,
                            identity: false,
                            parameter: false,
                            element: None,
                        },
                    )?;
                    self.words.push(probe);
                    shadowed.push(self.words.len());
                    self.words.push(0);
                }
                self.words.push(Op::LoadCell.abc(base, owner, index));
                base
            };
            self.words.push(Op::Has.abc(test, key, object));
            let absent = self.words.len();
            self.words.push(0);
            self.words.push(Op::UnscopablesKey.abc(filter, 0, 0));
            self.words.push(Op::Get.abc(filter, object, filter));
            self.words.push(Op::ObjectFlag.abc(test, filter, 0));
            self.words
                .push(Op::IfFalse.branch(test, 2).expect("no filter"));
            self.words.push(Op::Get.abc(test, filter, key));
            self.words
                .push(Op::IfTrue.branch(test, 2).expect("excluded"));
            self.words.push(Op::Copy.abc(base, object, 0));
            done.push(self.words.len());
            self.words.push(0);
            control::patch(span, &mut self.words, absent, Op::IfFalse, test)?;
        }
        for at in shadowed {
            control::patch(span, &mut self.words, at, Op::IfTrue, test)?;
        }
        self.words.push(Op::Empty.abc(base, 0, 0));
        for at in done {
            control::patch(span, &mut self.words, at, Op::Jump, 0)?
        }
        Ok(Some((base, key)))
    }
    pub(super) fn object_read(
        &mut self,
        span: Span,
        dst: u8,
        (base, key): (u8, u8),
    ) -> Result<(), Error> {
        let missing = self.words.len();
        self.words.push(0);
        self.checked_get(dst, base, key);

        let done = self.words.len();
        self.words.push(0);
        control::patch(span, &mut self.words, missing, Op::IfFalse, base)?;
        let word = match self.load(span, dst) {
            Err(Error::Unsupported(_)) => self.global(span, Op::LoadGlobal, dst)?,
            other => other?,
        };
        self.words.push(word);
        control::patch(span, &mut self.words, done, Op::Jump, 0)
    }
    // A proxy or the unscopables getter can change membership after resolution.
    fn checked_get(&mut self, dst: u8, base: u8, key: u8) {
        self.words.push(Op::Has.abc(dst, key, base));
        self.words.push(Op::IfFalse.branch(dst, 2).expect("absent"));
        self.words.push(Op::Get.abc(dst, base, key));
        self.words.push(Op::Jump.branch(0, 1).expect("read"));
        self.words.push(if self.plan.strict {
            Exception::ReferenceError.raise()
        } else {
            Op::Empty.abc(dst, 0, 0)
        });
    }
    pub(super) fn checked_set(&mut self, base: u8, key: u8, src: u8, test: u8) {
        self.words.push(Op::Has.abc(test, key, base));
        if self.plan.strict {
            self.words
                .push(Op::IfFalse.branch(test, 2).expect("absent"));
            self.words.push(Op::StrictSet.abc(base, key, src));
            self.words.push(Op::Jump.branch(0, 1).expect("written"));
            self.words.push(Exception::ReferenceError.raise());
        } else {
            self.words.push(Op::Set.abc(base, key, src));
        }
    }
    pub(super) fn reference_read(&mut self, dst: u8, (base, key): (u8, u8), fallback: u32, op: Op) {
        self.words.push(
            Op::IfFalse
                .branch(base, if op == Op::Get { 6 } else { 2 })
                .expect("fallback"),
        );
        if op == Op::Get {
            self.checked_get(dst, base, key)
        } else {
            self.words.push(op.abc(dst, base, key));
        }
        self.words.push(Op::Jump.branch(0, 1).expect("resolved"));
        self.words.push(fallback);
    }
    pub(super) fn saved_assignment(
        &mut self,
        target: Span,
        dst: u8,
        compound: bool,
        access: Access,
    ) -> Result<Option<(u32, u32)>, Error> {
        Ok(match access {
            Access::Cell(cell) if self.plan.scoped_access(cell) => {
                let resolve = self.scoped(target, Op::ScopedResolve, dst, cell)?;
                let put = self.scoped(target, Op::ScopedPut, dst, cell)?;
                Some((resolve, put))
            }
            Access::ScriptName | Access::Global
                if (!self.plan.strict && !compound)
                    || (self.plan.dynamic_chain
                        && (!self.plan.strict || matches!(access, Access::ScriptName))) =>
            {
                let op = if compound {
                    Op::CaptureLoose
                } else {
                    Op::ResolveLoose
                };
                let resolve = self.global(target, op, dst)?;
                let index = ruvex_bytecode::Decoded::decode(resolve)
                    .expect("name probe")
                    .bc();
                Some((resolve, Op::PutLoose.indexed(dst, index)))
            }
            _ => None,
        })
    }

    pub(super) fn save_write(
        &mut self,
        target: Span,
        slot: u8,
        compound: bool,
        access: Access,
    ) -> Result<Option<(u32, SavedWrite)>, Error> {
        if self.plan.strict
            && !compound
            && (matches!(access, Access::Global)
                || (!self.plan.dynamic_chain && matches!(access, Access::ScriptName)))
        {
            let op = if matches!(access, Access::Global) {
                Op::MissingGlobal
            } else {
                Op::MissingName
            };
            return Ok(Some((self.global(target, op, slot)?, SavedWrite::Strict)));
        }
        Ok(self
            .saved_assignment(target, slot, compound, access)?
            .map(|(resolve, put)| (resolve, SavedWrite::Pair(put))))
    }
    pub(super) fn commit_write(
        &mut self,
        target: Span,
        slot: u8,
        src: u8,
        write: SavedWrite,
    ) -> Result<(), Error> {
        match write {
            SavedWrite::Strict => {
                self.words
                    .push(Op::IfFalse.branch(slot, 1).expect("resolved"));
                self.words.push(Exception::ReferenceError.raise());
                self.store(target, src)
            }
            SavedWrite::Pair(put) => {
                if src != slot + 1 {
                    self.words.push(Op::Copy.abc(slot + 1, src, 0));
                }
                self.words.push(put);
                Ok(())
            }
        }
    }

    // When the object lookup misses, its key register is free to hold the
    // fallback binding. On a hit keep the original key and skip resolution.
    pub(super) fn with_fallback(
        &mut self,
        target: Span,
        (base, key): (u8, u8),
        compound: bool,
    ) -> Result<Option<SavedWrite>, Error> {
        let access = self
            .plan
            .resolve(target.spelling(self.source).expect("name"), target)?;
        let Some((resolve, put)) = self.save_write(target, key, compound, access)? else {
            return Ok(None);
        };
        self.words
            .push(Op::IfTrue.branch(base, 1).expect("object binding"));
        self.words.push(resolve);
        Ok(Some(put))
    }

    pub(super) fn object_write(
        &mut self,
        span: Span,
        src: u8,
        place: (u8, u8),
    ) -> Result<(), Error> {
        self.write_reference(span, src, place, None)
    }
    pub(super) fn write_reference(
        &mut self,
        span: Span,
        src: u8,
        (base, key): (u8, u8),
        fallback: Option<SavedWrite>,
    ) -> Result<(), Error> {
        self.words.push(
            Op::IfFalse
                .branch(base, if self.plan.strict { 6 } else { 3 })
                .expect("fallback"),
        );
        self.checked_set(base, key, src, base + 3);
        let done = self.words.len();
        self.words.push(0);
        if let Some(put) = fallback {
            self.commit_write(span, key, src, put)?;
        } else {
            self.store(span, src)?;
        }
        control::patch(span, &mut self.words, done, Op::Jump, 0)
    }
}
