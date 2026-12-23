//! Stable bottom-up merge over private views. Snapshot before comparing.
//! Sorting never exposes either work area to a comparator.
use super::*;
use scratch::dense::{save, slot};
const WIDTH: u8 = 4;
const LEFT: u8 = 5;
const RIGHT: u8 = 6;
const MIDDLE: u8 = 7;
const STOP: u8 = 8;
const CHECK_ORDER: u8 = 8;
const TAKE: u8 = 9;
const PREPARE: u8 = 10;
const MERGE: u8 = 11;
const COMPARED: u8 = 12;
const NUMBER: u8 = 16;
const PUBLISH: u8 = 24;

fn pos(c: &Invocation<'_>, field: u8) -> Result<usize, Failure> {
    let Value::Number(n) = slot(c, field)? else {
        return Err(StorageError::Kind.into());
    };
    Ok(n as usize)
}
fn mark(c: &mut Invocation<'_>, field: u8, n: usize) -> Result<(), Failure> {
    save(c, field, Value::Number(n as f64))
}

// Map IEEE encodings to unsigned order, with -0 before +0 and all
// NaNs equal at the end. The merge moves the original bytes unchanged.
fn float_key(bits: u64, sign: u64, infinity: u64) -> u64 {
    if bits & !sign > infinity {
        u64::MAX
    } else if bits & sign != 0 {
        !bits & (sign - 1)
    } else {
        bits | sign
    }
}

struct Runs {
    left: usize,
    right: usize,
    width: usize,
    cursor: usize,
}

impl Runs {
    fn merge<const N: usize, K: Ord>(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        key: impl Fn([u8; N]) -> K,
    ) {
        let src = input.as_chunks::<N>().0;
        let dst = output.as_chunks_mut::<N>().0;
        let n = src.len();
        let end = n.min(self.cursor.saturating_add(512));
        while self.cursor < end {
            // A partial merge may resume anywhere inside a pair of runs.
            let base = self.cursor & !((self.width - 1) | self.width);
            let mid = n.min(base.saturating_add(self.width));
            let stop = n.min(mid.saturating_add(self.width));
            let limit = stop.min(end);
            while self.left < mid && self.right < stop && self.cursor < limit {
                let a = src[self.left];
                let b = src[self.right];
                dst[self.cursor] = if key(a) <= key(b) {
                    self.left += 1;
                    a
                } else {
                    self.right += 1;
                    b
                };
                self.cursor += 1;
            }
            if self.cursor < limit {
                let at = if self.left == mid {
                    &mut self.right
                } else {
                    &mut self.left
                };
                let len = limit - self.cursor;
                dst[self.cursor..limit].copy_from_slice(&src[*at..*at + len]);
                *at += len;
                self.cursor = limit;
            }
            if self.cursor == stop {
                self.left = stop;
                self.right = n.min(stop.saturating_add(self.width));
            }
        }
    }
}

enum Pass<'a> {
    Check,
    Merge(&'a mut Runs, &'a mut [u8]),
}

impl Pass<'_> {
    // Both passes must agree on signed zero, NaNs and exact BigInt order.
    fn apply<const N: usize, K: Ord>(self, input: &[u8], key: impl Fn([u8; N]) -> K) -> bool {
        match self {
            Self::Check => input
                .as_chunks::<N>()
                .0
                .iter()
                .copied()
                .map(key)
                .is_sorted(),
            Self::Merge(runs, output) => {
                runs.merge(input, output, key);
                true
            }
        }
    }

    fn advance(self, kind: Element, a: &[u8]) -> bool {
        use Element::*;
        match kind {
            Int8 => self.apply(a, i8::from_le_bytes),
            Uint8 | Uint8Clamped => self.apply(a, u8::from_le_bytes),
            Int16 => self.apply(a, i16::from_le_bytes),
            Uint16 => self.apply(a, u16::from_le_bytes),
            Int32 => self.apply(a, i32::from_le_bytes),
            Uint32 => self.apply(a, u32::from_le_bytes),
            BigInt64 => self.apply(a, i64::from_le_bytes),
            BigUint64 => self.apply(a, u64::from_le_bytes),
            Float16 => self.apply(a, |x| {
                float_key(u16::from_le_bytes(x) as u64, 1 << 15, 0x7c00)
            }),
            Float32 => self.apply(a, |x| {
                float_key(u32::from_le_bytes(x) as u64, 1 << 31, 0x7f800000)
            }),
            Float64 => self.apply(a, |x| {
                float_key(u64::from_le_bytes(x), 1 << 63, 0x7ff0000000000000)
            }),
        }
    }
}

fn element(c: &Invocation<'_>, src: Handle, i: usize) -> Result<Slot, Failure> {
    c.heap.indexed_value(src, i as u32)?.ok_or(TYPE)
}

// A batch cannot run a getter, observe the destination or allocate.
// Keep untouched bytes in the private snapshot until publication.
fn numeric_run(
    c: &mut Invocation<'_>,
    callback: Handle,
    kind: Element,
    src: Handle,
    dest: Handle,
    mut left: usize,
    mut right: usize,
) -> Result<bool, Failure> {
    let mut mid = pos(c, MIDDLE)?;
    let mut stop = pos(c, STOP)?;
    let span = pos(c, WIDTH)?;
    let mut cursor = c.cursor;
    let n = c.length as usize;
    let width = kind.size();
    {
        let Some((heap, mut compare)) = c.numeric_pairs(callback) else {
            return Ok(false);
        };
        let (input, output) = heap.indexed_pair(src, dest, kind, n)?;
        let read = |index: usize| {
            let bytes = &input[index * width..][..width];
            let mut word = [0; 8];
            word[..width].copy_from_slice(bytes);
            let Value::Number(x) = kind.decode(u64::from_le_bytes(word)) else {
                unreachable!()
            };
            (bytes, x)
        };
        while left < mid && right < stop {
            let (a, x) = read(left);
            let (b, y) = read(right);
            let Some(order) = compare(x, y) else { break };
            let bytes = if order > 0. {
                right += 1;
                b
            } else {
                left += 1;
                a
            };
            output[cursor * width..][..width].copy_from_slice(bytes);
            cursor += 1;
            if left == mid || right == stop {
                // The final reply also pays for one bounded tail copy.
                // A subsequent comparison still pays its full call cost.
                let at = if left == mid { &mut right } else { &mut left };
                let count = (stop - cursor).min(512);
                output[cursor * width..(cursor + count) * width]
                    .copy_from_slice(&input[*at * width..(*at + count) * width]);
                *at += count;
                cursor += count;
                if cursor != stop || n - stop <= span {
                    break;
                }
                left = stop;
                mid = left + span;
                right = mid;
                stop = n.min(mid.saturating_add(span));
            }
        }
    }
    if cursor == c.cursor {
        return Ok(false);
    }
    c.cursor = cursor;
    // At a pair boundary the next call must start from PREPARE, just
    // like a single-step comparator that returned on its last unit.
    // A nonempty right run implies a full left run of length span.
    if cursor == stop || cursor == mid - span {
        c.phase = PREPARE;
        return Ok(true);
    }
    mark(c, MIDDLE, mid)?;
    mark(c, STOP, stop)?;
    mark(c, LEFT, left)?;
    mark(c, RIGHT, right)?;
    Ok(true)
}

pub(super) fn step(
    c: &mut Invocation<'_>,
    h: Handle,
    kind: Element,
    compare: Slot,
    op: Method,
) -> Step {
    if c.phase == 0 {
        if compare != Value::Undefined
            && !matches!(compare,Value::Object(f) if c.heap.is_callable(f)?)
        {
            return Err(TYPE);
        }
        c.length = view_length(c.heap, h)? as u64;
        scratch::dense::begin(c, STOP + 1)?;
        let src = indexed::allocate(c, c.length, kind)?;
        save(c, DEST, Value::Object(src))?;
        c.phase = TAKE;
        if compare == Value::Undefined && c.length > 1 {
            c.phase = CHECK_ORDER;
        } else if c.length > 1 {
            let work = indexed::allocate(c, c.length, kind)?;
            save(c, EXTRA, Value::Object(work))?;
        }
        mark(c, WIDTH, 1)?;
        return Ok(None);
    }
    let n = c.length as usize;
    let src = object(slot(c, DEST)?)?;
    // Start the first comparison in the same step as the run setup.
    // Every callback and every bounded tail copy still has its own step.
    if c.phase == PREPARE && compare != Value::Undefined && c.cursor < n {
        let width = pos(c, WIDTH)?;
        if width < n {
            let middle = n.min(c.cursor.saturating_add(width));
            mark(c, LEFT, c.cursor)?;
            mark(c, MIDDLE, middle)?;
            mark(c, RIGHT, middle)?;
            mark(c, STOP, n.min(middle.saturating_add(width)))?;
            c.phase = MERGE;
        }
    }
    match c.phase {
        CHECK_ORDER | TAKE => {
            let count = (n - c.cursor).min(512);
            movement::copy_elements(c.heap, h, src, c.cursor, c.cursor, count)?;
            if c.phase == CHECK_ORDER {
                // Include the preceding element to check the chunk boundary.
                // The private snapshot is a fixed view at byte offset zero.
                let buffer = c.heap.view_buffer(src)?.ok_or(TYPE)?;
                let bytes = c
                    .heap
                    .block(buffer)?
                    .ok_or(TYPE)?
                    .bytes()
                    .map_err(|_| TYPE)?;
                let start = c.cursor.saturating_sub(1) * kind.size();
                let end = (c.cursor + count) * kind.size();
                if !Pass::Check.advance(kind, &bytes[start..end]) {
                    let work = indexed::allocate(c, c.length, kind)?;
                    save(c, EXTRA, Value::Object(work))?;
                    c.phase = TAKE;
                }
            }
            c.cursor += count;
            if c.cursor == n {
                if c.phase == CHECK_ORDER {
                    mark(c, WIDTH, n)?;
                }
                c.cursor = 0;
                c.phase = PREPARE
            }
        }
        PREPARE => {
            let width = pos(c, WIDTH)?;
            if width >= n {
                if op == TypedToSorted {
                    return Ok(Some(Value::Object(src)));
                }
                c.phase = PUBLISH;
            } else if c.cursor == n {
                let other = slot(c, EXTRA)?;
                save(c, DEST, other)?;
                save(c, EXTRA, Value::Object(src))?;
                mark(c, WIDTH, width.saturating_mul(2))?;
                c.cursor = 0;
            } else {
                let dest = object(slot(c, EXTRA)?)?;
                let (left, right) = if c.cursor == 0 {
                    (0, width)
                } else {
                    (pos(c, LEFT)?, pos(c, RIGHT)?)
                };
                let mut runs = Runs {
                    left,
                    right,
                    width,
                    cursor: c.cursor,
                };
                let (a, b) = c.heap.indexed_pair(src, dest, kind, n)?;
                Pass::Merge(&mut runs, b).advance(kind, a);
                c.cursor = runs.cursor;
                if c.cursor < n {
                    mark(c, LEFT, runs.left)?;
                    mark(c, RIGHT, runs.right)?;
                }
            }
        }
        PUBLISH => {
            let end = n.min(c.cursor.saturating_add(512));
            // Revalidate each chunk after callbacks and pauses. Narrow
            // float stores can change NaN encodings and external buffers
            // require individual writes. A shortened view may still have
            // a writable prefix even if the full span no longer fits.
            let buffer = c.heap.view_buffer(h)?.ok_or(TYPE)?;
            if matches!(kind, Element::Float16 | Element::Float32)
                || c.heap.block(buffer)?.ok_or(TYPE)?.external()
                || !c
                    .heap
                    .copy_elements(src, h, c.cursor, c.cursor, end - c.cursor)?
            {
                for i in c.cursor..end {
                    let item = element(c, src, i)?;
                    c.heap.write_indexed(h, i as u32, item)?;
                }
            }
            c.cursor = end;
            if end == n {
                return Ok(Some(c.receiver));
            }
        }
        _ => {
            let dest = object(slot(c, EXTRA)?)?;
            let l = pos(c, LEFT)?;
            let r = pos(c, RIGHT)?;
            let stop = pos(c, STOP)?;
            let left = if c.phase == COMPARED {
                match c.callback_result()? {
                    Value::Number(n) => n.is_nan() || n <= 0.,
                    other => {
                        save(c, ITEM, other)?;
                        c.phase = NUMBER;
                        return Ok(None);
                    }
                }
            } else if c.phase >= NUMBER {
                c.phase -= NUMBER;
                let Some(num) = c.number_step(slot(c, ITEM)?)? else {
                    c.phase += NUMBER;
                    return Ok(None);
                };
                num.is_nan() || num <= 0.
            } else if l == pos(c, MIDDLE)? || r == stop {
                return finish_run(c, src, dest, l, r, stop);
            } else {
                if let Value::Object(callback) = compare {
                    if !kind.bigint() && numeric_run(c, callback, kind, src, dest, l, r)? {
                        return Ok(None);
                    }
                    let a = element(c, src, l)?;
                    let b = element(c, src, r)?;
                    c.call_two(callback, Value::Undefined, [a, b]);
                    c.phase = COMPARED;
                    return Ok(None);
                }
                return Err(TYPE);
            };
            let (field, index) = if left { (LEFT, l) } else { (RIGHT, r) };
            let v = element(c, src, index)?;
            c.heap.write_indexed(dest, c.cursor as u32, v)?;
            mark(c, field, index + 1)?;
            c.cursor += 1;
            return finish_run(
                c,
                src,
                dest,
                l + usize::from(left),
                r + usize::from(!left),
                stop,
            );
        }
    }
    Ok(None)
}

// Once a run is exhausted the remainder needs no further callbacks.
// Both views are private, so the last comparison can also copy one chunk.
fn finish_run(
    c: &mut Invocation<'_>,
    src: Handle,
    dest: Handle,
    l: usize,
    r: usize,
    stop: usize,
) -> Step {
    c.phase = MERGE;
    let (field, index) = if r == stop {
        (LEFT, l)
    } else if l == pos(c, MIDDLE)? {
        (RIGHT, r)
    } else {
        return Ok(None);
    };
    let count = (stop - c.cursor).min(512);
    movement::copy_elements(c.heap, src, dest, index, c.cursor, count)?;
    c.cursor += count;
    if c.cursor == stop {
        c.phase = PREPARE;
    } else {
        mark(c, field, index + count)?;
    }
    Ok(None)
}
