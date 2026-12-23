//! Private declarations cover the body, including keys before a declaration.
//! An extends expression can refer to an enclosing class but not the new body.
use super::*;
use alloc::borrow::Cow;

pub(super) struct PrivateDeclarations<'a> {
    pub(super) last: Option<u16>,
    start: u32,
    first_child: u16,
    names: Vec<(Cow<'a, str>, bool, u8)>,
}

impl<'a> PrivateDeclarations<'a> {
    pub(super) fn new(p: &Parser<'a>) -> Result<Self, Error> {
        Ok(Self {
            last: None,
            start: p.pos as u32,
            first_child: u16::try_from(p.functions.len()).map_err(|_| p.error(ErrorKind::Limit))?,
            names: Vec::new(),
        })
    }
    pub(super) fn declare(
        &mut self,
        p: &mut Parser<'a>,
        key: usize,
        keys: &mut u16,
        is_static: bool,
        accessor: Option<FieldKind>,
    ) -> Result<(), Error> {
        let span = p.nodes[key].span;
        let name = identifier_value(span.in_text(p.s).expect("private identifier"))?;
        let duplicate = Error {
            at: span.start,
            kind: ErrorKind::InvalidBinding,
        };
        if name == "#constructor" {
            return Err(duplicate);
        }
        let parts = match accessor {
            Some(FieldKind::Getter) => 1,
            Some(FieldKind::Setter) => 2,
            _ => 3,
        };
        let insert = match self.names.binary_search_by(|(k, _, _)| k.cmp(&name)) {
            Ok(index) => {
                let (_, side, prior) = &mut self.names[index];
                if *side != is_static || *prior & parts != 0 {
                    return Err(duplicate);
                }
                *prior |= parts;
                return Ok(());
            }
            Err(i) => i,
        };
        self.names
            .try_reserve(1)
            .map_err(|_| p.error(ErrorKind::Allocation))?;
        self.names.insert(insert, (name, is_static, parts));
        let slot = *keys;
        *keys = keys
            .checked_add(1)
            .ok_or_else(|| p.error(ErrorKind::Limit))?;
        let decl = p.push(
            span.start,
            Form::PrivateDecl {
                previous: self.last,
                slot,
                start: self.start,
                first_child: self.first_child,
            },
        )?;
        p.nodes[decl].span = span;
        self.last = Some(u16::try_from(decl).map_err(|_| p.error(ErrorKind::Limit))?);
        Ok(())
    }
}

impl Initializer<'_> {
    pub(super) fn private_key(&mut self, span: Span) -> Result<u16, Error> {
        self.parser.pos = span.end as usize;
        let key = self.parser.push(span.start, Form::Private)?;
        u16::try_from(key).map_err(|_| self.parser.error(ErrorKind::Limit))
    }
}

impl Parser<'_> {
    pub(crate) fn private_identifier(&mut self) -> Result<usize, Error> {
        let start = self.pos as u32;
        let id = script::identifier_prefix(&self.tail()[1..]).ok_or_else(|| Error {
            at: start + 1,
            kind: ErrorKind::InvalidToken,
        })?;
        self.pos += 1 + id.len();
        self.push(start, Form::Private)
    }

    pub(crate) fn check_private(&self) -> Result<(), Error> {
        self.check_private_with(core::iter::empty())
    }
    pub(crate) fn check_private_with<'a>(
        &self,
        names: impl Iterator<Item = &'a str>,
    ) -> Result<(), Error> {
        if !self.s.as_bytes().contains(&b'#') {
            return Ok(());
        }
        // The body range excludes heritage. Sort by spelling and start
        // offset so a large class never scans all declarations per use.
        struct Scope<'a> {
            key: Cow<'a, str>,
            start: u32,
            end: u32,
        }
        fn collect<'a>(
            s: &'a str,
            nodes: &[Node],
            children: &[Function],
            scopes: &mut Vec<Scope<'a>>,
        ) -> Result<(), Error> {
            for item in nodes {
                if let Form::Class { private, .. } = item.form {
                    let mut next = private;
                    while let Some(i) = next {
                        let node = nodes[i as usize];
                        let Form::PrivateDecl {
                            previous, start, ..
                        } = node.form
                        else {
                            unreachable!()
                        };
                        scopes.try_reserve(1).map_err(|_| Error {
                            at: start,
                            kind: ErrorKind::Allocation,
                        })?;
                        scopes.push(Scope {
                            key: identifier_value(node.span.in_text(s).expect("declaration"))?,
                            start,
                            end: item.span.end,
                        });
                        next = previous;
                    }
                }
            }
            for f in children {
                collect(s, &f.body.nodes, &f.body.functions, scopes)?;
            }
            Ok(())
        }
        fn check(
            s: &str,
            nodes: &[Node],
            children: &[Function],
            scopes: &[Scope],
        ) -> Result<(), Error> {
            for item in nodes {
                if matches!(item.form, Form::Private) {
                    let name = identifier_value(item.span.in_text(s).expect("private reference"))?;
                    let n = scopes.partition_point(|c| {
                        (c.key.as_ref(), c.start) <= (name.as_ref(), item.span.start)
                    });
                    if n == 0 || scopes[n - 1].key != name || scopes[n - 1].end < item.span.end {
                        return Err(Error {
                            at: item.span.start,
                            kind: ErrorKind::InvalidBinding,
                        });
                    }
                }
            }
            for f in children {
                check(s, &f.body.nodes, &f.body.functions, scopes)?;
            }
            Ok(())
        }
        let mut scopes = Vec::new();
        for name in names.filter(|name| name.starts_with('#')) {
            scopes
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            scopes.push(Scope {
                key: Cow::Borrowed(name),
                start: 0,
                end: self.s.len() as u32,
            });
        }
        collect(self.s, &self.nodes, &self.functions, &mut scopes)?;
        scopes.sort_unstable_by(|a, b| a.key.cmp(&b.key).then(a.start.cmp(&b.start)));
        // Nested classes may shadow an outer name. Keep the furthest
        // enclosing boundary for syntax checks. Binding picks the nearest.
        for i in 1..scopes.len() {
            if scopes[i - 1].key == scopes[i].key {
                scopes[i].end = scopes[i].end.max(scopes[i - 1].end);
            }
        }
        check(self.s, &self.nodes, &self.functions, &scopes)
    }
}
