//! A for-in cursor snapshots one prototype level at a time. Names remain
//! private, even if an image passes the cursor object to an ordinary operation.
use super::*;

#[cfg(test)]
mod tests;

/// Pending pays for one snapshot entry, a bounded duplicate search, a skipped
/// key or a prototype transition. Only Key starts another loop body.
#[derive(Debug, PartialEq, Eq)]
pub enum EnumerationStep {
    Pending,
    Key(PayloadKey),
    ProxyNames(Handle),
    ProxyParent(Handle),
    ProxyField(Handle, PayloadKey),
    Done,
}

struct Name {
    units: Vec<u16>,
    visited: bool,
}

pub(crate) struct Enumeration {
    pub(crate) owner: Option<Handle>,
    names: Vec<Name>,
    bytes: usize,
    // Entries before level belong to earlier objects. Within a level
    // own keys are unique, so they never need pairwise comparison.
    level: usize,
    position: usize,
    probe: usize,
    scanning: bool,
    pub(crate) global: Option<Handle>,
}

impl Enumeration {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    fn advance(&mut self, visited: bool) {
        self.names[self.position].visited = visited;
        self.position += 1;
        self.probe = 0;
    }
}

impl Heap {
    /// The caller boxes a primitive first. Null and undefined require no
    /// cursor. The private state is reachable only from this specific object.
    pub fn start_enumeration(&mut self, owner: Handle) -> Result<Handle, StorageError> {
        self.new_cursor(owner, None)
    }

    /// A Script dictionary mixes declarative and object-backed bindings.
    /// Only its enumerable entries represent global object properties.
    pub fn enumerate_script_names(
        &mut self,
        names: Handle,
        global: Handle,
    ) -> Result<Handle, StorageError> {
        self.header(global)?;
        self.new_cursor(names, Some(global))
    }

    fn new_cursor(
        &mut self,
        owner: Handle,
        global: Option<Handle>,
    ) -> Result<Handle, StorageError> {
        self.header(owner)?;
        self.reservation()?;
        let mut state = Vec::new();
        state.try_reserve_exact(1)?;
        state.push(Enumeration {
            owner: Some(owner),
            names: Vec::new(),
            bytes: size_of::<Enumeration>(),
            level: 0,
            position: 0,
            probe: 0,
            scanning: true,
            global,
        });
        let data = self.publish(Payload::Enumeration(state), false)?;
        let object = match self.object() {
            Ok(object) => object,
            Err(e) => {
                self.reclaim(data.index as usize);
                return Err(e);
            }
        };
        let head = self.header_mut(object)?;
        head.identity = Identity::Enumeration(data);
        head.parent = Prototype::Null;
        Ok(object)
    }

    fn enumeration_mut(&mut self, index: usize) -> &mut Enumeration {
        let Some(Payload::Enumeration(rows)) = self.entries[index].payload.as_mut() else {
            unreachable!("validated cursor state");
        };
        &mut rows[0]
    }

    fn proxy_cursor(&self, object: Handle) -> Result<usize, StorageError> {
        let Identity::Enumeration(data) = self.header(object)?.identity else {
            return Err(StorageError::Kind);
        };
        let index = self.check(data)?;
        let Some(Payload::Enumeration(rows)) = &self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        if !self.is_proxy(rows[0].owner.ok_or(StorageError::Kind)?)? {
            return Err(StorageError::Kind);
        }
        Ok(index)
    }

    pub fn enumerate_proxy_name(
        &mut self,
        object: Handle,
        name: Option<Vec<u16>>,
    ) -> Result<(), StorageError> {
        let index = self.proxy_cursor(object)?;
        if !self.enumeration_mut(index).scanning {
            return Err(StorageError::Kind);
        }
        let Some(units) = name else {
            self.enumeration_mut(index).scanning = false;
            return Ok(());
        };
        let bytes = size_of::<Name>()
            .checked_add(size_of_val(&*units))
            .ok_or(StorageError::Limit)?;
        self.preflight(bytes)?;
        self.reservation()?;
        let c = self.enumeration_mut(index);
        c.names.try_reserve(1)?;
        c.names.push(Name {
            units,
            visited: false,
        });
        c.bytes += bytes;
        self.charge(bytes);
        Ok(())
    }
    pub fn enumerate_proxy_field(
        &mut self,
        object: Handle,
        present: bool,
    ) -> Result<(), StorageError> {
        let index = self.proxy_cursor(object)?;
        let c = self.enumeration_mut(index);
        if c.scanning || c.position >= c.names.len() {
            return Err(StorageError::Kind);
        }
        c.advance(present);
        Ok(())
    }
    pub fn enumerate_proxy_parent(
        &mut self,
        object: Handle,
        next: Option<Handle>,
    ) -> Result<(), StorageError> {
        let index = self.proxy_cursor(object)?;
        if let Some(h) = next {
            self.header(h)?;
        }
        let c = self.enumeration_mut(index);
        if c.scanning || c.position != c.names.len() {
            return Err(StorageError::Kind);
        }
        c.owner = next;
        c.scanning = true;
        c.level = c.position;
        if next.is_none() {
            c.names = Vec::new();
            let released = c.bytes - size_of::<Enumeration>();
            c.bytes = size_of::<Enumeration>();
            self.stats.live_bytes -= released;
        }
        Ok(())
    }

    pub fn advance_enumeration(&mut self, object: Handle) -> Result<EnumerationStep, StorageError> {
        use EnumerationStep::{Done, Key, Pending};
        let Identity::Enumeration(data) = self.header(object)?.identity else {
            return Err(StorageError::Kind);
        };
        let index = self.check(data)?;
        let Some(Payload::Enumeration(rows)) = &self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        let state = &rows[0];
        let Some(owner) = state.owner else {
            return Ok(Done);
        };
        let proxy = self.is_proxy(owner)?;
        if state.scanning {
            if proxy {
                return Ok(EnumerationStep::ProxyNames(owner));
            }
            let at = state.names.len() - state.level;
            let Some((name, _)) = self.field(owner, at)? else {
                self.enumeration_mut(index).scanning = false;
                return Ok(Pending);
            };
            let extra = size_of::<Name>()
                .checked_add(size_of_val(&*name))
                .ok_or(StorageError::Limit)?;
            if extra > self.available() {
                return Err(StorageError::Limit);
            }
            let mut units = Vec::new();
            units.try_reserve_exact(name.len())?;
            units.extend_from_slice(&name);
            self.reservation()?;
            let cursor = self.enumeration_mut(index);
            cursor.names.try_reserve(1)?;
            cursor.names.push(Name {
                units,
                visited: false,
            });
            cursor.bytes += extra;
            self.charge(extra);
            return Ok(Pending);
        }
        let Some(name) = state.names.get(state.position) else {
            if proxy {
                return Ok(EnumerationStep::ProxyParent(owner));
            }
            let parent = if let Some(global) = state.global {
                Prototype::Link(global)
            } else {
                self.prototype(owner)?
            };
            let cursor = self.enumeration_mut(index);
            cursor.global = None;
            if let Prototype::Link(next) = parent {
                cursor.owner = Some(next);
                cursor.level = cursor.position;
                cursor.scanning = true;
                return Ok(Pending);
            }
            // A still-live exhausted cursor need not retain any key or receiver.
            cursor.owner = None;
            cursor.names = Vec::new();
            let released = cursor.bytes - size_of::<Enumeration>();
            cursor.bytes = size_of::<Enumeration>();
            self.stats.live_bytes -= released;
            return Ok(Done);
        };

        // Resuming a search must not rescan an arbitrarily large prefix.
        let end = state.probe.saturating_add(16).min(state.level);
        if state.names[state.probe..end]
            .iter()
            .any(|p| p.visited && p.units == name.units)
        {
            self.enumeration_mut(index).advance(false);
            return Ok(Pending);
        }
        if end < state.level {
            self.enumeration_mut(index).probe = end;
            return Ok(Pending);
        }
        // Re-read the descriptor after the previous body. A deleted own key
        // leaves the prototype visible. A non-enumerable one shadows it.
        if proxy {
            let mut text = self.buffer(name.units.len())?;
            text.extend_from_slice(&name.units);
            return Ok(EnumerationStep::ProxyField(
                owner,
                PayloadKey::Dynamic(self.insert(text)?),
            ));
        }
        let Some(desc) = self.member(owner, &name.units)? else {
            self.enumeration_mut(index).advance(false);
            return Ok(Pending);
        };
        if state.global.is_some() && !desc.attributes.enumerable {
            // Lexical names do not hide inherited properties.
            self.enumeration_mut(index).advance(false);
            return Ok(Pending);
        }
        let step = if !desc.attributes.enumerable {
            Pending
        } else if name.units.is_empty() {
            Key(PayloadKey::Empty)
        } else {
            let mut text = self.buffer(name.units.len())?;
            text.extend_from_slice(&name.units);
            Key(PayloadKey::Dynamic(self.insert(text)?))
        };
        // Commit only after a result can be published. Allocation pressure
        // can then retry without skipping an enumerable name.
        self.enumeration_mut(index).advance(true);
        Ok(step)
    }
}
