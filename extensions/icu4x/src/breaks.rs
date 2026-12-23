//! Default UAX #29 boundaries for Unicode 17.0. See UNICODE-LICENSE.txt.
//! Each cursor starts at a known boundary. Lookahead only copies the cursor.
const DATA: &[u8] = include_bytes!("breaks.dat");
#[derive(Clone, Copy)]
struct Cursor<'a> {
    input: &'a [u16],
    pos: usize,
}
impl Cursor<'_> {
    fn read(&mut self, work: &mut u64) -> Option<u32> {
        let first = *self.input.get(self.pos)?;
        *work = work.checked_sub(1)?;
        self.pos += 1;
        let cp = if (0xd800..=0xdbff).contains(&first)
            && let Some(&low @ 0xdc00..=0xdfff) = self.input.get(self.pos)
        {
            self.pos += 1;
            0x10000 + ((usize::from(first) - 0xd800) << 10) + (usize::from(low) - 0xdc00)
        } else {
            usize::from(first)
        };
        let page = (cp >> 8) * 2;
        let block = u16::from_le_bytes([DATA[page], DATA[page + 1]]) as usize;
        let i = 0x2200 + block * 1024 + (cp & 255) * 4;
        Some(u32::from_le_bytes(DATA[i..i + 4].try_into().ok()?))
    }
    fn peek(mut self, work: &mut u64, field: fn(u32) -> u8, skip: fn(u8) -> bool) -> Option<u8> {
        while self.pos < self.input.len() {
            let value = field(self.read(work)?);
            if !skip(value) {
                return Some(value);
            }
        }
        Some(0)
    }
}
fn pictographic(p: u32) -> bool {
    p & 0x8000 != 0
}
fn grapheme(mut cursor: Cursor<'_>, work: &mut u64) -> Option<usize> {
    let mut previous = 0;
    let mut indic = 0;
    let mut emoji = false;
    let mut joined = false;
    let mut odd = false;
    while cursor.pos < cursor.input.len() {
        let start = cursor.pos;
        let p = cursor.read(work)?;
        let current = p & 15;
        let consonant = (p >> 13) & 3;
        let keep = match (previous, current) {
            (1, 2) => true,
            (1..=3, _) | (_, 1..=3) => false,
            (9, 9 | 10 | 12 | 13) | (10 | 12, 10 | 11) | (11 | 13, 11) => true,
            (_, 4 | 5 | 8) | (7, _) => true,
            (_, 6) if odd => true,
            _ => (consonant == 3 && indic == 2) || (joined && pictographic(p)),
        };
        if start != 0 && !keep {
            return Some(start);
        }
        indic = match consonant {
            3 => 1,
            2 if indic != 0 => 2,
            1 => indic,
            _ => 0,
        };
        joined = emoji && current == 5;
        emoji = pictographic(p) || (current == 4 && emoji);
        odd = current == 6 && !odd;
        previous = current;
    }
    Some(cursor.pos)
}
fn word_class(p: u32) -> u8 {
    ((p >> 4) & 31) as u8
}
fn word(mut cursor: Cursor<'_>, work: &mut u64) -> Option<(usize, bool)> {
    let mut raw = 0;
    let mut last = 0;
    let mut prev = 0;
    let mut odd = false;
    let mut lexical = false;
    let letter = |x| matches!(x, 8 | 9);
    let mid_letter = |x| matches!(x, 13 | 14 | 16);
    let mid_num = |x| matches!(x, 14..=16);
    while cursor.pos < cursor.input.len() {
        let start = cursor.pos;
        let p = cursor.read(work)?;
        let c = word_class(p);
        let next = |w: &mut u64| cursor.peek(w, word_class, |x| matches!(x, 4..=6));
        let keep = if raw == 1 && c == 2 {
            true
        } else if matches!(raw, 1..=3) || matches!(c, 1..=3) {
            false
        } else if (raw == 5 && pictographic(p)) || (raw == 7 && c == 7) || matches!(c, 4..=6) {
            true
        } else {
            match (last, c) {
                (8..=10, 8..=10) | (9, 16) | (11, 11) | (8..=12, 12) | (12, 8..=11) => true,
                (18, 18) => odd,
                (9, 17) => next(work)? == 9,
                (17, 9) => prev == 9,
                (a, b) if letter(a) && mid_letter(b) => letter(next(work)?),
                (a, b) if mid_letter(a) && letter(b) => letter(prev),
                (10, b) if mid_num(b) => next(work)? == 10,
                (a, 10) if mid_num(a) => prev == 10,
                _ => false,
            }
        };
        if start != 0 && !keep {
            return Some((start, lexical));
        }
        lexical |= matches!(c, 8..=11) || (c == 0 && p & 0x10000 != 0);
        if start == 0 || !matches!(c, 4..=6) {
            odd = c == 18 && !odd;
            prev = last;
            last = c;
        }
        raw = c;
    }
    Some((cursor.pos, lexical))
}
fn sentence_class(p: u32) -> u8 {
    ((p >> 9) & 15) as u8
}
fn sentence(mut cursor: Cursor<'_>, work: &mut u64) -> Option<usize> {
    let mut prev = 0;
    let mut last = 0;
    let mut term = 0;
    let mut spaces = false;
    while cursor.pos < cursor.input.len() {
        let start = cursor.pos;
        let c = sentence_class(cursor.read(work)?);
        if matches!(last, 1..=3) && !(last == 1 && c == 2) {
            return Some(start);
        }
        if matches!(c, 4 | 5) {
            continue;
        }
        if term != 0 {
            let keep = matches!(c, 1..=3 | 6 | 7 | 13 | 14)
                || (c == 12 && !spaces)
                || (last == 6 && (c == 11 || (matches!(prev, 8 | 9) && c == 8)))
                || (term == 6
                    && (c == 9
                        || (matches!(c, 0 | 11 | 12)
                            && cursor.peek(
                                work,
                                sentence_class,
                                |x| !matches!(x,1..=3|6..=10),
                            )? == 9)));
            if !keep {
                return Some(start);
            }
        }
        match c {
            6 | 7 => {
                term = c;
                spaces = false;
            }
            12 if !spaces => {}
            13 => spaces = true,
            _ => term = 0,
        }
        prev = last;
        last = c;
    }
    Some(cursor.pos)
}

pub(super) fn next(input: &[u16], granularity: &str, work: &mut u64) -> Option<(usize, bool)> {
    let cursor = Cursor { input, pos: 0 };
    match granularity {
        "grapheme" => Some((grapheme(cursor, work)?, false)),
        "word" => word(cursor, work),
        "sentence" => Some((sentence(cursor, work)?, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn budget_limits_scanning_and_lookahead() {
        for kind in ["grapheme", "word", "sentence"] {
            assert_eq!(super::next(&[65, 0x301, 66], kind, &mut 1), None);
            assert_eq!(super::next(&[0xd800], kind, &mut 1), Some((1, false)));
        }
    }
}
