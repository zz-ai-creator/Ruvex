//! Default Unicode case conversion over UTF-16. Unpaired surrogates
//! survive unchanged and end the context for a possible final sigma.
use super::*;

fn context(c: char) -> Option<bool> {
    if c.is_ascii_alphabetic() {
        return Some(true);
    }
    if ruvex_regexp::unicode_property("Case_Ignorable", c)? {
        return None;
    }
    ruvex_regexp::unicode_property("Cased", c)
}

fn convert(s: &[u16], upper: bool, mut emit: impl FnMut(u16)) {
    let mut input = char::decode_utf16(s.iter().copied());
    let mut preceding = false;
    while let Some(item) = input.next() {
        let ch = match item {
            Ok(ch) => ch,
            Err(e) => {
                emit(e.unpaired_surrogate());
                preceding = false;
                continue;
            }
        };
        let mut push = |c: char| {
            for &u in c.encode_utf16(&mut [0; 2]).iter() {
                emit(u);
            }
        };
        if upper {
            ch.to_uppercase().for_each(push);
        } else {
            // Lookahead stops at the next non-ignorable scalar. Two
            // sigmas cannot scan the same run of ignorable characters.
            if ch == 'Σ'
                && preceding
                && !input
                    .clone()
                    .find_map(|r| r.map_or(Some(false), context))
                    .unwrap_or(false)
            {
                push('ς');
            } else {
                ch.to_lowercase().for_each(push);
            }
            if let Some(cased) = context(ch) {
                preceding = cased;
            }
        }
    }
}

pub(super) fn call(c: &mut Invocation<'_>, v: Slot, upper: bool) -> Step {
    let (size, changed) = c.with_string_work(v, v, |s, _, work| {
        *work = work
            .checked_sub(2 * s.len() as u64)
            .ok_or(StorageError::Work)?;
        let mut n = 0usize;
        let mut changed = false;
        convert(s, upper, |u| {
            changed |= s.get(n) != Some(&u);
            n += 1;
        });
        Ok((n, changed || n != s.len()))
    })?;
    if !changed {
        return Ok(Some(v));
    }
    let mut out = c.heap.buffer(size)?;
    convert(units(c, v)?, upper, |u| out.push(u));
    result(c, out)
}
