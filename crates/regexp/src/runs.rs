//! A greedy run of a single consuming predicate needs no pending threads.
//! With a final anchor only the last contiguous run can win.
use super::*;

// Keep only the dispatch choice and instruction index, never a copy of
// the predicate or a second allocation for the matching plan.
#[derive(Clone, Copy)]
pub(super) enum Plan {
    Ordered,
    Dependent,
    Captured,
    Atom,
    Repeat(Run),
    Prefixed,
    Branches([u8; 4]),
    Leading,
    Literal([u8; 2]),
    Words([u8; 4]),
}

#[derive(Clone, Copy)]
pub(super) struct Run {
    atom: u8,
    anchored: bool,
    suffix: bool,
    optional: bool,
}

fn matches_atom(atom: Op, scope: &Scoped<'_>, cp: u32, fuel: &mut u64) -> Result<bool> {
    Ok(match atom {
        Op::Consume(test) => test.matches(cp, scope),
        Op::Class(lo, hi, invert, ordered) => {
            scope.class_member(lo, hi, ordered, cp, fuel)? != invert
        }
        Op::Set(lo, hi, invert) => scope.set_member(lo, hi, cp, fuel)? != invert,
        _ => unreachable!(),
    })
}

// Beyond the largest possible member, a sequential class has a constant
// result and a constant number of predicate probes. A negated member
// short-circuits the suffix. Keep the bound local to this scan.
fn class_tail(members: &[Predicate]) -> Option<(u32, bool, u64)> {
    let mut end = 0;
    for (i, &Predicate(test, inverted)) in members.iter().enumerate() {
        let last = match test {
            Test::Range(_, last) => last,
            Test::Digit => 57,
            Test::Word => 122,
            Test::Space => 0xfeff,
            Test::Dot => 0x2029,
            _ => return None,
        };
        end = end.max(last);
        if matches!(test, Test::Dot) != inverted {
            return Some((end, true, (i + 1) as u64));
        }
    }
    Some((end, false, members.len() as u64))
}

pub(super) fn consuming(op: Op) -> bool {
    matches!(op, Op::Consume(_) | Op::Class(..) | Op::Set(..))
}
#[inline]
pub(super) fn charge(fuel: &mut u64, cost: u64) -> Result<()> {
    if *fuel < cost {
        *fuel = 0;
        return Err(Error::Budget);
    }
    *fuel -= cost;
    Ok(())
}

// Keep the bounded ASCII inner loop independent of Unicode fallback.
#[inline(never)]
fn ascii_run(
    text: &[u16],
    table: &[u8; 128],
    first: u64,
    restart: u64,
    fuel: &mut u64,
) -> Result<usize> {
    let mut count = 0;
    let mut cost = first;
    for &unit in text {
        let Some(&hit) = table.get(unit as usize) else {
            break;
        };
        if hit == 0 {
            break;
        }
        charge(fuel, cost + u64::from(hit) + restart)?;
        count += 1;
        cost = 4;
    }
    Ok(count)
}

impl Pattern {
    pub(super) fn execution_plan(&self) -> Plan {
        if self.counters != 0 || self.assertions || !self.targets.is_empty() {
            return Plan::Dependent;
        }
        if let [
            Op::Jump(1),
            Op::Jump(2),
            Op::Consume(_) | Op::Class(..) | Op::Set(..),
            Op::Accept,
        ] = self.code.as_slice()
            && self.modes.is_empty()
        {
            return Plan::Atom;
        }
        if self.modes.is_empty() && self.flags & IGNORE_CASE == 0 && self.is_captured_run() {
            return Plan::Captured;
        }
        if let Some(plan) = self.run_plan() {
            return Plan::Repeat(plan);
        }
        if self.modes.is_empty()
            && self.flags & MULTILINE == 0
            && let [
                Op::Jump(1),
                Op::Start,
                Op::Jump(3),
                first,
                Op::Repeat {
                    body: 5,
                    end: 6,
                    lazy: false,
                },
                tail,
                Op::Jump(4),
                Op::End,
                Op::Accept,
            ] = self.code.as_slice()
            && runs::consuming(*first)
            && runs::consuming(*tail)
        {
            return Plan::Prefixed;
        }
        if !self.sticky && self.modes.is_empty() && self.flags & IGNORE_CASE == 0 {
            if let Some(first) = self.literal_head() {
                return Plan::Literal((first as u16).to_le_bytes());
            }
            if self.leading_range(false).is_some() {
                return Plan::Leading;
            }
            for (pc, op) in self.code.iter().take(32).enumerate() {
                match *op {
                    Op::Jump(to) if to == pc + 1 => {}
                    Op::Fork(..) => return self.word_plan().unwrap_or_else(|| self.branch_plan()),
                    _ => break,
                }
            }
        }
        Plan::Ordered
    }

    fn simple_range(&self, op: Op) -> Option<(Range<u32>, u64)> {
        match op {
            Op::Consume(Predicate(Test::Range(a, b), false)) => Some((a..b + 1, 0)),
            Op::Class(lo, hi, false, _) if hi == lo + 1 => {
                if let Predicate(Test::Range(a, b), false) = self.members[lo] {
                    Some((a..b + 1, 1))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn is_captured_run(&self) -> bool {
        let [
            Op::Jump(1),
            Op::Jump(2),
            Op::Open(0, 1, true),
            Op::Jump(4),
            Op::Jump(5),
            atom,
            Op::Close(0),
            Op::Repeat {
                body: 2,
                end: 7,
                lazy: false,
            },
            rest @ ..,
        ] = self.code.as_slice()
        else {
            return false;
        };
        let Some((body, _)) = self.simple_range(*atom) else {
            return false;
        };
        let tail = match rest {
            [Op::Accept] => return true,
            [Op::Jump(9), tail, Op::Accept]
            | [
                Op::Jump(9),
                Op::Open(1, 2, true),
                Op::Jump(11),
                Op::Jump(12),
                tail,
                Op::Close(1),
                Op::Accept,
            ] => tail,
            _ => return false,
        };
        self.simple_range(*tail)
            .is_some_and(|(suffix, _)| body.end <= suffix.start || suffix.end <= body.start)
    }

    // The next scalar can continue the run or finish the suffix, never both.
    // Earlier captures are overwritten. Keep only the last span, but charge
    // every logical visit, including later starts merged at Close. Larger
    // histories use ordered threads to preserve the precise record limit.
    #[inline(never)]
    pub(super) fn captured_run(
        &self,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
        groups: Option<&mut Vec<Option<Range<usize>>>>,
    ) -> Result<Option<Range<usize>>> {
        let (body, extra) = self.simple_range(self.code[5]).ok_or(Error::Invalid)?;
        let suffix = match self.code.len() {
            9 => None,
            11 => self.simple_range(self.code[9]),
            _ => self.simple_range(self.code[12]),
        };
        // Close and Repeat re-enter at Open. A nonsticky suffix also
        // visits the next start and merges it after the first continuation.
        let costs = |present: bool| {
            let first = 6 + if present { extra } else { 0 };
            let (second, merged) = if let Some((_, tail)) = &suffix {
                let retry = if self.sticky { 0 } else { first };
                let second = first
                    + retry
                    + if self.captures == 2 { 5 } else { 2 }
                    + if present { *tail } else { 0 };
                (second, second + u64::from(!self.sticky))
            } else {
                (first + 1, first + 1)
            };
            [first, second, merged]
        };
        let live = costs(true);
        let mut start = pos;
        let mut last = pos;
        let mut count = 0u64;
        let mut end;
        loop {
            let read = self.read(input, pos);
            let index = count.min(2) as usize;
            let cost = if read.is_some() {
                live[index]
            } else {
                costs(false)[index]
            };
            charge(fuel, cost)?;
            let cp = read.map(|(c, _)| c);
            if cp.is_some_and(|c| body.contains(&c)) {
                count += 1;
                last = pos;
                pos += read.unwrap().1;
                // After the initial starts merge, each further match costs
                // exactly the same. Only batch one-unit non-surrogate runs.
                if count == 8
                    && (body.end <= 0xd800 || (body.start >= 0xe000 && body.end <= 0x10000))
                {
                    let base = body.start as u16;
                    let span = (body.end - body.start - 1) as u16;
                    while let Some(block) = input[pos..].first_chunk::<16>() {
                        let mut matches = true;
                        for &unit in block {
                            matches &= unit.wrapping_sub(base) <= span;
                        }
                        if !matches {
                            break;
                        }
                        charge(fuel, cost * 16)?;
                        pos += 16;
                        count += 16;
                        last = pos - 1;
                    }
                }
                continue;
            }
            end = pos;
            if count != 0 {
                let Some((range, _)) = &suffix else { break };
                if let Some((c, width)) = read
                    && range.contains(&c)
                {
                    end += width;
                    charge(fuel, self.captures as u64)?;
                    break;
                }
            }
            if self.sticky || read.is_none() {
                return Ok(None);
            }
            pos += read.unwrap().1;
            start = pos;
            count = 0;
        }
        if let Some(out) = groups {
            // History resolution reverses two marks per capture, reserves
            // all slots atomically, then visits both marks and clears one slot.
            let pairs = count + u64::from(self.captures == 2);
            charge(fuel, pairs * 2)?;
            *fuel = fuel
                .checked_sub(self.captures as u64)
                .ok_or(Error::Budget)?;
            charge(fuel, pairs * 3)?;
            out.try_reserve_exact(self.captures)
                .map_err(|_| Error::Allocation)?;
            out.push(Some(last..pos));
            if self.captures == 2 {
                out.push(Some(pos..end));
            }
        }
        Ok(Some(start..end))
    }

    // Recognize a flat choice of nonempty literal words. Each arm has
    // one head instruction, a sequence of jump/consume pairs, and (except
    // for the final arm) a jump to the common accept.
    fn word_plan(&self) -> Option<Plan> {
        let end = self.code.len().checked_sub(1)?;
        let mut offsets = [0; 4];
        let mut pc = 0;
        for slot in &mut offsets {
            let stop = match *self.code.get(pc)? {
                Op::Fork(left, right)
                    if left == pc + 1
                        && right > left
                        && right < end
                        && matches!(self.code[right-1],Op::Jump(dest) if dest==end) =>
                {
                    right - 1
                }
                Op::Jump(to) if to == pc + 1 => end,
                _ => return None,
            };
            if stop < pc + 3 {
                return None;
            }
            // Only the first instruction of an arm needs a compact offset.
            *slot = u8::try_from(pc + 2).ok()?;
            pc += 1;
            while pc < stop {
                if !matches!(self.code[pc],Op::Jump(dest) if dest==pc+1)
                    || !matches!(self.code[pc+1],Op::Consume(Predicate(Test::Range(a,b),false)) if a==b && a<128)
                {
                    return None;
                }
                pc += 2;
            }
            if pc != stop {
                return None;
            }
            if stop == end {
                return Some(Plan::Words(offsets));
            }
            pc += 1;
        }
        None
    }

    // Evaluate paths in priority order. Earlier starts outrank later
    // starts, then source order decides. A lower-priority path can still
    // accept sooner, cutting off later visits but never changing the
    // first winner. Only fixed-cost, capture-free paths use this schedule.
    #[inline(never)]
    pub(super) fn literal_choices(
        &self,
        offsets: [u8; 4],
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        let mut cutoff = usize::MAX;
        let mut winner = None;
        // Each arm must pay for its head, jump and first scalar test
        // before any nonempty alternative can accept.
        let mut heads = [u16::MAX; 4];
        let mut base = 0;
        for (head, &offset) in heads.iter_mut().zip(&offsets) {
            if offset == 0 {
                break;
            }
            let Op::Consume(Predicate(Test::Range(unit, _), _)) = self.code[offset as usize] else {
                return Err(Error::Invalid);
            };
            *head = unit as u16;
            base += 3;
        }
        while pos < cutoff {
            charge(fuel, base)?;
            let Some(&unit) = input.get(pos) else {
                break;
            };
            if unit >= 128 {
                pos += self.read(input, pos).ok_or(Error::Invalid)?.1;
                continue;
            }
            if !heads.contains(&unit) {
                pos += 1;
                continue;
            }
            for (index, (first, head)) in offsets.into_iter().zip(heads).enumerate() {
                if first == 0 {
                    break;
                }
                if head != unit {
                    continue;
                }
                // The compiler verified each jump/consume pair. The next
                // arm starts after an exit jump, a fork and a leading jump.
                let next = offsets.get(index + 1).copied().unwrap_or(0);
                let last = if next == 0 {
                    self.code.len() - 2
                } else {
                    usize::from(next) - 4
                };
                let mut pc = usize::from(first);
                let mut at = pos + 1;
                while at < cutoff {
                    if pc == last {
                        charge(fuel, 1 + u64::from(next != 0))?;
                        winner.get_or_insert(pos..at);
                        cutoff = at;
                        break;
                    }
                    pc += 2;
                    charge(fuel, 2)?;
                    let Op::Consume(Predicate(Test::Range(unit, _), _)) = self.code[pc] else {
                        return Err(Error::Invalid);
                    };
                    if input.get(at) != Some(&(unit as u16)) {
                        break;
                    }
                    at += 1;
                }
            }
            pos += 1;
        }
        Ok(winner)
    }

    // Retain up to four exact start hints in the existing plan payload.
    // A missing hint merely falls through to the full scanner.
    fn branch_plan(&self) -> Plan {
        let mut hints = [u8::MAX; 4];
        let mut pc = 0;
        let mut pending = None;
        let mut n = 0;
        for _ in 0..32 {
            match self.code[pc] {
                Op::Jump(to) if to == pc + 1 => pc = to,
                Op::Fork(left, right) if left == pc + 1 && pending.is_none() => {
                    pending = Some(right);
                    pc = left;
                }
                Op::Consume(Predicate(Test::Range(a, b), false)) if a == b && a < 128 => {
                    hints[n] = a as u8;
                    n += 1;
                    if n == hints.len() {
                        break;
                    }
                    let Some(next) = pending.take() else { break };
                    pc = next;
                }
                _ => return Plan::Ordered,
            }
        }
        Plan::Branches(hints)
    }

    // A disjoint literal prefix cannot merge with another start until
    // its first shared instruction. Charge the head tree once and each
    // private jump/test pair separately. Stop before any possible merge.
    #[inline(never)]
    pub(super) fn skip_branches(
        &self,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<usize> {
        // At most 16 alternatives fit in the 32-instruction head walk.
        // Index 0 denotes a miss. A shared head requires ordered execution.
        let mut heads = [0u8; 128];
        let mut tails = [[0u8; 8]; 16];
        let mut count = 0;
        let mut first = 0;
        let mut pc = 0;
        let mut pending = None;
        let mut cost = 0;
        loop {
            cost += 1;
            if cost > 32 {
                return Ok(pos);
            }
            match self.code[pc] {
                Op::Jump(to) if to == pc + 1 => pc = to,
                Op::Fork(left, right) if left == pc + 1 && pending.is_none() => {
                    pending = Some(right);
                    pc = left;
                }
                Op::Consume(Predicate(Test::Range(a, b), false)) if a == b && a < 128 => {
                    if count == tails.len() {
                        return Ok(pos);
                    }
                    let head = &mut heads[a as usize];
                    if *head != 0 {
                        *head = u8::MAX;
                    } else {
                        let mut tail = pc + 1;
                        for unit in &mut tails[count] {
                            let [
                                Op::Jump(dest),
                                Op::Consume(Predicate(Test::Range(c, d), false)),
                                ..,
                            ] = &self.code[tail..]
                            else {
                                break;
                            };
                            if *dest != tail + 1 || c != d || *c >= 128 {
                                break;
                            }
                            *unit = (*c as u8) + 1;
                            tail += 2;
                        }
                        first = a;
                        count += 1;
                        *head = count as u8;
                    }
                    match pending.take() {
                        Some(next) if next > pc => pc = next,
                        None => break,
                        _ => return Ok(pos),
                    }
                }
                _ => return Ok(pos),
            }
        }
        if count == 1 {
            return self.skip_range(input, pos, (first, first, cost), fuel);
        }
        'scan: while let Some(&unit) = input.get(pos) {
            if unit >= 128 {
                charge(fuel, cost)?;
                pos += self.read(input, pos).unwrap().1;
                continue;
            }
            let id = heads[unit as usize];
            if id == 0 {
                charge(fuel, cost)?;
                pos += 1;
                continue;
            }
            if id == u8::MAX {
                break;
            }
            for (i, &next) in tails[id as usize - 1].iter().enumerate() {
                if next == 0 {
                    break 'scan;
                }
                if input.get(pos + i + 1) != Some(&u16::from(next - 1)) {
                    charge(fuel, cost + 2 * (i as u64 + 1))?;
                    pos += 1;
                    continue 'scan;
                }
            }
            break;
        }
        Ok(pos)
    }

    // Reduce a fixed block to one candidate bit so the compiler can
    // vectorize comparisons. A high surrogate requires scalar decoding
    // even in the final lane, where the pair can span two blocks.
    pub(super) fn skip_range(
        &self,
        text: &[u16],
        mut pos: usize,
        (lo, hi, cost): (u32, u32, u64),
        fuel: &mut u64,
    ) -> Result<usize> {
        // Supplementary scalars can only start at high surrogates.
        let (base, span) = if lo > 0xffff {
            (0xd800, 0x3ff)
        } else {
            (lo as u16, (hi.min(0xffff) - lo) as u16)
        };
        while let Some(block) = text[pos..].first_chunk::<16>() {
            let mut hit = false;
            for &unit in block {
                hit |= unit.wrapping_sub(base) <= span;
                hit |= self.unicode && (unit & 0xfc00) == 0xd800;
            }
            if hit {
                break;
            }
            charge(fuel, cost * 16)?;
            pos += 16;
        }
        while let Some((cp, width)) = self.read(text, pos) {
            if (lo..=hi).contains(&cp) {
                break;
            }
            charge(fuel, cost)?;
            pos += width;
        }
        Ok(pos)
    }

    // A failed first range cannot contribute any pending transitions.
    // Return the number of discarded capture marks per failed start.
    pub(super) fn leading_range(&self, dependent: bool) -> Option<((u32, u32, u64), usize)> {
        let mut opens = 0;
        let mut rollback = 0;
        for (pc, op) in self.code.iter().take(12).enumerate() {
            let cost = pc as u64 + 1 + rollback;
            match *op {
                Op::Jump(n) if n == pc + 1 => {}
                Op::Open(..) if !dependent => opens += 1,
                // At a fresh start all slots are unset. One capture writes
                // its start and restores it on failure, plus one spend per slot.
                Op::Open(first, end, true) if dependent && rollback == 0 && end > first => {
                    rollback = (end - first) as u64 + 1;
                }
                Op::Consume(Predicate(Test::Range(a, b), false)) => {
                    return Some(((a, b, cost), opens));
                }
                Op::Class(lo, hi, false, _) if hi == lo + 1 => {
                    if let Predicate(Test::Range(a, b), false) = self.members[lo] {
                        return Some(((a, b, cost + 1), opens));
                    }
                    return None;
                }
                _ => return None,
            }
        }
        None
    }

    // A required atom followed by a greedy run between absolute anchors
    // has a single possible split. Account for failed restarts as well.
    #[inline(never)]
    pub(super) fn scan_prefixed_run(
        &self,
        first: Op,
        tail: Op,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        let scope = self.scoped(0);
        if self.sticky && pos != 0 {
            charge(fuel, 2)?;
            return Ok(None);
        }
        // Encode the first matching range and therefore the exact charged
        // predicate count. Later ranges must not shadow earlier ones.
        let mut ascii = [0u8; 128];
        let mut miss = None;
        if input.len() >= 128
            && !scope.ignore_case
            && let Op::Class(lo, hi, false, false) = tail
            && hi - lo <= 16
        {
            miss = Some((hi - lo) as u64);
            for (i, p) in scope.members[lo..hi].iter().enumerate().rev() {
                let Predicate(Test::Range(a, b), false) = *p else {
                    miss = None;
                    break;
                };
                if a < 128 {
                    ascii[a as usize..=b.min(127) as usize].fill(i as u8 + 1)
                }
            }
        }
        let mut live = pos == 0;
        let mut cost = 4;
        let mut atom = first;
        while live {
            if pos > 0 && miss.is_some() {
                let restart = if self.sticky { 0 } else { 2 };
                let n = ascii_run(&input[pos..], &ascii, cost, restart, fuel)?;
                pos += n;
                if n != 0 {
                    cost = 4;
                }
            }
            charge(fuel, cost)?;
            let Some((cp, width)) = self.read(input, pos) else {
                if pos == 0 {
                    return Ok(None);
                }
                spend(fuel)?;
                return Ok(Some(0..pos));
            };
            if pos != 0
                && cp < 128
                && let Some(n) = miss
            {
                let hit = ascii[cp as usize];
                live = hit != 0;
                charge(fuel, if live { u64::from(hit) } else { n })?;
            } else {
                live = matches_atom(atom, &scope, cp, fuel)?;
            }
            if pos != 0 && !self.sticky {
                charge(fuel, 2)?
            }
            cost = if pos == 0 { 3 } else { 4 };
            atom = tail;
            pos += width;
        }
        if !self.sticky {
            while let Some((_, width)) = self.read(input, pos) {
                charge(fuel, 2)?;
                pos += width;
            }
        }
        if !self.sticky {
            charge(fuel, 2)?
        }
        Ok(None)
    }

    // A single transition has no competing paths. Charge both jumps, the
    // predicate (including the end probe), and Accept exactly as the
    // ordered executor does, without allocating its thread queues.
    pub(super) fn scan_atom(
        &self,
        atom: Op,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        let scope = self.scoped(2);
        if let Op::Class(lo, hi, false, false) = atom
            && input.len() - pos >= 32
            && !self.sticky
        {
            return self.scan_class(input, pos, fuel, lo, hi);
        }
        loop {
            spend(fuel)?;
            spend(fuel)?;
            spend(fuel)?;
            let Some((cp, width)) = self.read(input, pos) else {
                return Ok(None);
            };
            if matches_atom(atom, &scope, cp, fuel)? {
                spend(fuel)?;
                return Ok(Some(pos..pos + width));
            }
            if self.sticky {
                return Ok(None);
            }
            pos += width;
        }
    }

    #[inline(never)]
    fn scan_class(
        &self,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
        lo: usize,
        hi: usize,
    ) -> Result<Option<Range<usize>>> {
        let scope = self.scoped(2);
        // Complete misses examine every member. Compare the full code
        // point so a collision can only cause an extra predicate scan.
        let mut misses = [u32::MAX; 64];
        loop {
            spend(fuel)?;
            spend(fuel)?;
            spend(fuel)?;
            let Some((cp, width)) = self.read(input, pos) else {
                return Ok(None);
            };
            let key = &mut misses[cp as usize % 64];
            if *key == cp {
                let cost = (hi - lo) as u64;
                if *fuel < cost {
                    *fuel = 0;
                    return Err(Error::Budget);
                }
                *fuel -= cost;
            } else if matches_atom(Op::Class(lo, hi, false, false), &scope, cp, fuel)? {
                spend(fuel)?;
                return Ok(Some(pos..pos + width));
            }
            *key = cp;
            pos += width;
        }
    }

    pub(super) fn run_plan(&self) -> Option<Run> {
        let [Op::Jump(1), rest @ .., Op::Accept] = self.code.as_slice() else {
            return None;
        };
        let (anchored, rest) = match rest {
            [Op::Start, rest @ ..] => (true, rest),
            _ => (false, rest),
        };
        let (suffix, rest) = match rest {
            [rest @ .., Op::End] => (true, rest),
            _ => (false, rest),
        };
        if (anchored || suffix) && self.flags & MULTILINE != 0 || !self.modes.is_empty() {
            return None;
        }
        let head = 1 + usize::from(anchored);
        let (atom, optional) = match *rest {
            [
                Op::Jump(j),
                atom,
                Op::Repeat {
                    body,
                    end,
                    lazy: false,
                },
            ] if j == head + 1 && body == j && end == head + 2 => (atom, false),
            [
                Op::Repeat {
                    body,
                    end,
                    lazy: false,
                },
                atom,
                Op::Jump(j),
            ] if j == head && body == head + 1 && end == head + 2 => (atom, true),
            _ => return None,
        };
        if !matches!(atom, Op::Consume(_) | Op::Class(..) | Op::Set(..)) {
            return None;
        }
        Some(Run {
            atom: (head + 1) as u8,
            anchored,
            suffix,
            optional,
        })
    }

    #[inline(never)]
    pub(super) fn dispatch_run(
        &self,
        run: Run,
        input: &[u16],
        pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        let scope = self.scoped(0);
        match self.code[usize::from(run.atom)] {
            Op::Class(lo, hi, inv, _)
                if hi == lo + 1
                    && !scope.ignore_case
                    && let Predicate(Test::Range(a, b), false) = scope.members[lo] =>
            {
                let pos = if !(inv || run.anchored || self.sticky || run.optional) {
                    self.skip_range(input, pos, (a, b, 2), fuel)?
                } else {
                    pos
                };
                self.scan_run(&run, input, pos, fuel, |cp, fuel| {
                    spend(fuel)?;
                    Ok((a..=b).contains(&cp) != inv)
                })
            }
            Op::Class(lo, hi, inv, false)
                if !scope.ignore_case
                    && hi - lo <= 16
                    && input.len().saturating_sub(pos) >= 32
                    && let Some((end, hit, cost)) = class_tail(&scope.members[lo..hi]) =>
            {
                self.scan_run(&run, input, pos, fuel, |cp, fuel| {
                    if cp > end {
                        charge(fuel, cost)?;
                        return Ok(hit != inv);
                    }
                    Ok(scope.class_member(lo, hi, false, cp, fuel)? != inv)
                })
            }
            Op::Consume(Predicate(Test::Property(lo, hi, negative), invert))
                if !scope.ignore_case && hi - lo > 4 =>
            {
                let ranges = &sets::RANGES[lo as usize..hi as usize];
                let negative = negative ^ invert;
                // Retain two successful spans for alternating scripts.
                // Each entry covers a positive range or a gap in a negated
                // property. Misses never become successful cache entries.
                let mut recent = (u32::MAX, u32::MAX);
                let mut previous = recent;
                self.scan_run(&run, input, pos, fuel, |cp, _| {
                    if (recent.0 <= cp && cp <= recent.1) || (previous.0 <= cp && cp <= previous.1)
                    {
                        return Ok(true);
                    }
                    let i = ranges.partition_point(|&(_, end)| end < cp);
                    let span = if let Some(&(lo, hi)) = ranges.get(i)
                        && lo <= cp
                    {
                        if negative {
                            return Ok(false);
                        }
                        (lo, hi)
                    } else {
                        if !negative {
                            return Ok(false);
                        }
                        let lo = if i == 0 { 0 } else { ranges[i - 1].1 + 1 };
                        (lo, ranges.get(i).map_or(0x10ffff, |&(next, _)| next - 1))
                    };
                    previous = recent;
                    recent = span;
                    Ok(true)
                })
            }
            Op::Consume(Predicate(Test::Range(a, b), false))
                if !scope.ignore_case && !run.anchored && !self.sticky && !run.optional =>
            {
                let pos = self.skip_range(input, pos, (a, b, 1), fuel)?;
                self.scan_run(&run, input, pos, fuel, |cp, _| Ok((a..=b).contains(&cp)))
            }
            Op::Consume(test) => {
                self.scan_run(&run, input, pos, fuel, |cp, _| Ok(test.matches(cp, &scope)))
            }
            atom => self.scan_run(&run, input, pos, fuel, |cp, fuel| {
                matches_atom(atom, &scope, cp, fuel)
            }),
        }
    }

    fn scan_run(
        &self,
        run: &Run,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
        mut matches: impl FnMut(u32, &mut u64) -> Result<bool>,
    ) -> Result<Option<Range<usize>>> {
        spend(fuel)?;
        if run.anchored && pos != 0 {
            return Ok(None);
        }
        let fixed = run.anchored || self.sticky;
        let mut start = pos;
        while let Some((cp, width)) = self.read(input, pos) {
            spend(fuel)?;
            if !matches(cp, fuel)? {
                if !run.suffix && (run.optional || start != pos) {
                    return Ok(Some(start..pos));
                }
                if fixed {
                    return Ok(None);
                }
                start = pos + width;
            }
            pos += width;
        }
        Ok((run.optional || start != pos).then_some(start..pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn skipped_marks_respect_limit_and_scratch_reuse() {
        let fast = Pattern::compile("((a))", "u").unwrap();
        let mut slow = Pattern::compile("((a))", "u").unwrap();
        slow.modes.resize(slow.code.len(), slow.flags);
        let mut scratch = Scratch::default();
        for n in [MARK_LIMIT / 2 - 2, MARK_LIMIT / 2 - 1, MARK_LIMIT / 2, 0] {
            let mut text = alloc::vec![32;n];
            text.push(97);
            let run = |p: &Pattern, s: &mut Scratch| {
                let mut f = 5_000_000;
                let mut g = Vec::new();
                let result = p.find_captures(&text, 0, &mut f, s, &mut g);
                (result, g, f)
            };
            let mut reference = Scratch::default();
            let expected = run(&slow, &mut reference);
            assert!(reference.history.marks.capacity() <= 1024);
            assert_eq!(run(&fast, &mut scratch), expected);
            if n < MARK_LIMIT / 2 {
                assert!(scratch.history.marks.len() < 16);
            }
        }
        let text = alloc::vec![0xd83d, 0xde00, 0xd800, 97];
        let mut groups = Vec::new();
        assert_eq!(
            fast.find_captures(&text, 0, &mut 1000, &mut scratch, &mut groups),
            Ok(Some(3..4))
        );
        assert_eq!(scratch.history.skipped, 4);
        assert_eq!(groups, [Some(3..4), Some(3..4)]);
    }

    #[test]
    fn repeated_capture_storage_and_fallback() {
        for (source, flags, expected) in [
            ("([0-9])+(x)", "u", true),
            ("(a)+", "", true),
            ("(a)+(a)", "", false),
            ("(a)+(b)", "i", false),
            ("(a)+?b", "u", false),
            ("(a)+(bc)", "u", false),
            ("(a)+(?=b)", "u", false),
        ] {
            let p = Pattern::compile(source, flags).unwrap();
            assert_eq!(
                matches!(p.plan, Plan::Captured),
                expected,
                "{source}/{flags}"
            );
        }
        let p = Pattern::compile("(a)+(b)", "u").unwrap();
        let mut scratch = Scratch::default();
        let mut groups = Vec::new();
        let mut input = alloc::vec![97;1024];
        input.push(98);
        assert_eq!(
            p.find_captures(&input, 0, &mut 50000, &mut scratch, &mut groups),
            Ok(Some(0..1025))
        );
        assert_eq!(groups, [Some(1023..1024), Some(1024..1025)]);
        assert_eq!(scratch.reserved_bytes(), 0);
        let long = alloc::vec![97;MARK_LIMIT/4+1];
        assert_eq!(
            p.find_captures(&long, 0, &mut 5_000_000, &mut scratch, &mut groups),
            Err(Error::Limit)
        );
        assert!(groups.is_empty());
        assert_eq!(p.find(&long, 0, &mut 5_000_000), Ok(None));
    }

    #[test]
    fn resumed_search_preserves_budget_and_history() {
        for (expr, candidate, hit) in [
            ("(ab)c", "ab!", "abc"),
            ("((ab)+)x", "abab!", "abx"),
            ("(😀)xy", "😀x!", "😀xy"),
        ] {
            let fast = Pattern::compile(expr, "u").unwrap();
            assert!(matches!(fast.plan, Plan::Leading));
            let mut slow = Pattern::compile(expr, "u").unwrap();
            slow.plan = Plan::Ordered;
            for gap in [15, 16, 17, 63, MARK_LIMIT / 2 - 8, MARK_LIMIT / 2] {
                let pad = ".".repeat(gap);
                let input: Vec<_> = alloc::format!("{candidate}💡{pad}{candidate}{pad}{hit}")
                    .encode_utf16()
                    .collect();
                let run = |p: &Pattern, mut fuel: u64| {
                    let mut g = Vec::new();
                    let mut scratch = Scratch::default();
                    let r = p.find_captures(&input, 0, &mut fuel, &mut scratch, &mut g);
                    (r, g, fuel)
                };
                let used = u64::MAX - run(&slow, u64::MAX).2;
                for n in [100, used - 1, used, used + 1] {
                    assert_eq!(run(&fast, n), run(&slow, n), "{expr} {gap} {n}");
                }
            }
        }
    }

    #[test]
    fn repeated_capture_blocks_match_ordered() {
        for expr in ["(a)+", "(a)+b", "([a-c])+(x)", "(😀)+(b)", "(界)+(b)"] {
            for flags in ["", "u", "uy"] {
                let fast = Pattern::compile(expr, flags).unwrap();
                let mut slow = Pattern::compile(expr, flags).unwrap();
                slow.plan = Plan::Ordered;
                for size in [7, 8, 23, 24, 25, 39, 40, 41, 65, 1024] {
                    let atom = expr[1..].chars().next().unwrap();
                    let run = if atom == '[' {
                        "abc".repeat(size)
                    } else {
                        alloc::format!("{atom}").repeat(size)
                    };
                    for text in [
                        alloc::format!("{run}b"),
                        alloc::format!("{run}!{run}x"),
                        alloc::format!("{run}😀"),
                    ] {
                        let input: Vec<_> = text.encode_utf16().collect();
                        let check = |p: &Pattern, mut f: u64| {
                            let mut g = Vec::new();
                            let r =
                                p.find_captures(&input, 0, &mut f, &mut Scratch::default(), &mut g);
                            (r, g, f)
                        };
                        let used = u64::MAX - check(&slow, u64::MAX).2;
                        for fuel in [100, 400, used - 1, used, used + 1] {
                            assert_eq!(
                                check(&fast, fuel),
                                check(&slow, fuel),
                                "{expr} {flags} {size} {fuel}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn repeated_capture_matches_threads_at_every_budget() {
        for expr in [
            "(a)+",
            "(a)+b",
            "(a)+(b)",
            "([a-c])+([x-z])",
            "(😀)+(b)",
            "(a)+(a)",
        ] {
            for flags in ["", "u", "uy", "i"] {
                let fast = Pattern::compile(expr, flags).unwrap();
                let mut slow = Pattern::compile(expr, flags).unwrap();
                slow.plan = Plan::Ordered;
                for text in [
                    "",
                    "b",
                    "a",
                    "aaa",
                    "aaab",
                    "aaax",
                    "!aa!ab",
                    "😀😀b",
                    "aa😀b",
                    "abx",
                ] {
                    let input: Vec<_> = text.encode_utf16().collect();
                    for start in 0..=input.len() {
                        for n in 0..=130 {
                            let run = |p: &Pattern| {
                                let mut f = n;
                                let mut g = Vec::new();
                                let r = p.find_captures(
                                    &input,
                                    start,
                                    &mut f,
                                    &mut Scratch::default(),
                                    &mut g,
                                );
                                (r, g, f)
                            };
                            assert_eq!(
                                run(&fast),
                                run(&slow),
                                "{expr}/{flags} {text} start={start} fuel={n}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn literal_selection_boundary() {
        for source in [
            "a|ab|abc",
            "aaaa|aa|a",
            "xy|xyz|x|z",
            "cab|ab|b",
            "xy|z|xyz",
        ] {
            let fast = Pattern::compile(source, "u").unwrap();
            let mut slow = Pattern::compile(source, "u").unwrap();
            slow.plan = Plan::Ordered;
            for len in [63, 64, 65, 80] {
                for suffix in ["abcd", "aaaa", "😀xyz", "cab", "xyz", "!"] {
                    let mut text = alloc::vec![32;len-suffix.encode_utf16().count()];
                    text.extend(suffix.encode_utf16());
                    for start in [0, 1, 16] {
                        let mut remaining = 10000;
                        slow.find(&text, start, &mut remaining).unwrap();
                        let cost = 10000 - remaining;
                        for n in [cost - 1, cost, cost + 1] {
                            let (mut a, mut b) = (n, n);
                            assert_eq!(
                                (fast.find(&text, start, &mut a), a),
                                (slow.find(&text, start, &mut b), b),
                                "{source} {len} {suffix} {start} {n}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn literal_priority_and_fuel() {
        let long = alloc::format!("abc|ab|z|{}", "a".repeat(130));
        let overflow = alloc::format!("{}|abc", "a".repeat(130));
        assert!(!matches!(
            Pattern::compile(&overflow, "u").unwrap().plan,
            Plan::Words(_)
        ));
        for source in [
            long.as_str(),
            "red|green|blue",
            "abcd|b|c",
            "abcd|ab|a",
            "abc|abc",
            "aa|a",
            "aa|bbb|a|ab",
            "cat|ca|cab",
            "ab|a|z",
        ] {
            let p = Pattern::compile(source, "u").unwrap();
            assert!(matches!(p.plan, Plan::Words(_)));
            let mut reference = Pattern::compile(source, "u").unwrap();
            reference.plan = Plan::Ordered;
            for text in [
                "",
                "ab",
                "abc",
                "abcd",
                "xabc",
                "aa",
                "green",
                "red",
                "cat",
                "ÿz",
                "😀blue",
                "😀🙃cab",
            ] {
                let input: Vec<_> = text.encode_utf16().collect();
                for start in 0..=input.len() {
                    for n in 0..=100 {
                        let (mut a, mut b) = (n, n);
                        assert_eq!(
                            (p.find(&input, start, &mut a), a),
                            (reference.find(&input, start, &mut b), b),
                            "{source} {text} {start} {n}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn frontier_generation_wrap_discards_old_visits() {
        let previous = [GENERATION, GENERATION | NO_GUARD as u64, u64::MAX];
        let mut seen = previous;
        let last = advance_generation(GENERATION * (u32::MAX as u64 - 1), &mut seen);
        assert_eq!(seen, previous);
        assert_eq!(last | NO_GUARD as u64, u64::MAX);
        assert_eq!(advance_generation(last, &mut seen), GENERATION);
        assert_eq!(seen, [0; 3]);
    }

    #[test]
    fn compact_indices_round_trip_without_narrowing_offsets() {
        let offset = usize::MAX - 1;
        for guard in [0, PROGRAM_LIMIT - 1, NO_GUARD] {
            let thread = Thread::new(PROGRAM_LIMIT - 1, offset, guard, MARK_LIMIT);
            assert_eq!(
                thread.unpack(),
                (PROGRAM_LIMIT - 1, offset, guard, MARK_LIMIT)
            );
        }
        assert!(size_of::<Thread>() <= size_of::<usize>() + 16);
        assert_eq!(size_of::<Mark>(), size_of::<usize>() + 8);
    }

    #[test]
    fn branch_hints_and_set_storage_are_bounded() {
        assert!(size_of::<Plan>() <= 5);
        let p = Pattern::compile("cat|dog|fish|bird|horse", "u").unwrap();
        assert!(matches!(p.plan, Plan::Branches([b'c', b'd', b'f', b'b'])));
        let mut set = Pattern::compile(r"[\q{a|b|c|ab}]", "v").unwrap();
        let size = set.reserved_bytes();
        let units = core::mem::take(&mut set.singles);
        assert_eq!(units.len(), 3);
        assert_eq!(
            size - set.reserved_bytes(),
            units.capacity() * size_of::<u32>()
        );
    }

    #[test]
    fn plans_keep_scoped_flags_and_capture_dependencies() {
        let select = |source, flags| Pattern::compile(source, flags).unwrap().plan;
        assert!(matches!(select("x", "u"), Plan::Atom));
        assert!(matches!(select("x+", "u"), Plan::Repeat(_)));
        assert!(matches!(select("^xy*$", "u"), Plan::Prefixed));
        assert!(matches!(select("^xy*$", "m"), Plan::Ordered));
        assert!(matches!(select("cat|dog", "u"), Plan::Words(_)));
        assert!(matches!(select("cat|dog", "i"), Plan::Ordered));
        assert!(matches!(select("cat|dog", "y"), Plan::Ordered));
        assert!(matches!(select("xy", "u"), Plan::Literal(_)));
        assert!(matches!(select("(?i:xy)", "u"), Plan::Ordered));
        assert!(matches!(select(r"(x)\1", "u"), Plan::Dependent));
        assert!(matches!(select("(?<=x)y", "u"), Plan::Dependent));
    }

    #[test]
    fn block_boundaries_preserve_offsets_and_costs() {
        for flags in ["", "u"] {
            let p = Pattern::compile("ab", flags).unwrap();
            for n in 14..=33 {
                let mut text = alloc::vec![111;n];
                text.extend([0xd801, 0xdc00, 0xd800, 0x61, 0x62]);
                for (lo, hi) in [
                    (97, 97),
                    (90, 110),
                    (0xd800, 0xdbff),
                    (0x10400, 0x10400),
                    (0, 1),
                ] {
                    for budget in 0..=120 {
                        let mut expected = budget;
                        let mut pos = 0;
                        let reference = (|| {
                            while let Some((cp, width)) = p.read(&text, pos) {
                                if (lo..=hi).contains(&cp) {
                                    break;
                                }
                                for _ in 0..3 {
                                    spend(&mut expected)?;
                                }
                                pos += width;
                            }
                            Ok(pos)
                        })();
                        let mut actual = budget;
                        assert_eq!(
                            (p.skip_range(&text, 0, (lo, hi, 3), &mut actual), actual),
                            (reference, expected)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn chunked_ascii_budget_at_mixed_boundaries() {
        for flags in ["u", "uy"] {
            let fast = Pattern::compile("^[a-z][a-z0-9_]*$", flags).unwrap();
            let mut slow = Pattern::compile("^[a-z][a-z0-9_]*$", flags).unwrap();
            slow.plan = Plan::Ordered;
            for index in [1, 63, 64, 65, 127, 128, 129, 159] {
                for unit in [95, 57, 33, 0xd800, 0xdc00] {
                    let mut text = alloc::vec![97;160];
                    text[index] = unit;
                    let mut rem = 5000;
                    slow.find(&text, 0, &mut rem).unwrap();
                    let cost = 5000 - rem;
                    for budget in [0, 1, 5, 20, 500, cost - 1, cost, cost + 1] {
                        let (mut a, mut b) = (budget, budget);
                        assert_eq!(
                            (fast.find(&text, 0, &mut a), a),
                            (slow.find(&text, 0, &mut b), b)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn long_scan_costs_and_captures() {
        for expr in [
            r"^[a-z][a-cb-z0-9_]*$",
            r"([a-z]+):\1",
            r"(?:ab|cd|ef)g",
            r"(?:ef|efg|eg)(g?)",
            r"(?:ef|abc|ab)(g?)",
            r"(?:ef|x|e)(g?)",
            r"(?:cat|dog|fish|bird|ef)(g?)",
            r"(?:abc|efg)(.*)",
            r"(?:a|abc|ab)c",
            r"[a-z]z",
        ] {
            for flags in ["u", "uy", ""] {
                let fast = Pattern::compile(expr, flags).unwrap();
                let mut slow = Pattern::compile(expr, flags).unwrap();
                slow.modes.resize(slow.code.len(), slow.flags);
                for suffix in ["", "!", "😀", "abc:abc", "efg"] {
                    let input: Vec<_> = (if expr.starts_with('^') {
                        "abc_9"
                    } else {
                        "     "
                    })
                    .repeat(27)
                    .encode_utf16()
                    .chain(suffix.encode_utf16())
                    .collect();
                    let mut rem = 100000;
                    let mut scratch = Scratch::default();
                    let mut groups = Vec::new();
                    slow.find_captures(&input, 0, &mut rem, &mut scratch, &mut groups)
                        .unwrap();
                    let cost = 100000 - rem;
                    for n in [0, 1, 21, cost / 2, cost - 1, cost, cost + 1] {
                        let run = |p: &Pattern| {
                            let mut f = n;
                            let mut g = Vec::new();
                            let r =
                                p.find_captures(&input, 0, &mut f, &mut Scratch::default(), &mut g);
                            (r, g, f)
                        };
                        assert_eq!(run(&fast), run(&slow), "{expr}/{flags} {suffix} {n}");
                    }
                }
            }
        }
    }

    #[test]
    fn deterministic_scans_match_every_budget() {
        for expr in [
            "(?:cat|dog|bird)[0-9]+",
            "(?:ab|cd|ef)g",
            "a|b|c|d|efg",
            "ab|abc|😀|efg|zz",
            "(?:a|b|)",
            r"([a-z]+):\1",
            r"(ab)\1",
            "^a[ab]*$",
            "^[a-z][0-9]*$",
            "^.[^x]*$",
            "^😀.*$",
            "ab",
            "aaa",
            "a(?:b|c)",
            "😀z",
        ] {
            for flags in ["", "u", "uy", "i", "iu", "m"] {
                let fast = Pattern::compile(expr, flags).unwrap();
                let mut baseline = Pattern::compile(expr, flags).unwrap();
                baseline.modes.resize(baseline.code.len(), baseline.flags);
                for text in [
                    "", "a", "abba", "aaab", "abcabc", "cat1", "bird", "caefg", "abefg", "abc:abc",
                    "a102", "ax", "😀😀", "b😀z", "a\nx",
                ] {
                    let input: Vec<_> = text.encode_utf16().collect();
                    for start in 0..=input.len() {
                        for n in 0..=48 {
                            let (mut a, mut b) = (n, n);
                            let x = fast.find(&input, start, &mut a);
                            let y = baseline.find(&input, start, &mut b);
                            assert_eq!(
                                (x, a),
                                (y, b),
                                "{expr}/{flags} {text} start={start} fuel={n}"
                            );
                        }
                    }
                }
            }
        }
        let mut scratch = Scratch::default();
        let p = Pattern::compile("^[a-z][0-9]*$", "u").unwrap();
        assert_eq!(
            p.find_with_scratch(&[97, 49], 0, &mut 100, &mut scratch),
            Ok(Some(0..2))
        );
        assert_eq!(scratch.reserved_bytes(), 0);
    }

    #[test]
    fn single_atom_matches_ordered_threads_at_every_budget() {
        let input = [0xd800, 97, 65, 10, 0xd801, 0xdc00, 97, 98, 0xdfff];
        for (expr, flags) in [
            (r"\w", ""),
            (".", "s"),
            ("[^a]", "iy"),
            ("z", "u"),
            ("[b-d0-9!]", ""),
            ("[b-d0-9!]", "iu"),
            ("[^aA]", ""),
            ("b", "y"),
            (r"\p{Letter}", "u"),
            ("[[a-z]--[a]]", "v"),
        ] {
            let fast = Pattern::compile(expr, flags).unwrap();
            let mut baseline = Pattern::compile(expr, flags).unwrap();
            baseline.modes.resize(baseline.code.len(), baseline.flags);
            let mut scratch = Scratch::default();
            for start in 0..=input.len() + 1 {
                for budget in 0..=64 {
                    let (mut f, mut b) = (budget, budget);
                    let actual = fast.find_with_scratch(&input, start, &mut f, &mut scratch);
                    let expected = baseline.find(&input, start, &mut b);
                    assert_eq!((actual, f), (expected, b), "{expr} {start} {budget}");
                }
            }
            assert_eq!(scratch.reserved_bytes(), 0, "{expr} {}", fast.code.len());
        }
    }

    #[test]
    fn cached_misses_preserve_collisions_and_budget() {
        let mut input = [97; 48];
        input[20] = 0xd801;
        input[21] = 0xdc00;
        input[47] = 33; // Same cache slot as 97.
        for expr in ["[!0-9a-z]", "[!0-9A-Z]", "[0-9A-Z]"] {
            let fast = Pattern::compile(expr, "u").unwrap();
            let mut reference = Pattern::compile(expr, "u").unwrap();
            reference
                .modes
                .resize(reference.code.len(), reference.flags);
            for budget in 0..350 {
                let (mut a, mut b) = (budget, budget);
                assert_eq!(
                    (fast.find(&input, 0, &mut a), a),
                    (reference.find(&input, 0, &mut b), b)
                );
            }
        }
    }

    #[test]
    fn compare_ordered_threads() {
        let input = [0xd800, 97, 65, 10, 0xd801, 0xdc00, 97, 98, 0xdfff];
        for (atom, flags) in [
            (r"\w", ""),
            (".", "s"),
            ("[^a]", "iy"),
            (r"\p{Any}", "u"),
            (r"\p{Letter}", "uy"),
            ("[[a-z]--[a]]", "v"),
        ] {
            for prefix in ["", "^"] {
                for suffix in ["", "$"] {
                    for repeat in ["+", "*"] {
                        let expr = format!("{prefix}{atom}{repeat}{suffix}");
                        let fast = Pattern::compile(&expr, flags).unwrap();
                        assert!(fast.run_plan().is_some(), "{expr}");
                        let mut baseline = Pattern::compile(&expr, flags).unwrap();
                        // Explicit per-instruction modes bypass run recognition.
                        baseline.modes.resize(baseline.code.len(), baseline.flags);
                        assert!(baseline.run_plan().is_none());
                        for n in 0..=input.len() {
                            for from in 0..=n + 1 {
                                let text = &input[..n];
                                assert_eq!(
                                    fast.find(text, from, &mut 10000).unwrap(),
                                    baseline.find(text, from, &mut 10000).unwrap(),
                                    "{expr}/{flags} {n} {from}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn property_intervals_preserve_boundaries_and_fuel() {
        let input = [
            0, 65, 90, 91, 96, 97, 122, 123, 0xd800, 0x4e00, 0x4eff, 0xd801, 0xdc00, 0xdfff,
            0xdbff, 0xdfff, 0x41, 0x4e00, 0x42, 0x4e01, 0x43, 0x4e02, 0x20, 0x3000, 0x21, 0x3000,
            0x22, 0x41, 0x3000,
        ];
        for expr in [
            r"^\p{Letter}+$",
            r"\P{Letter}*$",
            r"\p{Letter}+",
            r"\P{Letter}+",
            r"\p{Number}*$",
        ] {
            for flags in ["u", "uy", "iu"] {
                let fast = Pattern::compile(expr, flags).unwrap();
                let mut reference = Pattern::compile(expr, flags).unwrap();
                reference
                    .modes
                    .resize(reference.code.len(), reference.flags);
                for start in 0..=input.len() {
                    let mut pos = start;
                    if pos > 0 && fast.read(&input, pos - 1).is_some_and(|(_, n)| n == 2) {
                        pos -= 1;
                    }
                    let expected = reference.find(&input, start, &mut 10000).unwrap();
                    assert_eq!(fast.find(&input, start, &mut 10000).unwrap(), expected);
                    let plan = fast.run_plan().unwrap();
                    for budget in 0..=input.len() as u64 + 2 {
                        let (mut a, mut b) = (budget, budget);
                        let scope = fast.scoped(0);
                        let plain = fast.scan_run(&plan, &input, pos, &mut b, |cp, f| {
                            matches_atom(fast.code[usize::from(plan.atom)], &scope, cp, f)
                        });
                        assert_eq!((fast.find(&input, start, &mut a), a), (plain, b));
                    }
                }
            }
        }
    }

    #[test]
    fn class_tails_keep_short_circuit_costs_and_unicode_boundaries() {
        let mut input = alloc::vec![0xd801, 0xdc01].repeat(25);
        input.extend([0xfeff, 0xff00, 32, 57, 58, 122, 123, 0xd800, 0x2029, 0xdc00]);
        for source in [
            r"[\w\s]+",
            r"[^\dA-Z]+$",
            r"[\s\S]*",
            r"[\D\w]+",
            r"[\s\da-z]*$",
        ] {
            for flags in ["", "u", "uy", "iu"] {
                let pattern = Pattern::compile(source, flags).unwrap();
                let run = pattern.run_plan().unwrap();
                let scope = pattern.scoped(0);
                for start in [0, 2, 24, 34] {
                    for limit in 0..=256 {
                        let (mut a, mut b) = (limit, limit);
                        let expected = pattern.scan_run(&run, &input, start, &mut a, |cp, fuel| {
                            matches_atom(pattern.code[usize::from(run.atom)], &scope, cp, fuel)
                        });
                        let actual = pattern.dispatch_run(run, &input, start, &mut b);
                        assert_eq!(
                            (expected, a),
                            (actual, b),
                            "{source} {flags} {start} {limit}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bounds_and_fallbacks() {
        for (expr, flags) in [
            ("a+?", ""),
            ("a?", ""),
            ("^a+", "m"),
            ("a*$", "m"),
            ("a+b", ""),
            ("(a)+", ""),
            ("a+|b", ""),
        ] {
            assert!(Pattern::compile(expr, flags).unwrap().run_plan().is_none());
        }
        let p = Pattern::compile("^[ab]+$", "").unwrap();
        let mut scratch = Scratch::default();
        assert_eq!(
            p.find_with_scratch(&[98; 64], 0, &mut 64, &mut scratch),
            Err(Error::Budget)
        );
        assert_eq!(
            p.find_with_scratch(&[98; 64], 0, &mut 193, &mut scratch),
            Ok(Some(0..64))
        );
        assert_eq!(scratch.reserved_bytes(), 0);
    }
}

#[test]
fn ordered_classes_match_linear_membership() {
    for flags in ["", "i", "u"] {
        for (a, b) in [
            ("[ACEGIKMOQSUWYace]", "[eACEGIKMOQSUWYac]"),
            ("[^ACEGIKMOQSUWYace]+", "[^eACEGIKMOQSUWYac]+"),
            ("([ACEGIKMOQSUWYace])\\1", "([eACEGIKMOQSUWYac])\\1"),
        ] {
            let indexed = Pattern::compile(a, flags).unwrap();
            let linear = Pattern::compile(b, flags).unwrap();
            for cp in 0..128 {
                let input = [cp; 2];
                assert_eq!(
                    indexed.find(&input, 0, &mut 10000),
                    linear.find(&input, 0, &mut 10000)
                );
            }
        }
    }
}

#[test]
fn class_unions_stay_local_and_preserve_folding() {
    for flags in ["", "i", "u", "iu"] {
        for (a, b) in [
            ("[m-za-lla-f]", "[a-z]"),
            ("[^a-mg-zz]", "[^a-z]"),
            ("[ab][cd]", "[a-b][c-d]"),
            (r"[ab\Dcd]", r"[a-b\Dc-d]"),
            ("[a-cx-z]", "[abcxyz]"),
        ] {
            // Keep the first 32 members disjoint so the suffix reaches
            // the compaction threshold, including in negated classes.
            let prefix = "ab".repeat(16);
            let expand = |expr: &str| {
                let at = if expr.starts_with("[^") { 2 } else { 1 };
                alloc::format!("{}{}{}", &expr[..at], prefix, &expr[at..])
            };
            let joined = Pattern::compile(&expand(a), flags).unwrap();
            let reference = Pattern::compile(&expand(b), flags).unwrap();
            for cp in (0..128).chain([0x017f, 0x212a, 0xd800, 0xdc00]) {
                let input = [cp, 99];
                assert_eq!(
                    joined.find(&input, 0, &mut 10000),
                    reference.find(&input, 0, &mut 10000),
                    "{a} {flags} {cp}"
                );
            }
        }
    }
    let large = alloc::format!("[{}]", "a-mm-z".repeat(1024));
    let joined = Pattern::compile(&large, "").unwrap();
    assert_eq!(joined.members.len(), 32);
    assert!(joined.reserved_bytes() < 4096);
    for cp in 0..128u16 {
        assert_eq!(
            joined.find(&[cp], 0, &mut 10000).unwrap().is_some(),
            (97..=122).contains(&cp)
        );
    }
    assert!(Pattern::compile("[a-cz-a]", "").is_err());
}
