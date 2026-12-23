//! Keep traversal lowering and observable global property order out of
//! the ordinary function-body emitter.
use super::*;

impl Emitter<'_> {
    pub(crate) fn acquire_iterator(
        &mut self,
        area: Span,
        cursor: u8,
        test: u8,
        input: u8,
    ) -> Result<(), Error> {
        let receiver = cursor + 1;
        let next = self.text_word(area, Op::Text, test, "next")?;
        self.words.push(Op::Copy.abc(receiver, input, 0));
        self.words.push(Op::IteratorKey.abc(test, 0, 0));
        self.words.push(Op::Get.abc(cursor, receiver, test));
        self.words.push(Op::Call.abc(receiver, cursor, 0));
        self.words.push(Op::RequireObject.abc(receiver, 0, 0));
        self.words.push(next);
        self.words.push(Op::Get.abc(cursor, receiver, test));
        Ok(())
    }

    #[inline(never)]
    pub(super) fn enumerate(
        &mut self,
        statements: &[Statement],
        index: usize,
        out: u8,
        area: Span,
    ) -> Result<(), Error> {
        let stmt = statements[index];
        let Statement::Enumerate {
            values,
            asynchronous,
            target,
            source,
        } = stmt
        else {
            unreachable!("enumeration header")
        };
        let width = self.control.width;
        // Evaluate the source once with a lexical header still
        // uninitialized. Its closure must not see the first key.
        match target {
            EnumerationTarget::Binding(Kind::Let | Kind::Const, _) => {
                self.plan.advance(index - 1, stmt)
            }
            EnumerationTarget::Pattern(_, start) => self.plan.advance(start, stmt),
            _ => {}
        }
        let input = self.operand(source, width)?;
        self.plan.advance(index, stmt);
        let cursor = self.control.cursors as u8;
        self.control.cursors += if asynchronous {
            8
        } else if values {
            4
        } else {
            1
        };
        let key = self
            .region
            .name(width + 1, area)
            .ok_or(Error::Limit(area))?
            .register;
        let test = self
            .region
            .name(width + 2, area)
            .ok_or(Error::Limit(area))?
            .register;
        if values {
            // A call reads a contiguous method/receiver pair. Keep that pair
            // live across the loop, including when next is later overwritten.
            if asynchronous {
                self.acquire_async_iterator(area, cursor, test, input)?;
            } else {
                self.acquire_iterator(area, cursor, test, input)?;
            }
            let done = self.text_word(area, Op::Text, test, "done")?;
            let value = self.text_word(area, Op::Text, test, "value")?;
            self.control.iteration(&mut self.words, out, None, None);
            if asynchronous {
                control::await_step(
                    &mut self.words,
                    cursor,
                    key,
                    test,
                    done,
                    value,
                    control::SyncClose::Next,
                );
            } else {
                self.words.push(Op::Call.abc(key, cursor, 0));
            }
            self.words.push(Op::RequireObject.abc(key, 0, 0));
            self.words.push(done);
            self.words.push(Op::Get.abc(test, key, test));
            self.control.iterator_done(&mut self.words, test);
            self.words.push(value);
            self.words.push(Op::Get.abc(key, key, test));
            self.control.protect_iterator(&mut self.words, cursor + 2);
        } else {
            self.words.push(Op::Enumerate.abc(cursor, input, 0));
            self.control.iteration(&mut self.words, out, None, None);
            self.words.push(Op::NextKey.abc(key, cursor, 0));
            // Empty strings are keys. Only undefined ends a traversal.
            self.words.push(Op::Empty.abc(test, 0, 0));
            self.words.push(Op::StrictNe.abc(test, key, test));
            self.control.condition(&mut self.words, test);
        }
        match target {
            EnumerationTarget::Binding(kind, name) => {
                if kind != Kind::Var {
                    if let Some((first, last)) = self.plan.cell_range() {
                        self.words.push(Op::FreshCells.abc(0, first, last));
                    }
                }
                if let Some(Statement::Resource(a, _)) = statements.get(index + 1) {
                    self.register_resource(width, area, out, key, *a)?;
                    self.assign_declared(name, out + 4, kind)?;
                } else if kind == Kind::Var
                    && let Some(place) = self.object_lookup(name, width + 1)?
                {
                    self.write_scoped_var(name, key, place)?;
                } else {
                    self.assign_declared(name, key, kind)?;
                }
            }
            EnumerationTarget::Pattern(kind, start) => {
                if kind != Kind::Var {
                    if let Some((first, last)) = self.plan.cell_range() {
                        self.words.push(Op::FreshCells.abc(0, first, last));
                    }
                }
                self.unpack(statements, start..index, width + 1, area)?;
            }
            EnumerationTarget::Assignment { start, end } => {
                self.assign_pattern(start..end, width + 1, area)?;
            }
            EnumerationTarget::Place(place) => {
                let node = self.nodes[place];
                match node.form {
                    Form::Name => {
                        if let Some(place) = self.object_lookup(node.span, width + 1)? {
                            self.object_write(node.span, key, place)?;
                        } else {
                            self.store(node.span, key)?
                        }
                    }
                    Form::Call { .. } => {
                        self.emit(place, width + 2)?;
                        self.words.push(Exception::ReferenceError.raise());
                    }
                    Form::Property { base, key: field } => {
                        let r = self.reference(base, field, width + 2)?;
                        self.words.push(r.set(key, self.plan.strict));
                    }
                    _ => return Err(Error::Unsupported(node.span)),
                }
            }
        }

        Ok(())
    }

    #[inline(never)]
    pub(super) fn declare_script(&mut self, statements: &[Statement]) -> Result<(), Error> {
        // A restricted global function invalidates the entire declaration
        // phase before any new name becomes observable.
        if self.plan.evaluation && statements.iter().any(|s|matches!(s,Statement::Function{name,block:false,..} if name.spelling(self.source).is_some_and(|n|self.plan.restricted(n)))){
            self.words.push(Exception::TypeError.raise());
            return Ok(())
        }
        let declarations = self.plan.declarations(self.source, statements)?;
        let start = self.words.len();
        self.words
            .try_reserve(declarations.len() * 2)
            .map_err(|_| Error::Allocation)?;
        for (kind, span, function) in declarations {
            let name = span.spelling(self.source).expect("declaration");
            if self.plan.catch_variable(name).is_some()
                || (!self.plan.shared_binding(name) && !self.plan.catch_declaration(name))
                || self.plan.restricted(name)
            {
                continue;
            }
            let tag = match kind {
                Kind::Var if self.plan.evaluation => {
                    if function {
                        4
                    } else {
                        3
                    }
                }
                Kind::Var if function => 5,
                Kind::Var => 0,
                Kind::Let => 1,
                Kind::Const => 2,
            };
            let instruction = self.global(span, Op::DeclareName, tag)?;
            self.words.push(instruction);
        }
        // Check every declaration before publishing any binding. Reuse
        // the same key pool and charge a VM step per preflight operation.
        let end = self.words.len();
        if end - start > 1 {
            self.words.extend_from_within(start..end);
            for word in &mut self.words[start..end] {
                *word |= Op::DeclareName.abc(0x80, 0, 0);
            }
        }
        Ok(())
    }
}

impl Emitter<'_> {
    pub(crate) fn acquire_async_iterator(
        &mut self,
        area: Span,
        cursor: u8,
        test: u8,
        input: u8,
    ) -> Result<(), Error> {
        let receiver = cursor + 1;
        self.words.push(Op::Copy.abc(receiver, input, 0));
        self.words.push(Op::AsyncIteratorKey.abc(test, 0, 0));
        self.words.push(Op::Get.abc(cursor, receiver, test));
        self.words.push(Op::IsNullish.abc(cursor + 4, cursor, 0));
        self.words
            .push(Op::IfFalse.branch(cursor + 4, 2).expect("async"));
        self.words.push(Op::IteratorKey.abc(test, 0, 0));
        self.words.push(Op::Get.abc(cursor, receiver, test));
        self.words.push(Op::Call.abc(receiver, cursor, 0));
        self.words.push(Op::RequireObject.abc(receiver, 0, 0));
        let next = self.text_word(area, Op::Text, test, "next")?;
        self.words.push(next);
        self.words.push(Op::Get.abc(cursor, receiver, test));
        Ok(())
    }
}
