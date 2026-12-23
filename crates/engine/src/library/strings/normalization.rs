//! Unicode normalization of UTF-16. Lone surrogates act as inert starters.
use super::*;
mod data;

const S: u32 = 0xac00;
const L: u32 = 0x1100;
const V: u32 = 0x1161;
const T: u32 = 0x11a7;
const TRAILS: u32 = 28;
const VOWELS: u32 = 21;
const BLOCK: u32 = VOWELS * TRAILS;
const SYLLABLES: u32 = 19 * BLOCK;

pub(super) fn class(cp: u32) -> u8 {
    if cp < 0x300 {
        return 0;
    }
    data::CLASS
        .binary_search_by_key(&cp, |x| x.0)
        .map_or(0, |i| data::CLASS[i].1)
}

fn pair(a: u32, b: u32) -> Option<u32> {
    if (L..L + 19).contains(&a) && (V..V + VOWELS).contains(&b) {
        return Some(S + (a - L) * BLOCK + (b - V) * TRAILS);
    }
    if (S..S + SYLLABLES).contains(&a)
        && (a - S).is_multiple_of(TRAILS)
        && (T + 1..T + TRAILS).contains(&b)
    {
        return Some(a + b - T);
    }
    if b < 0x300 {
        return None;
    }
    data::COMPOSE
        .binary_search_by_key(&(a, b), |x| (x.0, x.1))
        .ok()
        .map(|i| data::COMPOSE[i].2)
}

fn decompose(cp: u32, compat: bool, tmp: &mut [u32; 3]) -> &[u32] {
    if (S..S + SYLLABLES).contains(&cp) {
        let n = cp - S;
        *tmp = [L + n / BLOCK, V + (n % BLOCK) / TRAILS, T + n % TRAILS];
        return &tmp[..if tmp[2] == T { 2 } else { 3 }];
    }
    if cp >= 0xa0
        && let Ok(i) = data::DECOMP.binary_search_by_key(&cp, |x| x.0)
    {
        let (_, a, n, b, m) = data::DECOMP[i];
        let (start, len) = if compat { (b, m) } else { (a, n) };
        if len != 0 {
            return &data::PARTS[start as usize..start as usize + len as usize];
        }
    }
    tmp[0] = cp;
    &tmp[..1]
}

// A stable bucket pass bounds the cost of arbitrarily long descending
// combining sequences. Short runs stay in place.
fn order(run: &mut [u32], spare: usize) -> Result<(), Failure> {
    if run.len() <= 32 {
        for i in 1..run.len() {
            let cp = run[i];
            let rank = class(cp);
            let mut j = i;
            while j > 0 && class(run[j - 1]) > rank {
                run[j] = run[j - 1];
                j -= 1;
            }
            run[j] = cp;
        }
        return Ok(());
    }
    if core::mem::size_of_val(run) > spare {
        return Err(StorageError::Limit.into());
    }
    let mut positions = [0usize; 256];
    for &v in run.iter() {
        positions[class(v) as usize] += 1;
    }
    let mut n = 0;
    for slot in &mut positions {
        let count = *slot;
        *slot = n;
        n += count;
    }
    let mut sorted = Vec::new();
    sorted
        .try_reserve_exact(n)
        .map_err(|_| StorageError::Allocation)?;
    sorted.resize(n, 0);
    for &v in run.iter() {
        let pos = &mut positions[class(v) as usize];
        sorted[*pos] = v;
        *pos += 1;
    }
    run.copy_from_slice(&sorted);
    Ok(())
}

fn compose(points: &mut Vec<u32>) {
    let mut starter: Option<usize> = None;
    let mut previous = 0;
    let mut dest = 0;
    for i in 0..points.len() {
        let b = points[i];
        let rank = class(b);
        if (previous == 0 || previous < rank)
            && let Some(k) = starter
            && let Some(a) = pair(points[k], b)
        {
            points[k] = a;
            continue;
        }
        if rank == 0 {
            starter = Some(dest)
        }
        points[dest] = b;
        dest += 1;
        previous = rank;
    }
    points.truncate(dest);
}

fn normalize(
    input: &[u16],
    compat: bool,
    composed: bool,
    limit: usize,
    work: &mut u64,
) -> Result<Vec<u32>, Failure> {
    let mut points = Vec::new();
    let mut first = 0;
    let mut last = 0;
    let mut unordered = false;
    for item in char::decode_utf16(input.iter().copied()) {
        let cp = item.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from);
        let mut tmp = [0; 3];
        let seq = decompose(cp, compat, &mut tmp);
        *work = work
            .checked_sub(1 + seq.len() as u64 * 4)
            .ok_or(StorageError::Work)?;
        if seq.len() > (limit / 4).saturating_sub(points.len()) {
            return Err(StorageError::Limit.into());
        }
        if points.capacity() - points.len() < seq.len() {
            let target = (points.capacity().saturating_mul(2))
                .max(16)
                .max(points.len() + seq.len())
                .min(limit / 4);
            points
                .try_reserve_exact(target - points.len())
                .map_err(|_| StorageError::Allocation)?;
        }
        for &v in seq {
            let rank = class(v);
            if rank == 0 {
                if unordered {
                    let spare = limit - points.capacity() * 4;
                    order(&mut points[first..], spare)?;
                }
                unordered = false;
                first = points.len() + 1;
            } else if rank < last {
                unordered = true;
            }
            last = rank;
            points.push(v);
        }
    }
    if unordered {
        let spare = limit - points.capacity() * 4;
        order(&mut points[first..], spare)?;
    }
    if composed {
        compose(&mut points)
    }
    Ok(points)
}

pub(super) fn call(c: &mut Invocation<'_>, input: Slot) -> Step {
    let form = c.argument(0)?;
    let (compat, composed) = if form == Value::Undefined {
        (false, true)
    } else {
        let Some(form) = c.string_step(form)? else {
            return Ok(None);
        };
        match units(c, form)? {
            [78, 70, 67] => (false, true),
            [78, 70, 68] => (false, false),
            [78, 70, 75, 67] => (true, true),
            [78, 70, 75, 68] => (true, false),
            _ => return Err(Failure::Thrown(Exception::RangeError)),
        }
    };
    let limit = c.heap.available();
    let points = c.with_string_work(input, input, |s, _, work| {
        if s.iter().all(|&x| x < 128) {
            *work = work.checked_sub(s.len() as u64).ok_or(StorageError::Work)?;
            return Ok(None);
        }
        normalize(s, compat, composed, limit, work).map(Some)
    })?;
    let Some(points) = points else {
        return Ok(Some(input));
    };
    if points
        .iter()
        .copied()
        .eq(char::decode_utf16(units(c, input)?.iter().copied())
            .map(|v| v.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from)))
    {
        return Ok(Some(input));
    }
    let len = points
        .iter()
        .map(|&cp| if cp > 0xffff { 2usize } else { 1 })
        .sum();
    if text_charge(len)? > limit.saturating_sub(points.capacity() * 4) {
        return Err(StorageError::Limit.into());
    }
    let mut out = c.heap.buffer(len)?;
    for cp in points {
        push(&mut out, cp)
    }
    result(c, out)
}

/// The default non-Intl order compares canonically decomposed code points.
/// Both operands must be converted before testing equality.
pub(super) fn compare(c: &mut Invocation<'_>, left: Slot) -> Step {
    let Some(right) = c.string_step(c.argument(0)?)? else {
        return Ok(None);
    };
    let limit = c.heap.available();
    let order = c.with_string_work(left, right, |a, b, work| {
        *work = work
            .checked_sub((a.len() + b.len()) as u64)
            .ok_or(StorageError::Work)?;
        if a == b || a.iter().chain(b).all(|&u| u < 128) {
            return Ok(a.cmp(b));
        }
        let first = normalize(a, false, false, limit, work)?;
        let second = normalize(
            b,
            false,
            false,
            limit.saturating_sub(first.capacity() * 4),
            work,
        )?;
        Ok(first.cmp(&second))
    })?;
    Ok(Some(Value::Number(match order {
        core::cmp::Ordering::Less => -1.,
        core::cmp::Ordering::Equal => 0.,
        core::cmp::Ordering::Greater => 1.,
    })))
}
