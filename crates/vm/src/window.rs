use alloc::vec::Vec;
use ruvex_heap::StorageError;
pub use ruvex_heap::{PayloadKey as Key, PropertyValue as Slot};
use ruvex_value::Value;

#[derive(Debug)]
pub struct Window {
    registers: Vec<Slot>,
}

/// One full and one small empty allocation per task, never live slots.
#[derive(Default)]
pub(super) struct Spare(Vec<Slot>, Vec<Slot>);

impl Spare {
    #[inline]
    pub fn take(&mut self, count: usize, limit: usize) -> Result<Window, StorageError> {
        self.take_with_inputs(count, limit, &[])
    }

    /// Initialize the paid window from the caller before filling missing
    /// arguments and locals. The spare never owns live values at entry.
    #[inline]
    pub fn take_with_inputs(
        &mut self,
        count: usize,
        limit: usize,
        inputs: &[Slot],
    ) -> Result<Window, StorageError> {
        if inputs.len() > count {
            return Err(StorageError::Kind);
        }
        let size = count
            .checked_mul(size_of::<Slot>())
            .ok_or(StorageError::Limit)?;
        if size > limit {
            return Err(StorageError::Limit);
        }
        // Keep the wider allocation available for the next nested call.
        let mut registers = if count <= self.1.capacity() {
            core::mem::take(&mut self.1)
        } else {
            core::mem::take(&mut self.0)
        };
        registers
            .try_reserve_exact(count)
            .map_err(|_| StorageError::Allocation)?;
        registers.extend_from_slice(inputs);
        registers.resize(count, Value::Undefined);
        Ok(Window { registers })
    }

    #[inline]
    pub fn replace(&mut self, current: &mut Window, next: Window) {
        let mut old = core::mem::replace(current, next);
        old.registers.clear();
        if old.registers.capacity() > self.0.capacity() {
            core::mem::swap(&mut self.0, &mut old.registers);
        }
        if old.registers.capacity() <= 32 && old.registers.capacity() > self.1.capacity() {
            self.1 = old.registers;
        }
    }
}

impl Window {
    #[inline]
    pub fn allocate(count: usize, limit: usize) -> Result<Self, StorageError> {
        Spare::default().take(count, limit)
    }
    pub fn slots(&mut self) -> &mut [Slot] {
        &mut self.registers
    }
    /// Move an overlapping argument range into the new activation.
    pub(super) fn transfer(&mut self, start: usize, count: usize, width: usize) {
        self.registers.copy_within(start..start + count, 0);
        self.registers.truncate(width);
        self.registers[count..].fill(Value::Undefined);
    }
    pub fn payload_bytes(&self) -> usize {
        self.registers.len() * size_of::<Slot>()
    }
}
#[cfg(test)]
mod window_tests {
    use super::*;
    #[test]
    fn prefilling_still_charges_full_width_and_clears_missing_arguments() {
        let mut spare = Spare::default();
        let mut previous = Window::allocate(9, 1024).unwrap();
        previous.slots().fill(Value::Null);
        spare.replace(&mut previous, Window::allocate(1, 1024).unwrap());
        let args = [Value::Number(1.), Value::Boolean(true)];
        let limit = 4 * size_of::<Slot>();
        assert_eq!(
            spare.take_with_inputs(4, limit - 1, &args).unwrap_err(),
            StorageError::Limit
        );
        assert_eq!(
            spare.take_with_inputs(1, limit, &args).unwrap_err(),
            StorageError::Kind
        );
        let mut next = spare.take_with_inputs(4, limit, &args).unwrap();
        assert_eq!(
            next.slots(),
            [args[0], args[1], Value::Undefined, Value::Undefined]
        );
        assert_eq!(next.payload_bytes(), limit);
    }
    #[test]
    fn guard_allocation() {
        let bytes = size_of::<Slot>();
        assert_eq!(
            Window::allocate(2, 2 * bytes - 1).unwrap_err(),
            StorageError::Limit
        );
        assert_eq!(
            Window::allocate(usize::MAX, usize::MAX).unwrap_err(),
            StorageError::Limit
        );
        let mut ok = Window::allocate(2, 2 * bytes).unwrap();
        assert_eq!(ok.slots(), [Value::Undefined; 2]);
        assert_eq!(ok.payload_bytes(), 2 * bytes);
    }

    #[test]
    fn nested_returns_keep_the_wider_allocation() {
        for (inner, outer) in [(3, 9), (9, 3)] {
            let mut spare = Spare::default();
            let mut active = Window::allocate(inner, 1024).unwrap();
            let caller = Window::allocate(outer, 1024).unwrap();
            let capacity = active.registers.capacity().max(caller.registers.capacity());
            spare.replace(&mut active, caller);
            spare.replace(&mut active, Window::allocate(1, 1024).unwrap());
            assert_eq!(spare.0.capacity(), capacity);
            assert!(spare.0.is_empty());
        }
    }

    #[test]
    fn nested_reuse_preserves_both_allocations_and_the_live_limit() {
        let bytes = size_of::<Slot>();
        let mut spare = Spare::default();
        let mut active = Window::allocate(8, 8 * bytes).unwrap();
        let mut caller = Window::allocate(4, 4 * bytes).unwrap();
        active.slots().fill(Value::Number(9.));
        caller.slots().fill(Value::Number(7.));
        let wide = active.slots().as_ptr();
        let small = caller.slots().as_ptr();
        spare.replace(&mut active, caller);
        spare.replace(&mut active, Window::allocate(1, bytes).unwrap());
        assert_eq!(spare.take(4, 3 * bytes).unwrap_err(), StorageError::Limit);
        let mut a = spare.take(4, 4 * bytes).unwrap();
        let mut b = spare.take(8, 8 * bytes).unwrap();
        assert_eq!(a.slots().as_ptr(), small);
        assert_eq!(b.slots().as_ptr(), wide);
        assert_eq!(a.slots(), [Value::Undefined; 4]);
        assert_eq!(b.slots(), [Value::Undefined; 8]);
    }

    #[test]
    fn extra_storage_is_bounded_for_wide_calls() {
        let limit = 256 * size_of::<Slot>();
        let mut spare = Spare::default();
        let mut current = Window::allocate(64, limit).unwrap();
        for width in [128, 32, 200, 5] {
            spare.replace(&mut current, Window::allocate(width, limit).unwrap());
            assert!(spare.0.is_empty() && spare.1.is_empty());
            assert!(spare.1.capacity() <= 32);
        }
        assert!(spare.0.capacity() >= 200);
    }

    #[test]
    fn recycled_window_is_empty_and_still_budgeted() {
        let bytes = size_of::<Slot>();
        let mut spare = Spare::default();
        let mut current = Window::allocate(7, 7 * bytes).unwrap();
        current.slots().fill(Value::Number(42.));
        let ptr = current.slots().as_ptr();
        spare.replace(&mut current, Window::allocate(2, 2 * bytes).unwrap());
        assert!(spare.0.is_empty());
        assert_eq!(current.slots(), [Value::Undefined; 2]);
        assert_eq!(
            spare.take(6, 6 * bytes - 1).unwrap_err(),
            StorageError::Limit
        );
        let mut short = spare.take(6, 6 * bytes).unwrap();
        assert_eq!(short.slots().as_ptr(), ptr);
        assert_eq!(short.slots(), [Value::Undefined; 6]);
        assert_eq!(short.payload_bytes(), 6 * bytes);
        short.slots().fill(Value::Boolean(true));
        spare.replace(&mut short, current);
        let mut wide = spare.take(12, 12 * bytes).unwrap();
        assert_eq!(wide.slots(), [Value::Undefined; 12]);
    }
}
