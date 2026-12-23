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

// The inline spelling fits beside the discriminant in a Vec-sized slot.
// Keep quota accounting identical for both forms, including proxy keys.
const INLINE: usize = if usize::BITS >= 64 { 7 } else { 3 };

enum Spelling {
    Index(u32),
    Inline([u16; INLINE], u8),
    Owned(Vec<u16>),
}

impl Spelling {
    fn snapshot(name: &[u16]) -> Result<Self, StorageError> {
        if name.len() <= INLINE {
            let mut units = [0; INLINE];
            units[..name.len()].copy_from_slice(name);
            return Ok(Self::Inline(units, name.len() as u8));
        }
        let mut units = Vec::new();
        units.try_reserve_exact(name.len())?;
        units.extend_from_slice(name);
        Ok(Self::Owned(units))
    }
    fn name(&self) -> FieldName<'_> {
        match self {
            Self::Index(i) => FieldName::index(*i),
            Self::Inline(units, len) => FieldName::borrowed(&units[..usize::from(*len)]),
            Self::Owned(units) => FieldName::borrowed(units),
        }
    }
    fn matches(&self, name: &[u16]) -> bool {
        match self {
            Self::Index(i) => {
                matches!(name.first(), Some(48..=57)) && ruvex_object::array_index(name) == Some(*i)
            }
            Self::Inline(units, len) => &units[..usize::from(*len)] == name,
            Self::Owned(units) => units == name,
        }
    }
}

struct Name {
    spelling: Spelling,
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
        head.set_parent(object, Prototype::Null)?;
        Ok(object)
    }

    fn enumeration_mut(&mut self, index: usize) -> &mut Enumeration {
        let Some(Payload::Enumeration(rows)) = self.entries[index].payload.as_mut() else {
            unreachable!("validated cursor state");
        };
        &mut rows[0]
    }

    pub fn enumerating_global(&self, object: Handle) -> Result<bool, StorageError> {
        let Identity::Enumeration(data) = self.header(object)?.identity else {
            return Err(StorageError::Kind);
        };
        let Some(Payload::Enumeration(rows)) = &self.entries[self.check(data)?].payload else {
            return Err(StorageError::Kind);
        };
        match rows[0].owner {
            Some(h) => Ok(self.header(h)?.has(Header::REALM_GLOBAL)),
            None => Ok(false),
        }
    }

    fn proxy_cursor(&self, object: Handle) -> Result<usize, StorageError> {
        let Identity::Enumeration(data) = self.header(object)?.identity else {
            return Err(StorageError::Kind);
        };
        let index = self.check(data)?;
        let Some(Payload::Enumeration(rows)) = &self.entries[index].payload else {
            return Err(StorageError::Kind);
        };
        if !self.is_proxy(rows[0].owner.ok_or(StorageError::Kind)?)?
            && !self.enumerating_global(object)?
        {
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
            spelling: Spelling::Owned(units),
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
        self.advance_cursor(object, false)
    }

    /// The runtime can supply virtual global keys using the same resumable
    /// snapshot and live descriptor protocol as proxy objects.
    pub fn advance_with_globals(
        &mut self,
        object: Handle,
    ) -> Result<EnumerationStep, StorageError> {
        self.advance_cursor(object, true)
    }

    fn advance_cursor(
        &mut self,
        object: Handle,
        globals: bool,
    ) -> Result<EnumerationStep, StorageError> {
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
        let proxy =
            self.is_proxy(owner)? || (globals && self.header(owner)?.has(Header::REALM_GLOBAL));
        if state.scanning {
            if proxy {
                return Ok(EnumerationStep::ProxyNames(owner));
            }
            let at = state.names.len() - state.level;
            let head = self.header(owner)?;
            let numeric =
                if head.fields.length().is_some() && matches!(head.identity, Identity::Ordinary) {
                    head.fields.index_at(at)
                } else {
                    None
                };
            let (units, extra) = if let Some(i) = numeric {
                let bytes = (i.checked_ilog10().unwrap_or(0) as usize + 1) * size_of::<u16>();
                let extra = size_of::<Name>() + bytes;
                if extra > self.available() {
                    return Err(StorageError::Limit);
                }
                (Spelling::Index(i), extra)
            } else {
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
                (Spelling::snapshot(&name)?, extra)
            };
            self.reservation()?;
            let cursor = self.enumeration_mut(index);
            cursor.names.try_reserve(1)?;
            cursor.names.push(Name {
                spelling: units,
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

        let spelling = name.spelling.name();
        let key = &*spelling;
        // Resuming a search must not rescan an arbitrarily large prefix.
        let end = state.probe.saturating_add(16).min(state.level);
        if state.names[state.probe..end]
            .iter()
            .any(|p| p.visited && p.spelling.matches(key))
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
            let text = self.copied_text(key)?;
            return Ok(EnumerationStep::ProxyField(
                owner,
                PayloadKey::Dynamic(text.publish(self)?),
            ));
        }
        let current = match name.spelling {
            Spelling::Index(i) => self
                .header(owner)?
                .fields
                .indexed(i)
                .map(|v| self.resolve(*v))
                .transpose()?,
            _ => self.member(owner, key)?,
        };
        let Some(desc) = current else {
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
        } else if key.is_empty() {
            Key(PayloadKey::Empty)
        } else {
            let text = self.copied_text(key)?;
            Key(PayloadKey::Dynamic(text.publish(self)?))
        };
        // Commit only after a result can be published. Allocation pressure
        // can then retry without skipping an enumerable name.
        self.enumeration_mut(index).advance(true);
        Ok(step)
    }
}
