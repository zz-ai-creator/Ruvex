//! Preserve the original coordinates and resolve escaped names exactly once
//! per token. String and numeric literal slices always retain their raw text.
use super::*;
use alloc::string::String;
use ruvex_syntax::{EnumerationTarget, Pattern, identifier_value};

#[derive(Default)]
pub(super) struct Source<'s> {
    pub raw: &'s str,
    pub originals: &'s [(usize, usize, u16)],
    decoded: Vec<(Span, String)>,
}

pub(super) trait Spelling {
    fn spelling<'s>(self, source: &'s Source<'_>) -> Option<&'s str>;
}

impl Spelling for Span {
    #[inline(never)]
    fn spelling<'s>(self, source: &'s Source<'_>) -> Option<&'s str> {
        if source.decoded.is_empty() {
            self.in_text(source.raw)
        } else {
            source.lookup(self)
        }
    }
}

impl<'s> Source<'s> {
    // Keep the search out of every raw span lookup in the compiler.
    #[inline(never)]
    fn lookup(&self, target: Span) -> Option<&str> {
        if let Ok(index) = self
            .decoded
            .binary_search_by_key(&target.start, |(s, _)| s.start)
        {
            let (span, name) = &self.decoded[index];
            if *span == target {
                return Some(name);
            }
        }
        target.in_text(self.raw)
    }

    pub fn new(
        raw: &'s str,
        nodes: &[Node],
        statements: &[Statement],
        children: &[Function],
    ) -> Result<Self, Error> {
        let mut source = Self {
            raw,
            decoded: Vec::new(),
            originals: &[],
        };
        if raw.as_bytes().contains(&b'\\') {
            source.collect(nodes, statements, children)?;
            source.decoded.sort_unstable_by_key(|(s, _)| s.start);
            source.decoded.dedup_by_key(|(s, _)| s.start);
        }
        Ok(source)
    }

    fn register(&mut self, span: Span) -> Result<(), Error> {
        let raw = span.in_text(self.raw).ok_or(Error::Unsupported(span))?;
        if let alloc::borrow::Cow::Owned(decoded) = identifier_value(raw).map_err(Error::Syntax)? {
            self.decoded.try_reserve(1).map_err(|_| Error::Allocation)?;
            self.decoded.push((span, decoded));
        }
        Ok(())
    }

    fn collect(
        &mut self,
        nodes: &[Node],
        statements: &[Statement],
        children: &[Function],
    ) -> Result<(), Error> {
        for node in nodes {
            match node.form {
                Form::Name
                | Form::Key
                | Form::Private
                | Form::PrivateDecl { .. }
                | Form::PrivateMethod { .. } => self.register(node.span)?,
                Form::Class {
                    name: Some(span), ..
                } => self.register(span)?,
                _ => {}
            }
        }
        for &statement in statements {
            match statement {
                Statement::Declare { name, .. }
                | Statement::Function { name, .. }
                | Statement::BindCatch(Some(name))
                | Statement::Pattern(Pattern::WriteName { target: name, .. })
                | Statement::Enumerate {
                    target: EnumerationTarget::Binding(_, name),
                    ..
                } => self.register(name)?,
                _ => {}
            }
        }
        for child in children {
            for &name in child.name.iter().chain(&child.bindings) {
                self.register(name)?;
            }
            let body = &child.body;
            self.collect(&body.nodes, &body.statements, &body.functions)?;
        }
        Ok(())
    }
}
