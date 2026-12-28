//! Shared foundation operators. Object conversion is an explicit host operation.
//! This crate owns no parser for programs, interpreter or bytecode format.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod compare;
pub mod parse;
pub mod stream;
mod symbols;

use ruvex_collection::{Content, Context};
use ruvex_identity::{Domain, Error, Heap, Local, SLOTS};
use ruvex_magnitude::{self as bigint, BigInt};
use ruvex_memory::StdVec;
use ruvex_number::primitive::{self as primitive, Binary, Equality, Relation, Unary};
use ruvex_object::{self as object, Objects};
use ruvex_sequence::{BulkWrite, Growable, InlineVec};
use ruvex_text::{
    Flat, Limits as TextLimits, View,
    store::{Budget, Store},
};
use ruvex_value::{Layout, Scalar};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Storage(Error),
    Integer(bigint::Error),
    Type,
    ConversionRequired,
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Self::Storage(e)
    }
}
impl From<bigint::Error> for Fault {
    fn from(e: bigint::Error) -> Self {
        Self::Integer(e)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub strings: Budget,
    pub integers: u32,
    pub integer: bigint::Limits,
    pub symbols: u32,
    pub objects: object::Limits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Default,
    Number,
    String,
}

pub struct Values<'d, L: Layout<'d>> {
    pub text: Store<'d>,
    pub objects: Objects<'d, L>,
    integers: Heap<'d, BigInt>,
    symbols: Heap<'d, symbols::Entry<'d>>,
    registry: StdVec<Local<'d>>,
    limits: Limits,
}

impl<'d, L: Layout<'d>> Values<'d, L> {
    pub fn new(d: &mut Domain<'d>, limits: Limits, seed: u64) -> Result<Self, Error> {
        // Owners cannot be recycled. Validate every later heap before the
        // object table reserves its first identity or allocates any rows.
        if limits.strings.atoms > limits.strings.nodes
            || limits.strings.nodes > SLOTS
            || limits.integers > SLOTS
            || limits.symbols > SLOTS
            || d.remaining_owners() < 3 + Objects::<L>::required_owners(limits.objects)
        {
            return Err(Error::Limit);
        }
        let objects = Objects::new(d, limits.objects)?;
        Ok(Self {
            objects,
            text: Store::new(d, limits.strings, seed)?,
            integers: d.heap(limits.integers)?,
            symbols: d.heap(limits.symbols)?,
            registry: StdVec::new(),
            limits,
        })
    }
    pub fn retained_bytes(&self) -> usize {
        let integer_bytes = self
            .integers
            .iter()
            .fold(self.integers.retained_bytes(), |n, (_, v)| {
                n.saturating_add(v.retained_bytes())
            });
        self.text
            .retained_bytes()
            .saturating_add(integer_bytes)
            .saturating_add(self.objects.retained_bytes())
            .saturating_add(self.symbols.retained_bytes())
            .saturating_add(self.registry.retained_bytes())
    }
    pub fn symbol(&mut self) -> Result<Scalar<'d>, Error> {
        self.fresh_symbol(None)
    }
    /// Results imported from another owner can retain spare capacity after
    /// cancellation or division. Charge the backing storage as well as the
    /// normalized length, rebuilding only an oversized allocation.
    pub fn integer(&mut self, b: BigInt) -> Result<Scalar<'d>, Error> {
        let limits = self.limits.integer;
        if b.words().len() > limits.words || !self.integers.can_insert() {
            return Err(Error::Limit);
        }
        let negative = b.is_negative();
        let b = if b.retained_bytes() / size_of::<u32>() > limits.words {
            let compact = BigInt::from_words(negative, b.words(), limits).map_err(|e| match e {
                bigint::Error::Allocation => Error::Allocation,
                _ => Error::Limit,
            })?;
            if compact.retained_bytes() / size_of::<u32>() > limits.words {
                return Err(Error::Limit);
            }
            compact
        } else {
            b
        };
        let words = self.integers.insert(b)?;
        Ok(Scalar::BigInt { negative, words })
    }
    pub fn resolve(&self, value: Scalar<'d>) -> Result<&BigInt, Error> {
        let Scalar::BigInt { negative, words } = value else {
            return Err(Error::Invalid);
        };
        self.integers
            .get(words)
            .filter(|v| v.is_negative() == negative)
            .ok_or(Error::Invalid)
    }
    pub fn truth(&self, v: Scalar<'d>) -> Result<bool, Error> {
        // Length and integer resolution already check the live owner.
        match v {
            Scalar::String(id) => Ok(self.text.length(id)? != 0),
            Scalar::BigInt { .. } => Ok(!self.resolve(v)?.is_zero()),
            _ => {
                self.validate(v)?;
                primitive::truth(v).map_err(|_| Error::Invalid)
            }
        }
    }
    pub fn equals(&self, op: Equality, x: Scalar<'d>, y: Scalar<'d>) -> Result<bool, Error> {
        match (x, y) {
            (Scalar::String(a), Scalar::String(b)) => self.text.equal(a, b),
            (Scalar::BigInt { .. }, Scalar::BigInt { .. }) => {
                Ok(self.resolve(x)? == self.resolve(y)?)
            }
            _ => {
                // Mixed types can compare unequal without reading either
                // payload. Validate both before taking that shortcut.
                self.validate(x)?;
                self.validate(y)?;
                op.checked(x, y).map_err(|_| Error::Invalid)
            }
        }
    }
    /// Pass primitives through unchanged. For an object, the host performs
    /// ToPrimitive with the requested hint, including any method lookups.
    /// A callback error or non-primitive result never triggers a second call.
    #[inline]
    pub fn to_primitive_with(
        &mut self,
        value: Scalar<'d>,
        hint: Hint,
        mut convert: impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<Scalar<'d>, Fault> {
        self.validate(value)?;
        let Scalar::Object(id) = value else {
            return Ok(value);
        };
        let result = convert(self, id, hint)?;
        if matches!(result, Scalar::Object(_)) {
            return Err(Fault::Type);
        }
        self.validate(result)?;
        Ok(result)
    }

    fn number(&self, v: Scalar<'d>) -> Result<f64, Fault> {
        Ok(match v {
            Scalar::Number(n) => n,
            Scalar::Undefined => f64::NAN,
            Scalar::Null => 0.0,
            Scalar::Bool(v) => f64::from(v),
            Scalar::String(id) => {
                let limit = self.limits.strings.units_per_string;
                match self.text.view(id)? {
                    Some(input) => parse::number_view(input, limit)?,
                    None => parse::number(self.text.chunks(id)?.flat_map(View::units), limit)?,
                }
            }
            Scalar::Object(_) => return Err(Fault::ConversionRequired),
            _ => return Err(Fault::Type),
        })
    }
    // Format the other primitive as a borrowed chunk. Only the completed
    // result gets a text node, so a failed join consumes no node or payload.
    fn concat_primitive(
        &mut self,
        text: Local<'d>,
        v: Scalar<'d>,
        prefix: bool,
    ) -> Result<Local<'d>, Fault> {
        let max_len = self.limits.strings.units_per_string;
        let room = max_len
            .checked_sub(self.text.length(text)?)
            .ok_or(Error::Limit)?;
        let mut out = ryu_js::Buffer::new();
        let decimal;
        let s = match v {
            Scalar::String(_) => unreachable!("string pair joined directly"),
            Scalar::Number(x) => out.format(x).as_bytes(),
            Scalar::Bool(true) => b"true",
            Scalar::Bool(false) => b"false",
            Scalar::Null => b"null",
            Scalar::Undefined => b"undefined",
            Scalar::BigInt { .. } => {
                decimal = decimal_bytes(self.resolve(v)?, self.limits.integer.work, room)?;
                &decimal
            }
            Scalar::Symbol(_) => return Err(Fault::Type),
            Scalar::Object(_) => return Err(Fault::ConversionRequired),
        };
        if s.len() > room {
            return Err(Error::Limit.into());
        }
        let limits = TextLimits {
            max_len,
            payload_bytes: self
                .limits
                .strings
                .payload_bytes
                .saturating_sub(self.text.payload_bytes()),
        };
        let part = View::Latin1(s);
        let chunks = prefix
            .then_some(part)
            .into_iter()
            .chain(self.text.chunks(text)?)
            .chain((!prefix).then_some(part));
        let result = Flat::from_chunks(chunks, limits)?;
        Ok(self.text.adopt(result)?)
    }
    #[inline]
    pub fn unary(&mut self, op: Unary, x: Scalar<'d>) -> Result<Scalar<'d>, Fault> {
        self.unary_with(op, x, |_, _, _| Err(Fault::ConversionRequired))
    }
    /// Convert an object with the number hint before dispatching to Number
    /// or BigInt. The operator still determines whether BigInt is allowed.
    #[inline]
    pub fn unary_with(
        &mut self,
        op: Unary,
        x: Scalar<'d>,
        convert: impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<Scalar<'d>, Fault> {
        if let Scalar::Number(n) = x {
            return Ok(Scalar::Number(op.apply(n)));
        }
        let x = self.to_primitive_with(x, Hint::Number, convert)?;
        if let Scalar::BigInt { .. } = x {
            let result = self.resolve(x)?.unary(op, self.limits.integer)?;
            return Ok(self.integer(result)?);
        }
        Ok(Scalar::Number(op.apply(self.number(x)?)))
    }
    #[inline]
    pub fn binary(
        &mut self,
        op: Binary,
        x: Scalar<'d>,
        y: Scalar<'d>,
    ) -> Result<Scalar<'d>, Fault> {
        self.binary_with(op, x, y, |_, _, _| Err(Fault::ConversionRequired))
    }
    /// Caller controls observable object conversion. The callback receives the
    /// left operand first. A rejected conversion is never retried.
    #[inline]
    pub fn binary_with(
        &mut self,
        op: Binary,
        x: Scalar<'d>,
        y: Scalar<'d>,
        mut convert: impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<Scalar<'d>, Fault> {
        if let (Scalar::Number(a), Scalar::Number(b)) = (x, y) {
            return Ok(Scalar::Number(op.apply(a, b)));
        }
        self.convert_binary(op, x, y, &mut convert)
    }
    #[inline(never)]
    fn convert_binary(
        &mut self,
        op: Binary,
        x: Scalar<'d>,
        y: Scalar<'d>,
        convert: &mut impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<Scalar<'d>, Fault> {
        use Scalar::*;
        let hint = if op == Binary::Add {
            Hint::Default
        } else {
            Hint::Number
        };
        let a = self.to_primitive_with(x, hint, &mut *convert)?;
        let to_numeric = |this: &Self, v| {
            if matches!(v, BigInt { .. }) {
                Ok(v)
            } else {
                this.number(v).map(Number)
            }
        };
        let a = if op == Binary::Add {
            a
        } else {
            to_numeric(self, a)?
        };
        let b = self.to_primitive_with(y, hint, convert)?;
        if matches!(y, Object(_)) {
            // Host code on the right may have collected the left result.
            self.validate(a)?;
        }
        let a = if op == Binary::Add {
            match (a, b) {
                (String(l), String(r)) => return Ok(String(self.text.join(l, r)?)),
                (String(text), v) => return self.concat_primitive(text, v, false).map(String),
                (v, String(text)) => return self.concat_primitive(text, v, true).map(String),
                _ => to_numeric(self, a)?,
            }
        } else {
            a // Already converted before observing the right operand.
        };
        let b = to_numeric(self, b)?;
        match (a, b) {
            (Number(a), Number(b)) => Ok(Number(op.apply(a, b))),
            (BigInt { .. }, BigInt { .. }) => {
                let n = self
                    .resolve(a)?
                    .binary(op, self.resolve(b)?, self.limits.integer)?;
                Ok(self.integer(n)?)
            }
            _ => Err(Fault::Type),
        }
    }

    fn mixed_order(
        &self,
        integer: Scalar<'d>,
        other: Scalar<'d>,
    ) -> Result<Option<core::cmp::Ordering>, Fault> {
        let n = self.resolve(integer)?;
        if let Scalar::String(id) = other {
            return Ok(compare::text(
                n,
                self.text.chunks(id)?.flat_map(View::units),
                self.limits.integer,
                self.limits.strings.units_per_string,
            )?);
        }
        Ok(compare::number(n, self.number(other)?))
    }

    /// Abstract equality on primitives. The host must supply ToPrimitive
    /// for objects when identity, null and undefined cannot decide it.
    pub fn loose_equal(&self, a: Scalar<'d>, b: Scalar<'d>) -> Result<bool, Fault> {
        use Scalar::*;
        if primitive::Kind::of(a) == primitive::Kind::of(b) {
            return Ok(self.equals(Equality::Strict, a, b)?);
        }
        self.validate(a)?;
        self.validate(b)?;
        Ok(match (a, b) {
            (Null, Undefined) | (Undefined, Null) => true,
            (Null | Undefined, _) | (_, Null | Undefined) => false,
            (Object(_), _) | (_, Object(_)) => return Err(Fault::ConversionRequired),
            (Symbol(_), _) | (_, Symbol(_)) => false,
            (BigInt { .. }, _) => self.mixed_order(a, b)?.is_some_and(|c| c.is_eq()),
            (_, BigInt { .. }) => self.mixed_order(b, a)?.is_some_and(|c| c.is_eq()),
            _ => self.number(a)? == self.number(b)?,
        })
    }

    /// Object identity and comparisons with null or undefined need no host
    /// code. Otherwise at most one operand requires the default hint.
    pub fn loose_equal_with(
        &mut self,
        a: Scalar<'d>,
        b: Scalar<'d>,
        convert: impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<bool, Fault> {
        use Scalar::*;
        let (object, other) = match (a, b) {
            (Object(_), Object(_)) | (Null | Undefined, _) | (_, Null | Undefined) => {
                return self.loose_equal(a, b);
            }
            (Object(_), _) => (a, b),
            (_, Object(_)) => (b, a),
            _ => return self.loose_equal(a, b),
        };
        // Check both operands before host effects. loose_equal checks the
        // unconverted one again afterwards in case the host reclaimed it.
        self.validate(other)?;
        let primitive = self.to_primitive_with(object, Hint::Default, convert)?;
        self.loose_equal(primitive, other)
    }

    /// All four relations convert in source order. Both primitive results
    /// are needed before choosing string, BigInt or Number comparison.
    pub fn relation_with(
        &mut self,
        op: Relation,
        x: Scalar<'d>,
        y: Scalar<'d>,
        mut convert: impl FnMut(&mut Self, Local<'d>, Hint) -> Result<Scalar<'d>, Fault>,
    ) -> Result<bool, Fault> {
        if !matches!(x, Scalar::Object(_)) && !matches!(y, Scalar::Object(_)) {
            return self.relation(op, x, y);
        }
        let a = self.to_primitive_with(x, Hint::Number, &mut convert)?;
        let b = self.to_primitive_with(y, Hint::Number, convert)?;
        if matches!(y, Scalar::Object(_)) {
            self.validate(a)?;
        }
        self.compare_validated(op, a, b)
    }

    /// Mixed BigInt comparisons require exact rational or integer text
    /// comparison. Never round a BigInt through binary64 to answer them.
    pub fn relation(&self, op: Relation, x: Scalar<'d>, y: Scalar<'d>) -> Result<bool, Fault> {
        self.validate(x)?;
        self.validate(y)?;
        self.compare_validated(op, x, y)
    }

    fn compare_validated(&self, op: Relation, x: Scalar<'d>, y: Scalar<'d>) -> Result<bool, Fault> {
        use Scalar::*;
        let ordering = match (x, y) {
            (String(a), String(b)) => self.text.compare(a, b)?,
            (BigInt { .. }, BigInt { .. }) => self.resolve(x)?.cmp(self.resolve(y)?),
            (Object(_), _) | (_, Object(_)) => return Err(Fault::ConversionRequired),
            (Symbol(_), _) | (_, Symbol(_)) => return Err(Fault::Type),
            (BigInt { .. }, _) => match self.mixed_order(x, y)? {
                Some(v) => v,
                None => return Ok(false),
            },
            (_, BigInt { .. }) => match self.mixed_order(y, x)? {
                Some(v) => v.reverse(),
                None => return Ok(false),
            },
            _ => {
                return op
                    .checked(Number(self.number(x)?), Number(self.number(y)?))
                    .map_err(|_| Fault::Type);
            }
        };
        Ok(match op {
            Relation::Less => ordering.is_lt(),
            Relation::LessEqual => ordering.is_le(),
            Relation::Greater => ordering.is_gt(),
            Relation::GreaterEqual => ordering.is_ge(),
        })
    }
}
impl<'d, L: Layout<'d>> Context<'d> for Values<'d, L> {
    fn validate(&self, v: Scalar<'d>) -> Result<(), Error> {
        match v {
            Scalar::Object(id) => self.objects.shape(id).map(|_| ()),
            Scalar::Symbol(_) => self.symbol_description(v).map(|_| ()),
            Scalar::BigInt { .. } => self.resolve(v).map(|_| ()),
            Scalar::String(id) => self.text.length(id).map(|_| ()),
            _ => Ok(()),
        }
    }
    fn hash(&self, content: Content<'d>) -> Result<u64, Error> {
        match content {
            Content::String(k) => Ok(self.text.hash(k)?.get()),
            Content::BigInt { negative, words } => {
                let b = self.resolve(Scalar::BigInt { negative, words })?;
                Ok(b.words().iter().fold(negative as u64, |h, &w| {
                    h.rotate_left(17)
                        .wrapping_add(u64::from(w))
                        .wrapping_mul(0x9e3779b97f4a7c15)
                }))
            }
        }
    }
    fn equal(&self, x: Content<'d>, y: Content<'d>) -> Result<bool, Error> {
        match (x, y) {
            (Content::String(a), Content::String(b)) => self.text.equal(a, b),
            (
                Content::BigInt {
                    negative: a,
                    words: k,
                },
                Content::BigInt {
                    negative: b,
                    words: l,
                },
            ) => Ok(self.resolve(Scalar::BigInt {
                negative: a,
                words: k,
            })? == self.resolve(Scalar::BigInt {
                negative: b,
                words: l,
            })?),
            _ => Ok(false),
        }
    }
}

/// Convert base 2^32 limbs to base 10^9 chunks with a bounded work estimate.
fn decimal_bytes(b: &BigInt, work: u64, room: usize) -> Result<InlineVec<u8, 32>, Error> {
    let len = b.words().len();
    // Each additional significant 32-bit word contributes at least nine
    // decimal digits. Reject impossible lengths before quadratic conversion.
    if len
        .saturating_sub(1)
        .saturating_mul(9)
        .saturating_add(1 + usize::from(b.is_negative()))
        > room
    {
        return Err(Error::Limit);
    }
    let max_digits = len
        .checked_mul(10)
        .and_then(|v| v.checked_add(1))
        .ok_or(Error::Limit)?;
    let capacity = max_digits.div_ceil(9);
    if (capacity as u64).saturating_mul(len as u64) > work {
        return Err(Error::Limit);
    }
    let mut parts = InlineVec::<u32, 4>::new(capacity);
    ruvex_sequence::Reservable::try_reserve(&mut parts, capacity)?;
    parts.try_push(0)?;
    for &w in b.words().iter().rev() {
        let mut carry = u64::from(w);
        for part in &mut parts {
            let v = (u64::from(*part) << 32) | carry;
            *part = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            parts.try_push((carry % 1_000_000_000) as u32)?;
            carry /= 1_000_000_000;
        }
    }
    let mut out = InlineVec::<u8, 32>::new(max_digits);
    ruvex_sequence::Reservable::try_reserve(&mut out, max_digits)?;
    if b.is_negative() {
        out.try_push(b'-')?;
    }
    for (i, &chunk) in parts.iter().rev().enumerate() {
        let mut digits = [0; 9];
        let mut remaining = chunk;
        for byte in digits.iter_mut().rev() {
            *byte = b'0' + (remaining % 10) as u8;
            remaining /= 10;
        }
        let start = if i == 0 {
            digits.iter().position(|&b| b != b'0').unwrap_or(8)
        } else {
            0
        };
        out.try_extend_from_slice(&digits[start..])?;
    }
    Ok(out)
}
