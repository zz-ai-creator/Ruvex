//! Longest-prefix numeric conversions. The radix conversion can run guest
//! code, so retain the original string across suspension and collection.
use super::*;
use alloc::vec::Vec;

pub(super) fn call(c: &mut Invocation<'_>, first: Slot, op: Method) -> Step {
    if c.cursor == 0 {
        let Some(s) = c.string_step(first)? else {
            return Ok(None);
        };
        c.saved = Some(s);
        c.cursor = 1;
        c.phase = 0;
        if op == Method::ParseInt {
            return Ok(None);
        }
    }
    let radix = if op == Method::ParseInt {
        let Some(n) = c.uint32_step(c.argument(1)?)? else {
            return Ok(None);
        };
        Some(n)
    } else {
        None
    };
    let s = c.saved.ok_or(StorageError::Kind)?;
    let available = c.heap.available();
    let n = c.with_string_work(s, s, |mut s, _, work| {
        *work = work.checked_sub(s.len() as u64).ok_or(StorageError::Work)?;
        while s.first().is_some_and(|u| ruvex_value::trim_char(*u)) {
            s = &s[1..];
        }
        let sign = if s.first() == Some(&45) { -1.0 } else { 1.0 };
        if matches!(s.first(), Some(43 | 45)) {
            s = &s[1..];
        }
        let n = match radix {
            Some(radix) => integer(s, radix, work)?,
            None => decimal(s, available)?,
        };
        Ok(sign * n)
    })?;
    Ok(Some(Value::Number(n)))
}

fn integer(mut s: &[u16], mut radix: u32, work: &mut u64) -> Result<f64, Failure> {
    if matches!(radix, 0 | 16) && matches!(s, [48, 88 | 120, ..]) {
        radix = 16;
        s = &s[2..];
    } else if radix == 0 {
        radix = 10;
    }
    if !(2..=36).contains(&radix) {
        return Ok(f64::NAN);
    }
    // Once the unsigned magnitude exceeds 1024 bits it cannot round
    // to a finite double, regardless of the remaining digits.
    let mut words = [0u32; 32];
    let mut len = 0;
    let mut found = false;
    for &u in s {
        let Some(d) = char::from_u32(u.into()).and_then(|c| c.to_digit(radix)) else {
            break;
        };
        found = true;
        *work = work.checked_sub(len as u64).ok_or(StorageError::Work)?;
        let mut carry = u64::from(d);
        for w in &mut words[..len] {
            carry += u64::from(*w) * u64::from(radix);
            *w = carry as u32;
            carry >>= 32;
        }
        if carry != 0 {
            if len == words.len() {
                return Ok(f64::INFINITY);
            }
            words[len] = carry as u32;
            len += 1;
        }
    }
    Ok(if found {
        ruvex_integer::Ref::new(false, &words[..len]).as_number()
    } else {
        f64::NAN
    })
}

fn decimal(s: &[u16], available: usize) -> Result<f64, Failure> {
    if s.starts_with(&b"Infinity".map(u16::from)) {
        return Ok(f64::INFINITY);
    }
    let digits = |mut i: usize| {
        while matches!(s.get(i), Some(48..=57)) {
            i += 1;
        }
        i
    };
    let mut end = digits(0);
    if s.get(end) == Some(&46) {
        end = digits(end + 1);
        if end == 1 {
            return Ok(f64::NAN);
        }
    }
    if end == 0 {
        return Ok(f64::NAN);
    }
    if matches!(s.get(end), Some(69 | 101)) {
        let start = end + 1 + usize::from(matches!(s.get(end + 1), Some(43 | 45)));
        let n = digits(start);
        if n > start {
            end = n;
        }
    }
    let mut local = [0; 64];
    let mut extra = Vec::new();
    let scratch = if end <= local.len() {
        &mut local[..end]
    } else {
        if end > available {
            return Err(StorageError::Limit.into());
        }
        extra
            .try_reserve_exact(end)
            .map_err(|_| StorageError::Allocation)?;
        extra.resize(end, 0);
        &mut extra[..]
    };
    ruvex_value::parse_number(&s[..end], scratch).ok_or(StorageError::Kind.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_trailing_code_unit() {
        for u in 0..=u16::MAX {
            let mut work = 100;
            let digit = char::from_u32(u.into()).and_then(|c| c.to_digit(36));
            let expected = digit.map_or(71, |d| 71 * 36 + d);
            assert_eq!(
                integer(&[49, 90, u], 36, &mut work).unwrap(),
                f64::from(expected)
            );
            if !(48..=57).contains(&u) {
                assert_eq!(decimal(&[48, 46, 49, 101, 49, u], 64).unwrap(), 1.0);
            }
        }
    }
}
