//! Hash the contents of literals and managed primitives identically.
//! A hash only selects candidates. Equality always checks the original key.
use super::*;
use core::hash::{Hash, Hasher};

struct Mixer(u64);
impl Hasher for Mixer {
    fn finish(&self) -> u64 {
        let z = self.0 ^ (self.0 >> 33);
        let z = z.wrapping_mul(0xff51afd7ed558ccd);
        z ^ (z >> 33)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
    }
}

fn hash(k: Slot, p: &crate::Code<'_>, h: &Heap) -> u64 {
    // SameValueZero identifies both signs of zero and all NaN payloads.
    // Mix a numeric key as one word instead of hashing each byte separately.
    if let Value::Number(n) = k {
        let bits = if n == 0. {
            0
        } else if n.is_nan() {
            f64::NAN.to_bits()
        } else {
            n.to_bits()
        };
        return Mixer(bits ^ 0x9e3779b97f4a7c15).finish();
    }
    let mut s = Mixer(0xcbf29ce484222325);
    core::mem::discriminant(&k).hash(&mut s);
    if let Value::Object(id) = k {
        id.hash(&mut s);
    } else {
        match view(&k, p, h) {
            Value::Boolean(b) => b.hash(&mut s),
            Value::Number(_) => unreachable!(),
            Value::BigInt { negative, words } => {
                negative.hash(&mut s);
                words.hash(&mut s);
            }
            Value::String(units) => units.hash(&mut s),
            Value::Symbol(id) => id.0.hash(&mut s),
            Value::Null | Value::Undefined => {}
            Value::Object(v) => match v {},
        }
    }
    s.finish()
}

fn equal<'a>(p: &'a crate::Code<'_>, key: Slot) -> impl Fn(&Heap, Slot) -> bool + 'a {
    move |h, other| match (key, other) {
        (Value::Object(a), Value::Object(b)) => a == b,
        (Value::Object(_), _) | (_, Value::Object(_)) => false,
        (Value::Number(a), Value::Number(b)) => a == b || a.is_nan() && b.is_nan(),
        _ => view(&key, p, h).same_value(view(&other, p, h)),
    }
}

impl Invocation<'_> {
    pub fn keyed_get(&self, h: Handle, key: Slot) -> Result<Option<Slot>, Failure> {
        Ok(self.heap.collection_get(
            h,
            hash(key, self.program, self.heap),
            equal(self.program, key),
        )?)
    }
    pub fn keyed_put(&mut self, h: Handle, key: Slot, value: Slot) -> Result<bool, Failure> {
        let key = if matches!(key,Value::Number(n) if n==0.) {
            Value::Number(0.)
        } else {
            key
        };
        Ok(self.heap.collection_put(
            h,
            hash(key, self.program, self.heap),
            key,
            value,
            equal(self.program, key),
        )?)
    }
    pub fn keyed_delete(&mut self, h: Handle, key: Slot) -> Result<bool, Failure> {
        Ok(self.heap.collection_delete(
            h,
            hash(key, self.program, self.heap),
            equal(self.program, key),
        )?)
    }
}
