//! A greedy run of a single consuming predicate needs no pending threads.
//! With a final anchor only the last contiguous run can win.
use super::*;

pub(super) struct Run {
    atom: Op,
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

impl Pattern {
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
            atom,
            anchored,
            suffix,
            optional,
        })
    }

    pub(super) fn scan_run(
        &self,
        run: Run,
        input: &[u16],
        mut pos: usize,
        fuel: &mut u64,
    ) -> Result<Option<Range<usize>>> {
        spend(fuel)?;
        if run.anchored && pos != 0 {
            return Ok(None);
        }
        let fixed = run.anchored || self.sticky;
        let mut start = pos;
        let scope = self.scoped(0);
        while let Some((cp, width)) = self.read(input, pos) {
            spend(fuel)?;
            let hit = matches_atom(run.atom, &scope, cp, fuel)?;
            if !hit {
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
