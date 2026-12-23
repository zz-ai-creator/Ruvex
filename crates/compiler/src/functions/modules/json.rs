//! Validate JSON before lowering it to the literal subset of a default export.
//! Computed keys always create data properties, including "__proto__".
use super::*;
use alloc::string::String;

pub(super) fn prepare(
    limit: usize,
    input: &[ModuleSource<'_>],
    compile: impl FnOnce(&[ModuleSource<'_>]) -> Result<Program>,
) -> Result<Program> {
    if !input.iter().any(|m| m.specifier.ends_with(".json")) {
        return compile(input);
    }
    if input.len() > 256 {
        return Err(ModuleError::Limit);
    }
    let mut left = 1usize << 20;
    let mut modules = Vec::new();
    let mut sources = Vec::new();
    modules.try_reserve(input.len()).map_err(allocation)?;
    sources.try_reserve(input.len()).map_err(allocation)?;
    for m in input {
        left = left.checked_sub(m.source.len()).ok_or(ModuleError::Limit)?;
        sources.push(if m.specifier.ends_with(".json") {
            Some(lower(m.source, limit)?)
        } else {
            None
        });
    }
    for (m, s) in input.iter().zip(&sources) {
        modules.push(ModuleSource {
            specifier: m.specifier,
            source: s.as_deref().unwrap_or(m.source),
        });
    }
    compile(&modules)
}

pub(super) fn supported(links: &ModuleLinks) -> bool {
    let mut typed = [false; 1024];
    for attr in &links.attributes {
        if attr.key != b"type".map(u16::from) || attr.value != b"json".map(u16::from) {
            return false;
        }
        typed[attr.request] = true;
    }
    links
        .requests
        .iter()
        .zip(typed)
        .all(|(name, flag)| name.ends_with(&b".json".map(u16::from)) == flag)
}

// An empty lowered source marks invalid data. Report it only when linked,
// so unused entries cannot cause an unrelated module to fail.
fn lower(raw: &str, limit: usize) -> Result<String> {
    if raw.len() > limit {
        return Err(ModuleError::Limit);
    }
    let mut out = String::new();
    out.try_reserve(raw.len() * 2 + 16).map_err(allocation)?;
    out.push_str("export default ");
    let mut p = Reader { raw, pos: 0, out };
    if !p.value(0)? || p.peek().is_some() {
        p.out.clear()
    }
    Ok(p.out)
}
struct Reader<'a> {
    raw: &'a str,
    pos: usize,
    out: String,
}
impl Reader<'_> {
    fn byte(&self) -> Option<u8> {
        self.raw.as_bytes().get(self.pos).copied()
    }
    fn peek(&mut self) -> Option<u8> {
        while matches!(self.byte(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1
        }
        self.byte()
    }
    fn take(&mut self, b: u8) -> bool {
        if self.byte() != Some(b) {
            return false;
        }
        self.pos += 1;
        true
    }
    fn digits(&mut self) -> bool {
        let start = self.pos;
        while matches!(self.byte(), Some(b'0'..=b'9')) {
            self.pos += 1
        }
        self.pos != start
    }
    fn number(&mut self) -> bool {
        self.take(b'-');
        if !self.take(b'0') && !self.digits() {
            return false;
        }
        if self.take(b'.') && !self.digits() {
            return false;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            return self.digits();
        }
        true
    }
    fn string(&mut self) -> bool {
        if !self.take(b'"') {
            return false;
        }
        while let Some(b) = self.byte() {
            self.pos += 1;
            match b {
                b'"' => return true,
                0..=31 => return false,
                b'\\' => {
                    if self.take(b'u') {
                        for _ in 0..4 {
                            if !self.byte().is_some_and(|b| b.is_ascii_hexdigit()) {
                                return false;
                            }
                            self.pos += 1;
                        }
                    } else if self.byte().is_some_and(|b| br#""\/bfnrt"#.contains(&b)) {
                        self.pos += 1
                    } else {
                        return false;
                    }
                }
                _ => {}
            }
        }
        false
    }
    fn value(&mut self, depth: u8) -> Result<bool> {
        if depth >= 64 {
            return Err(ModuleError::Limit);
        }
        let Some(b) = self.peek() else {
            return Ok(false);
        };
        let start = self.pos;
        if b == b'{' || b == b'[' {
            let close = if b == b'{' { b'}' } else { b']' };
            self.pos += 1;
            self.out.push(b as char);
            if self.peek() != Some(close) {
                loop {
                    if b == b'{' {
                        self.peek();
                        let key = self.pos;
                        if !self.string() {
                            return Ok(false);
                        }
                        self.out.push('[');
                        self.out.push_str(&self.raw[key..self.pos]);
                        self.out.push_str("]:");
                        self.peek();
                        if !self.take(b':') {
                            return Ok(false);
                        }
                    }
                    if !self.value(depth + 1)? {
                        return Ok(false);
                    }
                    self.peek();
                    if !self.take(b',') {
                        break;
                    }
                    self.out.push(',');
                }
            }
            self.out.push(close as char);
            return Ok(self.take(close));
        }
        let valid = match b {
            b'"' => self.string(),
            b'-' | b'0'..=b'9' => self.number(),
            _ => ["true", "false", "null"].iter().any(|word| {
                if self.raw[start..].starts_with(word) {
                    self.pos += word.len();
                    true
                } else {
                    false
                }
            }),
        };
        if valid {
            self.out.push_str(&self.raw[start..self.pos]);
        }
        Ok(valid)
    }
}
