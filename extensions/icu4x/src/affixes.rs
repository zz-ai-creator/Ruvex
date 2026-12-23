//! Currency and unit patterns and symbols from CLDR 48 (UNICODE-LICENSE.txt).
use super::parts::Sink;
use core::fmt;
use fixed_decimal::Sign;

fn exact(tag: &str, key: &str) -> Option<&'static str> {
    find(include_str!("affixes.tsv"), tag, key)
}
pub(super) fn find(mut rows: &'static str, tag: &str, key: &str) -> Option<&'static str> {
    while !rows.is_empty() {
        let middle = rows.len() >> 1;
        let start = rows.as_bytes()[..middle]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let (line, tail) = rows[start..].split_once('\n')?;
        let mut fields = line.trim_end_matches('\r').splitn(3, '\t');
        match (fields.next()?, fields.next()?).cmp(&(tag, key)) {
            core::cmp::Ordering::Equal => return fields.next(),
            core::cmp::Ordering::Greater => rows = &rows[..start],
            core::cmp::Ordering::Less => rows = tail,
        }
    }
    None
}
pub(super) fn lookup(mut tag: &str, key: &str) -> Option<&'static str> {
    loop {
        if let Some(value) = exact(tag, key) {
            return Some(value);
        }
        if tag == "root" {
            return None;
        }
        tag = parent(tag);
    }
}
pub(super) fn parent(tag: &str) -> &str {
    exact(tag, "parent")
        .or_else(|| tag.rsplit_once('-').map(|p| p.0))
        .unwrap_or("root")
}
pub(super) struct Currency<'a> {
    unit: &'a str,
    prefix: &'static str,
    suffix: &'static str,
    sign: &'static str,
    positive: bool,
}
impl<'a> Currency<'a> {
    pub(super) fn new(
        tag: &str,
        system: &str,
        (code, display, accounting): (&'a str, &str, bool),
        sign: Sign,
    ) -> Option<Self> {
        let unit = match display {
            "code" => code,
            "narrowSymbol" => lookup(tag, &alloc::format!("{code}*"))
                .or_else(|| lookup(tag, code))
                .unwrap_or(code),
            "symbol" => lookup(tag, code).unwrap_or(code),
            _ => return None,
        };
        let data = |name: &str| {
            lookup(tag, &alloc::format!("{system}:{name}"))
                .or_else(|| lookup(tag, &alloc::format!("latn:{name}")))
        };
        let pattern = accounting
            .then(|| data("accounting"))
            .flatten()
            .or_else(|| data("standard"))?;
        let (positive, negative) = pattern
            .split_once(';')
            .map_or((pattern, None), |(p, n)| (p, Some(n)));
        let selected = if sign == Sign::Negative {
            negative.unwrap_or(positive)
        } else {
            positive
        };
        let (prefix, suffix) = selected.split_once('@')?;
        let mark = match sign {
            Sign::Positive => data("plusSign").unwrap_or("+"),
            Sign::Negative if negative.is_none() || selected.contains('-') => {
                data("minusSign").unwrap_or("-")
            }
            _ => "",
        };
        Some(Self {
            unit,
            prefix,
            suffix,
            sign: mark,
            positive: sign == Sign::Positive,
        })
    }
    fn sign(&self, sink: &mut Sink<'_>) -> fmt::Result {
        for ch in self.sign.chars() {
            let kind = if matches!(ch, '\u{61c}' | '\u{200e}' | '\u{200f}') {
                "literal"
            } else if self.positive {
                "plusSign"
            } else {
                "minusSign"
            };
            sink.push(kind, ch.encode_utf8(&mut [0; 4]))?;
        }
        Ok(())
    }
    fn write(&self, sink: &mut Sink<'_>, pattern: &str) -> fmt::Result {
        for ch in pattern.chars() {
            match ch {
                '\u{a4}' => sink.push("currency", self.unit)?,
                '-' => self.sign(sink)?,
                _ => sink.push("literal", ch.encode_utf8(&mut [0; 4]))?,
            }
        }
        Ok(())
    }
    pub(super) fn before(&self, sink: &mut Sink<'_>) -> fmt::Result {
        if !self.prefix.contains('-') && !self.suffix.contains('-') {
            self.sign(sink)?
        }
        self.write(sink, self.prefix)?;
        if self.prefix.ends_with('\u{a4}') && self.unit.ends_with(char::is_alphabetic) {
            sink.push("literal", "\u{a0}")?
        }
        Ok(())
    }
    pub(super) fn after(&self, sink: &mut Sink<'_>) -> fmt::Result {
        if self.suffix.starts_with('\u{a4}') && self.unit.starts_with(char::is_alphabetic) {
            sink.push("literal", "\u{a0}")?
        }
        self.write(sink, self.suffix)
    }
}

pub(super) struct Unit(alloc::borrow::Cow<'static, str>);
impl Unit {
    pub(super) fn new(
        tag: &str,
        (unit, width): (&str, &str),
        category: icu_plurals::PluralCategory,
    ) -> Option<Self> {
        use icu_plurals::PluralCategory::*;
        let count = match category {
            One => "one",
            Two => "two",
            Few => "few",
            Many => "many",
            Zero => "zero",
            Other => "other",
        };
        let width = match width {
            "long" => "l",
            "narrow" => "n",
            _ => "s",
        };
        let pattern = |name: &str, count: &str| {
            let read = |w: &str| {
                lookup(tag, &alloc::format!("{w}:{count}:{name}"))
                    .or_else(|| lookup(tag, &alloc::format!("{w}:other:{name}")))
            };
            read(width).or_else(|| read("s"))
        };
        if let Some(value) = pattern(unit, count) {
            return Some(Self(value.into()));
        }
        let (top, bottom) = unit.split_once("-per-")?;
        let left = pattern(top, count)?;
        let right = pattern(bottom, "one")?.replace("{0}", "");
        let per = lookup(tag, &alloc::format!("{width}:per"))
            .or_else(|| lookup(tag, "s:per"))
            .unwrap_or("{0}/{1}");
        Some(Self(
            per.replace("{1}", right.trim()).replace("{0}", left).into(),
        ))
    }
    fn write(sink: &mut Sink<'_>, s: &str) -> fmt::Result {
        let label = s.trim();
        if label.is_empty() {
            return sink.push("literal", s);
        }
        let n = s.len() - s.trim_start().len();
        sink.push("literal", &s[..n])?;
        sink.push("unit", label)?;
        sink.push("literal", &s[n + label.len()..])
    }
    pub(super) fn before(&self, sink: &mut Sink<'_>) -> fmt::Result {
        Self::write(sink, self.0.split_once("{0}").map_or("", |p| p.0))
    }
    pub(super) fn after(&self, sink: &mut Sink<'_>) -> fmt::Result {
        Self::write(sink, self.0.split_once("{0}").map_or(&*self.0, |p| p.1))
    }
}
