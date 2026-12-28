//! An explicit root set owns the reachable text graph. Only flat text
//! can be interned. Atom chains are weak and rebuilt during a sweep.
use crate::{Error, Flat, Limits, TINY_LATIN1, View};
use core::{cell::Cell, num::NonZeroU64, ops::Range};
use ruvex_identity::{Domain, Heap, Local};
use ruvex_memory::StdVec;

const DEPTH: usize = 24;

#[derive(Debug, Clone, Copy)]
pub struct Budget {
    pub nodes: u32,
    pub units_per_string: usize,
    pub payload_bytes: usize,
    pub atoms: u32,
}

enum Body<'d> {
    Flat(Flat),
    Slice { base: Local<'d>, start: usize },
    Pair(Local<'d>, Local<'d>),
}

struct Node<'d> {
    body: Body<'d>,
    len: usize,
    hash: Cell<Option<NonZeroU64>>,
    next: Option<Local<'d>>,
    height: u8,
    atom: bool,
    marked: Cell<bool>,
}
impl<'d> Node<'d> {
    fn new(body: Body<'d>, len: usize, height: u8) -> Self {
        Self {
            body,
            len,
            hash: Cell::new(None),
            next: None,
            height,
            atom: false,
            marked: Cell::new(false),
        }
    }
    fn bytes(&self) -> usize {
        match &self.body {
            Body::Flat(f) => f.retained_bytes(),
            _ => 0,
        }
    }
}

pub struct Store<'d> {
    nodes: Heap<'d, Node<'d>>,
    buckets: StdVec<Option<Local<'d>>>,
    budget: Budget,
    payload: usize,
    atoms: u32,
    seed: u64,
}

/// Depth-first traversal with bounded stack. Each leaf spans a nonempty
/// interval, except for the root when the entire string is empty.
#[derive(Clone)]
pub struct Chunks<'s, 'd> {
    store: &'s Store<'d>,
    stack: [Option<Local<'d>>; DEPTH + 1],
    remaining: usize,
}
impl<'s, 'd> Iterator for Chunks<'s, 'd> {
    type Item = View<'s>;
    fn next(&mut self) -> Option<Self::Item> {
        while self.remaining != 0 {
            self.remaining -= 1;
            let key = self.stack[self.remaining].take().expect("pending subtree");
            let node = self.store.nodes.get(key).expect("reachable text");
            match &node.body {
                Body::Pair(l, r) => {
                    self.stack[self.remaining] = Some(*r);
                    self.stack[self.remaining + 1] = Some(*l);
                    self.remaining += 2;
                }
                _ => return Some(self.store.contiguous(node)),
            }
        }
        None
    }
}

fn digest(units: impl Iterator<Item = u16>, seed: u64) -> NonZeroU64 {
    let mut h = seed ^ 0x9e3779b97f4a7c15;
    for u in units {
        h = (h ^ u as u64).wrapping_mul(0x100000001b3);
    }
    h ^= h >> 32;
    NonZeroU64::new(h).unwrap_or(NonZeroU64::MIN)
}
impl<'d> Store<'d> {
    /// The seed selects a store-local hash distribution. Hash equality
    /// never implies content equality.
    pub fn new(domain: &mut Domain<'d>, budget: Budget, seed: u64) -> Result<Self, Error> {
        if budget.atoms > budget.nodes {
            return Err(Error::Limit);
        }
        Ok(Self {
            nodes: domain.heap(budget.nodes)?,
            buckets: StdVec::new(),
            budget,
            payload: 0,
            atoms: 0,
            seed,
        })
    }
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn atom_count(&self) -> u32 {
        self.atoms
    }
    pub fn payload_bytes(&self) -> usize {
        self.payload
    }
    pub fn retained_bytes(&self) -> usize {
        self.nodes
            .retained_bytes()
            .saturating_add(self.payload)
            .saturating_add(self.buckets.retained_bytes())
    }
    fn limits(&self) -> Limits {
        Limits {
            max_len: self.budget.units_per_string,
            payload_bytes: self.budget.payload_bytes - self.payload,
        }
    }
    fn node(&self, id: Local<'d>) -> Result<&Node<'d>, Error> {
        self.nodes.get(id).ok_or(Error::Invalid)
    }
    /// Check both ownership and canonical membership in this store.
    pub fn is_atom(&self, id: Local<'d>) -> Result<bool, Error> {
        Ok(self.node(id)?.atom)
    }

    pub fn length(&self, id: Local<'d>) -> Result<usize, Error> {
        Ok(self.node(id)?.len)
    }
    pub fn depth(&self, id: Local<'d>) -> Result<u8, Error> {
        Ok(self.node(id)?.height)
    }
    pub fn chunks(&self, id: Local<'d>) -> Result<Chunks<'_, 'd>, Error> {
        self.node(id)?;
        let mut stack = [None; DEPTH + 1];
        stack[0] = Some(id);
        Ok(Chunks {
            store: self,
            stack,
            remaining: 1,
        })
    }
    /// Start at the first intersecting leaf, leaving only its right
    /// successors on the traversal stack. Shared, repeated subtrees may
    /// represent many more logical leaves than there are allocated nodes.
    fn range_chunks(
        &self,
        id: Local<'d>,
        range: Range<usize>,
    ) -> Result<impl Iterator<Item = View<'_>> + Clone, Error> {
        let mut chunks = self.chunks(id)?;
        let mut offset = range.start;
        let mut left = range.len();
        while offset != 0 && left != 0 {
            let index = chunks.remaining - 1;
            let n = self.node(chunks.stack[index].expect("pending subtree"))?;
            let Body::Pair(l, r) = n.body else { break };
            let prefix = self.node(l)?.len;
            chunks.stack[index] = Some(r);
            if offset >= prefix {
                offset -= prefix;
            } else {
                chunks.stack[chunks.remaining] = Some(l);
                chunks.remaining += 1;
            }
        }
        Ok(core::iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            let v = chunks.next().expect("covered range");
            let take = left.min(v.len() - offset);
            let piece = v.slice(offset..offset + take).expect("covered leaf");
            offset = 0;
            left -= take;
            Some(piece)
        }))
    }
    fn contiguous<'s>(&'s self, node: &'s Node<'d>) -> View<'s> {
        match &node.body {
            Body::Flat(f) => f.view(),
            Body::Slice { base, start } => {
                let Body::Flat(f) = &self.nodes.get(*base).expect("slice base").body else {
                    unreachable!()
                };
                f.slice(*start..*start + node.len).expect("validated range")
            }
            Body::Pair(_, _) => unreachable!(),
        }
    }
    pub fn view(&self, id: Local<'d>) -> Result<Option<View<'_>>, Error> {
        let n = self.node(id)?;
        Ok((!matches!(n.body, Body::Pair(..))).then(|| self.contiguous(n)))
    }
    pub fn get(&self, id: Local<'d>, mut index: usize) -> Result<Option<u16>, Error> {
        let mut node = self.node(id)?;
        if index >= node.len {
            return Ok(None);
        }
        while let Body::Pair(left, right) = node.body {
            let a = self.node(left)?;
            node = if index < a.len {
                a
            } else {
                index -= a.len;
                self.node(right)?
            };
        }
        Ok(self.contiguous(node).get(index))
    }
    pub fn insert(&mut self, text: View<'_>) -> Result<Local<'d>, Error> {
        self.adopt(Flat::new(text, self.limits())?)
    }
    /// Give a new flat identity to another owner. If publication fails,
    /// release the text and invalidate the provisional identity.
    pub fn insert_with<T>(
        &mut self,
        text: View<'_>,
        publish: impl FnOnce(Local<'d>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let previous = self.payload;
        let key = self.insert(text)?;
        let result = publish(key);
        if result.is_err() {
            self.nodes.remove(key);
            self.payload = previous;
        }
        result
    }
    pub fn adopt(&mut self, f: Flat) -> Result<Local<'d>, Error> {
        let len = f.len();
        let bytes = f.retained_bytes();
        if len > self.budget.units_per_string || bytes > self.limits().payload_bytes {
            return Err(Error::Limit);
        }
        let id = self.nodes.insert(Node::new(Body::Flat(f), len, 0))?;
        self.payload += bytes;
        Ok(id)
    }
    /// Bound traversal and stack use even for pathological left-deep joins.
    /// For known batches use concat to avoid repeated materialization.
    pub fn join(&mut self, a: Local<'d>, b: Local<'d>) -> Result<Local<'d>, Error> {
        let [l, r] = self.nodes.get_many([a, b]).ok_or(Error::Invalid)?;
        if l.len == 0 {
            return Ok(b);
        }
        if r.len == 0 {
            return Ok(a);
        }
        let len = l
            .len
            .checked_add(r.len)
            .filter(|&n| n <= self.budget.units_per_string)
            .ok_or(Error::Limit)?;
        let depth = 1 + l.height.max(r.height);
        if len <= TINY_LATIN1 || usize::from(depth) > DEPTH {
            let f = Flat::from_chunks(self.chunks(a)?.chain(self.chunks(b)?), self.limits())?;
            return self.adopt(f);
        }
        self.nodes.insert(Node::new(Body::Pair(a, b), len, depth))
    }
    /// Collect a known sequence in a single result allocation.
    pub fn concat(&mut self, ids: &[Local<'d>]) -> Result<Local<'d>, Error> {
        for &k in ids {
            self.node(k)?;
        }
        let chunks = ids
            .iter()
            .flat_map(|&k| self.chunks(k).expect("checked root"));
        self.adopt(Flat::from_chunks(chunks, self.limits())?)
    }
    /// Materialize the requested root without changing the identity of any
    /// other root. The former children stay reachable until the next sweep.
    pub fn flatten(&mut self, id: Local<'d>) -> Result<View<'_>, Error> {
        if matches!(self.node(id)?.body, Body::Pair(..)) {
            let flat = Flat::from_chunks(self.chunks(id)?, self.limits())?;
            self.payload += flat.retained_bytes();
            let n = self.nodes.get_mut(id).expect("checked root");
            n.body = Body::Flat(flat);
            n.height = 0;
        }
        self.view(id)?.ok_or(Error::Invalid)
    }
    /// Slice of a slice resolves directly to the flat parent. Tiny ranges
    /// and ranges retaining over four times their length are detached.
    pub fn slice(&mut self, id: Local<'d>, range: Range<usize>) -> Result<Local<'d>, Error> {
        let node = self.node(id)?;
        if range.start > range.end || range.end > node.len {
            return Err(Error::Invalid);
        }
        if range.start == 0 && range.end == node.len {
            return Ok(id);
        }
        let len = range.len();
        let (base, start) = match node.body {
            Body::Flat(_) => (id, range.start),
            Body::Slice { base, start } => (base, start + range.start),
            Body::Pair(..) => {
                let parts = self.range_chunks(id, range)?;
                return self.adopt(Flat::from_chunks(parts, self.limits())?);
            }
        };
        let parent = self.node(base)?;
        if len <= TINY_LATIN1 || parent.len > len.saturating_mul(4) {
            let v = self
                .contiguous(parent)
                .slice(start..start + len)
                .ok_or(Error::Invalid)?;
            return self.adopt(Flat::new(v, self.limits())?);
        }
        self.nodes
            .insert(Node::new(Body::Slice { base, start }, len, 0))
    }
    pub fn hash(&self, id: Local<'d>) -> Result<NonZeroU64, Error> {
        let n = self.node(id)?;
        if let Some(hash) = n.hash.get() {
            return Ok(hash);
        }
        let h = match n.body {
            Body::Pair(..) => digest(self.chunks(id)?.flat_map(View::units), self.seed),
            _ => digest(self.contiguous(n).units(), self.seed),
        };
        n.hash.set(Some(h));
        Ok(h)
    }
    /// Compare unsigned code units without flattening either input.
    pub fn compare(&self, a: Local<'d>, b: Local<'d>) -> Result<core::cmp::Ordering, Error> {
        match (self.view(a)?, self.view(b)?) {
            (Some(left), Some(right)) => Ok(left.cmp(&right)),
            _ => Ok(self
                .chunks(a)?
                .flat_map(View::units)
                .cmp(self.chunks(b)?.flat_map(View::units))),
        }
    }
    pub fn equal(&self, a: Local<'d>, b: Local<'d>) -> Result<bool, Error> {
        let l = self.node(a)?;
        if a == b {
            return Ok(true);
        }
        let r = self.node(b)?;
        if l.len != r.len || (l.atom && r.atom) {
            return Ok(false);
        }
        if let (Some(x), Some(y)) = (l.hash.get(), r.hash.get())
            && x != y
        {
            return Ok(false);
        }
        if !matches!(l.body, Body::Pair(..)) && !matches!(r.body, Body::Pair(..)) {
            return Ok(self.contiguous(l) == self.contiguous(r));
        }
        Ok(self
            .chunks(a)?
            .flat_map(View::units)
            .eq(self.chunks(b)?.flat_map(View::units)))
    }
    fn link(&mut self, id: Local<'d>) {
        let n = self.nodes.get_mut(id).expect("live atom");
        let i = (n.hash.get().expect("atom hash").get() as usize) & (self.buckets.len() - 1);
        n.next = self.buckets[i];
        n.atom = true;
        self.buckets[i] = Some(id);
        self.atoms += 1;
    }
    fn rebuild(&mut self, collect: bool) {
        self.buckets.fill(None);
        self.atoms = 0;
        let bins = &mut self.buckets;
        let count = &mut self.atoms;
        let bytes = &mut self.payload;
        self.nodes.retain_mut(|k, n| {
            if collect && !n.marked.replace(false) {
                *bytes -= n.bytes();
                return false;
            }
            if n.atom {
                let i = n.hash.get().expect("atom hash").get() as usize & (bins.len() - 1);
                n.next = bins[i];
                bins[i] = Some(k);
                *count += 1;
            }
            true
        });
    }
    fn reserve_atom(&mut self) -> Result<(), Error> {
        if self.atoms >= self.budget.atoms {
            return Err(Error::Limit);
        }
        if self.atoms as usize >= self.buckets.len() {
            let wanted = ruvex_memory::next_capacity(
                self.buckets.len(),
                4,
                (self.budget.atoms as usize).next_power_of_two(),
            );
            ruvex_memory::ensure_len(&mut self.buckets, wanted, None)?;
            self.rebuild(false);
        }
        Ok(())
    }
    fn chain(&self, hash: NonZeroU64) -> Option<Local<'d>> {
        if self.buckets.is_empty() {
            return None;
        }
        self.buckets[hash.get() as usize & (self.buckets.len() - 1)]
    }
    /// Lookup does not allocate on a hit, even at the limit.
    pub fn atom(&mut self, view: View<'_>) -> Result<Local<'d>, Error> {
        if view.len() > self.budget.units_per_string {
            return Err(Error::Limit);
        }
        let hash = digest(view.units(), self.seed);
        let mut current = self.chain(hash);
        while let Some(k) = current {
            let n = self.node(k)?;
            if n.hash.get() == Some(hash) && self.contiguous(n) == view {
                return Ok(k);
            }
            current = n.next;
        }
        self.reserve_atom()?;
        let id = self.insert(view)?;
        self.node(id)?.hash.set(Some(hash));
        self.link(id);
        Ok(id)
    }
    pub fn intern(&mut self, id: Local<'d>) -> Result<Local<'d>, Error> {
        if self.node(id)?.atom {
            return Ok(id);
        }
        let hash = self.hash(id)?;
        let mut current = self.chain(hash);
        while let Some(k) = current {
            let n = self.node(k)?;
            if n.hash.get() == Some(hash) && self.equal(k, id)? {
                return Ok(k);
            }
            current = n.next;
        }
        self.reserve_atom()?;
        let k = if matches!(self.node(id)?.body, Body::Slice { .. }) {
            let flat = Flat::new(self.contiguous(self.node(id)?), self.limits())?;
            self.adopt(flat)?
        } else {
            self.flatten(id)?;
            id
        };
        self.node(k)?.hash.set(Some(hash));
        self.link(k);
        Ok(k)
    }
    fn mark(&self, id: Local<'d>) {
        let n = self.nodes.get(id).expect("validated root");
        if n.marked.replace(true) {
            return;
        }
        match n.body {
            Body::Flat(_) => {}
            Body::Slice { base, .. } => self.mark(base),
            Body::Pair(l, r) => {
                self.mark(l);
                self.mark(r);
            }
        }
    }
    /// Roots include all live string values and property keys. Invalid roots
    /// abort before marking. No allocation or recursive destruction is needed.
    pub fn collect(&mut self, roots: &[Local<'d>]) -> Result<usize, Error> {
        for &id in roots {
            self.node(id)?;
        }
        for &id in roots {
            self.mark(id);
        }
        let before = self.node_count();
        self.rebuild(true);
        Ok(before - self.node_count())
    }
}
