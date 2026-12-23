//! Validate JSON before lowering it to the literal subset of a default export.
//! Computed keys always create data properties, including "__proto__".
use super::*;
use alloc::string::String;

pub(super) fn prepare(
    limits: ModuleLimits,
    scripts: &[&str],
    input: &[ModuleSource<'_>],
    compile: impl FnOnce(&[ModuleSource<'_>]) -> Result<Program>,
) -> Result<Program> {
    if input.len() > 256 || scripts.len() > 256 - input.len() {
        return Err(ModuleError::Limit);
    }
    if !input.iter().any(|m| m.specifier.ends_with(".json")) {
        return compile(input);
    }
    // Raw JSON may shrink during lowering. Account for the original graph
    // before allocating, then independently bound the generated graph.
    let mut raw_left = limits.total;
    for script in scripts {
        raw_left = raw_left
            .checked_sub(script.len())
            .ok_or(ModuleError::Limit)?;
    }
    let mut generated_left = raw_left;
    for m in input {
        let n = m.source.len();
        raw_left = raw_left.checked_sub(n).ok_or(ModuleError::Limit)?;
        if m.specifier.ends_with(".json") {
            if n > limits.source {
                return Err(ModuleError::Limit);
            }
        } else {
            generated_left -= n;
        }
    }
    let mut modules = Vec::new();
    let mut sources = Vec::new();
    modules.try_reserve(input.len()).map_err(allocation)?;
    sources.try_reserve(input.len()).map_err(allocation)?;
    for m in input {
        sources.push(if m.specifier.ends_with(".json") {
            let text = lower(m.source, limits.source.min(generated_left))?;
            generated_left -= text.len();
            Some(text)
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

// Attributes are emitted in request order by the parser. Avoid a large
// per-recursion scratch table when following a deep module graph.
pub(super) fn request_type(links: &ModuleLinks, request: usize) -> Result<Option<&'static str>> {
    let start = links.attributes.partition_point(|a| a.request < request);
    let attr = links.attributes.get(start).filter(|a| a.request == request);
    let json = links.requests[request].ends_with(&b".json".map(u16::from));
    match attr {
        None if !json => Ok(None),
        Some(a)
            if a.key == b"type".map(u16::from)
                && links
                    .attributes
                    .get(start + 1)
                    .is_none_or(|next| next.request != request) =>
        {
            if a.value == b"bytes".map(u16::from) {
                Ok(Some("bytes"))
            } else if a.value == b"text".map(u16::from) {
                Ok(Some("text"))
            } else if json && a.value == b"json".map(u16::from) {
                Ok(Some("json"))
            } else {
                Err(ModuleError::UnsupportedAttributes)
            }
        }
        _ => Err(ModuleError::UnsupportedAttributes),
    }
}

pub(super) fn supported(links: &ModuleLinks) -> bool {
    (0..links.requests.len()).all(|i| request_type(links, i).is_ok())
}

// An empty lowered source marks invalid data. Report it only when linked,
// so unused entries cannot cause an unrelated module to fail.
fn lower(raw: &str, limit: usize) -> Result<String> {
    let mut p = Reader {
        raw,
        pos: 0,
        out: String::new(),
        limit,
        overflow: false,
    };
    p.emit("export default ")?;
    if !p.value(0)? || p.peek().is_some() {
        return Ok(String::new());
    }
    if p.overflow {
        return Err(ModuleError::Limit);
    }
    Ok(p.out)
}
struct Reader<'a> {
    raw: &'a str,
    pos: usize,
    out: String,
    limit: usize,
    overflow: bool,
}
impl Reader<'_> {
    // Keep validating after an overflow so malformed optional modules
    // retain deferred syntax errors without building any more output.
    fn emit(&mut self, fragment: &str) -> Result<()> {
        if self.overflow || fragment.len() > self.limit - self.out.len() {
            self.overflow = true;
        } else {
            self.out.try_reserve(fragment.len()).map_err(allocation)?;
            self.out.push_str(fragment);
        }
        Ok(())
    }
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
            self.emit(if b == b'{' { "{" } else { "[" })?;
            if self.peek() != Some(close) {
                loop {
                    if b == b'{' {
                        self.peek();
                        let key = self.pos;
                        if !self.string() {
                            return Ok(false);
                        }
                        self.emit("[")?;
                        self.emit(&self.raw[key..self.pos])?;
                        self.emit("]:")?;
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
                    self.emit(",")?;
                }
            }
            self.emit(if close == b'}' { "}" } else { "]" })?;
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
            self.emit(&self.raw[start..self.pos])?;
        }
        Ok(valid)
    }
}
