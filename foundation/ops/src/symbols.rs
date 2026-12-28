//! Each Values owner is one symbol namespace. Its registry holds strong
//! roots in lexicographic UTF-16 order. Fresh symbols share the same bounded
//! identity heap, but never enter the registry, even for equal descriptions.
//! All description storage is charged to the existing text store.
use super::Values;
use core::cmp::Ordering;
use ruvex_collection::Context;
use ruvex_identity::{Domain, Error, Local};
use ruvex_memory::Reserve;
use ruvex_object::{Key, Root};
use ruvex_sequence::{BoundedVec, Contiguous};
use ruvex_text::View;
use ruvex_value::{Layout, Scalar};

enum Source<'a, 'd> {
    Stored(Local<'d>),
    Borrowed(View<'a>),
}

pub(super) struct Entry<'d> {
    description: Option<Local<'d>>,
    registered: bool,
    marked: bool,
}

fn object_root(root: Root<'_>) -> Scalar<'_> {
    match root {
        Root::Key(key) => key.as_scalar(),
        Root::Value(value) => value,
    }
}

impl<'d, L: Layout<'d>> Values<'d, L> {
    /// Create a distinct symbol. None denotes an absent description, which
    /// is observable separately from the empty string.
    ///
    /// ```compile_fail
    /// use ruvex_ops::Values;
    /// use ruvex_identity::Local;
    /// use ruvex_value::Wide;
    /// fn foreign<'a, 'b>(values: &mut Values<'a, Wide>, key: Local<'b>) {
    ///     values.fresh_symbol(Some(key)).unwrap();
    /// }
    /// ```
    pub fn fresh_symbol(&mut self, description: Option<Local<'d>>) -> Result<Scalar<'d>, Error> {
        if let Some(key) = description {
            self.text.length(key)?;
        }
        self.symbols
            .insert(Entry {
                description,
                registered: false,
                marked: false,
            })
            .map(Scalar::Symbol)
    }

    fn symbol_entry(&self, symbol: Scalar<'d>) -> Result<&Entry<'d>, Error> {
        let Scalar::Symbol(id) = symbol else {
            return Err(Error::Invalid);
        };
        let entry = self.symbols.get(id).ok_or(Error::Invalid)?;
        if let Some(description) = entry.description {
            self.text.length(description)?;
        }
        Ok(entry)
    }

    /// Return the original description without coercing or allocating.
    pub fn symbol_description(&self, symbol: Scalar<'d>) -> Result<Option<Local<'d>>, Error> {
        Ok(self.symbol_entry(symbol)?.description)
    }

    /// Symbol.keyFor. Unregistered symbols have no registry key.
    pub fn symbol_key_for(&self, symbol: Scalar<'d>) -> Result<Option<Local<'d>>, Error> {
        let entry = self.symbol_entry(symbol)?;
        Ok(if entry.registered {
            entry.description
        } else {
            None
        })
    }

    /// Symbol.for. Compare complete code units, including isolated surrogates.
    /// A registry hit works at capacity and does not intern or flatten either
    /// input. The first registered text identity remains the stored key.
    pub fn symbol_for(&mut self, key: Local<'d>) -> Result<Scalar<'d>, Error> {
        self.register(Source::Stored(key))
    }

    /// Register a borrowed key with a single search. A hit allocates no text.
    /// A miss stores an independent copy in this owner's text budget.
    pub fn symbol_for_view(&mut self, key: View<'_>) -> Result<Scalar<'d>, Error> {
        self.register(Source::Borrowed(key))
    }

    fn register(&mut self, source: Source<'_, 'd>) -> Result<Scalar<'d>, Error> {
        let input = match source {
            Source::Stored(key) => self
                .text
                .view(key)?
                .map_or(Source::Stored(key), Source::Borrowed),
            Source::Borrowed(view) => Source::Borrowed(view),
        };
        let mut low = 0;
        let mut high = self.registry.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let id = self.registry[mid];
            let known = self
                .symbols
                .get(id)
                .and_then(|s| s.description)
                .ok_or(Error::Invalid)?;
            let cmp = match input {
                Source::Borrowed(view) => match self.text.view(known)? {
                    Some(a) => a.cmp(&view),
                    None => self
                        .text
                        .chunks(known)?
                        .flat_map(View::units)
                        .cmp(view.units()),
                },
                Source::Stored(key) => self.text.compare(known, key)?,
            };
            match cmp {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => return Ok(Scalar::Symbol(id)),
            }
        }
        if !self.symbols.can_insert() {
            return Err(Error::Limit);
        }
        let n = self.registry.len();
        if n == self.registry.capacity() {
            let target = ruvex_memory::next_capacity(n, 1, self.symbols.limit());
            self.registry.reserve_additional(target - n)?;
        }
        // The sorted position is reserved before publishing either identity.
        let mut publish = |key| {
            self.symbols.insert(Entry {
                description: Some(key),
                registered: true,
                marked: false,
            })
        };
        let id = match source {
            Source::Stored(key) => publish(key)?,
            Source::Borrowed(view) => self.text.insert_with(view, publish)?,
        };
        self.registry.insert_reserved(low, id);
        Ok(Scalar::Symbol(id))
    }

    /// Raw strong roots in UTF-16 key order. After a low-level sweep,
    /// validate the description before dereferencing each symbol.
    pub fn registered_symbols(&self) -> impl ExactSizeIterator<Item = Scalar<'d>> + '_ {
        self.registry.iter().copied().map(Scalar::Symbol)
    }

    /// Restore retired fresh-symbol slots when the namespace has no
    /// remaining identities. Registered symbols prevent this reset.
    pub fn reclaim_symbols(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        let count = self.symbols.retired();
        if count != 0 {
            self.symbols.rekey_empty(domain)?;
        }
        Ok(count)
    }

    /// A checked write for a non-index name. Only canonical atoms and
    /// symbols in this namespace can become persistent layout edges.
    /// The caller routes array indexes through the indexed storage layer.
    pub fn set_field(
        &mut self,
        object: Local<'d>,
        key: Key<'d>,
        value: Scalar<'d>,
    ) -> Result<(), Error> {
        if key.is_symbol() {
            self.validate(key.as_scalar())?;
        } else if !self.text.is_atom(key.handle())? {
            return Err(Error::Invalid);
        }
        self.validate(value)?;
        self.objects.set(object, key, value)
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Visit the text edges of every live symbol. Include these edges when
    /// calling the low-level text collector directly, or use [`Self::collect_text`].
    pub fn visit_symbol_roots(&self, mut visit: impl FnMut(Local<'d>)) -> Result<usize, Error> {
        let mut count = 0;
        for (_, symbol) in self.symbols.iter() {
            if let Some(key) = symbol.description {
                self.text.length(key)?;
                visit(key);
                count += 1;
            }
        }
        Ok(count)
    }

    /// Release unreachable fresh symbols. The registry and all object
    /// layouts are implicit roots. The caller supplies remaining roots from
    /// registers, columns and external collections. Validate before sweeping.
    pub fn collect_symbols(&mut self, roots: &[Scalar<'d>]) -> Result<usize, Error> {
        for &root in roots {
            self.validate(root)?;
        }
        for symbol in self.registered_symbols() {
            self.validate(symbol)?;
        }
        let mut result = Ok(());
        self.objects.visit_storage_roots(|root| {
            if result.is_ok() {
                result = self.validate(object_root(root));
            }
        })?;
        result?;
        let symbols = &mut self.symbols;
        let mut mark = |value: Scalar<'d>| {
            if let Scalar::Symbol(id) = value {
                symbols.get_mut(id).expect("validated symbol").marked = true;
            }
        };
        for &root in roots {
            mark(root);
        }
        self.objects
            .visit_storage_roots(|root| mark(object_root(root)))?;
        let before = symbols.len();
        symbols.retain_mut(|_, entry| {
            let keep = entry.registered || entry.marked;
            entry.marked = false;
            keep
        });
        Ok(before - symbols.len())
    }

    /// Sweep strings after tracing external roots, retained object keys and
    /// values, and all live symbol descriptions. Sweep fresh symbols first
    /// when both categories are to be reclaimed in the same cycle.
    pub fn collect_text(&mut self, roots: &[Scalar<'d>]) -> Result<usize, Error> {
        let mut keys = BoundedVec::new(u32::MAX as usize);
        // Count only the external text roots. A long numeric input needs no scratch.
        let count = roots
            .iter()
            .filter(|v| matches!(v, Scalar::String(_)))
            .count();
        ruvex_sequence::Reservable::try_reserve(&mut keys, count)?;
        self.collect_text_with(roots, &mut keys)
    }

    /// Reuse a caller-owned root list. No heap sweep begins until every
    /// root has been validated and the scratch list is complete.
    pub fn collect_text_with(
        &mut self,
        roots: &[Scalar<'d>],
        keys: &mut (impl Contiguous<Local<'d>> + ruvex_sequence::Growable<Local<'d>>),
    ) -> Result<usize, Error> {
        keys.clear();
        let mut add = |id: Local<'d>| -> Result<(), Error> { keys.try_push(id) };
        let mut result = Ok(());
        self.visit_symbol_roots(|id| {
            if result.is_ok() {
                result = add(id);
            }
        })?;
        result?;
        let mut trace = |root: Scalar<'d>| -> Result<(), Error> {
            self.validate(root)?;
            if let Scalar::String(id) = root {
                add(id)?;
            }
            Ok(())
        };
        for &root in roots {
            trace(root)?;
        }
        self.objects.visit_storage_roots(|root| {
            if result.is_ok() {
                result = trace(object_root(root));
            }
        })?;
        result?;
        self.text.collect(keys.as_slice())
    }
}
