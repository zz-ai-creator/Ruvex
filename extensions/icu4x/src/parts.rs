//! Flatten nested ICU number annotations without reparsing localized digits.
use alloc::{string::String, vec::Vec};
use core::fmt::{self, Write};
use icu_decimal::parts;
use writeable::{Part, PartsWrite, Writeable};

pub(super) struct Sink<'a> {
    text: String,
    parts: Option<&'a mut Vec<(&'static str, usize)>>,
    percent: Option<&'static [&'static str]>,
    power: bool,
    pub(super) compact: bool,
    pub(super) special: Option<(&'static str, &'static str)>,
    kind: &'static str,
}
impl Sink<'_> {
    pub(super) fn push(&mut self, kind: &'static str, s: &str) -> fmt::Result {
        if s.is_empty() {
            return Ok(());
        }
        if s.len() > 4096 - self.text.len() {
            return Err(fmt::Error);
        }
        self.text.try_reserve(s.len()).map_err(|_| fmt::Error)?;
        self.text.push_str(s);
        let Some(parts) = self.parts.as_mut() else {
            return Ok(());
        };
        if let Some((previous, end)) = parts.last_mut()
            && *previous == kind
        {
            *end = self.text.len();
        } else {
            parts.try_reserve(1).map_err(|_| fmt::Error)?;
            parts.push((kind, self.text.len()));
        }
        Ok(())
    }
}
impl Write for Sink<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.compact && self.kind == "literal" {
            for (i, ch) in s.char_indices() {
                self.push(
                    if ch.is_whitespace() || ch.is_control() {
                        "literal"
                    } else {
                        "compact"
                    },
                    &s[i..i + ch.len_utf8()],
                )?;
            }
            return Ok(());
        }
        if self.kind == "integer"
            && let Some((kind, symbol)) = self.special
        {
            return self.push(kind, symbol);
        }
        if matches!(
            self.kind,
            "plusSign" | "minusSign" | "exponentMinusSign" | "percentSign"
        ) {
            for (i, c) in s.char_indices() {
                let kind = if matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}') {
                    "literal"
                } else {
                    self.kind
                };
                self.push(kind, &s[i..i + c.len_utf8()])?;
            }
            Ok(())
        } else {
            self.push(self.kind, s)
        }
    }
}
impl PartsWrite for Sink<'_> {
    type SubPartsWrite = Self;
    fn with_part(
        &mut self,
        part: Part,
        mut f: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        if part == parts::INTEGER
            && !self.power
            && let Some(symbols) = self.percent
            && symbols[0] == "prefix"
        {
            self.percent_sign(symbols[2])?;
            self.push("literal", symbols[1])?;
            self.percent = None;
        }
        let previous = self.kind;
        self.kind = match part {
            parts::INTEGER if self.power => "exponentInteger",
            parts::MINUS_SIGN if self.power => "exponentMinusSign",
            parts::INTEGER => "integer",
            parts::FRACTION => "fraction",
            parts::DECIMAL => "decimal",
            parts::GROUP => "group",
            parts::MINUS_SIGN => "minusSign",
            parts::PLUS_SIGN => "plusSign",
            _ => "literal",
        };
        let result = f(self);
        self.kind = previous;
        result
    }
}
impl<'a> Sink<'a> {
    pub(super) fn new(
        mut parts: Option<&'a mut Vec<(&'static str, usize)>>,
        percent: Option<&'static [&'static str]>,
    ) -> Self {
        if let Some(v) = parts.as_mut() {
            v.clear()
        }
        Self {
            text: String::new(),
            parts,
            kind: "literal",
            percent,
            power: false,
            compact: false,
            special: None,
        }
    }
    fn percent_sign(&mut self, s: &str) -> fmt::Result {
        let previous = self.kind;
        self.kind = "percentSign";
        self.write_str(s)?;
        self.kind = previous;
        Ok(())
    }
    pub(super) fn mantissa(&mut self, value: &impl Writeable) -> Option<()> {
        value.write_to_parts(self).ok()
    }
    pub(super) fn exponent(&mut self, symbol: &str, value: &impl Writeable) -> Option<()> {
        self.push("exponentSeparator", symbol).ok()?;
        self.power = true;
        value.write_to_parts(self).ok()
    }
    pub(super) fn finish(mut self) -> Option<String> {
        if let Some(symbols) = self.percent {
            self.push("literal", symbols[1]).ok()?;
            self.percent_sign(symbols[2]).ok()?;
        }
        Some(self.text)
    }
}
