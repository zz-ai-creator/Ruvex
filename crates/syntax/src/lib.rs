//! Bounded parser for the initial expression grammar. Reject unsupported syntax.
#![no_std]
extern crate alloc;
mod classes;
mod functions;
mod identifier;
mod numeric;
mod regexp;
mod template;
pub use template::{template_units, template_units_with_limit};
mod operators;
pub use identifier::identifier_value;
use operators::Infix;
mod object;
use alloc::vec::Vec;
pub use classes::FieldKey;
pub use functions::{Function, FunctionKind, ParameterPattern};
pub use object::FieldKind;
use ruvex_source::Span;
pub const MAX_BYTES: usize = 65536;
pub const MAX_EXTENDED_BYTES: usize = 16 << 20;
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
pub enum Link {
    Property(usize),
    Call(Option<usize>),
}

impl Link {
    fn child(self) -> Option<usize> {
        match self {
            Self::Property(index) => Some(index),
            Self::Call(last) => last,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Form {
    RegExp,
    Literal,
    This,
    NewTarget,
    Import,
    ImportMeta,
    Super,
    Function(usize),
    Yield {
        value: Option<usize>,
        delegate: bool,
    },
    Class {
        name: Option<Span>,
        constructor: u16,
        // Use the same bounded index width as the constructor and children.
        heritage: Option<u16>,
        children: (u16, u16),
        last: Option<u16>,
        instance: Option<u16>,
        statics: Option<u16>,
        keys: u16,
        private: Option<u16>,
    },
    Private,
    PrivateDecl {
        previous: Option<u16>,
        start: u32,
        first_child: u16,
        slot: u16,
    },
    PrivateMethod {
        slot: u16,
    },
    InstallPrivate {
        key: u16,
        slot: u16,
        kind: FieldKind,
    },
    FieldName {
        previous: Option<usize>,
        key: usize,
        index: u16,
    },
    // Synthetic accessor bodies use an unspellable, per-class backing slot.
    AutoAccess {
        owner: u32,
        slot: u16,
        value: Option<usize>,
    },
    InitializeField {
        name: FieldKey,
        value: Option<usize>,
    },
    StaticBlock {
        body: usize,
    },
    ClassElement {
        backing: Option<u16>,
        previous: Option<usize>,
        key: usize,
        value: usize,
        kind: FieldKind,
        is_static: bool,
    },
    Name,
    Key,
    PatternStep(Pattern),
    Unpack {
        first: usize,
        end: usize,
        source: usize,
    },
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
    Chain {
        base: usize,
        link: Link,
        optional: bool,
        continuation: bool,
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
    Template {
        tag: Option<usize>,
        last: usize,
    },
    Part {
        previous: Option<usize>,
        value: Option<usize>,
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
    labels: Vec<(Span, bool)>,
    nesting: u16,
    level: u16,
    super_call: bool,
    await_reserved: bool,
    yield_reserved: bool,
    generator_body: bool,
    module: bool,
    async_body: bool,
    super_property: bool,
    uses_home: bool,
    new_target: bool,
    own_strict: bool,
    legacy_escape: Option<u32>,
    enumerates: bool,
    newline_at: Option<usize>,
    // The last non-empty trivia run can end a concise arrow body.
    trailing: (u32, u32),
    strict: bool,
}

mod script;
pub use script::modules::{
    ExportBinding, ImportAttribute, ImportBinding, ModuleLinks, parse_module,
    parse_module_with_limit,
};
pub use script::{
    EnumerationTarget, EvalContext, Kind, Pattern, Script, Statement, parse_eval_script,
    parse_lexical_eval, parse_scoped_eval, parse_script, parse_script_with_limit,
};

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

use ruvex_identifier::escape_value;

/// Decode UTF-16 code units, including lone surrogates. The scanner uses
/// the same state machine with no output allocation.
pub fn string_units(literal: &str) -> Result<Vec<u16>, Error> {
    string_units_with_limit(literal, MAX_BYTES)
}

/// Decode a quoted literal within a caller-selected source byte limit.
pub fn string_units_with_limit(literal: &str, limit: usize) -> Result<Vec<u16>, Error> {
    let mut p = Parser::bounded(literal, limit)?;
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

// The scanner already validated the complete quoted property name. Compare
// ASCII special names without allocating a second UTF-16 copy of a large key.
fn quoted_key_matches(literal: &str, word: &str) -> Result<bool, Error> {
    debug_assert!(word.is_ascii());
    let body = &literal[1..literal.len() - 1];
    let mut parser = Parser::bounded(body, body.len())?;
    let mut expected = word.bytes();
    while let Some(c) = parser.tail().chars().next() {
        parser.pos += c.len_utf8();
        let unit = if c == '\\' {
            let Some(unit) = parser.escape_unit()? else {
                continue;
            };
            unit
        } else {
            c as u32
        };
        if expected.next().map(u32::from) != Some(unit) {
            return Ok(false);
        }
    }
    Ok(expected.next().is_none())
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Result<Self, Error> {
        Self::bounded(s, MAX_BYTES)
    }
    fn bounded(s: &'a str, limit: usize) -> Result<Self, Error> {
        if s.len() > limit.min(MAX_EXTENDED_BYTES) {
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
            labels: Vec::new(),
            nesting: 0,
            level: 0,
            super_call: false,
            await_reserved: false,
            yield_reserved: false,
            generator_body: false,
            module: false,
            async_body: false,
            super_property: false,
            uses_home: false,
            new_target: false,
            own_strict: false,
            legacy_escape: None,
            enumerates: false,
            newline_at: None,
            trailing: (0, 0),
            strict: false,
        })
    }
    fn escape_unit(&mut self) -> Result<Option<u32>, Error> {
        let invalid = ErrorKind::InvalidToken;
        let e = self
            .tail()
            .chars()
            .next()
            .ok_or_else(|| self.error(invalid))?;
        self.pos += e.len_utf8();
        Ok(Some(match e {
            'u' | 'x' => {
                let (value, used) = escape_value(self.tail(), if e == 'u' { 4 } else { 2 })
                    .ok_or_else(|| self.error(invalid))?;
                self.pos += used;
                value
            }
            '\r' => {
                self.take("\n");
                return Ok(None);
            }
            '\n' | '\u{2028}' | '\u{2029}' => return Ok(None),
            '0' if !self
                .tail()
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit) =>
            {
                0
            }
            '0'..='9' => {
                if self.strict {
                    return Err(self.error(invalid));
                }
                self.legacy_escape.get_or_insert((self.pos - 2) as u32);
                if e >= '8' {
                    return Ok(Some(e as u32));
                }
                let mut n = e as u32 - 48;
                for _ in 0..if e <= '3' { 2 } else { 1 } {
                    let Some(&digit @ b'0'..=b'7') = self.s.as_bytes().get(self.pos) else {
                        break;
                    };
                    n = n * 8 + u32::from(digit - b'0');
                    self.pos += 1;
                }
                n
            }
            't' => 9,
            'b' => 8,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            _ => e as u32,
        }))
    }
    fn push_unit(units: &mut Vec<u16>, value: u32) {
        if value <= 0xffff {
            units.push(value as u16)
        } else {
            let trail = value - 0x10000;
            units.push(0xd800 + (trail >> 10) as u16);
            units.push(0xdc00 + (trail & 1023) as u16);
        }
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
                    let Some(unit) = self.escape_unit()? else {
                        continue;
                    };
                    unit
                }
                _ => c as u32,
            };
            if let Some(units) = output.as_deref_mut() {
                Self::push_unit(units, value);
            }
        }
    }
    #[inline(never)]
    fn skip(&mut self) -> Result<(), Error> {
        let before = self.pos as u32;
        self.skip_trivia()?;
        if self.pos as u32 != before {
            self.trailing = (before, self.pos as u32);
        }
        Ok(())
    }

    fn skip_trivia(&mut self) -> Result<(), Error> {
        let bytes = self.s.as_bytes();
        let start = self.pos == 0;
        while let Some(&b) = bytes.get(self.pos) {
            match b {
                b' ' | b'\t' => self.pos += 1,
                b'<' if !self.module && self.tail().starts_with("<!--") => {
                    return self.trivia(start);
                }
                b'-' if start && !self.module && self.tail().starts_with("-->") => {
                    return self.trivia(start);
                }
                b'\n'..=b'\r' | b'/' | 128..=255 => return self.trivia(start),
                b'#' if self.pos == 0 => return self.trivia(start),
                _ => break,
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn trivia(&mut self, start: bool) -> Result<(), Error> {
        let mut line = false;
        loop {
            if self.pos != 0 && self.tail().starts_with("#!") {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            // Script-only legacy comments. A block comment containing a line
            // terminator also permits a closing marker after its final delimiter.
            let html = !self.module
                && (self.tail().starts_with("<!--")
                    || ((start || line) && self.tail().starts_with("-->")));
            if html || self.tail().starts_with("//") || self.tail().starts_with("#!") {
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
        if raw.starts_with(['?', '>', ':', '&', '|'])
            || (raw.starts_with('.') && !raw.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
            || raw.starts_with("#!")
            || raw.starts_with(['=', ';', ')', ']'])
        {
            return self.error(ErrorKind::InvalidToken);
        }
        let skip = usize::from(raw.starts_with('#'));
        if let Some(index) = identifier::invalid_offset(&raw[skip..]) {
            return Error {
                kind: ErrorKind::InvalidToken,
                at: (self.pos + skip + index) as u32,
            };
        }
        self.error(ErrorKind::Expected)
    }
}

/// True only when the normal Script scanner consumes the whole source
/// without finding a token. Errors and oversized inputs require parsing.
pub fn is_trivia_only(source: &str) -> bool {
    let Ok(mut parser) = Parser::new(source) else {
        return false;
    };
    parser.skip_trivia().is_ok() && parser.pos == source.len()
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
    p.check_private()?;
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
        // A method can reference its home through a direct eval in an arrow.
        if self.super_property
            && let Form::Call { callee, .. } = form
            && matches!(self.nodes[callee].form, Form::Name)
            && identifier::matches(
                self.nodes[callee].span.in_text(self.s).expect("callee"),
                "eval",
            )
        {
            self.uses_home = true;
        }
        let heights = &self.heights;
        let height = 1 + match form {
            Form::Template { tag, last } => heights[last].max(tag.map_or(0, |i| heights[i])),
            Form::Part { previous, value }
            | Form::Element {
                previous, value, ..
            } => {
                previous
                    .map_or(1, |n| heights[n])
                    .max(value.map_or(1, |n| heights[n]))
                    - 1
            }
            Form::Class { heritage, last, .. } => heritage
                .map_or(0, |n| heights[usize::from(n)])
                .max(last.map_or(0, |n| heights[usize::from(n)])),
            Form::FieldName { previous, key, .. } => {
                heights[key].max(previous.map_or(0, |n| heights[n])) - 1
            }
            Form::AutoAccess { value, .. } | Form::InitializeField { value, .. } => {
                value.map_or(0, |n| heights[n])
            }
            Form::StaticBlock { .. }
            | Form::Private
            | Form::PrivateDecl { .. }
            | Form::PrivateMethod { .. }
            | Form::InstallPrivate { .. } => 0,
            Form::Array { last } | Form::Object { last, .. } => last.map_or(0, |n| heights[n]),
            Form::ClassElement {
                previous,
                key,
                value,
                ..
            }
            | Form::Field {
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
            Form::Chain { base, link, .. } => {
                heights[base].max(link.child().map_or(0, |id| heights[id]))
            }
            Form::Construct { callee, last } | Form::Call { callee, last } => {
                heights[callee].max(last.map_or(0, |n| heights[n]))
            }
            Form::Spread { previous, value }
            | Form::Argument {
                previous, value, ..
            } => heights[value].max(previous.map_or(0, |n| heights[n])) - 1,
            Form::Function(_)
            | Form::This
            | Form::Import
            | Form::ImportMeta
            | Form::NewTarget
            | Form::Super
            | Form::Key
            | Form::Name
            | Form::Literal
            | Form::Numeric { .. }
            | Form::RegExp
            | Form::String => 0,
            Form::PatternStep(_) => 0,
            Form::Unpack { source, .. } => heights[source],
            Form::Yield { value, .. } => value.map_or(0, |id| heights[id]),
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
            Form::Template { tag, last } => writes(last) || tag.is_some_and(writes),
            Form::PatternStep(_)
            | Form::Unpack { .. }
            | Form::Assign { .. }
            | Form::Update { .. }
            | Form::Store { .. } => true,
            // Guest code can change any captured binding while suspended.
            Form::Yield { .. } => true,
            Form::Unary("await", _) => true,
            Form::Unary(_, x) => writes(x),
            Form::Chain { base, link, .. } => writes(base) || link.child().is_some_and(writes),
            Form::Property { base: a, key: b } | Form::Binary(_, a, b) => writes(a) || writes(b),
            Form::Choice { condition, yes, no } => writes(condition) || writes(yes) || writes(no),
            Form::Call { callee, last } | Form::Construct { callee, last } => {
                let target = self.nodes[callee];
                (matches!(target.form, Form::Name)
                    && identifier::matches(target.span.in_text(self.s).expect("callee"), "eval"))
                    || writes(callee)
                    || last.is_some_and(writes)
            }
            Form::Class {
                heritage,
                last,
                statics,
                ..
            } => {
                statics.is_some()
                    || heritage.map(usize::from).is_some_and(writes)
                    || last.map(usize::from).is_some_and(writes)
            }
            Form::FieldName { previous, key, .. } => writes(key) || previous.is_some_and(writes),
            Form::AutoAccess { .. }
            | Form::InitializeField { .. }
            | Form::StaticBlock { .. }
            | Form::InstallPrivate { .. } => true,
            Form::Private | Form::PrivateDecl { .. } | Form::PrivateMethod { .. } => false,
            Form::Array { last } | Form::Object { last, .. } => last.is_some_and(writes),
            Form::Argument {
                previous, value, ..
            }
            | Form::Spread { previous, value } => writes(value) || previous.is_some_and(writes),
            Form::Part { previous, value }
            | Form::Element {
                previous, value, ..
            } => value.is_some_and(writes) || previous.is_some_and(writes),
            Form::ClassElement {
                previous,
                key,
                value,
                ..
            }
            | Form::Field {
                key,
                value,
                previous,
                ..
            } => writes(key) || writes(value) || previous.is_some_and(writes),
            Form::Function(_)
            | Form::This
            | Form::Import
            | Form::ImportMeta
            | Form::NewTarget
            | Form::Super
            | Form::Key
            | Form::Name
            | Form::Literal
            | Form::Numeric { .. }
            | Form::RegExp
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
    // A bare call in sloppy code is the web-compat target. It must be
    // evaluated before raising ReferenceError. Logical assignments require
    // simple targets even in sloppy code. Patterns are parsed separately.
    fn check_place(&self, index: usize, logical: bool) -> Result<(), Error> {
        let item = self.nodes[index];
        match item.form {
            Form::Property { .. } => Ok(()),
            Form::Name if !self.strict || !identifier::restricted(item.span, self.s) => Ok(()),
            Form::Call { callee, .. }
                if !self.strict
                    && !logical
                    && !matches!(self.nodes[callee].form, Form::Import | Form::Super) =>
            {
                Ok(())
            }
            _ => Err(Error {
                at: item.span.start,
                kind: ErrorKind::InvalidBinding,
            }),
        }
    }
    fn update(
        &mut self,
        start: u32,
        place: usize,
        increment: bool,
        prefix: bool,
    ) -> Result<usize, Error> {
        self.check_place(place, false)?;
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
            if self.tail().starts_with(',') {
                return Err(self.error(ErrorKind::InvalidToken));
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
        // Arrow lookahead and contextual words must compare the same raw
        // token. An escaped spelling can never introduce a keyword.
        let word = script::identifier_prefix(&self.s[self.pos..]);
        if word == Some("yield") && self.generator_body {
            if minimum != 0 {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.pos += 5;
            self.skip()?;
            // A bare yield is an AssignmentExpression, not a valid
            // conditional-expression test without parentheses.
            if self.tail().starts_with('?') {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            let empty = self.newline_at == Some(self.pos)
                || self.tail().is_empty()
                || self.tail().starts_with([',', ';', ':', ')', ']', '}']);
            let delegate = !empty && self.take("*");
            let value = if empty {
                None
            } else {
                Some(self.relation_expr(0, depth + 1, allow_in)?)
            };
            return self.push(start, Form::Yield { value, delegate });
        }
        if minimum == 0 && word == Some("async") {
            let old = (self.pos, self.newline_at);
            self.pos += 5;
            self.skip()?;
            let id = script::identifier_prefix(&self.s[self.pos..]);
            if self.newline_at != Some(self.pos) && self.arrow_head(id)? {
                let arrow = self.function_context(
                    start,
                    depth,
                    FunctionKind::Arrow,
                    allow_in,
                    false,
                    true,
                )?;
                self.skip()?;
                return Ok(arrow);
            }
            (self.pos, self.newline_at) = old;
        }
        if minimum == 0 && self.arrow_head(word)? {
            let arrow =
                self.function_context(start, depth, FunctionKind::Arrow, allow_in, false, false)?;
            self.skip()?;
            return Ok(arrow);
        }
        if minimum == 0 && self.tail().starts_with(['[', '{']) && self.pattern_ahead(false)? {
            let first = self.assignment_pattern(depth)?;
            let end = self.nodes.len();
            self.skip()?;
            if !self.assignment() {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let source = self.relation_expr(0, depth + 1, allow_in)?;
            return self.push(start, Form::Unpack { first, end, source });
        }
        let mut post = false;
        if minimum >= 13
            && (self.tail().starts_with(['!', '+', '-', '~'])
                || matches!(word, Some("delete" | "typeof" | "void")))
        {
            return Err(self.error(ErrorKind::Expected));
        }
        let mut unary = false;
        let mut left = if self.tail().starts_with('#') {
            if !allow_in || minimum > 7 {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let key = self.private_identifier()?;
            self.skip()?;
            if script::identifier_prefix(self.tail()) != Some("in") {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.pos += 2;
            let obj = self.expr(8, depth + 1)?;
            self.push(start, Form::Binary("#in", key, obj))?
        } else if self.tail().starts_with("++") || self.tail().starts_with("--") {
            let increment = self.tail().starts_with("++");
            self.pos += 2;
            let place = self.expr(12, depth + 1)?;
            self.update(start, place, increment, true)?
        } else if word == Some("import") {
            self.pos += 6;
            self.skip()?;
            if self.take(".") {
                self.skip()?;
                let key = script::identifier_prefix(self.tail());
                if matches!(key, Some("source" | "defer")) {
                    return Err(self.error(ErrorKind::Expected));
                }
                if !self.module || key != Some("meta") {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                self.pos += 4;
                self.push(start, Form::ImportMeta)?
            } else {
                if minimum >= 13 || !self.take("(") {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                let callee = self.push(start, Form::Import)?;
                let mut last: Option<usize> = None;
                loop {
                    self.skip()?;
                    if self.take(")") {
                        if last.is_none() {
                            return Err(self.error(ErrorKind::InvalidToken));
                        }
                        break;
                    }
                    if self.tail().starts_with("...") || self.tail().starts_with(",") {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                    if let Some(i) = last
                        && matches!(
                            self.nodes[i].form,
                            Form::Argument {
                                previous: Some(_),
                                ..
                            }
                        )
                    {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                    let at = self.pos as u32;
                    let value = self.expr(0, depth + 1)?;
                    last = Some(self.push(
                        at,
                        Form::Argument {
                            spread: false,
                            previous: last,
                            value,
                        },
                    )?);
                    if self.take(")") {
                        break;
                    }
                    if !self.take(",") {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                }
                self.push(start, Form::Call { callee, last })?
            }
        } else if word == Some("new") {
            self.pos += 3;
            self.skip()?;
            if self.tail().starts_with('.')
                && !self
                    .tail()
                    .as_bytes()
                    .get(1)
                    .is_some_and(u8::is_ascii_digit)
            {
                if !self.new_target {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                self.pos += 1;
                self.skip()?;
                if script::identifier_prefix(self.tail()) != Some("target") {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                self.pos += 6;
                self.push(start, Form::NewTarget)?
            } else {
                let callee = self.expr(13, depth + 1)?;
                let last = if self.take("(") {
                    self.arguments(depth)?
                } else {
                    None
                };
                self.push(start, Form::Construct { callee, last })?
            }
        } else if word == Some("class") {
            self.class(start, depth, false)?
        } else if word == Some("function")
            || (word == Some("async") && self.async_function_ahead()?)
        {
            self.function(start, depth, FunctionKind::Expression)?
        } else if word == Some("super") && !self.super_property {
            return Err(self.error(ErrorKind::InvalidBinding));
        } else if self.super_property && word == Some("super") {
            self.pos += 5;
            let callee = self.push(start, Form::Super)?;
            self.skip()?;
            if self.tail().starts_with("?.") || (!self.super_call && self.tail().starts_with('(')) {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            if self.super_call && minimum != 13 && self.take("(") {
                let last = self.arguments(depth)?;
                self.push(start, Form::Call { callee, last })?
            } else if self.tail().starts_with(['.', '[']) {
                self.uses_home = true;
                callee
            } else {
                return Err(self.error(ErrorKind::Expected));
            }
        } else if word == Some("this") {
            self.pos += 4;
            self.push(start, Form::This)?
        } else if self.take("[") {
            self.array(start, depth)?
        } else if self.take("{") {
            self.object(start, depth)?
        } else if word == Some("await") && self.async_body {
            if minimum >= 13 {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.pos += 5;
            unary = true;
            self.skip()?;
            if self.tail().is_empty() || self.tail().starts_with([';', ':', ',', ')', ']', '}']) {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            let operand = self.expr(12, depth + 1)?;
            self.push(start, Form::Unary("await", operand))?
        } else if matches!(word, Some("typeof" | "void")) {
            let op = if word == Some("void") {
                "void"
            } else {
                "typeof"
            };
            self.pos += op.len();
            unary = true;
            let value = self.expr(12, depth + 1)?;
            self.push(start, Form::Unary(op, value))?
        } else if word == Some("delete") {
            self.pos += 6;
            unary = true;
            let value = self.expr(12, depth + 1)?;
            if matches!(self.nodes[value].form,Form::Property{key,..} | Form::Chain{link:Link::Property(key),..} if matches!(self.nodes[key].form,Form::Private))
                || self.strict && matches!(self.nodes[value].form, Form::Name)
            {
                return Err(Error {
                    at: start,
                    kind: ErrorKind::InvalidBinding,
                });
            }
            self.push(start, Form::Unary("delete", value))?
        } else if self.take("(") {
            let n = self.sequence(depth + 1, true)?;
            self.skip()?;
            if self.tail().starts_with(';')
                || matches!(self.nodes[n].form, Form::Name)
                    && script::identifier_prefix(self.tail()).is_some()
            {
                return Err(self.error(ErrorKind::InvalidToken));
            }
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
        } else if self.take("/") {
            self.regexp()?;
            self.push(start, Form::RegExp)?
        } else if self.take("`") {
            self.template(start, depth, None)?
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
            let form = self.consume_identifier(
                word.ok_or_else(|| self.primary_error())?,
                true,
                self.await_reserved,
            )?;
            self.push(start, form)?
        };
        // Parentheses enter a fresh expression, so grouping permits mixing
        // coalescing and boolean operators without exposing a wrapper node.
        let mut coalescing = None;
        let mut chain = false;
        loop {
            self.skip()?;
            if matches!(
                self.s.as_bytes().get(self.pos),
                None | Some(b',' | b';' | b':' | b')' | b']' | b'}')
            ) {
                break;
            }
            // A following decimal digit starts the true arm of a conditional.
            let optional = self.tail().starts_with("?.")
                && !self
                    .tail()
                    .as_bytes()
                    .get(2)
                    .is_some_and(u8::is_ascii_digit);
            if chain && self.tail().starts_with('`') {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            if !post && self.take("`") {
                left = self.template(start, depth, Some(left))?;
                continue;
            }
            if optional && (minimum == 13 || post) {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            if (minimum == 13 && !self.tail().starts_with(['.', '[']))
                || (minimum == 14 && !optional && !self.tail().starts_with(['.', '[', '(']))
            {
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
            if optional || matches!(self.tail().as_bytes().first(), Some(b'.' | b'[' | b'(')) {
                if optional {
                    self.pos += 2;
                    self.skip()?;
                    if self.tail().starts_with('`') {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                }
                let segment = if self.take("[") {
                    let key = self.sequence(depth + 1, true)?;
                    if !self.take("]") {
                        return Err(self.error(ErrorKind::Expected));
                    }
                    Link::Property(key)
                } else if self.take("(") {
                    Link::Call(self.arguments(depth)?)
                } else {
                    if !optional {
                        self.pos += 1;
                    }
                    self.skip()?;
                    let key = if self.tail().starts_with('#') {
                        if matches!(self.nodes[left].form, Form::Super) {
                            return Err(self.error(ErrorKind::InvalidBinding));
                        }
                        self.private_identifier()?
                    } else {
                        let at = self.pos as u32;
                        let name = script::identifier_prefix(self.tail())
                            .ok_or_else(|| self.error(ErrorKind::InvalidToken))?;
                        self.pos += name.len();
                        self.push(at, Form::Key)?
                    };
                    Link::Property(key)
                };
                let form = if chain || optional {
                    Form::Chain {
                        base: left,
                        link: segment,
                        optional,
                        continuation: chain,
                    }
                } else {
                    match segment {
                        Link::Property(key) => Form::Property { base: left, key },
                        Link::Call(last) => Form::Call { callee: left, last },
                    }
                };
                chain |= optional;
                left = self.push(start, form)?;
                continue;
            }
            chain = false;
            // Valid arrow heads were consumed before postfix parsing.
            if self.tail().starts_with("=>") && matches!(self.nodes[left].form, Form::Call { .. }) {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            let Some(infix) = operators::infix(self.tail(), allow_in) else {
                break;
            };
            if let Infix::Assign(compound) = infix {
                if minimum > 0 {
                    break;
                }
                self.pos += compound.map_or(1, |op| op.len() + 1);
                let target = self.nodes[left];
                self.check_place(left, matches!(compound, Some("||" | "&&" | "??")))?;
                if matches!(target.form, Form::Property { .. } | Form::Call { .. }) {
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
            if let Infix::Conditional = infix {
                if minimum > 0 {
                    break;
                }
                self.pos += 1;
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
            let Infix::Binary(op, prec) = infix else {
                unreachable!()
            };
            if prec < minimum {
                break;
            }
            if op == "**" && unary {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            if prec <= 2 {
                let nullish = op == "??";
                if coalescing.is_some_and(|prior| prior != nullish) {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                coalescing = Some(nullish);
            }
            self.pos += op.len();
            let next = match op {
                "??" => 3,
                "**" => prec,
                _ => prec + 1,
            };
            let right = self.relation_expr(next, depth + 1, allow_in)?;
            left = self.push(start, Form::Binary(op, left, right))?;
        }
        Ok(left)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_keys_require_class_members_and_new_target_is_literal() {
        for src in [
            "({#x: 1})",
            "({get #x(){}})",
            "({set #x(v){}})",
            "({async *#m(){}})",
            "class C { #x; field = { #x(){} } }",
            r"function f(){new.t\u0061rget}",
            "function f(){new.other}",
        ] {
            assert!(
                matches!(
                    parse_script(src),
                    Err(Error {
                        kind: ErrorKind::InvalidBinding | ErrorKind::InvalidToken,
                        ..
                    })
                ),
                "{src}"
            );
        }
        for src in [
            "class C { #x; async *#m(){} f(){return {x:this.#x}} }",
            "function f(){return new /* gap */ . target}",
            "({'#x':1, ['#y']:2})",
        ] {
            assert!(parse_script(src).is_ok(), "{src}");
        }
    }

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
    fn legacy_tokens_observe_strictness_and_template_context() {
        for text in [
            r"'\123'",
            r"'\8'",
            r"'\08'",
            "077",
            "009.5e1",
            "08",
            "00.toString()",
        ] {
            assert!(parse_script(text).is_ok(), "{text}");
            assert_eq!(
                parse_script(&alloc::format!("'use strict';{text}"))
                    .unwrap_err()
                    .kind,
                ErrorKind::InvalidToken
            );
        }
        for text in [
            r"'\0';'use strict'",
            r"function f(){'\1'} 'use strict'",
            r"tag`\8`",
        ] {
            assert!(parse_script(text).is_ok(), "{text}");
        }
        for text in [
            r"'\8'; 'use strict'",
            r"function f(){'\123';'use strict'}",
            "00n",
            "08_0",
            "01e2",
        ] {
            assert_eq!(
                parse_script(text).unwrap_err().kind,
                ErrorKind::InvalidToken,
                "{text}"
            );
        }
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
        assert!(parse_script(r"\u0061").is_ok());
        for src in ["a +", "a.b =", "function f({ name = class extends {} }) {}"] {
            assert_ne!(
                parse_script(src).unwrap_err().kind,
                ErrorKind::InvalidToken,
                "{src}"
            );
        }
    }
    #[test]
    fn yield_grammar_is_local_to_the_generator_body() {
        let parsed = parse_script("function* f(){yield* [1];yield 2}").unwrap();
        assert!(parsed.functions[0].generator);
        assert!(
            parse_script("let yield=1; function* g(){function f(yield){return yield}yield f(2)}")
                .is_ok()
        );
        for src in [
            "function* f(yield){}",
            "function* g(a=yield 1){}",
            "class C{*constructor(){}}",
            "function* f(){let yield=1}",
            "function* f(){(yield 0)=1}",
            "function* g(){yield*;}",
        ] {
            assert!(parse_script(src).is_err(), "{src}");
        }
    }

    #[test]
    fn patterns_count_formals_separately_from_bound_names() {
        let src = "function f({ name }) {}";
        let tree = parse_script(src).unwrap();
        let f = &tree.functions[0];
        assert_eq!(f.arity(), 1);
        assert_eq!(f.bindings[0].in_text(src), Some("name"));
        let tree = parse_script("([a,b],{n},[]={},...r)=>n").unwrap();
        let f = &tree.functions[0];
        assert_eq!(f.arity(), 4);
        assert_eq!(f.bindings.len(), 4);
        assert_eq!(f.patterns[0].bindings_end, 2);
        assert_eq!(f.patterns[1].bindings_end, 3);
        assert_eq!(f.patterns[2].bindings_end, 3);
        assert!(f.defaults[2].is_some());
        assert_eq!(f.parameter_nodes + 1, f.body.nodes.len());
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
    fn control_headers_require_parentheses_and_expressions() {
        for s in [
            "while true break;",
            "for i;;){}",
            "while({1}){}",
            "for(;;{x++;}){}",
            "for({x=0;x++;};;){}",
        ] {
            assert_eq!(
                parse_script(s).err().unwrap().kind,
                ErrorKind::InvalidToken,
                "{s}"
            );
        }
        for s in ["while({1:0}) break;", "for(;false;{x}){}", "({x=1}=obj)"] {
            assert!(parse_script(s).is_ok(), "{s}");
        }
    }
    #[test]
    fn bounded_script_retains_wide_error_offsets() {
        let mut s = " ".repeat(MAX_BYTES + 9);
        s.push(')');
        assert_eq!(parse_script(&s).err().unwrap().kind, ErrorKind::Limit);
        assert_eq!(
            parse_script_with_limit(&s, s.len()).err().unwrap().at as usize,
            MAX_BYTES + 9
        );
        assert_eq!(
            parse_script_with_limit("42", 1).err().unwrap().kind,
            ErrorKind::Limit
        );
        assert!(parse_script_with_limit("42", 2).is_ok());
        assert_eq!(
            parse_script_with_limit(&" ".repeat(MAX_EXTENDED_BYTES + 1), usize::MAX)
                .err()
                .unwrap()
                .kind,
            ErrorKind::Limit
        );
    }
    #[test]
    fn precedence_and_limits() {
        let t = parse("1 + 2 * 4 > 2 ? true : false").unwrap();
        assert!(matches!(t.nodes[t.root].form, Form::Choice { .. }));
        for s in [
            "0x",
            "01n",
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
    #[test]
    fn admitted_literal_bounds_and_special_keys() {
        let body = "a".repeat(MAX_BYTES + 1);
        let literal = alloc::format!("'{body}'");
        assert!(string_units(&literal).is_err());
        assert!(template_units(&body, false).is_err());
        assert!(string_units_with_limit(&literal, literal.len() - 1).is_err());
        assert!(template_units_with_limit(&body, true, body.len() - 1).is_err());
        let over = "a".repeat(MAX_EXTENDED_BYTES + 1);
        assert!(template_units_with_limit(&over, true, usize::MAX).is_err());
        assert!(string_units_with_limit(&alloc::format!("'{over}'"), usize::MAX).is_err());
        assert!(quoted_key_matches(r#"'__pr\u006fto__'"#, "__proto__").unwrap());
        assert!(quoted_key_matches("'con\\\r\nstructor'", "constructor").unwrap());
        assert!(!quoted_key_matches(r#"'prototype\0'"#, "prototype").unwrap());
    }
}
