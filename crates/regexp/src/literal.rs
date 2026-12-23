//! Linear, fixed-width literal programs without capture or control edges.
use super::*;

impl Pattern {
    pub(super) fn literal_head(&self) -> Option<u32> {
        let [Op::Jump(1), words @ .., Op::Accept] = self.code.as_slice() else {
            return None;
        };
        if words.len() < 4 || !words.len().is_multiple_of(2) {
            return None;
        }
        let mut first = None;
        for (i, pair) in words.chunks_exact(2).enumerate() {
            let [
                Op::Jump(next),
                Op::Consume(Predicate(Test::Range(a, b), false)),
            ] = pair
            else {
                return None;
            };
            if *next != 2 * i + 2 || a != b || *a > 0xffff || (0xd800..=0xdfff).contains(a) {
                return None;
            }
            first.get_or_insert(*a);
        }
        first
    }

    // Every start visits two jumps and the initial consume. A partial
    // match pays two more instructions per attempted continuation.
    // Equal-length starts cannot merge. After success only starts before
    // the winning end contribute to the ordered executor's budget.
    #[inline(never)]
    pub(super) fn literal_search(
        &self,
        first: u32,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        let mut winner = None;
        let mut stop = input.len();
        loop {
            pos = self.skip_range(&input[..stop], pos, (first, first, 3), fuel)?;
            if pos == stop {
                if winner.is_none() {
                    runs::charge(fuel, 3)?;
                }
                return Ok(winner);
            }
            runs::charge(fuel, 3)?;
            let mut at = pos + 1;
            let mut pc = 4;
            while winner.is_none() || at < stop {
                if pc >= self.code.len() {
                    spend(fuel)?;
                    stop = at;
                    winner = Some(pos..at);
                    break;
                }
                runs::charge(fuel, 2)?;
                let Op::Consume(Predicate(Test::Range(c, _), _)) = self.code[pc] else {
                    return Err(Error::Invalid);
                };
                if input.get(at) != Some(&(c as u16)) {
                    break;
                }
                at += 1;
                pc += 2;
            }
            pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_literals_preserve_the_ordered_budget() {
        for source in ["aa", "aba", "aaaab", "界界", "abab", "xÿ", "αβ"] {
            for flags in ["", "u"] {
                let fast = Pattern::compile(source, flags).unwrap();
                assert!(matches!(fast.plan, runs::Plan::Literal(_)));
                let mut slow = Pattern::compile(source, flags).unwrap();
                slow.plan = runs::Plan::Ordered;
                for text in [
                    "",
                    "a",
                    "aaaaaaaa",
                    "aaaaab",
                    "ababa",
                    "😀界界",
                    "αβα",
                    "xÿ",
                    "😀x😀aa",
                ] {
                    let input: Vec<_> = text.encode_utf16().collect();
                    for start in 0..=input.len() {
                        for budget in 0..=96 {
                            let (mut a, mut b) = (budget, budget);
                            assert_eq!(
                                (fast.find(&input, start, &mut a), a),
                                (slow.find(&input, start, &mut b), b),
                                "{source}/{flags} {text} {start} {budget}"
                            );
                        }
                    }
                }
            }
        }
    }
}
