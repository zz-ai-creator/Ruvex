//! Eager guest function descriptors share only the spelling of fixed keys.
//! Neither an object nor its prototype escapes before both are initialized.
use super::*;
use core::num::NonZeroU16;
use ruvex_object::Attributes;

pub type MethodTable = ruvex_object::StaticLayout<(NonZeroU16, u8)>;

const NAME: &[u16] = &[110, 97, 109, 101];
const PROTOTYPE: &[u16] = &[112, 114, 111, 116, 111, 116, 121, 112, 101];
const CONSTRUCTOR: &[u16] = &[99, 111, 110, 115, 116, 114, 117, 99, 116, 111, 114];

fn descriptor(value: PropertyValue, writable: bool, configurable: bool) -> Data<Member> {
    Data {
        value: Member::Value(value),
        attributes: Attributes {
            writable,
            enumerable: false,
            configurable,
        },
    }
}

impl Heap {
    /// Admit the complete table before publishing any method on this owner.
    /// Only the immutable spellings and builtin codes are process-wide.
    pub fn defer_methods(
        &mut self,
        owner: Handle,
        table: &MethodTable,
    ) -> Result<(), StorageError> {
        let header = self.header(owner)?;
        if matches!(header.identity, Identity::Memory(_)) {
            return Err(StorageError::Kind);
        }
        let bytes = Properties::<Member>::static_bytes(table.count()).ok_or(StorageError::Limit)?;
        self.preflight(bytes)?;
        self.reservation()?;
        let ok = self
            .header_mut(owner)?
            .fields
            .append_static(table, |&(code, arity)| Data {
                value: Member::Deferred { code, arity },
                attributes: Attributes {
                    enumerable: false,
                    ..Attributes::ORDINARY
                },
            })?;
        if !ok {
            return Err(StorageError::Kind);
        }
        self.charge(bytes);
        Ok(())
    }

    // Constructors, closures and bound functions share a single allocation
    // path for their fixed, ordered descriptor lists.
    #[inline(never)]
    fn initial_fields(
        &mut self,
        h: Handle,
        fields: &[(&'static [u16], Data<Member>)],
    ) -> Result<(), StorageError> {
        let bytes = Properties::<Member>::static_bytes(fields.len()).ok_or(StorageError::Limit)?;
        self.preflight(bytes)?;
        self.reservation()?;
        let fields = Properties::from_static(fields)
            .map_err(|_| StorageError::Allocation)?
            .ok_or(StorageError::Kind)?;
        let header = self.header_mut(h)?;
        debug_assert_eq!(header.fields.bytes(), 0);
        debug_assert_eq!(fields.bytes(), bytes);
        header.fields = fields;
        self.charge(bytes);
        Ok(())
    }

    /// Allocate a native function with a fresh name value and fixed key
    /// spellings. Both descriptors are installed before the handle escapes.
    pub fn named_builtin(
        &mut self,
        code: NonZeroU16,
        label: Vec<u16>,
        arity: u8,
    ) -> Result<Handle, StorageError> {
        let fun = self.builtin(code)?;
        let named = !label.is_empty();
        let id = self.insert(label)?;
        if named {
            self.header_mut(fun)?.identity = Identity::NamedBuiltin(id, code);
        }
        self.initial_fields(
            fun,
            &[
                (LENGTH, descriptor(Value::Number(arity.into()), false, true)),
                (
                    NAME,
                    descriptor(Value::String(PayloadKey::Dynamic(id)), false, true),
                ),
            ],
        )?;
        Ok(fun)
    }

    /// Build a fresh error prototype in property order. Its initial name
    /// shares the immutable constructor label, never the mutable descriptor.
    pub fn error_prototype(
        &mut self,
        constructor: Handle,
        display: Option<NonZeroU16>,
    ) -> Result<Handle, StorageError> {
        let Identity::NamedBuiltin(label, _) = self.header(constructor)?.identity else {
            return Err(StorageError::Kind);
        };
        const MESSAGE: &[u16] = &[109, 101, 115, 115, 97, 103, 101];
        const TO_STRING: &[u16] = &[116, 111, 83, 116, 114, 105, 110, 103];
        let name = descriptor(Value::String(PayloadKey::Dynamic(label)), true, true);
        let message = descriptor(Value::String(PayloadKey::Empty), true, true);
        let link = descriptor(Value::Object(constructor), true, true);
        let proto = self.object()?;
        if let Some(code) = display {
            let method = Data {
                value: Member::Deferred { code, arity: 0 },
                attributes: name.attributes,
            };
            self.initial_fields(
                proto,
                &[
                    (TO_STRING, method),
                    (NAME, name),
                    (MESSAGE, message),
                    (CONSTRUCTOR, link),
                ],
            )?;
        } else {
            self.initial_fields(
                proto,
                &[(NAME, name), (MESSAGE, message), (CONSTRUCTOR, link)],
            )?;
        }
        Ok(proto)
    }

    pub fn initial_name(&self, fun: Handle) -> Result<&[u16], StorageError> {
        match self.header(fun)?.identity {
            Identity::NamedBuiltin(name, _) => self.get(name).ok_or(StorageError::InvalidHandle),
            _ => Ok(&[]),
        }
    }

    /// Capture the prototype before any observable length or name lookup.
    /// The caller appends the leading arguments to the private dense record
    /// and publishes the wrapper only after installing its descriptors.
    pub fn begin_binding(
        &mut self,
        target: Handle,
        receiver: PropertyValue,
    ) -> Result<(Handle, Handle), StorageError> {
        if !self.is_callable(target)? {
            return Err(StorageError::Kind);
        }
        self.validate_member(receiver)?;
        let parent = self.prototype(target)?;
        let record = self.array()?;
        for (key, value) in [(b'0', Value::Object(target)), (b'1', receiver)] {
            let mut name = Vec::new();
            name.try_reserve_exact(1)
                .map_err(|_| StorageError::Allocation)?;
            name.push(key.into());
            self.define_initial(record, name, Data::ordinary(value))?;
        }
        let wrapper = self.object()?;
        let header = self.header_mut(wrapper)?;
        header.set_parent(wrapper, parent)?;
        header.identity = Identity::Function(CallTarget::Bound(record));
        Ok((wrapper, record))
    }

    pub fn finish_binding(
        &mut self,
        wrapper: Handle,
        length: f64,
        name: PayloadKey,
    ) -> Result<(), StorageError> {
        self.validate_member(Value::String(name))?;
        let header = self.header(wrapper)?;
        if !matches!(header.identity.call(), CallTarget::Bound(_)) || header.fields.bytes() != 0 {
            return Err(StorageError::Kind);
        }
        self.initial_fields(
            wrapper,
            &[
                (LENGTH, descriptor(Value::Number(length), false, true)),
                (NAME, descriptor(Value::String(name), false, true)),
            ],
        )
    }

    pub fn guest_function(
        &mut self,
        function: Callable,
        name: PayloadKey,
        length: u8,
        constructible: bool,
    ) -> Result<Handle, StorageError> {
        self.make_function(function, name, length, constructible, false)
    }

    pub fn class_constructor(
        &mut self,
        function: Callable,
        name: PayloadKey,
        length: u8,
    ) -> Result<Handle, StorageError> {
        self.make_function(function, name, length, true, true)
    }

    fn make_function(
        &mut self,
        function: Callable,
        name: PayloadKey,
        length: u8,
        constructible: bool,
        class: bool,
    ) -> Result<Handle, StorageError> {
        self.validate_member(Value::String(name))?;
        let h = self.closure(function)?;
        let length = (
            LENGTH,
            descriptor(Value::Number(length.into()), false, true),
        );
        let name = (NAME, descriptor(Value::String(name), false, true));
        if constructible {
            let proto = self.object()?;
            self.initial_fields(
                proto,
                &[(CONSTRUCTOR, descriptor(Value::Object(h), true, true))],
            )?;
            self.initial_fields(
                h,
                &[
                    length,
                    name,
                    (PROTOTYPE, descriptor(Value::Object(proto), !class, false)),
                ],
            )?;
        } else {
            self.initial_fields(h, &[length, name])?;
        }
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    const FN: Callable = Callable {
        index: 1,
        environment: None,
    };

    #[test]
    fn method_tables_are_budgeted_and_independent() {
        const ID: NonZeroU16 = NonZeroU16::new(7).unwrap();
        const TABLE: MethodTable =
            MethodTable::checked(&[(&[97], (ID, 1)), (&[98], (ID, 2))]).unwrap();
        let mut heap = Heap::new(65536);
        let a = heap.array().unwrap();
        let b = heap.object().unwrap();
        let initial = heap.used();
        let bytes = Properties::<Member>::static_bytes(2).unwrap();
        heap.limit = initial + bytes - 1;
        assert_eq!(heap.defer_methods(a, &TABLE), Err(StorageError::Limit));
        assert_eq!(heap.used(), initial);
        assert_eq!(heap.member(a, &[97]).unwrap(), None);
        heap.limit = 65536;
        heap.fail_at = Some(0);
        assert_eq!(heap.defer_methods(a, &TABLE), Err(StorageError::Allocation));
        heap.fail_at = None;
        assert_eq!(heap.used(), initial);
        assert_eq!(heap.member(a, &[98]).unwrap(), None);
        heap.defer_methods(a, &TABLE).unwrap();
        assert_eq!(heap.used(), initial + bytes);
        assert_eq!(heap.defer_methods(a, &TABLE), Err(StorageError::Kind));
        heap.defer_methods(b, &TABLE).unwrap();
        assert_eq!(heap.used(), initial + 2 * bytes);
        assert_eq!(heap.length(a).unwrap().unwrap().value, 0);
        assert!(heap.delete(a, &[98]).unwrap());
        assert!(heap.member(b, &[98]).unwrap().is_some());
        let fa = heap.observed_member(a, &[97]).unwrap().unwrap();
        let fb = heap.observed_member(b, &[97]).unwrap().unwrap();
        assert_ne!(fa.value, fb.value);
        heap.collect(&[a, b]).unwrap();
        assert_eq!(heap.observed_member(a, &[97]).unwrap(), Some(fa));
        assert_eq!(heap.observed_member(b, &[97]).unwrap(), Some(fb));
        assert!(heap.delete(a, &[97]).unwrap());
        heap.collect(&[a]).unwrap();
        assert_eq!(heap.used(), initial / 2);
    }

    #[test]
    fn descriptors_keep_cyclic_edges_and_release_only_owned_bytes() {
        let mut heap = Heap::new(1 << 16);
        let name = heap.insert(vec![0xd800]).unwrap();
        let f = heap
            .guest_function(FN, PayloadKey::Dynamic(name), 2, true)
            .unwrap();
        let Value::Object(proto) = heap.own(f, PROTOTYPE).unwrap().unwrap().value else {
            panic!()
        };
        assert_eq!(
            heap.own(proto, CONSTRUCTOR).unwrap().unwrap().value,
            Value::Object(f)
        );
        assert_eq!(heap.collect(&[proto]).unwrap().live_entries, 3);
        let bytes = heap.used();
        assert!(!heap.delete(f, PROTOTYPE).unwrap());
        assert!(heap.delete(f, NAME).unwrap());
        assert_eq!(
            bytes - heap.used(),
            Properties::<Member>::static_bytes(1).unwrap()
        );
        assert_eq!(heap.collect(&[proto]).unwrap().live_entries, 2);
        assert_eq!(
            heap.guest_function(FN, PayloadKey::Dynamic(name), 1, false),
            Err(StorageError::InvalidHandle)
        );
        assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
    }

    #[test]
    fn private_bound_inputs_remain_reachable_and_partial_records_collect() {
        let mut reached = false;
        for point in 0..32 {
            let mut heap = Heap::new(1 << 16);
            let target = heap
                .guest_function(FN, PayloadKey::Empty, 1, false)
                .unwrap();
            let receiver = heap.object().unwrap();
            let prefix = heap.object().unwrap();
            let name = heap.insert(vec![0xd800]).unwrap();
            heap.fail_at = Some(point);
            let result = (|| {
                let (wrapper, record) = heap.begin_binding(target, Value::Object(receiver))?;
                heap.define_initial(record, vec![50], Data::ordinary(Value::Object(prefix)))?;
                heap.finish_binding(wrapper, 0., PayloadKey::Dynamic(name))?;
                Ok::<_, StorageError>(wrapper)
            })();
            heap.fail_at = None;
            match result {
                Ok(wrapper) => {
                    assert_eq!(heap.collect(&[wrapper]).unwrap().live_entries, 6);
                    assert_eq!(
                        heap.finish_binding(wrapper, 0., PayloadKey::Empty),
                        Err(StorageError::Kind)
                    );
                    assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
                    reached = true;
                    break;
                }
                Err(err) => {
                    assert_eq!(err, StorageError::Allocation);
                    assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
                }
            }
        }
        assert!(reached);
    }

    #[test]
    fn partial_construction_is_collectible_at_each_reservation() {
        for constructible in [false, true] {
            let mut size = None;
            for point in 0..16 {
                let mut heap = Heap::new(1 << 16);
                heap.fail_at = Some(point);
                let result = heap.guest_function(FN, PayloadKey::Empty, 0, constructible);
                heap.fail_at = None;
                if result.is_ok() {
                    size = Some(heap.used());
                    break;
                }
                assert_eq!(result, Err(StorageError::Allocation));
                assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
            }
            let exact = size.unwrap();
            let mut heap = Heap::new(exact - 1);
            assert_eq!(
                heap.guest_function(FN, PayloadKey::Empty, 0, constructible),
                Err(StorageError::Limit)
            );
            assert_eq!(heap.collect(&[]).unwrap().live_bytes, 0);
            let mut heap = Heap::new(exact);
            heap.guest_function(FN, PayloadKey::Empty, 0, constructible)
                .unwrap();
            assert_eq!(heap.used(), exact);
        }
    }
}
