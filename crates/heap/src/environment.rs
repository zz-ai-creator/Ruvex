//! Private traced cells. Index zero contains the parent identity, never
//! returned as a guest value. An empty binding is distinct from undefined.
use crate::{
    Data, Handle, Heap, PropertyValue as Slot, Prototype, StorageError,
    arena::{Entry, Payload},
};
use alloc::vec::Vec;
use ruvex_value::Value;

pub(super) fn root(value: Option<Slot>) -> Option<Handle> {
    match value? {
        Value::Symbol(id) => Some(Handle::from(id)),
        Value::Object(h) => Some(h),
        Value::String(k) | Value::BigInt { words: k, .. } => k.dynamic(),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    // Slot zero has room for a non-tracing hint alongside the parent.
    Parent(Option<Handle>, Option<WeakChild>),
    Local(Option<Slot>),
    Shared(Handle),
    // Shared storage, distance to the lexical owner, and write protection.
    // Only eval aliases can cross intervening dynamic variable tables.
    Eval(Handle, u8, bool),
    Import(Handle),
}
impl Binding {
    pub(super) fn edge(self) -> Option<Handle> {
        match self {
            Self::Parent(parent, _) => parent,
            Self::Local(value) => root(value),
            Self::Shared(h) | Self::Import(h) | Self::Eval(h, ..) => Some(h),
        }
    }
}
// A weak hint never crosses arenas. Its validated parent supplies the
// owner, and generation zero is reserved for the empty option.
#[derive(Clone, Copy)]
pub(super) struct WeakChild {
    index: u32,
    generation: core::num::NonZeroU32,
}
const _: () = assert!(size_of::<Option<WeakChild>>() == 8);

impl Heap {
    /// A frame with no local cells is just an immutable edge. Reuse it
    /// only for the exact same parent. Retaining this edge preserves
    /// lexical depth for closures that outlive either invocation.
    pub fn call_environment(
        &mut self,
        active: Option<Handle>,
        parent: Option<Handle>,
        count: u16,
    ) -> Result<Handle, StorageError> {
        let (0, Some(outer)) = (count, parent) else {
            return self.environment(parent, count);
        };
        if let Some(child) = self.cached_call_environment(active, outer)? {
            return Ok(child);
        }
        if cfg!(feature = "disable-scope-reuse") {
            return self.environment(Some(outer), 0);
        }
        let index = self.check(outer)?;
        let child = self.environment(Some(outer), 0)?;
        let header = match &mut self.entries[index].payload {
            Some(Payload::Environment(values, _)) => &mut values[0],
            Some(Payload::ScopeHeader(header)) => header,
            _ => unreachable!("publishing a scope preserves its parent"),
        };
        let Binding::Parent(_, cached) = header else {
            unreachable!("scope header")
        };
        *cached = Some(WeakChild {
            index: child.index,
            generation: child.generation,
        });
        Ok(child)
    }

    /// Probe an existing zero-cell activation without allocating or rooting
    /// it. A caller must revalidate after any intervening collection.
    pub fn cached_call_environment(
        &self,
        active: Option<Handle>,
        outer: Handle,
    ) -> Result<Option<Handle>, StorageError> {
        // Keep validation even when neither kind of reuse is permitted.
        if cfg!(feature = "disable-scope-reuse") {
            if let Some(h) = active {
                self.scope(h)?;
            }
            self.scope(outer)?;
            return Ok(None);
        }
        if let Some(h) = active
            && matches!(self.scope(h)?, [Binding::Parent(Some(p), _)] if *p==outer)
        {
            return Ok(Some(h));
        }
        // Repeated sibling calls can share the same empty edge even when
        // the caller has locals. A dead child's generation never matches
        // a new occupant of the slot. The hint keeps neither endpoint alive.
        let Binding::Parent(_, cached) = &self.scope(outer)?[0] else {
            return Err(StorageError::Kind);
        };
        if let Some(hint) = *cached {
            let h = Handle {
                owner: outer.owner,
                index: hint.index,
                generation: hint.generation,
            };
            if self.check(h).is_ok() {
                return Ok(Some(h));
            }
        }
        Ok(None)
    }

    pub fn environment(
        &mut self,
        parent: Option<Handle>,
        count: u16,
    ) -> Result<Handle, StorageError> {
        if let Some(h) = parent {
            self.scope(h)?;
        }
        let len = usize::from(count) + 1;
        if self.available() < size_of::<Entry>() + len * size_of::<Binding>() {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        // Store the parent in the arena when no directory is needed.
        // It keeps the same logical byte charge, lifetime and lexical depth.
        if count == 0 && !cfg!(feature = "disable-scope-header") {
            return self.publish(Payload::ScopeHeader(Binding::Parent(parent, None)), false);
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(len)
            .map_err(|_| StorageError::Allocation)?;
        values.resize(len, Binding::Local(None));
        values[0] = Binding::Parent(parent, None);
        self.publish(Payload::Environment(values, None), false)
    }
    pub(super) fn scope(&self, h: Handle) -> Result<&[Binding], StorageError> {
        match self.lookup(h) {
            Some(Payload::Environment(v, ..)) => Ok(v),
            Some(Payload::ScopeHeader(header)) => Ok(core::slice::from_ref(header)),
            Some(_) => Err(StorageError::Kind),
            None => Err(StorageError::InvalidHandle),
        }
    }
    /// Each non-strict activation that can extend its variable environment
    /// owns one private directory. Block renewals share the same directory.
    pub fn open_variables(&mut self, h: Handle) -> Result<(), StorageError> {
        if self.scope(h)?.len() < 2 || self.variable_table(h)?.is_some() {
            return Err(StorageError::Kind);
        }
        self.install_variables(h, Prototype::Null)
    }
    fn install_variables(&mut self, h: Handle, parent: Prototype) -> Result<(), StorageError> {
        let table = self.object()?;
        if !self.set_prototype(table, parent)? {
            return Err(StorageError::Kind);
        }
        let i = self.check(h)?;
        let Some(Payload::Environment(_, vars)) = &mut self.entries[i].payload else {
            return Err(StorageError::Kind);
        };
        *vars = Some(table);
        Ok(())
    }
    fn variable_table(&self, h: Handle) -> Result<Option<Handle>, StorageError> {
        match self.lookup(h) {
            Some(Payload::Environment(_, table)) => Ok(*table),
            Some(Payload::ScopeHeader(_)) => Ok(None),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn variable_owner(
        &self,
        current: Option<Handle>,
        name: &[u16],
        declare: bool,
    ) -> Result<Option<Handle>, StorageError> {
        self.variable_before(current, name, declare, usize::MAX)
    }
    // The low byte records activation depth. Bit 8 selects its parameter
    // table, keeping saved assignment references independent of later writes.
    pub fn activation_variables(
        &self,
        h: Handle,
        location: u16,
    ) -> Result<Option<Handle>, StorageError> {
        let table = self.variable_table(self.owner(h, location as u8)?)?;
        match (location >> 8, table) {
            (0, _) => Ok(table),
            (1, Some(body)) => self.parameter_table(body),
            _ => Err(StorageError::Kind),
        }
    }
    // Private variable directories have null prototypes except for this
    // traced link. Never walk guest prototypes or invoke property hooks.
    fn parameter_table(&self, body: Handle) -> Result<Option<Handle>, StorageError> {
        match self.prototype(body)? {
            Prototype::Link(h) => Ok(Some(h)),
            Prototype::Null => Ok(None),
            Prototype::Intrinsic => Err(StorageError::Kind),
        }
    }
    fn find_variable(
        &self,
        env: Handle,
        name: &[u16],
        hint: &mut u16,
    ) -> Result<Option<(Handle, Data<Slot>, u16)>, StorageError> {
        if let Some(table) = self.variable_table(env)? {
            if let Some(data) = self.own_hint(table, name, hint)? {
                return Ok(Some((table, data, 0)));
            }
            if let Some(parent) = self.parameter_table(table)?
                && let Some(data) = self.own_hint(parent, name, hint)?
            {
                return Ok(Some((parent, data, 256)));
            }
        }
        Ok(None)
    }
    /// Record only the distance to a dynamic binding, never its table handle.
    pub fn binding_distance(
        &self,
        mut current: Option<Handle>,
        name: &[u16],
        hint: &mut u16,
    ) -> Result<Option<u16>, StorageError> {
        let mut level = 0usize;
        while let Some(env) = current {
            if let Some((_, _, tag)) = self.find_variable(env, name, hint)? {
                return Ok(Some(
                    u16::from(u8::try_from(level).map_err(|_| StorageError::Limit)?) | tag,
                ));
            }
            current = self.scope(env)?[0].edge();
            level += 1;
        }
        Ok(None)
    }
    pub fn variable_depth(
        &self,
        env: Handle,
        name: &[u16],
        limit: u8,
    ) -> Result<u16, StorageError> {
        self.variable_depth_hint(env, name, limit, &mut 0)
    }
    pub fn variable_depth_hint(
        &self,
        mut env: Handle,
        name: &[u16],
        limit: u8,
        hint: &mut u16,
    ) -> Result<u16, StorageError> {
        for level in 0..limit {
            if let Some((_, _, tag)) = self.find_variable(env, name, hint)? {
                return Ok(u16::from(level) | tag);
            }
            if level + 1 == limit {
                break;
            }
            env = self.scope(env)?[0]
                .edge()
                .ok_or(StorageError::InvalidHandle)?;
        }
        Ok(u16::from(limit))
    }
    pub fn variable_before(
        &self,
        current: Option<Handle>,
        name: &[u16],
        declare: bool,
        levels: usize,
    ) -> Result<Option<Handle>, StorageError> {
        if !declare {
            return Ok(self
                .variable_binding(current, name, levels, &mut 0)?
                .map(|(table, _)| table));
        }
        let mut current = current;
        for _ in 0..levels {
            let Some(h) = current else { break };
            if let Some(table) = self.variable_table(h)? {
                return Ok(Some(table));
            }
            current = self.scope(h)?[0].edge();
        }
        Ok(None)
    }
    /// Resolve from the innermost activation on every access. The offset
    /// only accelerates a spelling check inside the current candidate.
    pub fn variable_binding(
        &self,
        mut current: Option<Handle>,
        name: &[u16],
        mut levels: usize,
        hint: &mut u16,
    ) -> Result<Option<(Handle, Data<Slot>)>, StorageError> {
        while let Some(h) = current {
            if levels == 0 {
                break;
            }
            levels -= 1;
            if let Some((table, binding, _)) = self.find_variable(h, name, hint)? {
                return Ok(Some((table, binding)));
            }
            current = self.scope(h)?[0].edge();
        }
        Ok(None)
    }
    fn owner(&self, mut h: Handle, depth: u8) -> Result<Handle, StorageError> {
        for _ in 0..depth {
            h = self.scope(h)?[0]
                .edge()
                .ok_or(StorageError::InvalidHandle)?;
        }
        Ok(h)
    }

    fn binding_value(&self, b: Binding) -> Result<Option<Slot>, StorageError> {
        match b {
            Binding::Parent(..) => Err(StorageError::Kind),
            Binding::Local(v) => Ok(v),
            Binding::Shared(h) | Binding::Import(h) | Binding::Eval(h, ..) => {
                match self.lookup(h) {
                    Some(Payload::Shared(value)) => Ok(*value),
                    _ => Err(StorageError::Kind),
                }
            }
        }
    }
    fn binding(&self, h: Handle, at: usize) -> Result<Binding, StorageError> {
        self.scope(h)?
            .get(at)
            .copied()
            .ok_or(StorageError::InvalidHandle)
    }
    fn binding_mut(&mut self, h: Handle, at: usize) -> Result<&mut Binding, StorageError> {
        let i = self.check(h)?;
        let values = match &mut self.entries[i].payload {
            Some(Payload::Environment(values, ..)) => values.as_mut_slice(),
            Some(Payload::ScopeHeader(header)) => core::slice::from_mut(header),
            _ => return Err(StorageError::Kind),
        };
        values.get_mut(at).ok_or(StorageError::InvalidHandle)
    }

    /// Fork the current function environment at the same lexical depth.
    /// Outside [first,last] both directories refer to the same mutable cells.
    /// A block entry clears the range. A for-let transition copies its values.
    pub fn renew_cells(
        &mut self,
        h: Handle,
        first: u8,
        last: u8,
        copy: bool,
    ) -> Result<Handle, StorageError> {
        let start = usize::from(first) + 1;
        let end = usize::from(last) + 1;
        if start > end {
            return Err(StorageError::InvalidHandle);
        }
        self.fork_cells(h, start, end, copy)
    }

    /// Retain shared parameter bindings and leave earlier closures on the
    /// original directory. The empty interval promotes every local cell.
    pub fn body_environment(&mut self, h: Handle) -> Result<Handle, StorageError> {
        let parameters = self
            .variable_table(h)?
            .map_or(Prototype::Null, Prototype::Link);
        let body = self.fork_cells(h, 0, 0, false)?;
        self.install_variables(body, parameters)?;
        Ok(body)
    }

    fn fork_cells(
        &mut self,
        h: Handle,
        start: usize,
        end: usize,
        copy: bool,
    ) -> Result<Handle, StorageError> {
        let old = self.scope(h)?;
        let len = old.len();
        if end >= len || len > 257 {
            return Err(StorageError::InvalidHandle);
        }
        let extra = old
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(i, b)| !(start..=end).contains(i) && matches!(b, Binding::Local(_)))
            .count();
        if self.available() < (1 + extra) * size_of::<Entry>() + size_of_val(old) {
            return Err(StorageError::Limit);
        }
        self.reservation()?;
        let mut next = Vec::new();
        next.try_reserve_exact(len)
            .map_err(|_| StorageError::Allocation)?;
        next.push(Binding::Parent(self.scope(h)?[0].edge(), None));
        for i in 1..len {
            let binding = self.binding(h, i)?;
            next.push(if (start..=end).contains(&i) {
                Binding::Local(if copy {
                    self.binding_value(binding)?
                } else {
                    None
                })
            } else if let Binding::Local(v) = binding {
                // Promotion does not change observable identity or value. A
                // failed later allocation leaves a valid, retryable directory.
                let shared = Binding::Shared(self.publish(Payload::Shared(v), false)?);
                *self.binding_mut(h, i)? = shared;
                shared
            } else {
                binding
            });
        }
        let vars = self.variable_table(h)?;
        self.publish(Payload::Environment(next, vars), false)
    }

    pub(crate) fn alias_import(
        &mut self,
        dest: Handle,
        slot: u8,
        source: Handle,
        key: u8,
    ) -> Result<(), StorageError> {
        self.link_binding(dest, slot, source, key, true, 0)
    }

    /// Share a visible caller binding with a newly allocated evaluation scope.
    /// An imported binding cannot acquire write access through another alias.
    pub fn link_eval_slot(
        &mut self,
        dest: Handle,
        slot: u8,
        caller: Handle,
        depth: u8,
        key: u8,
        readonly: bool,
    ) -> Result<(), StorageError> {
        let source = self.owner(caller, depth)?;
        let distance = self.scoped_depth(caller, depth, key)?;
        // Each eval contributes one environment, even for a cell owned
        // directly by its caller. Preserve the full distance through aliases.
        let extra = distance.checked_add(1).ok_or(StorageError::Limit)?;
        self.link_binding(dest, slot, source, key, readonly, extra)
    }

    /// Search through eval aliases up to, but excluding, the lexical owner.
    pub fn scoped_depth(&self, env: Handle, depth: u8, key: u8) -> Result<u8, StorageError> {
        let owner = self.owner(env, depth)?;
        match self.binding(owner, usize::from(key) + 1)? {
            Binding::Eval(_, extra, _) => depth.checked_add(extra).ok_or(StorageError::Limit),
            _ => Ok(depth),
        }
    }

    fn link_binding(
        &mut self,
        dest: Handle,
        slot: u8,
        source: Handle,
        key: u8,
        readonly: bool,
        distance: u8,
    ) -> Result<(), StorageError> {
        let at = usize::from(slot) + 1;
        let from = usize::from(key) + 1;
        if !matches!(self.binding(dest, at)?, Binding::Local(None))
            || (dest == source && at == from)
        {
            return Err(StorageError::Kind);
        }
        let binding = self.binding(source, from)?;
        let readonly =
            readonly || matches!(binding, Binding::Import(_) | Binding::Eval(_, _, true));
        let shared = match binding {
            Binding::Parent(..) => return Err(StorageError::Kind),
            Binding::Shared(h) | Binding::Import(h) | Binding::Eval(h, ..) => h,
            Binding::Local(value) => {
                self.preflight(size_of::<Option<Slot>>())?;
                self.reservation()?;
                let h = self.publish(Payload::Shared(value), false)?;
                *self.binding_mut(source, from)? = Binding::Shared(h);
                h
            }
        };
        *self.binding_mut(dest, at)? = if distance != 0 {
            Binding::Eval(shared, distance, readonly)
        } else if readonly {
            Binding::Import(shared)
        } else {
            Binding::Shared(shared)
        };
        Ok(())
    }

    pub fn cell(&self, h: Handle, depth: u8, key: u8) -> Result<Option<Slot>, StorageError> {
        let b = self.binding(self.owner(h, depth)?, usize::from(key) + 1)?;
        self.binding_value(b)
    }
    /// The first write must initialize. Later writes require an initialized cell.
    pub fn set_cell(
        &mut self,
        h: Handle,
        depth: u8,
        key: u8,
        value: Slot,
        init: bool,
    ) -> Result<bool, StorageError> {
        self.validate_member(value)?;
        let owner = self.owner(h, depth)?;
        let at = usize::from(key) + 1;
        let slot = match self.binding_mut(owner, at)? {
            Binding::Parent(..) => return Err(StorageError::Kind),
            Binding::Local(slot) => slot,
            Binding::Import(_) | Binding::Eval(_, _, true) => return Ok(false),
            Binding::Shared(shared) | Binding::Eval(shared, _, false) => {
                let h = *shared;
                let id = self.check(h)?;
                let Some(Payload::Shared(slot)) = &mut self.entries[id].payload else {
                    return Err(StorageError::Kind);
                };
                slot
            }
        };
        if slot.is_none() != init {
            return Ok(false);
        }
        *slot = Some(value);
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Callable;
    use crate::PayloadKey;
    #[test]
    fn evaluation_aliases_preserve_identity_initialization_and_imports() {
        let mut h = Heap::new(1 << 16);
        let root = h.environment(None, 2).unwrap();
        let caller = h.environment(Some(root), 1).unwrap();
        let scope = h.environment(None, 3).unwrap();
        h.link_eval_slot(scope, 0, caller, 1, 0, false).unwrap();
        assert_eq!(h.cell(scope, 0, 0).unwrap(), None);
        assert!(!h.set_cell(scope, 0, 0, Value::Number(0.), false).unwrap());
        assert!(h.set_cell(root, 0, 0, Value::Number(40.), true).unwrap());
        assert_eq!(h.cell(scope, 0, 0).unwrap(), Some(Value::Number(40.)));
        assert!(h.set_cell(scope, 0, 0, Value::Number(42.), false).unwrap());
        assert_eq!(h.cell(root, 0, 0).unwrap(), Some(Value::Number(42.)));
        h.alias_import(caller, 0, root, 0).unwrap();
        h.link_eval_slot(scope, 1, caller, 0, 0, false).unwrap();
        h.link_eval_slot(scope, 2, caller, 1, 0, true).unwrap();
        for i in [1, 2] {
            assert!(!h.set_cell(scope, 0, i, Value::Null, false).unwrap());
            assert_eq!(h.cell(scope, 0, i).unwrap(), Some(Value::Number(42.)));
        }
        assert!(h.link_eval_slot(scope, 0, caller, 1, 1, false).is_err());
        let next = h.renew_cells(root, 0, 0, true).unwrap();
        assert!(h.set_cell(next, 0, 0, Value::Number(7.), false).unwrap());
        assert_eq!(h.cell(scope, 0, 0).unwrap(), Some(Value::Number(42.)));
    }
    #[test]
    fn parent_only_scopes_keep_their_charge_and_identity() {
        let charge = size_of::<Entry>() + size_of::<Binding>();
        let mut short = Heap::new(charge - 1);
        assert_eq!(short.environment(None, 0), Err(StorageError::Limit));
        assert_eq!(short.used(), 0);
        let mut heap = Heap::new(2 * charge);
        let parent = heap.environment(None, 0).unwrap();
        let child = heap.environment(Some(parent), 0).unwrap();
        assert_ne!(child, parent);
        assert_eq!(heap.available(), 0);
        assert_eq!(
            matches!(heap.lookup(child), Some(Payload::ScopeHeader(_))),
            !cfg!(feature = "disable-scope-header")
        );
        heap.collect(&[child]).unwrap();
        assert_eq!(heap.used(), 2 * charge);
        assert_eq!(heap.scope(child).unwrap()[0].edge(), Some(parent));
        assert_eq!(heap.open_variables(child), Err(StorageError::Kind));
        heap.collect(&[]).unwrap();
        assert_eq!(heap.used(), 0);
        assert_eq!(
            heap.environment(Some(child), 0),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn body_scope_preserves_the_variable_table_without_local_cells() {
        let mut heap = Heap::new(8192);
        let parent = heap.environment(None, 1).unwrap();
        let params = heap.environment(Some(parent), 0).unwrap();
        let body = heap.body_environment(params).unwrap();
        let vars = heap.variable_table(body).unwrap().unwrap();
        heap.collect(&[body]).unwrap();
        assert!(heap.lookup(vars).is_some());
        assert!(heap.lookup(params).is_none());
        assert!(heap.set_cell(body, 1, 0, Value::Number(42.), true).unwrap());
        assert_eq!(heap.cell(parent, 0, 0).unwrap(), Some(Value::Number(42.)));
    }

    #[test]
    fn empty_scope_reuse_requires_the_identical_live_parent() {
        let mut heap = Heap::new(8192);
        let parent = heap.environment(None, 1).unwrap();
        let other = heap.environment(None, 1).unwrap();
        let h = heap.environment(Some(parent), 0).unwrap();
        let bytes = heap.used();
        let same = heap.call_environment(Some(h), Some(parent), 0).unwrap();
        if cfg!(feature = "disable-scope-reuse") {
            assert_ne!(same, h);
            assert!(heap.used() > bytes);
        } else {
            assert_eq!(same, h);
            assert_eq!(heap.used(), bytes);
        }
        let distinct = heap.call_environment(Some(h), Some(other), 0).unwrap();
        assert_ne!(h, distinct);
        let locals = heap.call_environment(Some(h), Some(parent), 1).unwrap();
        assert_ne!(locals, h);
        assert_ne!(
            locals,
            heap.call_environment(Some(locals), Some(parent), 0)
                .unwrap()
        );
        assert!(heap.set_cell(same, 1, 0, Value::Number(42.), true).unwrap());
        assert_eq!(heap.cell(distinct, 1, 0).unwrap(), None);
        heap.collect(&[same]).unwrap();
        if cfg!(feature = "disable-scope-reuse") {
            assert_eq!(heap.cell(h, 1, 0), Err(StorageError::InvalidHandle));
        }
        let h = same;
        assert_eq!(heap.cell(h, 1, 0).unwrap(), Some(Value::Number(42.)));
        assert_eq!(
            heap.call_environment(Some(h), Some(other), 0),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(
            heap.call_environment(Some(distinct), Some(parent), 0),
            Err(StorageError::InvalidHandle)
        );
    }

    #[test]
    fn weak_children_stay_with_their_heap() {
        let mut left = Heap::new(8192);
        let mut right = Heap::new(8192);
        let a = left.environment(None, 1).unwrap();
        let b = right.environment(None, 1).unwrap();
        let child = left.call_environment(None, Some(a), 0).unwrap();
        let other = right.call_environment(None, Some(b), 0).unwrap();
        assert_eq!(
            (child.index, child.generation),
            (other.index, other.generation)
        );
        assert_ne!(child, other);
        assert_eq!(
            left.call_environment(None, Some(b), 0),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(
            right.call_environment(None, Some(a), 0),
            Err(StorageError::InvalidHandle)
        );
        let next = left.call_environment(None, Some(a), 0).unwrap();
        assert_eq!(next == child, !cfg!(feature = "disable-scope-reuse"));
    }

    #[test]
    fn empty_children_are_weak_and_generation_checked() {
        let mut heap = Heap::new(8192);
        let parent = heap.environment(None, 1).unwrap();
        let sibling = heap.environment(None, 2).unwrap();
        let before = heap.used();
        let first = heap
            .call_environment(Some(sibling), Some(parent), 0)
            .unwrap();
        let after = heap.used();
        for _ in 0..128 {
            let next = heap.call_environment(None, Some(parent), 0).unwrap();
            if cfg!(feature = "disable-scope-reuse") {
                assert_ne!(next, first);
                heap.collect(&[parent, sibling, first]).unwrap();
            } else {
                assert_eq!(next, first);
            }
        }
        assert_eq!(heap.used(), after);
        heap.collect(&[parent, sibling]).unwrap();
        assert_eq!(heap.used(), before);
        assert_eq!(heap.cell(first, 1, 0), Err(StorageError::InvalidHandle));
        let occupant = heap.environment(Some(sibling), 1).unwrap();
        assert_eq!(occupant.index, first.index);
        assert_eq!(
            heap.cached_call_environment(Some(sibling), parent),
            Ok(None)
        );
        let second = heap
            .call_environment(Some(sibling), Some(parent), 0)
            .unwrap();
        assert_eq!(
            heap.cached_call_environment(Some(sibling), parent),
            Ok((!cfg!(feature = "disable-scope-reuse")).then_some(second))
        );
        assert_ne!(second, first);
        assert_ne!(second, occupant);
        assert!(
            heap.set_cell(second, 1, 0, Value::Number(42.), true)
                .unwrap()
        );
        assert_eq!(heap.cell(parent, 0, 0).unwrap(), Some(Value::Number(42.)));
        assert_eq!(heap.cell(sibling, 0, 0).unwrap(), None);
        heap.collect(&[]).unwrap();
        assert_eq!(heap.used(), 0);
    }

    #[test]
    fn empty_children_follow_renewal_and_preserve_independent_locals() {
        let mut heap = Heap::new(8192);
        let outer = heap.environment(None, 1).unwrap();
        let old = heap.call_environment(None, Some(outer), 0).unwrap();
        let renewed = heap.renew_cells(outer, 0, 0, false).unwrap();
        assert_eq!(heap.cached_call_environment(None, renewed), Ok(None));
        let new = heap.call_environment(Some(old), Some(renewed), 0).unwrap();
        assert_ne!(old, new);
        assert!(heap.set_cell(new, 1, 0, Value::Number(42.), true).unwrap());
        assert_eq!(heap.cell(old, 1, 0).unwrap(), None);
        let a = heap.call_environment(Some(old), Some(outer), 1).unwrap();
        let b = heap.call_environment(Some(new), Some(outer), 1).unwrap();
        assert_ne!(a, b);
        assert!(heap.set_cell(a, 0, 0, Value::Number(41.), true).unwrap());
        assert_eq!(heap.cell(b, 0, 0).unwrap(), None);
        heap.collect(&[new]).unwrap();
        let next = heap.call_environment(None, Some(renewed), 0).unwrap();
        assert_eq!(next == new, !cfg!(feature = "disable-scope-reuse"));
        assert_eq!(heap.cell(new, 1, 0).unwrap(), Some(Value::Number(42.)));
    }

    #[test]
    fn renewal_preserves_external_aliases_and_releases_old_values() {
        let mut heap = Heap::new(8192);
        let outer = heap.environment(None, 1).unwrap();
        let first = heap.environment(Some(outer), 3).unwrap();
        let text = heap.insert(alloc::vec![65]).unwrap();
        let dynamic = Value::String(PayloadKey::Dynamic(text));
        assert!(heap.set_cell(first, 0, 0, Value::Number(1.), true).unwrap());
        assert!(heap.set_cell(first, 0, 1, dynamic, true).unwrap());
        let second = heap.renew_cells(first, 1, 1, true).unwrap();
        assert_eq!(heap.cell(second, 0, 1).unwrap(), Some(dynamic));
        assert!(
            heap.set_cell(second, 0, 1, Value::Number(42.), false)
                .unwrap()
        );
        assert!(
            heap.set_cell(second, 0, 0, Value::Number(2.), false)
                .unwrap()
        );
        assert!(heap.set_cell(second, 0, 2, Value::Null, true).unwrap());
        assert!(heap.set_cell(first, 1, 0, Value::Undefined, true).unwrap());
        assert_eq!(heap.cell(first, 0, 1).unwrap(), Some(dynamic));
        assert_eq!(heap.cell(first, 0, 0).unwrap(), Some(Value::Number(2.)));
        assert_eq!(heap.cell(first, 0, 2).unwrap(), Some(Value::Null));
        assert_eq!(heap.cell(second, 1, 0).unwrap(), Some(Value::Undefined));
        heap.collect(&[second]).unwrap();
        assert!(heap.check(text).is_err());
        let third = heap.renew_cells(second, 0, 0, false).unwrap();
        assert_eq!(heap.cell(third, 0, 0).unwrap(), None);
        assert_eq!(heap.cell(second, 0, 0).unwrap(), Some(Value::Number(2.)));
        assert!(heap.set_cell(third, 0, 1, Value::Undefined, false).unwrap());
        assert_eq!(heap.cell(second, 0, 1).unwrap(), Some(Value::Undefined));
        assert_eq!(heap.collect(&[]).unwrap().live_entries, 0);
    }
    #[test]
    fn import_edges_are_read_only_and_trace_the_current_value() {
        let mut heap = Heap::new(16384);
        let src = heap.environment(None, 1).unwrap();
        let dst = heap.environment(None, 1).unwrap();
        let next = heap.environment(None, 1).unwrap();
        heap.alias_import(dst, 0, src, 0).unwrap();
        assert_eq!(heap.cell(dst, 0, 0).unwrap(), None);
        assert!(!heap.set_cell(dst, 0, 0, Value::Null, true).unwrap());
        assert!(heap.set_cell(src, 0, 0, Value::Null, true).unwrap());
        heap.alias_import(next, 0, dst, 0).unwrap();
        assert!(!heap.set_cell(next, 0, 0, Value::Undefined, false).unwrap());
        assert_eq!(heap.cell(src, 0, 0).unwrap(), Some(Value::Null));
        let obj = heap.object().unwrap();
        assert!(heap.set_cell(src, 0, 0, Value::Object(obj), false).unwrap());
        heap.collect(&[next]).unwrap();
        assert_eq!(heap.cell(next, 0, 0).unwrap(), Some(Value::Object(obj)));
        heap.check(obj).unwrap();
        heap.collect(&[]).unwrap();
        assert!(heap.check(obj).is_err());
    }
    #[test]
    fn failed_renewal_preserves_every_binding() {
        for reservations in 0..=4 {
            let mut h = Heap::new(4096);
            let a = h.environment(None, 3).unwrap();
            let obj = h.object().unwrap();
            assert!(h.set_cell(a, 0, 0, Value::Object(obj), true).unwrap());
            assert!(h.renew_cells(a, 2, 1, false).is_err());
            assert!(h.renew_cells(a, 2, 3, false).is_err());
            h.fail_at = Some(reservations);
            let result = h.renew_cells(a, 1, 1, false);
            h.fail_at = None;
            if result.is_err() {
                assert_eq!(result, Err(StorageError::Allocation))
            }
            h.collect(&[a]).unwrap();
            assert_eq!(h.cell(a, 0, 0).unwrap(), Some(Value::Object(obj)));
            let b = h.renew_cells(a, 1, 1, true).unwrap();
            h.collect(&[b]).unwrap();
            assert_eq!(h.cell(b, 0, 0).unwrap(), Some(Value::Object(obj)));
            h.check(obj).unwrap();
            assert_eq!(h.cell(b, 0, 2).unwrap(), None);
        }
    }
    #[test]
    fn escaped_cells_are_shared_and_cycles_collect() {
        let mut heap = Heap::new(4096);
        let parent = heap.environment(None, 2).unwrap();
        let child = heap.environment(Some(parent), 0).unwrap();
        let function = heap
            .closure(Callable {
                index: 1,
                environment: Some(child),
            })
            .unwrap();
        assert!(!heap.set_cell(child, 1, 0, Value::Undefined, false).unwrap());
        assert!(
            heap.set_cell(parent, 0, 0, Value::Object(function), true)
                .unwrap()
        );
        let text = heap.insert(alloc::vec![65, 66]).unwrap();
        assert!(
            heap.set_cell(parent, 0, 1, Value::String(PayloadKey::Dynamic(text)), true)
                .unwrap()
        );
        assert_eq!(heap.collect(&[function]).unwrap().live_entries, 4);
        assert_eq!(
            heap.cell(child, 1, 0).unwrap(),
            Some(Value::Object(function))
        );
        assert!(heap.set_cell(child, 1, 1, Value::Undefined, false).unwrap());
        assert_eq!(heap.collect(&[child]).unwrap().live_entries, 3);
        assert_eq!(heap.cell(parent, 0, 1).unwrap(), Some(Value::Undefined));
        assert_eq!(heap.collect(&[]).unwrap().live_entries, 0);
        assert_eq!(heap.cell(child, 1, 0), Err(StorageError::InvalidHandle));
    }
}
