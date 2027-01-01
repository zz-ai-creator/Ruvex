//! Object literal entries retain key/value order, including duplicate keys.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Named,
    Computed,
    Prototype,
    Getter,
    Setter,
}

pub(super) struct MemberKey {
    pub at: u32,
    pub key: usize,
    pub kind: FieldKind,
    pub accessor: Option<FieldKind>,
    pub proto_name: bool,
    pub generator: bool,
    pub asynchronous: bool,
}

impl Parser<'_> {
    pub(super) fn member_key(
        &mut self,
        depth: u16,
        class: bool,
        field_only: bool,
    ) -> Result<MemberKey, Error> {
        let mut kind = FieldKind::Named;
        let mut asynchronous = false;
        if !field_only && script::identifier_prefix(self.tail()) == Some("async") {
            let old = (self.pos, self.newline_at);
            self.pos += 5;
            self.skip()?;
            if self.newline_at == Some(self.pos)
                || self.tail().starts_with(['(', ':', ',', '}', ';', '='])
            {
                (self.pos, self.newline_at) = old;
            } else {
                asynchronous = true;
            }
        }
        let generator = !field_only && self.take("*");
        if generator {
            self.skip()?;
        }
        let mut accessor = None;
        if !field_only
            && !asynchronous
            && !generator
            && let Some(word @ ("get" | "set")) = script::identifier_prefix(self.tail())
        {
            let getter = word == "get";
            let initial = (self.pos, self.newline_at);
            self.pos += 3;
            self.skip()?;
            if self.tail().starts_with([':', ',', '}', '(', '=', ';'])
                || (class && self.newline_at == Some(self.pos) && self.tail().starts_with('*'))
            {
                (self.pos, self.newline_at) = initial;
            } else {
                accessor = Some(if getter {
                    FieldKind::Getter
                } else {
                    FieldKind::Setter
                });
            }
        }
        let at = self.pos as u32;
        let mut setter = false;
        let key = if self.tail().starts_with('#') {
            if !class {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.private_identifier()?
        } else if self.take("[") {
            kind = FieldKind::Computed;
            let index = self.expr(0, depth + 1)?;
            if !self.take("]") {
                return Err(self.error(ErrorKind::Expected));
            }
            index
        } else if self.tail().starts_with(['\'', '"']) {
            self.quoted(None)?;
            let literal = &self.s[at as usize..self.pos];
            setter = quoted_key_matches(literal, "__proto__")?;
            self.push(at, Form::String)?
        } else if self
            .tail()
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
            || (self.tail().starts_with('.')
                && self
                    .tail()
                    .as_bytes()
                    .get(1)
                    .is_some_and(u8::is_ascii_digit))
        {
            let form = self.numeric_token()?;
            self.push(at, form)?
        } else {
            let name =
                script::identifier_prefix(self.tail()).ok_or_else(|| self.primary_error())?;
            setter = identifier::matches(name, "__proto__");
            self.pos += name.len();
            self.push(at, Form::Key)?
        };
        self.skip()?;
        if (generator || asynchronous) && !self.tail().starts_with('(') {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        Ok(MemberKey {
            generator,
            asynchronous,
            at,
            key,
            kind,
            accessor,
            proto_name: setter,
        })
    }

    pub(super) fn accessor(&mut self, at: u32, depth: u16, tag: FieldKind) -> Result<usize, Error> {
        let method = self.function(at, depth + 1, FunctionKind::Method)?;
        let Form::Function(id) = self.nodes[method].form else {
            unreachable!()
        };
        if self.functions[id].rest
            || self.functions[id].arity() != usize::from(tag == FieldKind::Setter)
        {
            return Err(Error {
                at,
                kind: ErrorKind::InvalidBinding,
            });
        }
        Ok(method)
    }
    pub(super) fn object(&mut self, start: u32, depth: u16) -> Result<usize, Error> {
        let mut last = None;
        let mut proto = false;
        let mut duplicate = None;
        loop {
            self.skip()?;
            if self.take("}") {
                break;
            }
            let at = self.pos as u32;
            if self.take("...") {
                let value = self.expr(0, depth + 1)?;
                last = Some(self.push(
                    at,
                    Form::Spread {
                        previous: last,
                        value,
                    },
                )?);
                if self.take("}") {
                    break;
                }
                if !self.take(",") {
                    return Err(self.error(ErrorKind::Expected));
                }
                continue;
            }
            let method_start = at;
            let MemberKey {
                at,
                key,
                mut kind,
                accessor,
                proto_name: setter,
                generator,
                asynchronous,
            } = self.member_key(depth, false, false)?;
            let value = if let Some(tag) = accessor {
                kind = tag;
                self.accessor(method_start, depth, tag)?
            } else if self.take(":") {
                if setter {
                    if proto {
                        duplicate = Some(self.nodes[key].span)
                    }
                    proto = true;
                    kind = FieldKind::Prototype;
                }
                self.expr(0, depth + 1)?
            } else if self.tail().starts_with('(') {
                self.function_context(
                    method_start,
                    depth + 1,
                    FunctionKind::Method,
                    true,
                    generator,
                    asynchronous,
                )?
            } else if kind == FieldKind::Named
                && matches!(self.nodes[key].form, Form::Key)
                && self.tail().starts_with([',', '}'])
            {
                // A shorthand entry refers to the lexical binding. Its name
                // is never the special colon form of a prototype setter.
                let saved = self.pos;
                self.pos = at as usize;
                // Shorthand reads an IdentifierReference, not a binding.
                // In this position a reserved word cannot start a different
                // expression. Report a definite syntax error for the key.
                let reference = self.identifier(true).map_err(|error| {
                    if error.kind == ErrorKind::Expected {
                        self.error(ErrorKind::InvalidBinding)
                    } else {
                        error
                    }
                })?;
                if !matches!(reference, Form::Name) {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                let id = self.push(at, Form::Name)?;
                self.pos = saved;
                id
            } else {
                // Assignment patterns and arrow parameters have their own
                // parser. A shorthand initializer cannot survive as a literal.
                return Err(self.error(ErrorKind::InvalidToken));
            };
            last = Some(self.push(
                at,
                Form::Field {
                    previous: last,
                    key,
                    value,
                    kind,
                },
            )?);
            // Methods and accessors finish at their closing brace.
            self.skip()?;
            if self.take("}") {
                break;
            }
            if !self.take(",") {
                return Err(self.error(ErrorKind::Expected));
            }
        }
        self.push(start, Form::Object { last, duplicate })
    }
}
