//! Agent-local promises and optional shared queue tickets. No wall clock or thread dependency.
use super::*;
use alloc::vec::Vec;
use ruvex_value::Value;

pub(super) struct Waiter {
    pub buffer: Handle,
    pub promise: Handle,
    offset: usize,
    remaining: f64,
    #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
    ticket: Option<ruvex_buffer::Ticket>,
}

impl Heap {
    pub fn next_wait_ms(&self) -> Option<f64> {
        self.waiters
            .iter()
            .filter(|w| {
                #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
                if w.ticket.is_some() {
                    return true;
                }
                w.remaining.is_finite()
            })
            .map(|w| w.remaining)
            .reduce(f64::min)
    }
    pub fn cancel_waits(&mut self) {
        self.stats.live_bytes -= self.waiters.capacity() * size_of::<Waiter>();
        self.waiters = Vec::new();
    }
    pub fn pending_waits(&self) -> usize {
        self.waiters.len()
    }

    pub fn wait_async(
        &mut self,
        buffer: Handle,
        offset: usize,
        promise: Handle,
        timeout: f64,
        kind: crate::Element,
        expected: u64,
    ) -> Result<bool, StorageError> {
        if !self
            .block(buffer)?
            .is_some_and(|b| b.shared() && offset < b.byte_length())
            || !self.is_promise(promise)?
            || timeout.is_nan()
            || timeout <= 0.0
        {
            return Err(StorageError::Kind);
        }
        if !matches!(kind, crate::Element::Int32 | crate::Element::BigInt64) {
            return Err(StorageError::Kind);
        }
        let _ = expected;
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        let ticket = if let Some(shared) = self.block(buffer)?.and_then(|b| b.exported()) {
            let Some(t) = shared
                .subscribe(offset, kind.width(), expected)
                .map_err(|_| StorageError::Limit)?
            else {
                return Ok(false);
            };
            Some(t)
        } else {
            None
        };
        if self.waiters.len() == self.waiters.capacity() {
            let count = self
                .waiters
                .len()
                .clamp(1, 128)
                .min((self.available() / size_of::<Waiter>()).max(1));
            let bytes = count * size_of::<Waiter>();
            self.preflight(bytes)?;
            self.reservation()?;
            self.waiters.try_reserve_exact(count)?;
            self.charge(bytes);
        }
        self.waiters.push(Waiter {
            buffer,
            offset,
            promise,
            remaining: timeout,
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            ticket,
        });
        Ok(true)
    }

    pub fn notify_waits(
        &mut self,
        buffer: Handle,
        offset: usize,
        count: usize,
    ) -> Result<usize, StorageError> {
        #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
        if let Some(shared) = self.block(buffer)?.and_then(|b| b.exported()) {
            let n = shared.notify(offset, count);
            self.advance_waits(core::time::Duration::ZERO)?;
            return Ok(n);
        }
        self.resolve_waits(Some((buffer, offset)), count, 0.0)
    }
    pub fn advance_waits(&mut self, elapsed: core::time::Duration) -> Result<usize, StorageError> {
        self.resolve_waits(None, usize::MAX, elapsed.as_secs_f64() * 1000.0)
    }
    fn resolve_waits(
        &mut self,
        key: Option<(Handle, usize)>,
        count: usize,
        elapsed: f64,
    ) -> Result<usize, StorageError> {
        if count == 0 || self.waiters.is_empty() {
            return Ok(0);
        }
        let mut results = [None, None];
        let mut queue = core::mem::take(&mut self.waiters);
        let mut resolved = 0;
        let mut error = None;
        queue.retain_mut(|w| {
            let outcome = if let Some(k) = key {
                (resolved < count && k == (w.buffer, w.offset)).then_some(true)
            } else {
                (w.remaining <= elapsed).then_some(false)
            };
            #[cfg(all(target_has_atomic = "64", target_has_atomic = "ptr"))]
            let outcome = if let Some(ticket) = &w.ticket {
                ticket.poll(key.is_none() && w.remaining <= elapsed)
            } else {
                outcome
            };
            if let Some(awoken) = outcome
                && error.is_none()
            {
                let slot = &mut results[usize::from(awoken)];
                let settle = || -> Result<(), StorageError> {
                    if slot.is_none() {
                        let name = if awoken { "ok" } else { "timed-out" };
                        let mut text = self.buffer(name.len())?;
                        text.extend(name.encode_utf16());
                        *slot = Some(Value::String(PayloadKey::Dynamic(self.insert(text)?)));
                    }
                    self.settle(w.promise, Settlement::Fulfilled(slot.expect("status")))?;
                    Ok(())
                };
                let mut settle = settle;
                match settle() {
                    Ok(_) => {
                        resolved += 1;
                        return false;
                    }
                    Err(e) => error = Some(e),
                }
            }
            w.remaining -= elapsed;
            true
        });
        if queue.is_empty() {
            self.stats.live_bytes -= queue.capacity() * size_of::<Waiter>();
            self.waiters = Vec::new();
        } else {
            self.waiters = queue
        }
        error.map_or(Ok(resolved), Err)
    }
}
