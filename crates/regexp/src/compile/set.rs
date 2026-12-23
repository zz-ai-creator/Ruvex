//! A class expression uses one Boolean register per nesting level. No
//! recursion or set materialization is needed while matching a code point.
use super::*;

#[derive(Clone, Copy, PartialEq, Default)]
enum OpKind {
    #[default]
    First,
    Union,
    Intersection,
    Difference,
}

#[derive(Clone, Copy)]
pub(crate) struct Step {
    register: u8,
    kind: OpKind,
    operand: Option<Predicate>,
    invert: bool,
}

impl Scoped<'_> {
    pub(crate) fn set_member(&self, lo: usize, hi: usize, c: u32, fuel: &mut u64) -> Result<bool> {
        let mut values = 0u128;
        for step in &self.steps[lo..hi] {
            spend(fuel)?;
            let bit = 1u128 << step.register;
            let rhs = match step.operand {
                Some(test) => test.matches(c, self),
                None => values & (bit << 1) != 0,
            } != step.invert;
            let lhs = values & bit != 0;
            let yes = match step.kind {
                OpKind::First => rhs,
                OpKind::Union => lhs || rhs,
                OpKind::Intersection => lhs && rhs,
                OpKind::Difference => lhs && !rhs,
            };
            if yes { values |= bit } else { values &= !bit }
        }
        Ok(values & 1 != 0)
    }
}

#[derive(Default)]
struct Level {
    words: Words,
    kind: OpKind,
    negative: bool,
    ready: bool,
}

impl Builder<'_> {
    fn set_atom(&mut self) -> Result<Predicate> {
        let c = self.read()?;
        if "()[]{}/-|".contains(c)
            || ("!#$%&*+,.:;<=>?@^~\u{60}".contains(c) && self.s.starts_with(c))
        {
            return Err(Invalid);
        }
        self.predicate(c, true)
    }
    pub(super) fn set_class(&mut self, backward: bool) -> Result<()> {
        let start = self.p.steps.len();
        let mut levels = Vec::new();
        push(
            &mut levels,
            Level {
                negative: self.take('^'),
                ..Level::default()
            },
        )?;
        loop {
            let depth = levels.len() - 1;
            let state = &mut levels[depth];
            if self.take(']') {
                let negative = state.negative;
                if !state.ready {
                    if state.kind != OpKind::First {
                        return Err(Invalid);
                    }
                    // No code point has this value.
                    push(
                        &mut self.p.steps,
                        Step {
                            register: depth as u8,
                            kind: OpKind::First,
                            operand: Some(single(0x110000)),
                            invert: false,
                        },
                    )?;
                }
                let words = core::mem::take(&mut state.words);
                if negative && words.may_contain_strings {
                    return Err(Invalid);
                }
                levels.pop();
                let Some(parent) = levels.last_mut() else {
                    self.emit_words(
                        words,
                        Op::Set(start, self.p.steps.len(), negative),
                        backward,
                    )?;
                    return Ok(());
                };
                push(
                    &mut self.p.steps,
                    Step {
                        register: (depth - 1) as u8,
                        kind: parent.kind,
                        operand: None,
                        invert: negative,
                    },
                )?;
                parent.words.combine(words, parent.kind)?;
                parent.ready = true;
                continue;
            }
            if state.ready {
                let operation = if self.s.starts_with("&&") {
                    if self.s.starts_with("&&&") {
                        return Err(Invalid);
                    }
                    self.s = &self.s[2..];
                    OpKind::Intersection
                } else if self.s.starts_with("--") {
                    self.s = &self.s[2..];
                    OpKind::Difference
                } else {
                    OpKind::Union
                };
                if state.kind != OpKind::First && state.kind != operation {
                    return Err(Invalid);
                }
                state.kind = operation;
                state.ready = false;
            }
            if self.take('[') {
                if depth >= 95 {
                    return Err(Limit);
                }
                push(
                    &mut levels,
                    Level {
                        negative: self.take('^'),
                        ..Level::default()
                    },
                )?;
                continue;
            }
            if let Some((words, test)) = self.string_operand()? {
                state.words.combine(words, state.kind)?;
                push(
                    &mut self.p.steps,
                    Step {
                        register: depth as u8,
                        kind: state.kind,
                        operand: Some(test),
                        invert: false,
                    },
                )?;
                state.ready = true;
                continue;
            }
            state.words.combine(Words::default(), state.kind)?;
            let mut test = self.set_atom()?;
            if !self.s.starts_with("--") && self.take('-') {
                let end = self.set_atom()?;
                let (Test::Range(a, _), Test::Range(b, _)) = (test.0, end.0) else {
                    return Err(Invalid);
                };
                if a > b || !matches!(state.kind, OpKind::First | OpKind::Union) {
                    return Err(Invalid);
                }
                // Ranges only occur in union productions.
                let kind = state.kind;
                state.kind = OpKind::Union;
                test = Predicate(Test::Range(a, b), false);
                push(
                    &mut self.p.steps,
                    Step {
                        register: depth as u8,
                        kind,
                        operand: Some(test),
                        invert: false,
                    },
                )?;
            } else {
                push(
                    &mut self.p.steps,
                    Step {
                        register: depth as u8,
                        kind: state.kind,
                        operand: Some(test),
                        invert: false,
                    },
                )?;
            }
            state.ready = true;
        }
    }
}

// Singletons participate in the code point expression. Longer words and
// the empty string use finite set algebra before instruction emission.
#[derive(Default)]
struct Words {
    entries: Vec<Vec<u32>>,
    may_contain_strings: bool,
}
impl Words {
    fn combine(&mut self, mut other: Self, op: OpKind) -> Result<()> {
        let a = &mut self.entries;
        let b = &mut other.entries;
        match op {
            OpKind::First => *self = other,
            OpKind::Union => {
                self.may_contain_strings |= other.may_contain_strings;
                a.try_reserve(b.len()).map_err(|_| Error::Allocation)?;
                a.append(b);
            }
            OpKind::Intersection | OpKind::Difference => {
                let intersect = op == OpKind::Intersection;
                if intersect {
                    self.may_contain_strings &= other.may_contain_strings;
                }
                b.sort_unstable();
                a.retain(|word| b.binary_search(word).is_ok() == intersect);
            }
        }
        Ok(())
    }
}

impl Builder<'_> {
    fn canonical(&self, cp: u32) -> u32 {
        if self.mode & IGNORE_CASE != 0 {
            fold::representative(cp)
        } else {
            cp
        }
    }
    fn add_word(&mut self, words: &mut Words, word: Vec<u32>) -> Result<()> {
        self.expansion = self.expansion.checked_add(word.len() + 1).ok_or(Limit)?;
        if self.expansion > 262144 {
            return Err(Limit);
        }
        if let [cp] = word[..] {
            push(&mut self.p.singles, cp)?;
        } else {
            words.may_contain_strings = true;
            push(&mut words.entries, word)?;
        }
        Ok(())
    }
    fn string_operand(&mut self) -> Result<Option<(Words, Predicate)>> {
        let mut words = Words::default();
        let lo = self.p.singles.len();
        if let Some(rest) = self.s.strip_prefix("\\q{") {
            self.s = rest;
            loop {
                let mut word = Vec::new();
                while !self.s.starts_with(['|', '}']) {
                    let Test::Range(cp, _) = self.set_atom()?.0 else {
                        return Err(Invalid);
                    };
                    push(&mut word, self.canonical(cp))?;
                }
                self.add_word(&mut words, word)?;
                if self.take('}') {
                    break;
                }
                self.read()?;
            }
        } else if let Some((name, rest)) =
            self.s.strip_prefix("\\p{").and_then(|s| s.split_once('}'))
        {
            for &(prop, items) in emoji::GROUPS {
                if name != prop && name != "RGI_Emoji" {
                    continue;
                }
                words.may_contain_strings = true;
                for text in items.split_ascii_whitespace() {
                    let mut word = Vec::new();
                    for c in text.chars() {
                        push(&mut word, self.canonical(c as u32))?;
                    }
                    self.add_word(&mut words, word)?;
                }
            }
            if !words.may_contain_strings {
                return Ok(None);
            }
            self.s = rest;
        } else {
            return Ok(None);
        }
        self.p.singles[lo..].sort_unstable();
        Ok(Some((
            words,
            Predicate(Test::Choices(lo, self.p.singles.len()), false),
        )))
    }
    pub(super) fn standalone_strings(&mut self, backward: bool) -> Result<()> {
        let (words, test) = self.string_operand()?.ok_or(Invalid)?;
        self.emit_words(words, Op::Consume(test), backward)
    }
    // Alternatives must prefer the longest match, then backtrack to
    // shorter prefixes. Share the first edge of disjoint alternatives.
    fn emit_words(&mut self, mut words: Words, point: Op, backward: bool) -> Result<()> {
        let list = &mut words.entries;
        if backward {
            for w in list.iter_mut() {
                w.reverse();
            }
        }
        list.sort_unstable_by(|a, b| {
            a.first()
                .cmp(&b.first())
                .then(b.len().cmp(&a.len()))
                .then(a.cmp(b))
        });
        list.dedup();
        let empty = list.first().is_some_and(Vec::is_empty);
        let mut exits = Vec::new();
        let mut i = usize::from(empty);
        while i < list.len() {
            let first = list[i][0];
            let fork = self.emit(Op::Jump(0))?;
            self.emit(Op::Consume(single(first)))?;
            while i < list.len() && list[i][0] == first {
                let alt = self.emit(Op::Jump(0))?;
                for &cp in &list[i][1..] {
                    self.emit(Op::Consume(single(cp)))?;
                }
                push(&mut exits, self.emit(Op::Jump(0))?)?;
                i += 1;
                self.p.code[alt] = if i < list.len() && list[i][0] == first {
                    Op::Fork(alt + 1, self.p.code.len())
                } else {
                    Op::Jump(alt + 1)
                };
            }
            self.p.code[fork] = Op::Fork(fork + 1, self.p.code.len());
        }
        if empty {
            let n = self.p.code.len();
            self.emit(Op::Fork(n + 1, n + 2))?;
        }
        self.emit(point)?;
        for exit in exits {
            self.p.code[exit] = Op::Jump(self.p.code.len());
        }
        Ok(())
    }
}
