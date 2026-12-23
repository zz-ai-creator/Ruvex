use super::*;
pub(super) mod set;
use Error::{Invalid, Limit, Unsupported};

struct Builder<'a> {
    mode: u8,
    expansion: usize,
    s: &'a str,
    p: Pattern,
    named_refs: Vec<(usize, alloc::string::String)>,
    path_units: usize,
    legacy_captures: usize,
    named_escapes: bool,
    paths: Vec<(usize, Vec<(usize, usize)>)>,
}

// Outside Unicode mode a decimal escape can be a forward reference or
// a legacy octal escape. Count only unescaped groups outside classes.
fn legacy_groups(body: &str) -> (usize, bool) {
    let mut s = body.as_bytes();
    let mut class = false;
    let mut count = 0;
    let mut named = false;
    while let Some((&byte, tail)) = s.split_first() {
        s = tail;
        match byte {
            b'\\' => s = s.get(1..).unwrap_or_default(),
            b'[' => class = true,
            b']' => class = false,
            b'(' if !class => {
                if !s.starts_with(b"?") {
                    count += 1;
                } else if s.starts_with(b"?<") && !matches!(s.get(2), Some(b'=' | b'!')) {
                    named = true;
                    count += 1;
                }
            }
            _ => {}
        }
    }
    (count, named)
}

impl Pattern {
    /// Compile a pattern body without slash delimiters. The caller manages
    /// lastIndex and global iteration. No capture values are materialized.
    pub fn compile(source: &str, flags: &str) -> Result<Self> {
        if source.len() > 65536 {
            return Err(Limit);
        }
        let mut seen = 0u16;
        for c in flags.chars() {
            let bit = 1 << "dgimsuvy".find(c).ok_or(Invalid)?;
            if seen & bit != 0 {
                return Err(Invalid);
            }
            seen |= bit;
        }
        if flags.contains('v') && flags.contains('u') {
            return Err(Invalid);
        }
        let (legacy_captures, named_escapes) = if flags.contains(['u', 'v']) {
            (0, true)
        } else if source.contains('\\') {
            legacy_groups(source)
        } else {
            (0, false)
        };
        let mode = (u8::from(flags.contains('i')) * IGNORE_CASE)
            | (u8::from(flags.contains('m')) * MULTILINE)
            | (u8::from(flags.contains('s')) * DOT_ALL);
        let mut b = Builder {
            expansion: 0,
            mode,
            legacy_captures,
            named_escapes,
            s: source,
            named_refs: Vec::new(),
            path_units: 0,
            paths: Vec::new(),
            p: Self {
                plan: runs::Plan::Ordered,
                code: Vec::new(),
                members: Vec::new(),
                singles: Vec::new(),
                flags: mode,
                modes: Vec::new(),
                unicode: flags.contains(['u', 'v']),
                unicode_sets: flags.contains('v'),
                steps: Vec::new(),
                sticky: flags.contains('y'),
                captures: 0,
                targets: Vec::new(),
                assertions: false,
                counters: 0,
                names: Vec::new(),
            },
        };
        b.expression()?;
        if !b.s.is_empty() {
            return Err(Invalid);
        }
        // Adjacent occurrences of the same name must be separated by an
        // alternative of a common enclosing disjunction.
        b.paths.sort_unstable_by(|(a, _), (z, _)| {
            b.p.names[*a].1.cmp(&b.p.names[*z].1).then(a.cmp(z))
        });
        for pair in b.paths.windows(2) {
            let (a, left) = &pair[0];
            let (z, right) = &pair[1];
            if b.p.names[*a].1 == b.p.names[*z].1
                && !left
                    .iter()
                    .zip(right)
                    .any(|(l, r)| l.0 == r.0 && l.1 != r.1)
            {
                return Err(Invalid);
            }
        }
        if b.p.targets.iter().any(|&id| id >= b.p.captures) {
            // Annex B can reinterpret out-of-range decimal escapes as octal.
            return Err(if b.p.unicode { Invalid } else { Unsupported });
        }
        if !b.named_refs.is_empty() {
            let base = b.p.targets.len();
            for (i, _) in &b.paths {
                push(&mut b.p.targets, b.p.names[*i].0 - 1)?;
            }
            for (pc, key) in b.named_refs.drain(..) {
                let lo = b.paths.partition_point(|(i, _)| b.p.names[*i].1 < key);
                let hi = b.paths.partition_point(|(i, _)| b.p.names[*i].1 <= key);
                if lo == hi {
                    return Err(if b.p.unicode || !b.p.names.is_empty() {
                        Invalid
                    } else {
                        Unsupported
                    });
                }
                b.p.code[pc] = Op::Reference(base + lo, base + hi);
            }
        }
        b.emit(Op::Accept)?;
        b.p.plan = b.p.execution_plan();
        Ok(b.p)
    }
}

// Inspect the text after an opening brace without consuming legacy literals.
fn bounds(s: &str) -> Result<Option<(u32, u32, &str)>> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return Ok(None);
    }
    let (lo, tail) = s.split_at(n);
    let (hi, tail) = if let Some(rest) = tail.strip_prefix(',') {
        rest.split_at(rest.bytes().take_while(u8::is_ascii_digit).count())
    } else {
        (lo, tail)
    };
    let Some(rest) = tail.strip_prefix('}') else {
        return Ok(None);
    };
    // Compare decimal bounds before narrowing. Even an empty iteration
    // consumes a rollback record, so no execution can reach u32::MAX.
    let low = lo.trim_start_matches('0');
    let high = hi.trim_start_matches('0');
    if !hi.is_empty() && (low.len(), low) > (high.len(), high) {
        return Err(Invalid);
    }
    let min = lo.parse().unwrap_or(u32::MAX);
    let max = hi.parse().unwrap_or(u32::MAX);
    Ok(Some((min, max, rest)))
}

enum Group {
    Root,
    Capture { first: usize, capture: bool },
    Look { negative: bool },
}

struct Frame {
    mode: u8,
    group: Group,
    scope: usize,
    branch: usize,
    ends: Vec<usize>,
    backward: bool,
    entry: Option<usize>,
    previous: Option<usize>,
    exit: Option<usize>,
}

impl Builder<'_> {
    fn emit(&mut self, op: Op) -> Result<usize> {
        let at = self.p.code.len();
        if at >= PROGRAM_LIMIT {
            return Err(Limit);
        }
        if self.mode != self.p.flags {
            let modes = &mut self.p.modes;
            modes
                .try_reserve(at + 1 - modes.len())
                .map_err(|_| Error::Allocation)?;
            modes.resize(at, self.p.flags);
            modes.push(self.mode);
        }
        push(&mut self.p.code, op)?;
        Ok(at)
    }
    fn modifiers(&mut self) -> Result<()> {
        let mut seen = 0;
        let mut minus = false;

        loop {
            let flag = match self.read()? {
                'i' => IGNORE_CASE,
                'm' => MULTILINE,
                's' => DOT_ALL,
                '-' if !minus => {
                    minus = true;
                    continue;
                }
                ':' if seen != 0 => return Ok(()),
                _ => return Err(Invalid),
            };
            if seen & flag != 0 {
                return Err(Invalid);
            }
            seen |= flag;
            if minus {
                self.mode &= !flag;
            } else {
                self.mode |= flag;
            }
        }
    }
    fn take(&mut self, c: char) -> bool {
        if let Some(rest) = self.s.strip_prefix(c) {
            self.s = rest;
            true
        } else {
            false
        }
    }
    fn read(&mut self) -> Result<char> {
        let c = self.s.chars().next().ok_or(Invalid)?;
        self.s = &self.s[c.len_utf8()..];
        Ok(c)
    }
    fn frame(&mut self, group: Group, backward: bool) -> Result<Frame> {
        let branch = self.emit(Op::Jump(0))?;
        let entry = if backward {
            Some(self.emit(Op::Jump(0))?)
        } else {
            None
        };
        Ok(Frame {
            mode: self.mode,
            group,
            scope: branch,
            branch,
            ends: Vec::new(),
            backward,
            entry,
            previous: None,
            exit: None,
        })
    }
    // Each nested group suspends its arm on a fallible heap stack. The
    // caller's native stack usage is independent of the nesting depth.
    fn expression(&mut self) -> Result<()> {
        let mut frames = Vec::new();
        push(&mut frames, self.frame(Group::Root, false)?)?;
        loop {
            let frame = frames.last_mut().ok_or(Invalid)?;
            let backward = frame.backward;
            let start = if self.s.is_empty() || self.s.starts_with(['|', ')']) {
                if let Some(i) = frame.entry {
                    self.p.code[i] = Op::Jump(frame.previous.unwrap_or(i + 1));
                    if let Some(j) = frame.exit {
                        self.p.code[j] = Op::Jump(self.p.code.len())
                    }
                }
                if self.take('|') {
                    let exit = self.emit(Op::Jump(0))?;
                    push(&mut frame.ends, exit)?;
                    self.p.code[frame.branch] = Op::Fork(frame.branch + 1, exit + 1);
                    frame.branch = self.emit(Op::Jump(0))?;
                    frame.entry = if backward {
                        Some(self.emit(Op::Jump(0))?)
                    } else {
                        None
                    };
                    frame.previous = None;
                    frame.exit = None;
                    continue;
                }
                let frame = frames.pop().ok_or(Invalid)?;
                self.mode = frame.mode;
                self.p.code[frame.branch] = Op::Jump(frame.branch + 1);
                let end = self.p.code.len();
                for i in frame.ends {
                    self.p.code[i] = Op::Jump(end)
                }
                if matches!(frame.group, Group::Root) {
                    return Ok(());
                }
                if !self.take(')') {
                    return Err(Invalid);
                }
                let open = frame.scope - 1;
                match frame.group {
                    Group::Root => return Err(Invalid),
                    Group::Look { negative } => {
                        if (backward || self.p.unicode)
                            && (self.s.starts_with(['?', '*', '+'])
                                || (self.s.starts_with('{') && bounds(&self.s[1..])?.is_some()))
                        {
                            return Err(Invalid);
                        }
                        self.emit(Op::EndLook)?;
                        self.p.code[open] = Op::Look {
                            after: self.p.code.len(),
                            negative,
                            backward,
                        };
                    }
                    Group::Capture { first, capture } => {
                        self.p.code[open] = if first == self.p.captures {
                            Op::Jump(open + 1)
                        } else {
                            Op::Open(first, self.p.captures, capture)
                        };
                        if capture {
                            self.emit(Op::Close(first))?;
                        }
                    }
                }
                self.quantify(open - 1, None)?;
                open - 1
            } else if self.take('(') {
                if frames.len() >= 4096 {
                    return Err(Limit);
                }
                self.emit(Op::Jump(0))?;
                self.emit(Op::Jump(0))?;
                let parent_mode = self.mode;
                let mut child = if ["?=", "?!", "?<=", "?<!"]
                    .iter()
                    .any(|s| self.s.starts_with(s))
                {
                    let behind = self.s.starts_with("?<");
                    let negative = self.s.starts_with("?!") || self.s.starts_with("?<!");
                    self.s = &self.s[if behind { 3 } else { 2 }..];
                    self.p.assertions = true;
                    self.frame(Group::Look { negative }, behind)?
                } else {
                    let first = self.p.captures;
                    let capture = if !self.take('?') {
                        true
                    } else if self.take(':') {
                        false
                    } else if self.take('<') && !self.s.starts_with(['=', '!']) {
                        let name =
                            ruvex_identifier::group_name(&mut self.s).map_err(|e| match e {
                                ruvex_identifier::NameError::Invalid => Invalid,
                                ruvex_identifier::NameError::Allocation => Error::Allocation,
                            })?;
                        let mut path = Vec::new();
                        path.try_reserve_exact(frames.len())
                            .map_err(|_| Error::Allocation)?;
                        self.path_units += frames.len();
                        if self.path_units > 262144 {
                            return Err(Limit);
                        }
                        path.extend(frames.iter().map(|v| (v.scope, v.branch)));
                        push(&mut self.paths, (self.p.names.len(), path))?;
                        push(&mut self.p.names, (first + 1, name))?;
                        true
                    } else {
                        self.modifiers()?;
                        false
                    };
                    self.p.captures += usize::from(capture);

                    self.frame(Group::Capture { first, capture }, backward)?
                };
                child.mode = parent_mode;
                push(&mut frames, child)?;
                continue;
            } else {
                let start = self.p.code.len();
                self.term(backward)?;
                start
            };
            // Lookbehind reverses terms but preserves source capture numbering.
            let frame = frames.last_mut().ok_or(Invalid)?;
            if frame.backward {
                let link = self.emit(Op::Jump(frame.previous.unwrap_or(0)))?;
                if frame.previous.is_none() {
                    frame.exit = Some(link)
                }
                frame.previous = Some(start);
            }
        }
    }
    fn term(&mut self, backward: bool) -> Result<()> {
        let original = self.s;
        let c = self.read()?;
        let assert = match c {
            '^' => Some(Op::Start),
            '$' => Some(Op::End),
            '\\' if self.s.starts_with(['b', 'B']) => Some(Op::Boundary(self.read()? == 'B')),
            _ => None,
        };
        if let Some(op) = assert {
            self.emit(op)?;
            return Ok(());
        }
        let mut trailing_unit = None;
        let mut head = self.emit(Op::Jump(0))?;
        match c {
            '\\' if self.s.starts_with(|c: char| matches!(c, '1'..='9'))
                && (self.p.unicode
                    || self
                        .s
                        .bytes()
                        .take_while(u8::is_ascii_digit)
                        .fold(0usize, |n, b| {
                            n.saturating_mul(10).saturating_add(usize::from(b - 48))
                        })
                        <= self.legacy_captures) =>
            {
                let mut n = 0usize;
                while let Some(&b @ b'0'..=b'9') = self.s.as_bytes().first() {
                    n = n
                        .checked_mul(10)
                        .and_then(|v| v.checked_add(usize::from(b - b'0')))
                        .ok_or(if self.p.unicode { Invalid } else { Unsupported })?;
                    self.s = &self.s[1..];
                }
                let offset = self.p.targets.len();
                push(&mut self.p.targets, n - 1)?;
                self.emit(Op::Reference(offset, offset + 1))?;
            }
            '\\' if self.named_escapes && self.s.starts_with("k<") => {
                self.s = &self.s[2..];
                let key = ruvex_identifier::group_name(&mut self.s).map_err(|e| match e {
                    ruvex_identifier::NameError::Invalid => Invalid,
                    ruvex_identifier::NameError::Allocation => Error::Allocation,
                })?;
                let pc = self.emit(Op::Reference(0, 0))?;
                push(&mut self.named_refs, (pc, key))?;
            }
            '[' if self.p.unicode_sets => self.set_class(backward)?,
            '\\' if self.p.unicode_sets
                && self
                    .s
                    .strip_prefix("p{")
                    .and_then(|s| s.split_once('}'))
                    .is_some_and(|(name, _)| {
                        name == "RGI_Emoji" || emoji::GROUPS.iter().any(|&(p, _)| p == name)
                    }) =>
            {
                self.s = original;
                self.standalone_strings(backward)?;
            }
            '[' => self.class()?,
            '.' => {
                self.emit(Op::Consume(Predicate(Test::Dot, false)))?;
            }
            '*' | '+' | '?' => return Err(Invalid),
            '{' if bounds(self.s)?.is_some() => return Err(Invalid),
            '{' | '}' | ']' if self.p.unicode => return Err(Invalid),
            _ => {
                if let Some(c) = self.legacy_pair(c)? {
                    let mut pair = [0; 2];
                    c.encode_utf16(&mut pair);
                    if backward {
                        trailing_unit = Some(pair[0]);
                    } else {
                        self.p.code[head] = Op::Consume(single(pair[0].into()));
                        head = self.emit(Op::Jump(0))?;
                    }
                    self.emit(Op::Consume(single(pair[1].into())))?;
                } else {
                    let pred = self.predicate(c, false)?;
                    self.emit(Op::Consume(pred))?;
                }
            }
        }
        self.quantify(head, trailing_unit)
    }
    fn quantify(&mut self, head: usize, trailing_unit: Option<u16>) -> Result<()> {
        self.p.code[head] = Op::Jump(head + 1);
        if self.s.starts_with(['*', '+', '?']) {
            let q = self.read()?;
            let lazy = self.take('?');
            let end = self.p.code.len();
            let repeat = Op::Repeat {
                body: head + 1,
                end,
                lazy,
            };
            match q {
                '+' => {
                    self.emit(repeat)?;
                }
                _ => {
                    self.p.code[head] = repeat;
                    self.emit(Op::Jump(if q == '*' { head } else { end + 1 }))?;
                }
            }
        } else if let Some(body) = self.s.strip_prefix('{')
            && let Some((min, max, rest)) = bounds(body)?
        {
            self.s = rest;
            let lazy = self.take('?');
            let slot = self.p.counters;
            self.p.counters += 1;
            let end = self.emit(Op::EndCount(head))?;
            self.p.code[head] = Op::Count {
                slot,
                end: end as u32,
                min,
                max,
                lazy,
            };
        }
        // In legacy mode the quantifier applies only to the low surrogate.
        if let Some(unit) = trailing_unit {
            self.emit(Op::Consume(single(unit.into())))?;
        }
        Ok(())
    }
    fn fixed_hex(&mut self, n: usize) -> Option<u32> {
        let digits = self.s.get(..n)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        self.s = &self.s[n..];
        Some(value)
    }
    fn hex_escape(&mut self, letter: char) -> Result<u32> {
        if self.p.unicode && letter == 'u' && self.take('{') {
            let (digits, rest) = self.s.split_once('}').ok_or(Invalid)?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Invalid);
            }
            self.s = rest;
            return u32::from_str_radix(digits, 16)
                .ok()
                .filter(|&v| v <= 0x10ffff)
                .ok_or(Invalid);
        }
        let Some(cp) = self.fixed_hex(if letter == 'x' { 2 } else { 4 }) else {
            // Annex B leaves the incomplete hex digits for the next atom.
            return if self.p.unicode {
                Err(Invalid)
            } else {
                Ok(letter as u32)
            };
        };
        if self.p.unicode && (0xd800..=0xdbff).contains(&cp) && self.s.starts_with("\\u") {
            let saved = self.s;
            self.s = &saved[2..];
            if let Some(low @ 0xdc00..=0xdfff) = self.fixed_hex(4) {
                return Ok(0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00));
            }
            self.s = saved;
        }
        Ok(cp)
    }
    fn property_escape(&mut self, negative: bool) -> Result<Predicate> {
        if !self.take('{') {
            return Err(Invalid);
        }
        let (spec, rest) = self.s.split_once('}').ok_or(Invalid)?;
        self.s = rest;
        let (prefix, name) = match spec.split_once('=') {
            Some(("gc" | "General_Category", v)) => ("gc=", v),
            Some(("sc" | "Script", v)) => ("sc=", v),
            Some(("scx" | "Script_Extensions", v)) => ("scx=", v),
            None => ("", spec),
            _ => return Err(Invalid),
        };
        let index = sets::NAMES
            .binary_search_by(|(s, ..)| s.bytes().cmp(prefix.bytes().chain(name.bytes())))
            .map_err(|_| Invalid)?;
        let (_, lo, hi) = sets::NAMES[index];
        // In /v, case closure precedes property complementation.
        Ok(Predicate(
            Test::Property(lo, hi, negative && !self.p.unicode_sets),
            negative && self.p.unicode_sets,
        ))
    }
    fn predicate(&mut self, c: char, class: bool) -> Result<Predicate> {
        if c != '\\' {
            if !self.p.unicode && c.len_utf16() > 1 {
                return Err(Unsupported);
            }
            return Ok(single(c as u32));
        }
        let before = self.s;
        let e = self.read()?;
        let test = match e {
            'p' | 'P' if self.p.unicode => return self.property_escape(e == 'P'),
            'd' | 'D' => Test::Digit,
            'w' | 'W' => Test::Word,
            's' | 'S' => Test::Space,
            _ => {
                let cp = match e {
                    'b' if class => 8,
                    'c' if self.s.starts_with(|v: char| v.is_ascii_alphabetic()) => {
                        self.read()? as u32 % 32
                    }
                    _ if class && self.p.unicode_sets && "!#%&,:;<=>@~\u{60}".contains(e) => {
                        e as u32
                    }
                    't' => 9,
                    'n' => 10,
                    'v' => 11,
                    'f' => 12,
                    'r' => 13,
                    '0' if !self.s.starts_with(|c: char| c.is_ascii_digit()) => 0,
                    'x' | 'u' => self.hex_escape(e)?,
                    _ if "^$\\.*+?()[]{}|/".contains(e) || class && e == '-' => e as u32,
                    _ if self.p.unicode_sets && class && "!#%&,:;<=>@`~".contains(e) => e as u32,
                    '0'..='7' if !self.p.unicode => {
                        let mut n = e as u32 - 48;
                        for _ in 0..if n < 4 { 2 } else { 1 } {
                            let Some(&b @ b'0'..=b'7') = self.s.as_bytes().first() else {
                                break;
                            };
                            n = n * 8 + u32::from(b - 48);
                            self.s = &self.s[1..];
                        }
                        n
                    }
                    'c' if !self.p.unicode => {
                        if class && self.s.starts_with(|v: char| v.is_ascii_digit() || v == '_') {
                            self.read()? as u32 % 32
                        } else {
                            self.s = before;
                            92
                        }
                    }
                    'k' if self.named_escapes => return Err(Invalid),
                    _ if self.p.unicode => return Err(Invalid),
                    _ if e.len_utf16() == 1 => e as u32,
                    _ => return Err(Unsupported),
                };
                return Ok(single(cp));
            }
        };
        Ok(Predicate(test, e.is_ascii_uppercase()))
    }
    fn legacy_pair(&mut self, c: char) -> Result<Option<char>> {
        if self.p.unicode {
            return Ok(None);
        }
        if c == '\\' && self.s.starts_with(|next: char| next.len_utf16() == 2) {
            return self.read().map(Some);
        }
        Ok((c.len_utf16() == 2).then_some(c))
    }

    fn class_atom(&mut self, pending: &mut Option<u16>) -> Result<Predicate> {
        if let Some(unit) = pending.take() {
            return Ok(single(unit.into()));
        }
        let first = self.read()?;
        if let Some(c) = self.legacy_pair(first)? {
            let mut pair = [0; 2];
            c.encode_utf16(&mut pair);
            *pending = Some(pair[1]);
            return Ok(single(pair[0].into()));
        }
        self.predicate(first, true)
    }

    fn class(&mut self) -> Result<()> {
        let negative = self.take('^');
        let start = self.p.members.len();
        // In legacy mode only one code unit participates in a range endpoint.
        let mut pending = None;
        while pending.is_some() || !self.take(']') {
            let mut test = self.class_atom(&mut pending)?;
            if pending.is_none() && !self.s.starts_with("-]") && self.take('-') {
                let other = self.class_atom(&mut pending)?;
                let (Test::Range(a, _), Test::Range(b, _)) = (test.0, other.0) else {
                    if self.p.unicode {
                        return Err(Invalid);
                    }
                    // Legacy classes treat a hyphen next to a class escape literally.
                    push(&mut self.p.members, test)?;
                    push(&mut self.p.members, single(b'-' as u32))?;
                    push(&mut self.p.members, other)?;
                    continue;
                };
                if a > b {
                    return Err(Invalid);
                }
                test = Predicate(Test::Range(a, b), false);
            }
            // Union overlapping intervals while parsing, before growing storage.
            // Restrict the lookback to this class and preserve class escapes.
            if self.p.members.len() - start >= 32
                && let Predicate(Test::Range(lo, hi), false) = test
                && let Some(Predicate(Test::Range(a, b), false)) =
                    self.p.members[start..].last_mut()
                && lo <= *b
                && *a <= hi
            {
                *a = (*a).min(lo);
                *b = (*b).max(hi);
                continue;
            }
            push(&mut self.p.members, test)?;
        }
        // Only plain disjoint intervals admit a numeric lookup. Scoped
        // case folding is checked at execution, where the mode is known.
        let members = &self.p.members[start..];
        let ordered = members.len() >= 16 && members.windows(2).all(|pair| {
            matches!(pair, [Predicate(Test::Range(_, a), false), Predicate(Test::Range(b, _), false)] if a < b)
        });
        self.emit(Op::Class(start, self.p.members.len(), negative, ordered))?;
        Ok(())
    }
}
fn single(c: u32) -> Predicate {
    Predicate(Test::Range(c, c), false)
}
