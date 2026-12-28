//! Allocation-free stop-the-world tracing. The VM supplies verified roots.
//! Failed marking restores the previous heap before returning to the caller.
use super::{
    Handle, Heap, HeapStats, StorageError,
    arena::{NONE, Payload},
};

struct Trace {
    head: u32,
    remaining: usize,
    visits: u64,
    weak_passes: u64,
    cleanup: core::ops::Range<usize>,
}
impl Trace {
    fn spend(&mut self, amount: usize) -> Result<(), StorageError> {
        self.remaining = self
            .remaining
            .checked_sub(amount)
            .ok_or(StorageError::Work)?;
        Ok(())
    }
}

impl Heap {
    pub fn collect(&mut self, value_roots: &[Handle]) -> Result<HeapStats, StorageError> {
        self.collect_with_work(value_roots, 16_000_000)
    }

    pub fn collect_with_work(
        &mut self,
        value_roots: &[Handle],
        work: usize,
    ) -> Result<HeapStats, StorageError> {
        let mut trace = Trace {
            head: NONE,
            remaining: work,
            visits: 0,
            weak_passes: 0,
            cleanup: self.entries.len()..0,
        };
        // Reserve the final scans before a mutation. No fallible operation
        // follows the mark commit, and a rejected trace never clears weak edges.
        trace.spend(self.entries.len().saturating_mul(4))?;
        trace.spend(self.atoms.len())?;
        trace.spend(value_roots.len())?;
        if let Err(err) = self.trace(value_roots, &mut trace) {
            for slot in &mut self.entries {
                // Reset pending weak links too, preserving the free list.
                if slot.payload.is_some() {
                    if let Some(Payload::TextBuffer(_, live)) = &mut slot.payload {
                        *live = 0;
                    }
                    slot.marked = false;
                    slot.link = NONE;
                }
            }
            return Err(err);
        }
        self.clear_dead_weak(trace.cleanup);
        for i in 0..self.entries.len() {
            if self.entries[i].marked {
                match &mut self.entries[i].payload {
                    Some(Payload::TextBuffer(text, live)) => {
                        // The backing capacity stays charged until reclaimed.
                        text.truncate(*live);
                        *live = 0;
                    }
                    Some(Payload::Object(object)) => object.release_empty_storage(),
                    _ => {}
                }
                self.entries[i].marked = false;
            } else if self.entries[i].payload.is_some() {
                match self.reclaim(i) {
                    Some(Payload::Object(object)) => self.recycle_object(object),
                    Some(Payload::Text(v) | Payload::TextBuffer(v, _)) => {
                        if let Some(p) = self.pool.first_mut() {
                            p.return_text(v)
                        }
                    }
                    Some(Payload::NumericTail(_, v)) => {
                        if let Some(p) = self.pool.first_mut() {
                            p.return_numeric(v)
                        }
                    }
                    Some(Payload::Dense(v)) => {
                        if let Some(p) = self.pool.first_mut() {
                            p.return_dense(v)
                        }
                    }
                    _ => {}
                }
            }
        }
        self.threshold = self.stats.live_entries.saturating_add(self.interval);
        self.byte_threshold = if let Some(p) = self.pool.first_mut() {
            p.threshold(self.stats.live_bytes, self.byte_interval)
        } else {
            self.stats.live_bytes.saturating_add(self.byte_interval)
        };
        self.stats.collections = self.stats.collections.saturating_add(1);
        self.stats.mark_visits = self.stats.mark_visits.saturating_add(trace.visits);
        self.stats.weak_passes = self.stats.weak_passes.saturating_add(trace.weak_passes);
        Ok(self.stats)
    }

    fn shade(&mut self, mut i: usize, t: &mut Trace) {
        // Unmarked occupied slots can hold one pending weak successor.
        // Transfer each link to the mark stack before following it so
        // cycles terminate. Each successor was paid for at registration.
        while !self.entries[i].marked {
            let slot = &mut self.entries[i];
            let pending = slot.link;
            slot.marked = true;
            slot.link = t.head;
            t.head = i as u32;
            if pending == NONE {
                break;
            }
            i = pending as usize;
        }
    }

    fn strong_edges(&mut self, t: &mut Trace) -> Result<(), StorageError> {
        while t.head != NONE {
            t.spend(1)?;
            let i = t.head as usize;
            t.head = self.entries[i].link;
            self.entries[i].link = NONE;
            t.visits += 1;
            // Only marked weak containers can require post-mark cleanup.
            if matches!(
                self.entries[i].payload,
                Some(Payload::Registry(_) | Payload::Ordered(_) | Payload::Ephemerons(_))
            ) {
                t.cleanup.start = t.cleanup.start.min(i);
                t.cleanup.end = t.cleanup.end.max(i + 1);
            }
            if let Some(Payload::Prefix(owner, len)) = self.entries[i].payload {
                let index = self.check(owner)?;
                let Some(Payload::TextBuffer(_, live)) = &mut self.entries[index].payload else {
                    return Err(StorageError::Kind);
                };
                *live = (*live).max(len);
            }
            let mut cursor = 0;
            loop {
                let edge = match &self.entries[i].payload {
                    Some(Payload::Object(o)) => match o.edge(self.owner, cursor) {
                        None => break,
                        Some(None) => {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                        Some(Some(h)) => Some(h),
                    },
                    Some(Payload::Promise(state)) if cursor == 0 => state[0].edge(),
                    Some(Payload::Registry(data)) => match data[0].edge(cursor) {
                        None => break,
                        Some(Some(h)) => Some(h),
                        Some(None) => {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                    },
                    Some(Payload::Job(job)) => job[0].edge(cursor),
                    Some(Payload::Ordered(state)) => match state[0].edge(cursor) {
                        None => break,
                        Some(None) => {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                        Some(Some(h)) => Some(h),
                    },
                    Some(Payload::Suspension(state)) => match state[0].edge(cursor) {
                        None => break,
                        Some(None) => {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                        Some(Some(h)) => Some(h),
                    },
                    Some(Payload::Private(table)) => {
                        let Some(slot) = table.get(cursor / 3) else {
                            break;
                        };
                        match slot.edge(cursor % 3) {
                            Some(h) => Some(h),
                            None => {
                                t.spend(1)?;
                                cursor += 1;
                                continue;
                            }
                        }
                    }
                    Some(Payload::ScopeHeader(header)) if cursor == 0 => match header.edge() {
                        Some(h) => Some(h),
                        None => {
                            t.spend(1)?;
                            break;
                        }
                    },
                    Some(Payload::Environment(values, table)) => match values.get(cursor) {
                        None if cursor == values.len() && table.is_some() => *table,
                        None => break,
                        Some(v) => match v.edge() {
                            Some(h) => Some(h),
                            None => {
                                t.spend(1)?;
                                cursor += 1;
                                continue;
                            }
                        },
                    },
                    Some(Payload::View(v)) if cursor == 0 => Some(v.buffer),
                    Some(Payload::Prefix(owner, _)) if cursor == 0 => Some(*owner),
                    Some(Payload::Sequence(s)) if cursor == 0 => Some(s[0].owner),
                    Some(Payload::Enumeration(s)) if cursor == 0 => s[0].owner,
                    Some(Payload::Enumeration(s)) if cursor == 1 => s[0].global,
                    Some(Payload::Shared(v)) if cursor == 0 => super::environment::root(*v),
                    Some(Payload::NumericTail(prefix, numbers)) if cursor == prefix.len() => {
                        t.spend(numbers.len())?;
                        break;
                    }
                    Some(Payload::NumericTail(prefix, _)) => {
                        if let Some(h) = super::environment::root(Some(prefix[cursor])) {
                            Some(h)
                        } else {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                    }
                    Some(Payload::Dense(values)) => {
                        let Some(value) = values.get(cursor) else {
                            break;
                        };
                        if let Some(h) = super::environment::root(Some(*value)) {
                            Some(h)
                        } else {
                            t.spend(1)?;
                            cursor += 1;
                            continue;
                        }
                    }
                    Some(Payload::Record(fields)) => fields.get(cursor).copied(),
                    Some(Payload::Symbol(description)) if cursor == 0 => *description,
                    _ => None,
                };
                let Some(target) = edge else { break };
                t.spend(1)?;
                self.shade(self.check(target)?, t);
                cursor += 1;
            }
        }
        Ok(())
    }

    fn trace(&mut self, value_roots: &[Handle], t: &mut Trace) -> Result<(), StorageError> {
        let mut weak = false;
        for i in 0..self.entries.len() {
            let e = &self.entries[i];
            weak |= matches!(e.payload, Some(Payload::Ephemerons(_)))
                || matches!(&e.payload,Some(Payload::Ordered(t)) if t[0].weak_len()!=0);
            if e.roots != 0 || e.kept_next != crate::arena::NONE {
                self.shade(i, t)
            }
        }
        for slot in 0..self.suspended.len() {
            t.spend(1)?;
            let state = &self.suspended[slot];
            let roots = state
                .scalar
                .into_iter()
                .chain([state.symbols])
                .chain(state.parked)
                .chain(state.regexp.roots());
            for h in roots.flatten() {
                t.spend(1)?;
                let i = self.check(h)?;
                self.shade(i, t);
            }
        }
        for index in 0..=self.suspended.len() {
            let Some(r) = self.realm_at(index as u16) else {
                continue;
            };
            t.spend(8)?;
            for h in [
                r.thrower,
                r.bindings,
                r.object,
                r.array,
                r.registry,
                r.string,
                r.function,
                r.function_constructor,
            ] {
                let i = self.check(h)?;
                self.shade(i, t);
            }
        }
        for h in self
            .scalar_prototypes
            .into_iter()
            .chain([self.symbol_constructor, self.jobs.root()])
            .chain(self.parked)
            .chain(self.regexp_statics.roots())
            .flatten()
        {
            t.spend(1)?;
            let i = self.check(h)?;
            self.shade(i, t);
        }
        let mut pending = self.active_requests;
        for i in 0..self.requests.len() {
            t.spend(1)?;
            if let Some(promise) = self.requests[i].promise() {
                let index = self.check(promise)?;
                self.shade(index, t);
                pending -= 1;
                if pending == 0 {
                    break;
                }
            }
        }
        for i in 0..self.waiters.len() {
            let waiter = &self.waiters[i];
            t.spend(2)?;
            for h in [waiter.buffer, waiter.promise] {
                let index = self.check(h)?;
                self.shade(index, t);
            }
        }
        for h in value_roots {
            let i = self.check(*h)?;
            if !matches!(
                self.entries[i].payload,
                Some(
                    Payload::Text(_)
                        | Payload::InlineText(..)
                        | Payload::Prefix(..)
                        | Payload::Sequence(_)
                        | Payload::Dense(_)
                        | Payload::NumericTail(..)
                        | Payload::Sum(_)
                        | Payload::Integer(_)
                        | Payload::Object(_)
                        | Payload::Symbol(_)
                        | Payload::Environment(..)
                        | Payload::ScopeHeader(_)
                )
            ) {
                return Err(StorageError::Kind);
            }
            self.shade(i, t);
        }
        self.strong_edges(t)?;
        if !weak {
            return Ok(());
        }
        // An association becomes strong only after both container and key
        // become reachable. A new mark can unlock an earlier association.
        loop {
            t.spend(self.entries.len())?;
            t.weak_passes += 1;
            for i in 0..self.entries.len() {
                if !self.entries[i].marked {
                    continue;
                }
                if let Some(Payload::Ordered(tables)) = &self.entries[i].payload {
                    let n = tables[0].weak_len();
                    // Reserve marking and the infallible sweep before committing.
                    t.spend(n.saturating_mul(5))?;
                    for j in 0..n {
                        let Some(Payload::Ordered(tables)) = &self.entries[i].payload else {
                            unreachable!()
                        };
                        if let Some((key, Some(value))) = tables[0].association(j) {
                            let k = self.check(key)?;
                            let v = self.check(value)?;
                            if self.entries[k].marked {
                                self.shade(v, t);
                            } else if self.entries[k].link == NONE && !self.entries[v].marked {
                                // Extra associations for this key in other tables
                                // are picked up by the next fixpoint pass.
                                self.entries[k].link = v as u32;
                            }
                        }
                    }
                    continue;
                }
                let Some(Payload::Ephemerons(values)) = &self.entries[i].payload else {
                    continue;
                };
                // Include the eventual clear scan.
                t.spend(values.len().saturating_mul(2))?;
                for j in 0..values.len() {
                    let (key, value) = match &self.entries[i].payload {
                        Some(Payload::Ephemerons(v)) => v[j],
                        _ => unreachable!(),
                    };
                    let k = self.check(key)?;
                    let v = self.check(value)?;
                    if self.entries[k].marked {
                        self.shade(v, t);
                    }
                }
            }
            if t.head == NONE {
                break;
            }
            self.strong_edges(t)?;
        }
        Ok(())
    }

    fn clear_dead_weak(&mut self, range: core::ops::Range<usize>) {
        self.atoms.retain(|h| self.entries[h.index as usize].marked);
        for i in range {
            if self.entries[i].marked
                && matches!(self.entries[i].payload, Some(Payload::Registry(_)))
            {
                self.queue_dead_targets(i);
                continue;
            }
            if self.entries[i].marked
                && matches!(&self.entries[i].payload, Some(Payload::Ordered(t)) if t[0].weak_len()!=0)
            {
                let Some(Payload::Ordered(mut tables)) = self.entries[i].payload.take() else {
                    unreachable!()
                };
                tables[0].sweep(|h| self.entries[h.index as usize].marked);
                self.entries[i].payload = Some(Payload::Ordered(tables));
                continue;
            }
            if !self.entries[i].marked
                || !matches!(self.entries[i].payload, Some(Payload::Ephemerons(_)))
            {
                continue;
            }
            let Some(Payload::Ephemerons(mut pairs)) = self.entries[i].payload.take() else {
                unreachable!()
            };
            let old = pairs.len();
            pairs.retain(|(key, _)| self.entries[key.index as usize].marked);
            let bytes = (old - pairs.len()) * size_of::<(Handle, Handle)>();
            self.stats.live_bytes -= bytes;
            self.stats.reclaimed_bytes = self.stats.reclaimed_bytes.saturating_add(bytes as u64);
            self.entries[i].payload = Some(Payload::Ephemerons(pairs));
        }
    }
}
