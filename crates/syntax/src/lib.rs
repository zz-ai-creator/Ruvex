//! Bounded parser for the initial expression grammar. Reject unsupported syntax.
#![no_std]
extern crate alloc;
mod functions;
mod numeric;
mod object;
use alloc::vec::Vec;
pub use functions::{Function, FunctionKind};
pub use object::FieldKind;
use ruvex_source::Span;
pub const MAX_BYTES: usize = 65536;
const MAX_DEPTH: u16 = 96;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// A definite lexical failure, distinct from an unimplemented production.
    InvalidToken,
    InvalidBinding,
    Expected,
    Trailing,
    Limit,
    Allocation,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Error {
    pub at: u32,
    pub kind: ErrorKind,
}
#[derive(Clone, Copy, Debug)]
pub enum Form {
    Literal,
    This,
    Function(usize),
    Name,
    Key,
    Object {
        last: Option<usize>,
        duplicate: Option<Span>,
    },
    Spread {
        previous: Option<usize>,
        value: usize,
    },
    Field {
        previous: Option<usize>,
        key: usize,
        value: usize,
        kind: FieldKind,
    },
    Update {
        place: usize,
        increment: bool,
        prefix: bool,
    },
    Store {
        place: usize,
        rhs: usize,
        compound: Option<&'static str>,
    },
    Property {
        base: usize,
        key: usize,
    },
    Construct {
        callee: usize,
        last: Option<usize>,
    },
    Call {
        callee: usize,
        last: Option<usize>,
    },
    Argument {
        previous: Option<usize>,
        value: usize,
        spread: bool,
    },
    Array {
        last: Option<usize>,
    },
    Element {
        previous: Option<usize>,
        value: Option<usize>,
        spread: bool,
    },
    Assign {
        compound: Option<&'static str>,
        target: Span,
        rhs: usize,
    },
    Numeric {
        radix: u32,
        bigint: bool,
    },
    String,
    Unary(&'static str, usize),
    Binary(&'static str, usize, usize),
    Choice {
        condition: usize,
        yes: usize,
        no: usize,
    },
}
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub span: Span,
    pub form: Form,
    /// Syntactic binding writes during evaluation of this expression.
    /// Calls and accessors may still modify captured or global bindings.
    pub writes_binding: bool,
}
#[derive(Debug)]
pub struct Tree {
    /// A nested function may observe names on the global receiver.
    pub enumerates: bool,
    pub functions: Vec<Function>,
    pub nodes: Vec<Node>,
    pub root: usize,
}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    nodes: Vec<Node>,
    heights: Vec<u16>,
    functions: Vec<Function>,
    nesting: u16,
    level: u16,
    own_strict: bool,
    enumerates: bool,
    newline_at: Option<usize>,
    strict: bool,
}

mod script;
pub use script::{EnumerationTarget, Kind, Script, Statement, parse_script};

fn line_terminator(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}')
}

fn white_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\x0b' | '\x0c' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

fn escape_value(tail: &str, digits: usize) -> Option<(u32, usize)> {
    let (hex, consumed) = if digits == 4 && tail.starts_with('{') {
        let end = tail.find('}')?;
        (&tail[1..end], end + 1)
    } else {
        (tail.get(..digits)?, digits)
    };
    if hex.is_empty() {
        return None;
    }
    let mut value = 0u32;
    for b in hex.bytes() {
        value = value
            .checked_mul(16)?
            .checked_add(char::from(b).to_digit(16)?)?;
        if value > 0x10ffff {
            return None;
        }
    }
    Some((value, consumed))
}

/// Decode UTF-16 code units, including lone surrogates. The scanner uses
/// the same state machine with no output allocation.
pub fn string_units(literal: &str) -> Result<Vec<u16>, Error> {
    let mut p = Parser::new(literal)?;
    let mut units = Vec::new();
    units
        .try_reserve_exact(literal.len())
        .map_err(|_| p.error(ErrorKind::Allocation))?;
    p.quoted(Some(&mut units))?;
    if p.pos != literal.len() {
        return Err(p.error(ErrorKind::Trailing));
    }
    Ok(units)
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Result<Self, Error> {
        if s.len() > MAX_BYTES {
            return Err(Error {
                at: 0,
                kind: ErrorKind::Limit,
            });
        }
        Ok(Self {
            s,
            pos: 0,
            nodes: Vec::new(),
            heights: Vec::new(),
            functions: Vec::new(),
            nesting: 0,
            level: 0,
            own_strict: false,
            enumerates: false,
            newline_at: None,
            strict: false,
        })
    }
    fn quoted(&mut self, mut output: Option<&mut Vec<u16>>) -> Result<(), Error> {
        let quote = self
            .tail()
            .chars()
            .next()
            .ok_or_else(|| self.error(ErrorKind::Expected))?;
        if !matches!(quote, '\'' | '"') {
            return Err(self.error(ErrorKind::Expected));
        }
        self.pos += 1;
        loop {
            let invalid = ErrorKind::InvalidToken;
            let c = self
                .tail()
                .chars()
                .next()
                .ok_or_else(|| self.error(invalid))?;
            self.pos += c.len_utf8();
            if c == quote {
                return Ok(());
            }
            let value = match c {
                '\r' | '\n' => return Err(self.error(invalid)),
                '\\' => {
                    let e = self
                        .tail()
                        .chars()
                        .next()
                        .ok_or_else(|| self.error(invalid))?;
                    self.pos += e.len_utf8();
                    match e {
                        'u' | 'x' => {
                            let (value, used) =
                                escape_value(self.tail(), if e == 'u' { 4 } else { 2 })
                                    .ok_or_else(|| self.error(invalid))?;
                            self.pos += used;
                            value
                        }
                        '\r' => {
                            self.take("\n");
                            continue;
                        }
                        '\n' | '\u{2028}' | '\u{2029}' => continue,
                        '0' if !self
                            .tail()
                            .as_bytes()
                            .first()
                            .is_some_and(u8::is_ascii_digit) =>
                        {
                            0
                        }
                        '0'..='9' => return Err(self.error(ErrorKind::Expected)),
                        't' => 9,
                        'b' => 8,
                        'n' => 10,
                        'v' => 11,
                        'f' => 12,
                        'r' => 13,
                        _ => e as u32,
                    }
                }
                _ => c as u32,
            };
            if let Some(units) = output.as_deref_mut() {
                if value <= 0xffff {
                    units.push(value as u16)
                } else {
                    let trail = value - 0x10000;
                    units.push(0xd800 + (trail >> 10) as u16);
                    units.push(0xdc00 + (trail & 1023) as u16);
                }
            }
        }
    }
    fn skip(&mut self) -> Result<(), Error> {
        let mut line = false;
        loop {
            if self.tail().starts_with("//") || (self.pos == 0 && self.tail().starts_with("#!")) {
                self.pos += self
                    .tail()
                    .find(line_terminator)
                    .unwrap_or(self.tail().len());
            } else if self.take("/*") {
                let n = self
                    .tail()
                    .find("*/")
                    .ok_or_else(|| self.error(ErrorKind::InvalidToken))?;
                line |= self.tail()[..n].contains(line_terminator);
                self.pos += n + 2;
            } else if let Some(c) = self
                .tail()
                .chars()
                .next()
                .filter(|c| white_space(*c) || line_terminator(*c))
            {
                line |= line_terminator(c);
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if line {
            self.newline_at = Some(self.pos)
        }
        Ok(())
    }
    fn primary_error(&self) -> Error {
        let raw = self.tail();
        // At a primary-expression start, an identifier escape must be a
        // Unicode escape. Only reject known-invalid starts here. Keep
        // unknown Unicode identifier classes outside the supported subset.
        if raw.starts_with("#!") {
            return self.error(ErrorKind::InvalidToken);
        }
        if let Some(t) = raw.strip_prefix('#').unwrap_or(raw).strip_prefix('\\') {
            let Some((cp, _)) = t.strip_prefix('u').and_then(|s| escape_value(s, 4)) else {
                return self.error(ErrorKind::InvalidToken);
            };
            if cp < 128 && !matches!(cp as u8,b'a'..=b'z'|b'A'..=b'Z'|b'$'|b'_') {
                return self.error(ErrorKind::InvalidToken);
            }
        }
        self.error(ErrorKind::Expected)
    }
}

pub fn parse(s: &str) -> Result<Tree, Error> {
    let mut p = Parser::new(s)?;
    let root = p.sequence(0, true)?;
    p.skip()?;
    if p.take(";") {
        p.skip()?;
    }
    if p.pos != s.len() {
        return Err(p.error(ErrorKind::Trailing));
    }
    Ok(Tree {
        enumerates: p.enumerates,
        functions: p.functions,
        nodes: p.nodes,
        root,
    })
}
impl Parser<'_> {
    fn error(&self, kind: ErrorKind) -> Error {
        Error {
            at: self.pos as u32,
            kind,
        }
    }
    fn tail(&self) -> &str {
        &self.s[self.pos..]
    }
    fn take(&mut self, t: &str) -> bool {
        if self.tail().starts_with(t) {
            self.pos += t.len();
            true
        } else {
            false
        }
    }
    fn push(&mut self, start: u32, form: Form) -> Result<usize, Error> {
        let heights = &self.heights;
        let height = 1 + match form {
            Form::Element {
                previous, value, ..
            } => {
                previous
                    .map_or(1, |n| heights[n])
                    .max(value.map_or(1, |n| heights[n]))
                    - 1
            }
            Form::Array { last } | Form::Object { last, .. } => last.map_or(0, |n| heights[n]),
            Form::Field {
                previous,
                key,
                value,
                ..
            } => {
                heights[key]
                    .max(heights[value])
                    .max(previous.map_or(0, |n| heights[n]))
                    - 1
            }
            Form::Update { place, .. } => heights[place],
            Form::Store { place, rhs, .. } => heights[place].max(heights[rhs]),
            Form::Property { base, key } => heights[base].max(heights[key]),
            Form::Construct { callee, last } | Form::Call { callee, last } => {
                heights[callee].max(last.map_or(0, |n| heights[n]))
            }
            Form::Spread { previous, value }
            | Form::Argument {
                previous, value, ..
            } => heights[value].max(previous.map_or(0, |n| heights[n])) - 1,
            Form::Function(_)
            | Form::This
            | Form::Key
            | Form::Name
            | Form::Literal
            | Form::Numeric { .. }
            | Form::String => 0,
            Form::Unary(_, n) | Form::Assign { rhs: n, .. } => heights[n],
            // Lowering walks a binary left spine iteratively. Measure only
            // the maximum number of nested emitter calls.
            Form::Binary(_, a, b) => {
                let shared = u16::from(matches!(self.nodes[a].form, Form::Binary(..)));
                (heights[a] - shared).max(heights[b])
            }
            Form::Choice { condition, yes, no } => {
                heights[condition].max(heights[yes]).max(heights[no])
            }
        };
        if height > MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        let n = self.nodes.len();
        self.nodes
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        self.heights
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        // Children and list predecessors are in postorder. Summarize once
        // without recursing down either long chains or argument lists.
        let writes = |id: usize| self.nodes[id].writes_binding;
        let writes_binding = match form {
            Form::Assign { .. } | Form::Update { .. } | Form::Store { .. } => true,
            Form::Unary(_, x) => writes(x),
            Form::Property { base: a, key: b } | Form::Binary(_, a, b) => writes(a) || writes(b),
            Form::Choice { condition, yes, no } => writes(condition) || writes(yes) || writes(no),
            Form::Call { callee, last } | Form::Construct { callee, last } => {
                let target = self.nodes[callee];
                (matches!(target.form, Form::Name) && target.span.in_text(self.s) == Some("eval"))
                    || writes(callee)
                    || last.is_some_and(writes)
            }
            Form::Array { last } | Form::Object { last, .. } => last.is_some_and(writes),
            Form::Argument {
                previous, value, ..
            }
            | Form::Spread { previous, value } => writes(value) || previous.is_some_and(writes),
            Form::Element {
                previous, value, ..
            } => value.is_some_and(writes) || previous.is_some_and(writes),
            Form::Field {
                key,
                value,
                previous,
                ..
            } => writes(key) || writes(value) || previous.is_some_and(writes),
            Form::Function(_)
            | Form::This
            | Form::Key
            | Form::Name
            | Form::Literal
            | Form::Numeric { .. }
            | Form::String => false,
        };
        self.nodes.push(Node {
            writes_binding,
            span: Span {
                start,
                end: self.pos as u32,
            },
            form,
        });
        self.heights.push(height);
        Ok(n)
    }
    fn update(
        &mut self,
        start: u32,
        place: usize,
        increment: bool,
        prefix: bool,
    ) -> Result<usize, Error> {
        let item = self.nodes[place];
        if !matches!(item.form, Form::Property { .. } | Form::Name) {
            return Err(self.error(ErrorKind::Expected));
        }
        if self.strict
            && matches!(item.form, Form::Name)
            && matches!(item.span.in_text(self.s), Some("eval" | "arguments"))
        {
            return Err(Error {
                at: item.span.start,
                kind: ErrorKind::InvalidBinding,
            });
        }
        self.push(
            start,
            Form::Update {
                place,
                increment,
                prefix,
            },
        )
    }
    fn array(&mut self, start: u32, depth: u16) -> Result<usize, Error> {
        let mut last = None;
        loop {
            self.skip()?;
            if self.take("]") {
                break;
            }
            let at = self.pos as u32;
            let spread = self.take("...");
            let value = if !spread && self.tail().starts_with(',') {
                None
            } else {
                Some(self.expr(0, depth + 1)?)
            };
            last = Some(self.push(
                at,
                Form::Element {
                    previous: last,
                    value,
                    spread,
                },
            )?);
            if self.take("]") {
                break;
            }
            if !self.take(",") {
                return Err(self.error(ErrorKind::Expected));
            }
        }
        self.push(start, Form::Array { last })
    }
    fn arguments(&mut self, depth: u16) -> Result<Option<usize>, Error> {
        let mut last = None;
        loop {
            self.skip()?;
            if self.take(")") {
                break;
            }
            let at = self.pos as u32;
            let spread = self.take("...");
            let value = self.expr(0, depth + 1)?;
            last = Some(self.push(
                at,
                Form::Argument {
                    spread,
                    previous: last,
                    value,
                },
            )?);
            if self.take(")") {
                break;
            }
            if !self.take(",") {
                return Err(self.error(ErrorKind::Expected));
            }
        }
        Ok(last)
    }
    // The comma operator is available in Expression contexts, never in
    // individual call arguments, literal entries or declaration initializers.
    fn sequence(&mut self, depth: u16, allow_in: bool) -> Result<usize, Error> {
        self.skip()?;
        let start = self.pos as u32;
        let mut n = self.relation_expr(0, depth, allow_in)?;
        while self.take(",") {
            let right = self.relation_expr(0, depth, allow_in)?;
            n = self.push(start, Form::Binary(",", n, right))?;
        }
        Ok(n)
    }
    fn expr(&mut self, minimum: u8, depth: u16) -> Result<usize, Error> {
        self.relation_expr(minimum, depth, true)
    }
    fn relation_expr(&mut self, minimum: u8, depth: u16, allow_in: bool) -> Result<usize, Error> {
        if self.nesting + depth >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        self.skip()?;
        let start = self.pos as u32;
        if minimum == 0 && self.arrow_head()? {
            return self.function_context(start, depth, FunctionKind::Arrow, allow_in);
        }
        let mut post = false;
        let mut unary = false;
        let mut left = if self.tail().starts_with("++") || self.tail().starts_with("--") {
            let increment = self.tail().starts_with("++");
            self.pos += 2;
            let place = self.expr(12, depth + 1)?;
            self.update(start, place, increment, true)?
        } else if script::identifier_prefix(self.tail()) == Some("new") {
            self.pos += 3;
            self.skip()?;
            if self.tail().starts_with(['!', '+', '-', '~', '.'])
                || script::identifier_prefix(self.tail()) == Some("delete")
            {
                return Err(self.error(ErrorKind::Expected));
            }
            let callee = self.expr(13, depth + 1)?;
            let last = if self.take("(") {
                self.arguments(depth)?
            } else {
                None
            };
            self.push(start, Form::Construct { callee, last })?
        } else if script::identifier_prefix(self.tail()) == Some("function") {
            self.function(start, depth, FunctionKind::Expression)?
        } else if script::identifier_prefix(self.tail()) == Some("this") {
            self.pos += 4;
            self.push(start, Form::This)?
        } else if self.take("[") {
            self.array(start, depth)?
        } else if self.take("{") {
            self.object(start, depth)?
        } else if script::identifier_prefix(self.tail()) == Some("typeof") {
            self.pos += 6;
            unary = true;
            let value = self.expr(12, depth + 1)?;
            self.push(start, Form::Unary("typeof", value))?
        } else if script::identifier_prefix(self.tail()) == Some("delete") {
            self.pos += 6;
            unary = true;
            let value = self.expr(12, depth + 1)?;
            if self.strict && matches!(self.nodes[value].form, Form::Name) {
                return Err(Error {
                    at: start,
                    kind: ErrorKind::InvalidBinding,
                });
            }
            self.push(start, Form::Unary("delete", value))?
        } else if self.take("(") {
            let n = self.sequence(depth + 1, true)?;
            self.skip()?;
            if !self.take(")") {
                return Err(self.error(ErrorKind::Expected));
            }
            n
        } else if let Some(op) = ["!", "-", "+", "~"].into_iter().find(|op| self.take(op)) {
            unary = true;
            let value = self.expr(12, depth + 1)?;
            self.push(start, Form::Unary(op, value))?
        } else if self.tail().starts_with(['\'', '"']) {
            self.quoted(None)?;
            self.push(start, Form::String)?
        } else if self
            .s
            .as_bytes()
            .get(self.pos)
            .is_some_and(u8::is_ascii_digit)
            || (self.tail().starts_with('.')
                && self
                    .s
                    .as_bytes()
                    .get(self.pos + 1)
                    .is_some_and(u8::is_ascii_digit))
        {
            let form = self.numeric_token()?;
            self.push(start, form)?
        } else {
            let form = self.identifier(true)?;
            self.push(start, form)?
        };
        loop {
            self.skip()?;
            if minimum == 13 && !self.tail().starts_with(['.', '[']) {
                break;
            }
            if self.tail().starts_with("++") || self.tail().starts_with("--") {
                if self.newline_at == Some(self.pos) {
                    break;
                }
                let increment = self.tail().starts_with("++");
                self.pos += 2;
                left = self.update(start, left, increment, false)?;
                post = true;
                continue;
            }
            if post && self.tail().starts_with(['.', '[', '(']) {
                return Err(self.error(ErrorKind::Expected));
            }
            if self.take(".") {
                self.skip()?;
                let at = self.pos as u32;
                let name = script::identifier_prefix(self.tail())
                    .ok_or_else(|| self.error(ErrorKind::Expected))?;
                self.pos += name.len();
                let key = self.push(at, Form::Key)?;
                left = self.push(start, Form::Property { base: left, key })?;
                continue;
            }
            if self.take("[") {
                let key = self.sequence(depth + 1, true)?;
                if !self.take("]") {
                    return Err(self.error(ErrorKind::Expected));
                }
                left = self.push(start, Form::Property { base: left, key })?;
                continue;
            }
            if self.take("(") {
                let last = self.arguments(depth)?;
                left = self.push(start, Form::Call { callee: left, last })?;
                continue;
            }
            let compound = [
                ">>>", "<<", ">>", "+", "-", "**", "*", "/", "%", "|", "&", "^",
            ]
            .into_iter()
            .find(|op| {
                self.tail()
                    .strip_prefix(op)
                    .is_some_and(|s| s.starts_with('='))
            });
            if compound.is_some() && minimum > 0 {
                break;
            }
            if minimum == 0 && (compound.is_some() || self.assignment()) {
                if let Some(op) = compound {
                    self.pos += op.len() + 1
                }
                let target = self.nodes[left];
                if matches!(target.form, Form::Property { .. }) {
                    let rhs = self.relation_expr(0, depth + 1, allow_in)?;
                    return self.push(
                        start,
                        Form::Store {
                            place: left,
                            rhs,
                            compound,
                        },
                    );
                }
                if !matches!(target.form, Form::Name) {
                    return Err(self.error(ErrorKind::Expected));
                }
                if self.strict && matches!(target.span.in_text(self.s), Some("eval" | "arguments"))
                {
                    return Err(Error {
                        at: target.span.start,
                        kind: ErrorKind::InvalidBinding,
                    });
                }
                let rhs = self.relation_expr(0, depth + 1, allow_in)?;
                return self.push(
                    start,
                    Form::Assign {
                        target: target.span,
                        compound,
                        rhs,
                    },
                );
            }
            if minimum == 0 && self.take("?") {
                let yes = self.expr(0, depth + 1)?;
                self.skip()?;
                if !self.take(":") {
                    return Err(self.error(ErrorKind::Expected));
                }
                let no = self.relation_expr(0, depth + 1, allow_in)?;
                left = self.push(
                    start,
                    Form::Choice {
                        condition: left,
                        yes,
                        no,
                    },
                )?;
                continue;
            }
            let relation = match script::identifier_prefix(self.tail()) {
                Some("in") if allow_in => Some("in"),
                Some("instanceof") => Some("instanceof"),
                _ => None,
            };
            if let Some(op) = relation {
                if minimum > 7 {
                    break;
                }
                self.pos += op.len();
                let right = self.expr(8, depth + 1)?;
                left = self.push(start, Form::Binary(op, left, right))?;
                continue;
            }
            let candidates = [
                ("&&", 2),
                ("||", 1),
                ("===", 6),
                ("!==", 6),
                ("==", 6),
                ("!=", 6),
                (">>>", 8),
                (">>", 8),
                ("<<", 8),
                ("<=", 7),
                (">=", 7),
                ("<", 7),
                (">", 7),
                ("|", 3),
                ("^", 4),
                ("&", 5),
                ("+", 9),
                ("-", 9),
                ("**", 11),
                ("*", 10),
                ("/", 10),
                ("%", 10),
            ];
            let Some((op, prec)) = candidates
                .into_iter()
                .find(|(op, _)| self.tail().starts_with(op))
            else {
                break;
            };
            if prec < minimum {
                break;
            }
            if op == "**" && unary {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            self.pos += op.len();
            let right = self.relation_expr(prec + u8::from(op != "**"), depth + 1, allow_in)?;
            left = self.push(start, Form::Binary(op, left, right))?;
        }
        Ok(left)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trivia_and_script_boundaries() {
        for sep in ["\n", "\r", "\r\n", "\u{2028}", "\u{2029}"] {
            let mut script = alloc::string::String::from("#! first");
            script.push_str(sep);
            script.push_str(" { 1 /*");
            script.push_str(sep);
            script.push_str("*/ 2; } // tail");
            let s = parse_script(&script).unwrap();
            assert_eq!(s.statements.len(), 4);
            let Statement::Expression(i) = s.statements[2] else {
                panic!()
            };
            assert_eq!(s.nodes[i].span.in_text(&script), Some("2"));
        }
        assert_eq!(parse_script("1\n+2").unwrap().statements.len(), 1);
        for s in [
            "1 2",
            "1 /* gap */ 2",
            "1\n(2",
            "1\n[]",
            "1\n.2",
            "{",
            "}",
            "()",
            "true\n.",
        ] {
            assert!(parse_script(s).is_err(), "{s}");
        }
        assert!(parse_script("\u{feff}1\u{a0}+\u{3000}2").is_ok());
        assert!(parse_script("1\u{85}2").is_err());
    }
    #[test]
    fn distinguish_unsupported_from_definite_errors() {
        for src in [
            "/*",
            " #!",
            "#!\n#!",
            "'unterminated",
            "\\x41",
            "#\\u{21}",
            "\\u0023",
            r#""\u{110000}""#,
        ] {
            assert_eq!(
                parse_script(src).unwrap_err().kind,
                ErrorKind::InvalidToken,
                "{src}"
            );
        }
        for src in [
            "\\u0061",
            "function* f(){}",
            "'\\123'",
            "a.b =",
            "let [name] = x;",
        ] {
            assert_ne!(
                parse_script(src).unwrap_err().kind,
                ErrorKind::InvalidToken,
                "{src}"
            );
        }
    }
    #[test]
    fn postfix_operators_continue_across_lines() {
        for s in ["1\n(2)", "1\n[2]", "true\n.foo", "f(a,b,c,).return['x']()"] {
            assert_eq!(parse_script(s).unwrap().statements.len(), 1);
        }
        for s in ["f(,)", "f(1,,2)", "x.1", "x[1,]", "x..a", "x[]"] {
            assert!(parse_script(s).is_err(), "{s}");
        }
        let tree = parse("-x.a[0]").unwrap();
        let Form::Unary("-", i) = tree.nodes[tree.root].form else {
            panic!()
        };
        assert!(matches!(tree.nodes[i].form, Form::Property { .. }));
    }
    #[test]
    fn literal_code_units() {
        assert_eq!(
            string_units(r#""A\uD800\xFF\u{1f642}\uDC00""#).unwrap(),
            [65, 0xd800, 255, 0xd83d, 0xde42, 0xdc00]
        );
        assert_eq!(
            string_units("'\\\r\n\\t🌲\\0'").unwrap(),
            [9, 0xd83c, 0xdf32, 0]
        );
        assert_eq!(
            string_units("'\u{2028}\u{2029}'").unwrap(),
            [0x2028, 0x2029]
        );
        for s in [
            r#""\u12""#,
            r#""\u{z}""#,
            r#""\x{2}""#,
            "'a\nb'",
            "'á' 'b'",
            "'\\u🪻'",
        ] {
            assert!(string_units(s).is_err());
        }
    }
    #[test]
    fn precedence_and_limits() {
        let t = parse("1 + 2 * 4 > 2 ? true : false").unwrap();
        assert!(matches!(t.nodes[t.root].form, Form::Choice { .. }));
        for s in [
            "0x",
            "01",
            "true false",
            "3 ? 1",
            "4--1",
            "++5",
            "1e",
            "0;5",
            "💧",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        assert_eq!(
            parse(&"1+".repeat(500)).unwrap_err().kind,
            ErrorKind::Expected
        );
        assert_eq!(parse(&"!".repeat(500)).unwrap_err().kind, ErrorKind::Limit);
        assert!(parse(&("1+".repeat(500) + "1")).is_ok());
    }
}
