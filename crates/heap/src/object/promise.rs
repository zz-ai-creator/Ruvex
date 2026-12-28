//! A pending promise owns its reactions. Settlement transfers the entire
//! chain to the heap's FIFO without allocating or invoking guest code.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Settlement {
    Fulfilled(PropertyValue),
    Rejected(PropertyValue),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Queue {
    head: Option<Handle>,
    tail: Option<Handle>,
}

impl Queue {
    pub(crate) fn root(self) -> Option<Handle> {
        self.head
    }
}

#[derive(Default)]
pub(crate) struct Promise {
    result: Option<Settlement>,
    waiting: Queue,
}

impl Promise {
    pub(crate) fn edge(&self) -> Option<Handle> {
        match self.result {
            Some(Settlement::Fulfilled(v) | Settlement::Rejected(v)) => {
                crate::environment::root(Some(v))
            }
            None => self.waiting.head,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Cleanup,
    Reaction {
        continuation: Handle,
        result: Settlement,
    },
    Thenable {
        promise: Handle,
        receiver: Handle,
        then: Handle,
    },
}

#[derive(Clone, Copy)]
enum Action {
    Cleanup {
        registry: Handle,
        slot: usize,
    },
    Reaction {
        source: Handle,
        continuation: Handle,
    },
    Thenable {
        promise: Handle,
        receiver: Handle,
        then: Handle,
    },
}

pub(crate) struct Link {
    action: Action,
    next: Option<Handle>,
}
impl Link {
    pub(crate) fn edge(&self, i: usize) -> Option<Handle> {
        match (i, self.action) {
            (0, Action::Cleanup { registry, .. }) => Some(registry),
            (1, Action::Cleanup { .. }) => self.next,
            (0, Action::Reaction { source, .. }) => Some(source),
            (1, Action::Reaction { continuation, .. }) => Some(continuation),
            (2, Action::Reaction { .. }) | (3, Action::Thenable { .. }) => self.next,
            (0, Action::Thenable { promise, .. }) => Some(promise),
            (1, Action::Thenable { receiver, .. }) => Some(receiver),
            (2, Action::Thenable { then, .. }) => Some(then),
            _ => None,
        }
    }
}

impl Heap {
    pub fn capture_record(&mut self, h: Handle, record: Handle) -> Result<(), StorageError> {
        if !matches!(
            self.lookup(record),
            Some(Payload::Environment(..) | Payload::ScopeHeader(_))
        ) {
            return Err(StorageError::Kind);
        }
        let Identity::Function(CallTarget::Native(code)) = self.header(h)?.identity else {
            return Err(StorageError::Kind);
        };
        self.header_mut(h)?.identity = Identity::Captured(record, code);
        Ok(())
    }
    pub fn captured_record(&self, h: Handle) -> Result<Handle, StorageError> {
        match self.header(h)?.identity {
            Identity::Captured(record, _) => Ok(record),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn is_promise(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(matches!(self.header(h)?.identity, Identity::Promise(_)))
    }

    pub fn promise(&mut self, proto: Handle) -> Result<Handle, StorageError> {
        self.header(proto)?;
        self.preflight(size_of::<Promise>())?;
        self.reservation()?;
        let mut data = Vec::new();
        data.try_reserve_exact(1)?;
        data.push(Promise::default());
        let id = self.publish(Payload::Promise(data), false)?;
        let h = self.object()?;
        let header = self.header_mut(h)?;
        header.identity = Identity::Promise(id);
        header.set_parent(h, Prototype::Link(proto))?;
        Ok(h)
    }

    fn promise_id(&self, h: Handle) -> Result<Handle, StorageError> {
        match self.header(h)?.identity {
            Identity::Promise(id) => Ok(id),
            _ => Err(StorageError::Kind),
        }
    }

    fn state(&self, id: Handle) -> &Promise {
        let Some(Payload::Promise(data)) = self.lookup(id) else {
            unreachable!()
        };
        &data[0]
    }

    fn state_mut(&mut self, id: Handle) -> &mut Promise {
        let Some(Payload::Promise(data)) = &mut self.entries[id.index as usize].payload else {
            unreachable!()
        };
        &mut data[0]
    }

    pub fn promise_result(&self, h: Handle) -> Result<Option<Settlement>, StorageError> {
        Ok(self.state(self.promise_id(h)?).result)
    }

    fn new_job(&mut self, action: Action) -> Result<Queue, StorageError> {
        self.preflight(size_of::<Link>())?;
        self.reservation()?;
        let mut data = Vec::new();
        data.try_reserve_exact(1)?;
        data.push(Link { action, next: None });
        let handle = self.publish(Payload::Job(data), false)?;
        Ok(Queue {
            head: Some(handle),
            tail: Some(handle),
        })
    }

    fn append_jobs(&mut self, mut queue: Queue, more: Queue) -> Queue {
        if more.head.is_none() {
            return queue;
        }
        if let Some(tail) = queue.tail {
            let Some(Payload::Job(data)) = &mut self.entries[tail.index as usize].payload else {
                unreachable!()
            };
            data[0].next = more.head;
        } else {
            queue.head = more.head;
        }
        queue.tail = more.tail;
        queue
    }

    /// A continuation is the internal reaction record owned by the caller.
    pub fn react(&mut self, h: Handle, continuation: Handle) -> Result<(), StorageError> {
        let source = self.promise_id(h)?;
        self.header(continuation)?;
        let new = self.new_job(Action::Reaction {
            source,
            continuation,
        })?;
        if self.state(source).result.is_some() {
            self.jobs = self.append_jobs(self.jobs, new);
        } else {
            let queue = self.append_jobs(self.state(source).waiting, new);
            self.state_mut(source).waiting = queue;
        }
        Ok(())
    }

    pub fn settle(&mut self, h: Handle, result: Settlement) -> Result<bool, StorageError> {
        let id = self.promise_id(h)?;
        if self.state(id).result.is_some() {
            return Ok(false);
        }
        let (Settlement::Fulfilled(v) | Settlement::Rejected(v)) = result;
        self.validate_member(v)?;
        let state = self.state_mut(id);
        state.result = Some(result);
        let queue = core::mem::take(&mut state.waiting);
        self.jobs = self.append_jobs(self.jobs, queue);
        Ok(true)
    }

    pub fn enqueue_thenable(
        &mut self,
        promise: Handle,
        receiver: Handle,
        then: Handle,
    ) -> Result<(), StorageError> {
        self.promise_id(promise)?;
        self.header(receiver)?;
        self.header(then)?;
        let new = self.new_job(Action::Thenable {
            promise,
            receiver,
            then,
        })?;
        self.jobs = self.append_jobs(self.jobs, new);
        Ok(())
    }

    /// Peek before allocating a call frame. Commit only once its roots are live.
    pub fn front_job(&self) -> Option<Job> {
        let id = self.jobs.head?;
        let Some(Payload::Job(data)) = self.lookup(id) else {
            unreachable!()
        };
        Some(match data[0].action {
            Action::Cleanup { .. } => Job::Cleanup,
            Action::Reaction {
                source,
                continuation,
            } => Job::Reaction {
                continuation,
                result: self.state(source).result.expect("settled reaction"),
            },
            Action::Thenable {
                promise,
                receiver,
                then,
            } => Job::Thenable {
                promise,
                receiver,
                then,
            },
        })
    }

    pub(super) fn reserve_cleanup(
        &mut self,
        registry: Handle,
        slot: usize,
    ) -> Result<Handle, StorageError> {
        self.new_job(Action::Cleanup { registry, slot })?
            .head
            .ok_or(StorageError::Kind)
    }
    pub(super) fn enqueue_cleanup(&mut self, job: Handle) {
        self.jobs = self.append_jobs(
            self.jobs,
            Queue {
                head: Some(job),
                tail: Some(job),
            },
        );
    }
    // Remove cancelled cleanup jobs in one pass without disturbing the
    // active job or the relative order of unrelated reactions.
    pub(super) fn remove_cancelled(&mut self, id: Handle) {
        let mut previous: Option<Handle> = None;
        let mut cursor = self.jobs.head;
        while let Some(job) = cursor {
            let Some(Payload::Job(data)) = self.lookup(job) else {
                unreachable!()
            };
            cursor = data[0].next;
            if let Action::Cleanup { registry, slot } = data[0].action
                && registry == id
                && self.is_cancelled(id, slot, job)
            {
                if let Some(tail) = previous {
                    let Some(Payload::Job(data)) = &mut self.entries[tail.index as usize].payload
                    else {
                        unreachable!()
                    };
                    data[0].next = cursor;
                } else {
                    self.jobs.head = cursor;
                }
                drop(self.reclaim(job.index as usize));
            } else {
                previous = Some(job);
            }
        }
        self.jobs.tail = previous;
    }
    pub fn cleanup_callback(&mut self) -> Result<Option<(Handle, PropertyValue)>, StorageError> {
        let id = self.jobs.head.ok_or(StorageError::Kind)?;
        let Some(Payload::Job(data)) = self.lookup(id) else {
            return Err(StorageError::Kind);
        };
        let Action::Cleanup { registry, slot } = data[0].action else {
            return Err(StorageError::Kind);
        };
        Ok(self.start_cleanup(registry, slot, id))
    }

    pub fn finish_job(&mut self) -> bool {
        let Some(id) = self.jobs.head else {
            return false;
        };
        let Some(Payload::Job(data)) = self.lookup(id) else {
            unreachable!()
        };
        let action = data[0].action;
        self.jobs.head = data[0].next;
        if let Action::Cleanup { registry, slot } = action {
            self.finish_cleanup(registry, slot, id);
        }
        if self.jobs.head.is_none() {
            self.jobs.tail = None;
        }
        drop(self.reclaim(id.index as usize));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Settlement::{Fulfilled, Rejected};

    #[test]
    fn settlement_splices_fifo_without_allocating() {
        let mut h = Heap::new(1 << 20);
        let proto = h.object().unwrap();
        let p = h.promise(proto).unwrap();
        let q = h.promise(proto).unwrap();
        let a = h.object().unwrap();
        let b = h.object().unwrap();
        let c = h.object().unwrap();
        let value = h.object().unwrap();
        let result = Rejected(Value::Object(value));
        h.react(p, a).unwrap();
        h.react(p, b).unwrap();
        assert_eq!(h.front_job(), None);
        h.enqueue_thenable(q, proto, c).unwrap();
        h.collect(&[p, value]).unwrap();
        h.fail_at = Some(0);
        assert!(h.settle(p, result).unwrap());
        assert!(!h.settle(p, Fulfilled(Value::Null)).unwrap());
        assert_eq!(h.promise_result(p).unwrap(), Some(result));
        assert_eq!(h.react(p, c), Err(StorageError::Allocation));
        h.fail_at = None;
        h.react(p, c).unwrap();
        h.collect(&[]).unwrap();
        assert_eq!(
            h.front_job(),
            Some(Job::Thenable {
                promise: q,
                receiver: proto,
                then: c
            })
        );
        assert!(h.finish_job());
        for continuation in [a, b, c] {
            h.collect(&[]).unwrap();
            assert!(h.check(value).is_ok());
            assert!(h.check(continuation).is_ok());
            let expected = Some(Job::Reaction {
                continuation,
                result,
            });
            assert_eq!(h.front_job(), expected);
            assert_eq!(h.collect_with_work(&[], 0), Err(StorageError::Work));
            assert_eq!(h.front_job(), expected);
            assert!(h.finish_job());
        }
        assert!(!h.finish_job());
        assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
    }

    #[test]
    fn pending_cycles_die_and_foreign_edges_are_rejected() {
        let mut h = Heap::new(1 << 20);
        let foreign = Heap::new(1 << 20).object().unwrap();
        let proto = h.object().unwrap();
        let p = h.promise(proto).unwrap();
        assert_eq!(h.react(p, foreign), Err(StorageError::InvalidHandle));
        assert_eq!(
            h.settle(p, Fulfilled(Value::Object(foreign))),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(h.promise_result(p).unwrap(), None);
        assert_eq!(h.react(proto, p), Err(StorageError::Kind));
        h.react(p, p).unwrap();
        assert_eq!(h.collect(&[]).unwrap().live_entries, 0);
    }

    #[test]
    fn drained_job_storage_is_reusable() {
        let mut h = Heap::new(1 << 20);
        let proto = h.object().unwrap();
        let p = h.promise(proto).unwrap();
        h.settle(p, Fulfilled(Value::Number(42.0))).unwrap();
        let before = h.stats().live_bytes;
        let mut slots = None;
        for _ in 0..4096 {
            h.react(p, proto).unwrap();
            assert_eq!(
                h.front_job(),
                Some(Job::Reaction {
                    continuation: proto,
                    result: Fulfilled(Value::Number(42.0))
                })
            );
            assert!(h.finish_job());
            assert_eq!(h.stats().live_bytes, before);
            assert_eq!(
                *slots.get_or_insert(h.allocated_slots()),
                h.allocated_slots()
            );
        }
    }
}
