use super::storage::{Escapes, Slot};
use super::{Boxed, Scalar};
use crate::NumberOp;
use crate::identity::{Domain, Error, Heap, Local, SLOTS};
struct Add;
impl NumberOp for Add {
    fn apply(self, x: f64, y: f64) -> f64 {
        x + y
    }
}
use alloc::vec::Vec;

/// Storage and register widths are selected by the embedding code. They stay
/// fixed across mutation, independent of the types and order of inputs.
pub trait Layout<'d> {
    type Cell: Slot<'d>;
    type Register: Slot<'d>;
}

/// Explicit tags in both memory and registers.
pub struct Wide;
impl<'d> Layout<'d> for Wide {
    type Cell = Scalar<'d>;
    type Register = Scalar<'d>;
}

/// One eight-byte word in both memory and registers.
pub struct Packed;
impl<'d> Layout<'d> for Packed {
    type Cell = Boxed<'d>;
    type Register = Boxed<'d>;
}

/// Packed memory with decoded registers.
pub struct Mixed;
impl<'d> Layout<'d> for Mixed {
    type Cell = Boxed<'d>;
    type Register = Scalar<'d>;
}

/// Fixed-size, fallibly allocated storage and a register file. All slots start
/// undefined. Raw packed words never escape this owner. Reading a value through
/// [`Self::get`] or [`Self::register`] returns a decoded copy with no dependence
/// on the lifetime of the original numeric payload.
pub struct Column<'d, L: Layout<'d>> {
    cells: Vec<L::Cell>,
    registers: Vec<L::Register>,
    escapes: Escapes<'d>,
}

fn allocate<'d, T: Slot<'d>>(len: usize) -> Result<Vec<T>, Error> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| Error::Allocation)?;
    values.resize(len, T::EMPTY);
    Ok(values)
}

impl<'d, L: Layout<'d>> Column<'d, L> {
    /// `escape_limit` bounds the identity table for conflicting raw NaNs.
    /// Packed-to-packed transfers share a root. Decoding to a wide register
    /// copies the number, so a subsequent store may require a fresh entry.
    /// An invalid index, type error, full table or allocation failure leaves
    /// the destination and its previous roots intact.
    pub fn new(
        domain: &mut Domain<'d>,
        slots: usize,
        registers: usize,
        escape_limit: u32,
    ) -> Result<Self, Error> {
        if escape_limit > SLOTS
            || domain.remaining_owners() < Self::required_owners(escape_limit)
            || slots > isize::MAX as usize / size_of::<L::Cell>()
            || registers > isize::MAX as usize / size_of::<L::Register>()
        {
            return Err(Error::Limit);
        }
        Ok(Self {
            cells: allocate(slots)?,
            registers: allocate(registers)?,
            escapes: Escapes::new(domain, escape_limit, L::Cell::PACKED || L::Register::PACKED)?,
        })
    }

    pub fn required_owners(escape_limit: u32) -> usize {
        usize::from(escape_limit != 0 && (L::Cell::PACKED || L::Register::PACKED))
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    // Reserve without creating empty cells that would be overwritten on append.
    pub fn reserve_cells(&mut self, slots: usize) -> Result<(), Error> {
        ruvex_memory::reserve_to(&mut self.cells, slots, usize::MAX).map_err(|e| match e {
            ruvex_memory::Error::Limit => Error::Limit,
            _ => Error::Allocation,
        })
    }
    #[inline]
    pub fn full(&self) -> bool {
        self.cells.len() == self.cells.capacity()
    }
    #[inline]
    pub fn push_reserved(&mut self, value: Scalar<'d>) -> Result<(), Error> {
        if self.full() {
            return Err(Error::Limit);
        }
        let mut word = L::Cell::EMPTY;
        word.put(value, &mut self.escapes)?;
        self.cells.push(word);
        Ok(())
    }

    /// Ensure at least this many slots. Existing words stay in their column,
    /// including packed roots whose address may change on reallocation.
    pub fn grow(&mut self, slots: usize) -> Result<(), Error> {
        let extra = slots.saturating_sub(self.cells.len());
        if extra == 0 {
            return Ok(());
        }
        if slots > isize::MAX as usize / size_of::<L::Cell>() {
            return Err(Error::Limit);
        }
        self.cells
            .try_reserve_exact(extra)
            .map_err(|_| Error::Allocation)?;
        self.cells.resize(slots, L::Cell::EMPTY);
        Ok(())
    }

    /// Move two roots together, preserving reference counts.
    pub fn swap(&mut self, a: usize, b: usize) -> Result<(), Error> {
        if a.max(b) >= self.cells.len() {
            return Err(Error::Invalid);
        }
        self.cells.swap(a, b);
        Ok(())
    }

    /// Report opaque references without dereferencing them. Each owner
    /// must validate its own keys before acting on the resulting set.
    pub fn visit_roots(&self, mut visit: impl FnMut(Scalar<'d>)) -> Result<usize, Error> {
        self.scan(|value, _| {
            visit(value);
            Ok(())
        })
    }

    // Stores with their own liveness ledger may leave undefined cells
    // beyond the last slot. No register or temporary belongs to that span.
    pub fn visit_prefix(
        &self,
        len: usize,
        mut visit: impl FnMut(Scalar<'d>),
    ) -> Result<usize, Error> {
        let cells = self.cells.get(..len).ok_or(Error::Invalid)?;
        scan_roots(cells, &self.escapes, &mut |value, _| {
            visit(value);
            Ok(())
        })
    }

    // Only vacated cells can be dropped. A fallible right-size operation
    // copies raw words once without acquiring aliases or decoding live NaNs.
    pub fn trim_empty_tail(&mut self, len: usize) -> Result<(), Error> {
        let tail = self.cells.get(len..).ok_or(Error::Invalid)?;
        if len == self.cells.capacity() {
            return Ok(());
        }
        for word in tail {
            if !matches!(word.read(&self.escapes)?, Scalar::Undefined) {
                return Err(Error::Invalid);
            }
        }
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(len)
            .map_err(|_| Error::Allocation)?;
        cells.extend_from_slice(&self.cells[..len]);
        self.cells = cells;
        Ok(())
    }

    pub fn register_count(&self) -> usize {
        self.registers.len()
    }

    /// Number of live escape entries, independent of the count of aliases.
    pub fn escapes(&self) -> usize {
        self.escapes.len()
    }

    /// Recover retired escape slots at an explicit safe point, after the
    /// final escape is overwritten. The old owner is never reissued.
    /// No work or owner is required when nothing has retired.
    pub fn reclaim_escapes(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        self.escapes.reclaim(domain)
    }

    /// Rotate exhausted private generations without discarding live numbers.
    /// Returns false when no rotation was needed. A successful rotation
    /// consumes one owner and rewrites internal aliases in place. Failure
    /// leaves every value and reference intact.
    pub fn refresh_escapes(&mut self, domain: &mut Domain<'d>) -> Result<bool, Error> {
        self.escapes
            .refresh(domain, &mut self.cells, &mut self.registers)
    }

    /// Retained vector and escape table capacities, excluding inline metadata.
    pub fn retained_bytes(&self) -> usize {
        self.cells.capacity() * size_of::<L::Cell>()
            + self.registers.capacity() * size_of::<L::Register>()
            + self.escapes.retained_bytes()
    }

    /// Access a property of a stored word without expanding an unrelated
    /// reference or recovering a numerical payload to test its tag.
    #[inline]
    pub fn nullish_at(&self, slot: usize) -> Result<bool, Error> {
        Ok(self.cells.get(slot).ok_or(Error::Invalid)?.nullish())
    }

    /// Count null and undefined cells in a checked range without decoding payloads.
    #[inline(never)]
    pub fn count_nullish(&self, range: core::ops::Range<usize>) -> Result<usize, Error> {
        let cells = self.cells.get(range).ok_or(Error::Invalid)?;
        if L::Cell::PACKED {
            return Ok(cells.iter().filter(|v| v.nullish()).count());
        }
        let (blocks, tail) = cells.as_chunks::<32>();
        let mut count = 0usize;
        for block in blocks {
            count += block.iter().map(|v| u8::from(v.nullish())).sum::<u8>() as usize;
        }
        Ok(count + tail.iter().filter(|v| v.nullish()).count())
    }

    /// Numeric projection at the point of access. None requests the caller's
    /// non-numeric path. Raw NaNs still round-trip through the column owner.
    #[inline]
    pub fn number_at(&self, slot: usize) -> Result<Option<f64>, Error> {
        self.cells
            .get(slot)
            .ok_or(Error::Invalid)?
            .number(&self.escapes)
    }

    /// Borrow a packed numeric reader when no exceptional payloads require a lookup.
    /// Holding the reader prevents writes that could invalidate this check.
    #[inline]
    pub fn direct_numbers(&self) -> Option<impl Fn(usize) -> Result<Option<f64>, Error> + '_> {
        if !L::Cell::PACKED || !self.escapes.is_empty() {
            return None;
        }
        Some(move |i| {
            self.cells
                .get(i)
                .map(Self::inline_number)
                .ok_or(Error::Invalid)
        })
    }

    // Only valid when no cells reference an escaped NaN payload.
    #[inline]
    fn inline_number(v: &L::Cell) -> Option<f64> {
        match v.input() {
            super::storage::Input::Wide(x) => crate::numeric::number(x),
            super::storage::Input::Packed(w) => {
                let bits = w.bits();
                (bits < super::BASE).then_some(f64::from_bits(bits))
            }
        }
    }

    /// Sum numeric cells in order without coercing other kinds.
    #[inline]
    pub fn sum_numbers(&self, range: core::ops::Range<usize>, initial: f64) -> Result<f64, Error> {
        let cells = self.cells.get(range).ok_or(Error::Invalid)?;
        if L::Cell::PACKED && self.escapes.is_empty() {
            return Ok(Self::packed_sum(cells, initial));
        }
        self.checked_sum(cells, initial)
    }
    #[inline(never)]
    fn checked_sum(&self, cells: &[L::Cell], initial: f64) -> Result<f64, Error> {
        let step = |a: f64, x: &L::Cell| Ok(x.number(&self.escapes)?.map_or(a, |n| a + n));
        let (blocks, tail) = cells.as_chunks::<32>();
        let mut acc = initial;
        for block in blocks {
            for x in block {
                acc = step(acc, x)?;
            }
        }
        tail.iter().try_fold(acc, step)
    }

    #[inline(never)]
    fn packed_sum(cells: &[L::Cell], initial: f64) -> f64 {
        let step = |a: f64, v: &L::Cell| {
            let n = Self::inline_number(v);
            n.map_or(a, |x| a + x)
        };
        let (blocks, tail) = cells.as_chunks::<32>();
        let mut acc = initial;
        for block in blocks {
            for v in block {
                acc = step(acc, v);
            }
        }
        tail.iter().fold(acc, step)
    }

    #[inline]
    pub fn range(
        &self,
        range: core::ops::Range<usize>,
    ) -> impl ExactSizeIterator<Item = Result<Scalar<'d>, Error>> + '_ {
        self.cells[range]
            .iter()
            .map(|cell| cell.read(&self.escapes))
    }
    /// Check the full range before writing. The caller owns the destination.
    /// Copy raw numbers, never escape handles tied to the source column.
    pub fn read_into(&self, start: usize, out: &mut [Scalar<'d>]) -> Result<(), Error> {
        let end = start.checked_add(out.len()).ok_or(Error::Invalid)?;
        let src = self.cells.get(start..end).ok_or(Error::Invalid)?;
        for (word, dst) in src.iter().zip(out) {
            *dst = word.read(&self.escapes)?;
        }
        Ok(())
    }

    #[inline]
    pub fn get(&self, slot: usize) -> Result<Scalar<'d>, Error> {
        self.cells
            .get(slot)
            .ok_or(Error::Invalid)?
            .read(&self.escapes)
    }

    #[inline]
    pub fn set(&mut self, slot: usize, value: Scalar<'d>) -> Result<(), Error> {
        self.cells
            .get_mut(slot)
            .ok_or(Error::Invalid)?
            .put(value, &mut self.escapes)
    }

    #[inline]
    pub fn register(&self, reg: usize) -> Result<Scalar<'d>, Error> {
        self.registers
            .get(reg)
            .ok_or(Error::Invalid)?
            .read(&self.escapes)
    }

    #[inline]
    pub fn set_register(&mut self, reg: usize, value: Scalar<'d>) -> Result<(), Error> {
        self.registers
            .get_mut(reg)
            .ok_or(Error::Invalid)?
            .put(value, &mut self.escapes)
    }

    #[inline]
    pub fn copy(&mut self, dst: usize, src: usize) -> Result<(), Error> {
        let src = *self.cells.get(src).ok_or(Error::Invalid)?;
        let dest = self.cells.get_mut(dst).ok_or(Error::Invalid)?;
        src.assign_to(dest, &mut self.escapes)
    }

    /// Copy a range of cells as if through a temporary slice. Both ranges
    /// are validated before writing. No temporary allocation is needed.
    pub fn copy_within(&mut self, src: core::ops::Range<usize>, dst: usize) -> Result<(), Error> {
        let count = self.cells.get(src.clone()).ok_or(Error::Invalid)?.len();
        if dst > self.cells.len() - count {
            return Err(Error::Invalid);
        }
        if dst == src.start || count == 0 {
            return Ok(());
        }
        // Every escape root belongs to this column. With no live entries,
        // copying the representation cannot acquire or release any root.
        if !L::Cell::PACKED || self.escapes.is_empty() {
            self.cells.copy_within(src, dst);
        } else if dst > src.start && dst < src.end {
            for i in (0..count).rev() {
                self.copy(dst + i, src.start + i)?;
            }
        } else {
            for i in 0..count {
                self.copy(dst + i, src.start + i)?;
            }
        }
        Ok(())
    }

    #[inline]
    pub fn load(&mut self, register: usize, slot: usize) -> Result<(), Error> {
        let src = *self.cells.get(slot).ok_or(Error::Invalid)?;
        let dest = self.registers.get_mut(register).ok_or(Error::Invalid)?;
        src.assign_to(dest, &mut self.escapes)
    }

    /// Numeric addition only. Read both operands before writing, including
    /// when the output register overlaps one or both operands.
    #[inline]
    pub fn add(&mut self, dst: usize, lhs: usize, rhs: usize) -> Result<(), Error> {
        self.binary(dst, Add, lhs, rhs)
    }

    /// Apply one binary operation to two Number registers. No conversion,
    /// property read or callback is involved. A missing or non-numeric
    /// operand returns Invalid with no write. Both inputs may alias the
    /// destination, including escape-backed numbers.
    #[inline]
    pub fn binary(
        &mut self,
        dst: usize,
        op: impl NumberOp,
        lhs: usize,
        rhs: usize,
    ) -> Result<(), Error> {
        let number = |index: usize| {
            self.registers
                .get(index)
                .ok_or(Error::Invalid)?
                .number(&self.escapes)?
                .ok_or(Error::Invalid)
        };
        let left = number(lhs)?;
        let right = number(rhs)?;
        self.set_register(dst, Scalar::Number(op.apply(left, right)))
    }

    #[inline]
    pub fn store(&mut self, slot: usize, register: usize) -> Result<(), Error> {
        let src = *self.registers.get(register).ok_or(Error::Invalid)?;
        let dest = self.cells.get_mut(slot).ok_or(Error::Invalid)?;
        src.assign_to(dest, &mut self.escapes)
    }

    /// Visit cells in order, followed by registers, preserving duplicate
    /// roots. A stale key stops the scan before the offending callback.
    /// Callers must finish a successful scan before reclaiming anything.
    pub fn trace<'a, T>(
        &self,
        heap: &'a Heap<'d, T>,
        mut visit: impl FnMut(Local<'d>, &'a T),
    ) -> Result<usize, Error> {
        let mut visit_key = |key| {
            visit(key, heap.get(key).ok_or(Error::Invalid)?);
            Ok(())
        };
        let cells = scan_keys(&self.cells, &self.escapes, &mut visit_key)?;
        Ok(cells + scan_keys(&self.registers, &self.escapes, &mut visit_key)?)
    }

    /// Validate the owner, generation and kind when reference families live
    /// in distinct heaps. Negative and positive BigInts both use `words`.
    pub fn trace_typed<O, S, Y, I>(
        &self,
        objects: &Heap<'d, O>,
        strings: &Heap<'d, S>,
        symbols: &Heap<'d, Y>,
        words: &Heap<'d, I>,
        mut visit: impl FnMut(Scalar<'d>),
    ) -> Result<usize, Error> {
        self.scan(|value, key| {
            value.validate_root(key, objects, strings, symbols, words)?;
            visit(value);
            Ok(())
        })
    }

    fn scan(
        &self,
        mut visit: impl FnMut(Scalar<'d>, Local<'d>) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        let cells = scan_roots(&self.cells, &self.escapes, &mut visit)?;
        Ok(cells + scan_roots(&self.registers, &self.escapes, &mut visit)?)
    }
}

// Traverse homogeneous slices independently. A mixed layout never needs
// an intermediate enum to distinguish a cell from a register.
#[inline]
fn scan_keys<'d, S: Slot<'d>>(
    words: &[S],
    escapes: &Escapes<'d>,
    visit: &mut impl FnMut(Local<'d>) -> Result<(), Error>,
) -> Result<usize, Error> {
    let mut count = 0;
    for &word in words {
        if let Some(key) = word.root(escapes)? {
            visit(key)?;
            count += 1;
        }
    }
    Ok(count)
}

#[inline]
fn scan_roots<'d, S: Slot<'d>>(
    words: &[S],
    escapes: &Escapes<'d>,
    visit: &mut impl FnMut(Scalar<'d>, Local<'d>) -> Result<(), Error>,
) -> Result<usize, Error> {
    let mut count = 0;
    for &word in words {
        if let Some((value, key)) = word.rooted_value(escapes)? {
            visit(value, key)?;
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod maintenance_tests {
    use super::{Column, Domain, Error, Layout, Mixed, Packed, Scalar, Wide};
    use crate::identity::with_domain;
    use core::num::NonZeroU64;

    fn prefix<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut heap = d.heap(2).unwrap();
        let first = Scalar::Object(heap.insert(()).unwrap());
        let last = Scalar::Object(heap.insert(()).unwrap());
        let mut column = Column::<L>::new(d, 4, 1, 0).unwrap();
        column.set(0, first).unwrap();
        column.set(2, first).unwrap();
        column.set(3, last).unwrap();
        column.set_register(0, last).unwrap();

        for len in [5, usize::MAX] {
            assert_eq!(
                column.visit_prefix(len, |_| panic!("invalid prefix visited a root")),
                Err(Error::Invalid)
            );
            assert_eq!(column.trim_empty_tail(len), Err(Error::Invalid));
        }
        assert_eq!(column.visit_prefix(0, |_| panic!("empty prefix")), Ok(0));
        assert_eq!(column.visit_prefix(3, |v| assert_eq!(v, first)), Ok(2));
        assert_eq!(column.visit_prefix(4, |_| {}), Ok(3));
        assert_eq!(column.visit_roots(|_| {}), Ok(4));
    }

    #[test]
    fn prefix_checks_bounds_before_visiting_and_excludes_registers() {
        with_domain(NonZeroU64::MIN, |d| {
            prefix::<Wide>(d);
            prefix::<Packed>(d);
            prefix::<Mixed>(d);
        });
    }

    fn same_bits<'d>(got: Scalar<'d>, expected: Scalar<'d>) {
        match (got, expected) {
            (Scalar::Number(x), Scalar::Number(y)) => assert_eq!(x.to_bits(), y.to_bits()),
            _ => assert_eq!(got, expected),
        }
    }

    fn tail<'d, L: Layout<'d>>(d: &mut Domain<'d>) {
        let mut heap = d.heap(1).unwrap();
        let id = heap.insert(()).unwrap();
        for value in [
            Scalar::Null,
            Scalar::Bool(false),
            Scalar::Bool(true),
            Scalar::Number(-0.0),
            Scalar::Number(42.5),
            Scalar::Number(f64::from_bits(u64::MAX)),
            Scalar::Object(id),
            Scalar::String(id),
            Scalar::Symbol(id),
            Scalar::BigInt {
                negative: false,
                words: id,
            },
            Scalar::BigInt {
                negative: true,
                words: id,
            },
        ] {
            let mut column = Column::<L>::new(d, 4, 0, 1).unwrap();
            column.set(3, value).unwrap();
            // For a packed conflict this creates a second root of the same escape.
            column.copy(1, 3).unwrap();
            let before = (column.retained_bytes(), column.escapes());
            // Slot 2 is empty. The last slot still prevents the entire trim.
            assert_eq!(column.trim_empty_tail(2), Err(Error::Invalid));
            assert_eq!(column.len(), 4);
            assert_eq!((column.retained_bytes(), column.escapes()), before);
            assert_eq!(column.get(2), Ok(Scalar::Undefined));
            same_bits(column.get(1).unwrap(), value);
            same_bits(column.get(3).unwrap(), value);

            column.set(3, Scalar::Undefined).unwrap();
            column.trim_empty_tail(2).unwrap();
            assert_eq!(column.len(), 2);
            assert_eq!(column.escapes(), before.1);
            same_bits(column.get(1).unwrap(), value);
            column.set(1, Scalar::Undefined).unwrap();
            assert_eq!(column.escapes(), 0);
        }
    }

    #[test]
    fn trim_rejects_every_occupied_tail_without_releasing_live_words() {
        with_domain(NonZeroU64::MIN, |d| {
            tail::<Wide>(d);
            tail::<Packed>(d);
            tail::<Mixed>(d);
        });
    }
}
