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

#[derive(Clone, Copy, PartialEq)]
enum Language {
    Default,
    Turkic,
    #[cfg(feature = "intl")]
    Lithuanian,
}

#[cfg(feature = "intl")]
pub(super) fn localized(c: &mut Invocation<'_>, upper: bool) -> Step {
    // Convert the receiver once, before any observable locale list access.
    let initial = if c.output.is_none() {
        let Some(value) = c.string_step(c.receiver)? else {
            return Ok(None);
        };
        c.phase = 0;
        Some(value)
    } else {
        None
    };
    let locales = intl::canonical_into(c, c.argument(0)?, 3)?;
    if let Some(value) = initial {
        scratch::dense::save(c, 2, value)?;
    }
    let Some(Value::Object(array)) = locales else {
        return Ok(None);
    };
    let language = if let Some(tag) = c.heap.direct_index(array, 0)? {
        let units = units(c, tag)?;
        let primary = units.split(|u| *u == 45).next().unwrap_or_default();
        if primary == b"tr".map(u16::from) || primary == b"az".map(u16::from) {
            Language::Turkic
        } else if primary == b"lt".map(u16::from) {
            Language::Lithuanian
        } else {
            Language::Default
        }
    } else {
        Language::Default
    };
    transform(c, scratch::dense::slot(c, 2)?, upper, language)
}

fn convert(s: &[u16], upper: bool, language: Language, mut emit: impl FnMut(u16)) {
    let mut after_base = false;
    let mut input = char::decode_utf16(s.iter().copied());
    let mut preceding = false;
    while let Some(item) = input.next() {
        let ch = match item {
            Ok(ch) => ch,
            Err(e) => {
                emit(e.unpaired_surrogate());
                preceding = false;
                after_base = false;
                continue;
            }
        };
        let mut push = |c: char| {
            for &u in c.encode_utf16(&mut [0; 2]).iter() {
                emit(u);
            }
        };
        // Unicode SpecialCasing contexts stop at a starter or an above
        // mark. Inspect original scalars, including supplementary marks.
        let mut mapped = false;
        if language != Language::Default {
            let turkic = language == Language::Turkic;
            let above = || {
                input
                    .clone()
                    .map_while(Result::ok)
                    .find(|&cp| matches!(normalization::class(cp as u32), 0 | 230))
            };
            mapped = true;
            match (turkic, upper, ch) {
                (true, true, 'i') => push('İ'),
                (true, false, 'İ') => push('i'),
                (true, false, 'I') if above() != Some('\u{307}') => push('ı'),
                (true, false, '\u{307}') | (false, true, '\u{307}') if after_base => {}
                (false, false, 'I' | 'J' | 'Į')
                    if above().is_some_and(|v| normalization::class(v as u32) == 230) =>
                {
                    ch.to_lowercase().for_each(&mut push);
                    push('\u{307}');
                }
                (false, false, 'Ì' | 'Í' | 'Ĩ') => {
                    push('i');
                    push('\u{307}');
                    push(match ch {
                        'Ì' => '\u{300}',
                        'Í' => '\u{301}',
                        _ => '\u{303}',
                    });
                }
                _ => mapped = false,
            }
            if matches!(normalization::class(ch as u32), 0 | 230) {
                after_base = if turkic {
                    ch == 'I'
                } else {
                    upper && ruvex_regexp::unicode_property("Soft_Dotted", ch) == Some(true)
                };
            }
        }
        if upper && !mapped {
            ch.to_uppercase().for_each(push);
        } else if !upper {
            // Lookahead stops at the next non-ignorable scalar. Two
            // sigmas cannot scan the same run of ignorable characters.
            if !mapped
                && ch == 'Σ'
                && preceding
                && !input
                    .clone()
                    .find_map(|r| r.map_or(Some(false), context))
                    .unwrap_or(false)
            {
                push('ς');
            } else if !mapped {
                ch.to_lowercase().for_each(push);
            }
            if let Some(cased) = context(ch) {
                preceding = cased;
            }
        }
    }
}

pub(super) fn call(c: &mut Invocation<'_>, v: Slot, upper: bool) -> Step {
    transform(c, v, upper, Language::Default)
}

#[inline]
fn transform(c: &mut Invocation<'_>, v: Slot, upper: bool, language: Language) -> Step {
    let (size, changed) = c.with_string_work(v, v, |s, _, work| {
        *work = work
            .checked_sub(2 * s.len() as u64)
            .ok_or(StorageError::Work)?;
        let mut n = 0usize;
        let mut changed = false;
        convert(s, upper, language, |u| {
            changed |= s.get(n) != Some(&u);
            n += 1;
        });
        Ok((n, changed || n != s.len()))
    })?;
    if !changed {
        return Ok(Some(v));
    }
    let mut out = c.heap.buffer(size)?;
    convert(units(c, v)?, upper, language, |u| out.push(u));
    result(c, out)
}
