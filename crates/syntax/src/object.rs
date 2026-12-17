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

impl Parser<'_> {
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
            let mut kind = FieldKind::Named;
            let mut accessor = None;
            if let Some(word @ ("get" | "set")) = script::identifier_prefix(self.tail()) {
                let getter = word == "get";
                let initial = (self.pos, self.newline_at);
                self.pos += 3;
                self.skip()?;
                if self.tail().starts_with([':', ',', '}', '(']) {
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
            let key = if self.take("[") {
                kind = FieldKind::Computed;
                let index = self.expr(0, depth + 1)?;
                if !self.take("]") {
                    return Err(self.error(ErrorKind::Expected));
                }
                index
            } else if self.tail().starts_with(['\'', '"']) {
                self.quoted(None)?;
                let literal = &self.s[at as usize..self.pos];
                setter = string_units(literal)?
                    .into_iter()
                    .eq("__proto__".encode_utf16());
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
                let name = script::identifier_prefix(self.tail())
                    .ok_or_else(|| self.error(ErrorKind::Expected))?;
                setter = name == "__proto__";
                self.pos += name.len();
                self.push(at, Form::Key)?
            };
            self.skip()?;
            let value = if let Some(tag) = accessor {
                kind = tag;
                let method = self.function(at, depth + 1, FunctionKind::Method)?;
                let Form::Function(id) = self.nodes[method].form else {
                    unreachable!()
                };
                if self.functions[id].rest
                    || self.functions[id].parameters.len() != usize::from(tag == FieldKind::Setter)
                {
                    return Err(Error {
                        at,
                        kind: ErrorKind::InvalidBinding,
                    });
                }
                method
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
                self.function(at, depth + 1, FunctionKind::Method)?
            } else if kind == FieldKind::Named
                && matches!(self.nodes[key].form, Form::Key)
                && self.tail().starts_with([',', '}'])
            {
                // A shorthand entry refers to the lexical binding. Its name
                // is never the special colon form of a prototype setter.
                let saved = self.pos;
                self.pos = at as usize;
                self.identifier(false)?;
                let id = self.push(at, Form::Name)?;
                self.pos = saved;
                id
            } else {
                return Err(self.error(ErrorKind::Expected));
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
