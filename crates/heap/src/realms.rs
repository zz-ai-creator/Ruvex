//! Realm-local roots in a single agent heap. The primary realm requires no
//! auxiliary allocation. Each extra realm retains one budgeted record.
use crate::{Handle, Heap, Realm, RegExpStatics, StorageError};

#[derive(Default)]
pub(super) struct RealmState {
    pub realm: Option<Realm>,
    pub scalar: [Option<Handle>; 4],
    pub symbols: Option<Handle>,
    pub regexp: RegExpStatics,
    pub parked: [Option<Handle>; 2],
    random_calls: u64,
}

impl Heap {
    /// Agent-wide intrinsic identities are rooted in the initial realm.
    pub fn primary_realm(&self) -> Option<Realm> {
        self.realm_at(0)
    }

    // Slot n-1 contains realm n except while n is active, when it
    // contains the primary realm. Always switch through the primary.
    fn exchange(&mut self, id: u16) {
        use core::mem::swap;
        let other = &mut self.suspended[usize::from(id) - 1];
        swap(&mut other.realm, &mut self.realm);
        swap(&mut other.parked, &mut self.parked);
        swap(&mut other.scalar, &mut self.scalar_prototypes);
        swap(&mut other.symbols, &mut self.symbol_constructor);
        swap(&mut other.regexp, &mut self.regexp_statics);
        swap(&mut other.random_calls, &mut self.random_calls);
    }

    pub(super) fn select(&mut self, id: u16) {
        if self.current_realm == id {
            return;
        }
        if self.current_realm != 0 {
            self.exchange(self.current_realm);
        }
        if id != 0 {
            self.exchange(id);
        }
        self.current_realm = id;
    }

    pub(super) fn realm_at(&self, id: u16) -> Option<Realm> {
        self.realm_ref_at(id).copied()
    }

    pub(super) fn realm_ref_at(&self, id: u16) -> Option<&Realm> {
        if id == self.current_realm {
            return self.realm.as_ref();
        }
        let slot = if id == 0 { self.current_realm } else { id };
        self.suspended[usize::from(slot) - 1].realm.as_ref()
    }

    pub fn parked_names(&self) -> Option<Handle> {
        self.parked[1]
    }

    /// Locate a suspended script table without activating its realm.
    pub fn parked_names_of(&self, global: Handle) -> Result<Option<Handle>, StorageError> {
        let id = self.creation_realm(global)?;
        if id == self.current_realm {
            return Ok(self.parked_names());
        }
        let slot = if id == 0 { self.current_realm } else { id };
        Ok(self.suspended[usize::from(slot) - 1].parked[1])
    }

    /// Publish a child environment only after its namespace is complete.
    pub fn park_script(
        &mut self,
        global: Option<Handle>,
        names: Handle,
    ) -> Result<(), StorageError> {
        if self.current_realm == 0
            || self.creation_realm(names)? != self.current_realm
            || global.is_some_and(|h| self.creation_realm(h) != Ok(self.current_realm))
            || self.parked != [None; 2]
        {
            return Err(StorageError::Kind);
        }
        self.parked = [global, Some(names)];
        Ok(())
    }

    /// Swap the task's active global and lexical table with the target
    /// realm's saved pair. None identifies the original realm.
    pub fn activate_script(
        &mut self,
        target: Option<Handle>,
        global: &mut Option<Handle>,
        names: &mut Option<Handle>,
    ) -> Result<Option<Handle>, StorageError> {
        let id = match target {
            Some(h) => self.creation_realm(h)?,
            None => 0,
        };
        let realm = self.realm_at(id).ok_or(StorageError::Kind)?;
        if id != self.current_realm {
            self.parked = [*global, *names];
            self.select(id);
            [*global, *names] = core::mem::take(&mut self.parked);
        }
        Ok((id != 0).then_some(realm.bindings))
    }

    /// Shared registry for agent-wide identities such as well-known symbols.
    pub fn agent_registry(&self) -> Option<Handle> {
        self.realm_at(0).map(|r| r.registry)
    }

    /// Install an additional realm and restore the previous selection.
    /// Only installed realms are selectable. Allocation failures retain
    /// their charged slot so a leaked handle can never alias another realm.
    pub fn create_realm(
        &mut self,
        install: fn(&mut Self) -> Result<(), StorageError>,
    ) -> Result<Realm, StorageError> {
        self.realm.ok_or(StorageError::Kind)?;
        let id = u16::try_from(self.suspended.len() + 1).map_err(|_| StorageError::Limit)?;
        self.preflight(size_of::<RealmState>())?;
        self.reservation()?;
        self.suspended
            .try_reserve_exact(1)
            .map_err(|_| StorageError::Allocation)?;
        self.suspended.push(RealmState::default());
        self.charge(size_of::<RealmState>());
        let previous = self.current_realm;
        self.select(id);
        let result = install(self).and_then(|_| self.realm.ok_or(StorageError::Kind));
        self.select(previous);
        result
    }

    /// Compare binding identities without copying either intrinsic table.
    /// A missing table retains the same semantics as the optional realm APIs.
    pub fn shares_current_bindings(&self, object: Handle) -> Result<bool, StorageError> {
        let owner = self.realm_ref_at(self.creation_realm(object)?);
        Ok(owner.map(|r| r.bindings) == self.realm.as_ref().map(|r| r.bindings))
    }

    /// Check the allocation realm without copying either intrinsic table.
    /// This does not unwrap proxies or bound functions.
    pub fn created_in_current_realm(&self, object: Handle) -> Result<bool, StorageError> {
        Ok(self.creation_realm(object)? == self.current_realm)
    }

    /// Enter the realm that allocated an object. Returning the old
    /// bindings handle lets a caller restore the selection after a call.
    pub fn enter_realm_of(&mut self, object: Handle) -> Result<Handle, StorageError> {
        let previous = self.realm.ok_or(StorageError::Kind)?.bindings;
        let id = self.creation_realm(object)?;
        self.realm_at(id).ok_or(StorageError::Kind)?;
        self.select(id);
        Ok(previous)
    }
}
