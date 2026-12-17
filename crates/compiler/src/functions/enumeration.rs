//! Keep traversal lowering and observable global property order out of
//! the ordinary function-body emitter.
use super::*;

impl Emitter<'_> {
    #[inline(never)]
    pub(super) fn enumerate(
        &mut self,
        stmt: Statement,
        index: usize,
        control: &mut control::Control,
        out: u8,
        area: Span,
    ) -> Result<(), Error> {
        let Statement::Enumerate { target, source } = stmt else {
            unreachable!("enumeration header")
        };
        let width = control.width;
        // Evaluate the source once with a lexical header still
        // uninitialized. Its closure must not see the first key.
        if matches!(
            target,
            EnumerationTarget::Binding(Kind::Let | Kind::Const, _)
        ) {
            self.plan.advance(index - 1, stmt);
        }
        let input = self.operand(source, width)?;
        self.plan.advance(index, stmt);
        let cursor = control.cursors as u8;
        control.cursors += 1;
        self.words.push(Op::Enumerate.abc(cursor, input, 0));
        control.iteration(&mut self.words, out, None, None);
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
        self.words.push(Op::NextKey.abc(key, cursor, 0));
        // Empty strings are keys. Only undefined ends a traversal.
        self.words.push(Op::Empty.abc(test, 0, 0));
        self.words.push(Op::StrictNe.abc(test, key, test));
        control.condition(&mut self.words, test);
        match target {
            EnumerationTarget::Binding(kind, name) => {
                if kind != Kind::Var {
                    if let Some((first, last)) = self.plan.cell_range() {
                        self.words.push(Op::FreshCells.abc(0, first, last));
                    }
                }
                self.assign_declared(name, key, kind)?;
            }
            EnumerationTarget::Place(place) => {
                let node = self.nodes[place];
                match node.form {
                    Form::Name => self.store(node.span, key)?,
                    Form::Property { base, key: field } => {
                        let receiver = self.emit(base, width + 2)?;
                        let prop = self.emit(field, width + 3)?;
                        let op = if self.plan.strict {
                            Op::StrictSet
                        } else {
                            Op::Set
                        };
                        self.words.push(op.abc(receiver, prop, key));
                    }
                    _ => return Err(Error::Unsupported(node.span)),
                }
            }
        }

        Ok(())
    }

    #[inline(never)]
    pub(super) fn declare_script(&mut self, statements: &[Statement]) -> Result<(), Error> {
        for (kind, span) in self.plan.declarations(self.source, statements)? {
            let name = span.in_text(self.source).expect("declaration");
            if self.plan.restricted(name) {
                continue;
            }
            let tag = match kind {
                Kind::Var => 0,
                Kind::Let => 1,
                Kind::Const => 2,
            };
            let instruction = self.global(span, Op::DeclareName, tag)?;
            self.words.push(instruction);
        }

        Ok(())
    }
}
