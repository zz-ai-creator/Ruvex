//! Bounded parser for the initial expression grammar. Reject unsupported syntax.

extern crate alloc;
use crate::Span;
use alloc::vec::Vec;
pub const MAX_BYTES: usize = 65536;
const MAX_DEPTH: u16 = 96;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ErrorKind {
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
}
#[derive(Debug)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub root: usize,
}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    nodes: Vec<Node>,
    heights: Vec<u16>,
}

pub fn parse(s: &str) -> Result<Tree, Error> {
    if s.len() > MAX_BYTES {
        return Err(Error {
            at: 0,
            kind: ErrorKind::Limit,
        });
    }
    let mut p = Parser {
        s,
        pos: 0,
        nodes: Vec::new(),
        heights: Vec::new(),
    };
    let root = p.expr(0, 0)?;
    p.skip();
    if p.take(";") {
        p.skip();
    }
    if p.pos != s.len() {
        return Err(p.error(ErrorKind::Trailing));
    }
    Ok(Tree {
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
    fn skip(&mut self) {
        while matches!(
            self.s.as_bytes().get(self.pos),
            Some(b' ' | b'\t' | b'\r' | b'\n' | 11 | 12)
        ) {
            self.pos += 1;
        }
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
            Form::Literal => 0,
            Form::Unary(_, n) => heights[n],
            Form::Binary(_, a, b) => heights[a].max(heights[b]),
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
        self.nodes.push(Node {
            span: Span {
                start,
                end: self.pos as u32,
            },
            form,
        });
        self.heights.push(height);
        Ok(n)
    }
    fn expr(&mut self, minimum: u8, depth: u16) -> Result<usize, Error> {
        if depth >= MAX_DEPTH {
            return Err(self.error(ErrorKind::Limit));
        }
        self.skip();
        let start = self.pos as u32;
        if self.tail().starts_with("++") || self.tail().starts_with("--") {
            return Err(self.error(ErrorKind::Expected));
        }
        let mut left = if self.take("(") {
            let n = self.expr(0, depth + 1)?;
            self.skip();
            if !self.take(")") {
                return Err(self.error(ErrorKind::Expected));
            }
            n
        } else if let Some(op) = ["!", "-", "+"].into_iter().find(|op| self.take(op)) {
            let value = self.expr(6, depth + 1)?;
            self.push(start, Form::Unary(op, value))?
        } else {
            let bytes = self.s.as_bytes();
            if bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
                if bytes[start as usize] == b'0'
                    && bytes.get(self.pos).is_some_and(u8::is_ascii_digit)
                {
                    return Err(self.error(ErrorKind::Expected));
                }
                while bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    self.pos += 1;
                }
                if self.take(".") {
                    while bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                        self.pos += 1;
                    }
                }
                if self.take("e") || self.take("E") {
                    if !self.take("-") {
                        self.take("+");
                    }
                    if !bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                        return Err(self.error(ErrorKind::Expected));
                    }
                    while bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                        self.pos += 1;
                    }
                }
            } else if !["true", "false", "null"].into_iter().any(|k| self.take(k)) {
                return Err(self.error(ErrorKind::Expected));
            }
            self.push(start, Form::Literal)?
        };
        loop {
            self.skip();
            if minimum == 0 && self.take("?") {
                let yes = self.expr(0, depth + 1)?;
                self.skip();
                if !self.take(":") {
                    return Err(self.error(ErrorKind::Expected));
                }
                let no = self.expr(0, depth + 1)?;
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
            let candidates = [
                ("===", 2),
                ("!==", 2),
                ("<=", 3),
                (">=", 3),
                ("<", 3),
                (">", 3),
                ("+", 4),
                ("-", 4),
                ("*", 5),
                ("/", 5),
                ("%", 5),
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
            if self.tail().starts_with("++") || self.tail().starts_with("--") {
                return Err(self.error(ErrorKind::Expected));
            }
            self.pos += op.len();
            let right = self.expr(prec + 1, depth + 1)?;
            left = self.push(start, Form::Binary(op, left, right))?;
        }
        Ok(left)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence_and_limits() {
        let t = parse("1 + 2 * 4 > 2 ? true : false").unwrap();
        assert!(matches!(t.nodes[t.root].form, Form::Choice { .. }));
        for s in [
            "0x",
            "01",
            "truefalse",
            "3 ? 1",
            "4--1",
            "++5",
            "1e",
            "0;5",
            "💧",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        assert_eq!(parse(&"1+".repeat(500)).unwrap_err().kind, ErrorKind::Limit);
    }
}
