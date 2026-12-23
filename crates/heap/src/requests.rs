//! Pending host operations root their promises independently of guest references.
use super::{Handle, Heap, Settlement, StorageError};

/// An opaque task-local ticket. The handle includes heap identity and generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct HostRequest {
    slot: u8,
    promise: Handle,
}

impl HostRequest {
    /// A reusable routing hint, never a unique request ID. Always compare the
    /// full ticket or an independent generation before accepting a completion.
    pub fn slot(self) -> u8 {
        self.slot
    }
}

#[derive(Clone, Copy)]
pub(super) enum Entry {
    Pending(Handle),
    Free(Option<u8>),
}

impl Entry {
    pub(super) fn promise(self) -> Option<Handle> {
        match self {
            Self::Pending(h) => Some(h),
            Self::Free(_) => None,
        }
    }
}

impl Heap {
    pub fn has_host_requests(&self) -> bool {
        self.active_requests != 0
    }

    /// Reserve a root before invoking the host. No allocation follows dispatch.
    pub fn start_host_request(&mut self, prototype: Handle) -> Result<HostRequest, StorageError> {
        let slot = match self.free_request {
            Some(slot) => slot,
            None => u8::try_from(self.requests.len()).map_err(|_| StorageError::Limit)?,
        };
        let index = usize::from(slot);
        if index == self.requests.capacity() {
            let count = self
                .requests
                .capacity()
                .clamp(1, 32)
                .min((self.available() / size_of::<Entry>()).max(1));
            let bytes = count * size_of::<Entry>();
            self.preflight(bytes)?;
            self.reservation()?;
            self.requests.try_reserve_exact(count)?;
            self.charge(bytes);
        }
        let promise = self.promise(prototype)?;
        if index == self.requests.len() {
            self.requests.push(Entry::Pending(promise));
        } else {
            let Entry::Free(next) = self.requests[index] else {
                return Err(StorageError::Kind);
            };
            self.free_request = next;
            self.requests[index] = Entry::Pending(promise);
        }
        self.active_requests += 1;
        Ok(HostRequest { slot, promise })
    }

    pub fn request_promise(&self, request: HostRequest) -> Option<Handle> {
        self.requests
            .get(usize::from(request.slot))
            .copied()
            .and_then(Entry::promise)
            .filter(|&h| h == request.promise)
    }

    pub fn finish_host_request(
        &mut self,
        request: HostRequest,
        result: Settlement,
    ) -> Result<bool, StorageError> {
        let Some(promise) = self.request_promise(request) else {
            return Ok(false);
        };
        if !self.settle(promise, result)? {
            return Err(StorageError::Kind);
        }
        self.active_requests -= 1;
        if self.active_requests == 0 {
            self.requests.clear();
            self.free_request = None;
        } else {
            self.requests[usize::from(request.slot)] = Entry::Free(self.free_request);
            self.free_request = Some(request.slot);
        }
        Ok(true)
    }

    pub fn cancel_host_requests(&mut self) {
        self.stats.live_bytes -= self.requests.capacity() * size_of::<Entry>();
        self.requests = Default::default();
        self.free_request = None;
        self.active_requests = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvex_value::Value;

    #[test]
    fn sparse_pending_roots_survive_collection_and_release_storage() {
        let mut heap = Heap::new(1 << 20);
        let proto = heap.object().unwrap();
        let requests =
            core::array::from_fn::<_, 256, _>(|_| heap.start_host_request(proto).unwrap());
        let result = Settlement::Fulfilled(Value::Undefined);
        for ticket in &requests[..255] {
            assert!(heap.finish_host_request(*ticket, result).unwrap());
        }
        heap.collect(&[proto]).unwrap();
        assert!(heap.promise_result(requests[0].promise).is_err());
        assert_eq!(heap.promise_result(requests[255].promise), Ok(None));
        let new = heap.start_host_request(proto).unwrap();
        heap.collect(&[proto]).unwrap();
        assert!(heap.finish_host_request(requests[255], result).unwrap());
        assert!(heap.finish_host_request(new, result).unwrap());
        let retained = heap.requests.capacity() * size_of::<Entry>();
        let before = heap.used();
        heap.cancel_host_requests();
        assert_eq!(before - heap.used(), retained);
        heap.collect(&[proto]).unwrap();
        assert!(heap.promise_result(new.promise).is_err());
    }

    #[test]
    fn fragmented_slots_survive_arbitrary_completion_order() {
        let mut heap = Heap::new(1 << 20);
        let proto = heap.object().unwrap();
        let mut requests =
            core::array::from_fn::<_, 256, _>(|_| heap.start_host_request(proto).unwrap());
        let done = Settlement::Rejected(Value::Null);
        for round in 0..4 {
            for i in 0..128 {
                let ticket = requests[(i * 73 + round) & 255];
                assert!(heap.finish_host_request(ticket, done).unwrap());
            }
            assert_eq!(heap.active_requests, 128);
            for i in 0..128 {
                let old = &mut requests[(i * 73 + round) & 255];
                let next = heap.start_host_request(proto).unwrap();
                assert!(!heap.finish_host_request(*old, done).unwrap());
                *old = next;
            }
            assert_eq!(heap.active_requests, 256);
        }
        for ticket in requests {
            assert!(heap.finish_host_request(ticket, done).unwrap());
        }
        assert!(!heap.has_host_requests());
        assert_eq!(heap.start_host_request(proto).unwrap().slot(), 0);
    }

    #[test]
    fn requests_are_bounded_and_slot_reuse_invalidates_the_previous_ticket() {
        let mut heap = Heap::new(1 << 20);
        let proto = heap.object().unwrap();
        let first = heap.start_host_request(proto).unwrap();
        for _ in 1..256 {
            heap.start_host_request(proto).unwrap();
        }
        let used = heap.used();
        assert_eq!(heap.start_host_request(proto), Err(StorageError::Limit));
        assert_eq!(used, heap.used());
        let result = Settlement::Fulfilled(Value::Undefined);
        assert!(heap.finish_host_request(first, result).unwrap());
        let next = heap.start_host_request(proto).unwrap();
        assert_eq!(first.slot, next.slot);
        assert_ne!(first, next);
        assert!(!heap.finish_host_request(first, result).unwrap());
        assert!(heap.finish_host_request(next, result).unwrap());
        heap.cancel_host_requests();
        assert!(!heap.has_host_requests());
    }
}
