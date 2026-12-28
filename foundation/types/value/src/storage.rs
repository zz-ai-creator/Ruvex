//! The column owns every packed root. Transfers see the old destination until
//! the replacement has acquired a root, including on bounded allocation errors.
use super::{BASE, Boxed, NAN, Scalar};
use crate::identity::{Domain, Error, Local, RotatingHeap as Heap, SLOTS};

#[derive(Clone, Copy)]
struct Escape {
    bits: u64,
    roots: usize,
}

pub struct Escapes<'d>(Option<Heap<'d, Escape>>);
impl<'d> Escapes<'d> {
    pub fn empty() -> Self {
        Self(None)
    }
    pub fn new(d: &mut Domain<'d>, limit: u32, packed: bool) -> Result<Self, Error> {
        if limit > SLOTS {
            return Err(Error::Limit);
        }
        Ok(Self(if packed && limit != 0 {
            Some(Heap::new(d, limit)?)
        } else {
            None
        }))
    }

    pub fn reclaim(&mut self, domain: &mut Domain<'d>) -> Result<u32, Error> {
        let Some(heap) = &mut self.0 else {
            return Ok(0);
        };
        let count = heap.retired();
        if count != 0 {
            heap.rekey_empty(domain)?;
        }
        Ok(count)
    }

    pub fn rotate(
        &mut self,
        domain: &mut Domain<'d>,
    ) -> Result<Option<impl Fn(Local<'d>) -> Local<'d> + use<'d>>, Error> {
        let Some(heap) = &mut self.0 else {
            return Ok(None);
        };
        heap.rotate(domain)
    }

    pub(super) fn refresh<C: Slot<'d>, R: Slot<'d>>(
        &mut self,
        domain: &mut Domain<'d>,
        cells: &mut [C],
        registers: &mut [R],
    ) -> Result<bool, Error> {
        let Some(remap) = self.rotate(domain)? else {
            return Ok(false);
        };
        if C::PACKED {
            for slot in cells {
                slot.remap_escape(&remap)
            }
        }
        if R::PACKED {
            for slot in registers {
                slot.remap_escape(&remap)
            }
        }
        Ok(true)
    }

    pub fn bits(&self, key: Local<'d>) -> Option<u64> {
        Some(self.0.as_ref()?.get(key)?.bits)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, Heap::len)
    }

    pub fn retained_bytes(&self) -> usize {
        self.0.as_ref().map_or(0, Heap::retained_bytes)
    }
}

/// Read-only access to one occupied slot. The caller lending a cell
/// must supply its own escape directory when it has one. No operation
/// returns a raw packed handle. Missing escapes fail closed.
#[derive(Clone, Copy)]
pub struct CellRef<'s, 'd, C: Slot<'d>> {
    cell: &'s C,
    escapes: Option<&'s Escapes<'d>>,
}

impl<'s, 'd, C: Slot<'d>> CellRef<'s, 'd, C> {
    #[inline]
    pub fn new(cell: &'s C, escapes: Option<&'s Escapes<'d>>) -> Self {
        Self { cell, escapes }
    }
    #[inline]
    pub fn value(self) -> Result<Scalar<'d>, Error> {
        self.cell.read_in(self.escapes)
    }
    #[inline]
    pub fn number(self) -> Result<Option<f64>, Error> {
        match self.escapes {
            Some(owner) => self.cell.number(owner),
            None => self.cell.input().number_in(None),
        }
    }
    #[inline]
    pub fn nullish(self) -> bool {
        self.cell.nullish()
    }
}

/// A borrowed transfer operand, used only while both endpoints are held by
/// the same column. A packed word alone never owns a root.
#[derive(Clone, Copy)]
pub enum Input<'d> {
    Wide(Scalar<'d>),
    Packed(Boxed<'d>),
}

impl<'d> Input<'d> {
    #[inline]
    fn number_in(self, escapes: Option<&Escapes<'d>>) -> Result<Option<f64>, Error> {
        match self {
            Self::Wide(v) => Ok(crate::numeric::number(v)),
            Self::Packed(w) => {
                let bits = w.bits();
                if bits < BASE {
                    Ok(Some(f64::from_bits(bits)))
                } else if bits >> 48 == NAN {
                    Self::escaped(w, escapes.ok_or(Error::Invalid)?).map(Some)
                } else {
                    Ok(None)
                }
            }
        }
    }
    #[cold]
    #[inline(never)]
    fn escaped(word: Boxed<'d>, escapes: &Escapes<'d>) -> Result<f64, Error> {
        let key = word.escape().ok_or(Error::Invalid)?;
        Ok(f64::from_bits(escapes.bits(key).ok_or(Error::Invalid)?))
    }

    #[inline]
    pub(super) fn root(self, escapes: &Escapes<'d>) -> Result<Option<Local<'d>>, Error> {
        match self {
            Self::Wide(v) => Ok(v.reference()),
            Self::Packed(w) => {
                let bits = w.bits();
                // Numbers and singletons precede the contiguous reference
                // tags. Only the final tag requires checking an escape root.
                const _: () = assert!(super::NEG + 1 == NAN && NAN == 0xffff);
                if bits < super::OBJ << 48 {
                    return Ok(None);
                }
                if bits < NAN << 48 {
                    return w.0.handle().ok_or(Error::Invalid).map(Some);
                }
                Self::escaped(w, escapes)?;
                Ok(None)
            }
        }
    }
    #[inline]
    pub fn decode(self, escapes: &Escapes<'d>) -> Result<Scalar<'d>, Error> {
        match self {
            Self::Wide(value) => Ok(value),
            Self::Packed(word) => word.decode(escapes).ok_or(Error::Invalid),
        }
    }
}

pub trait Slot<'d>: Copy {
    const EMPTY: Self;
    const PACKED: bool;
    fn remap_escape(&mut self, remap: &impl Fn(Local<'d>) -> Local<'d>);
    fn input(self) -> Input<'d>;
    #[inline]
    fn root(self, escapes: &Escapes<'d>) -> Result<Option<Local<'d>>, Error> {
        self.input().root(escapes)
    }
    #[inline]
    fn rooted_value(self, escapes: &Escapes<'d>) -> Result<Option<(Scalar<'d>, Local<'d>)>, Error> {
        let value = self.read(escapes)?;
        Ok(value.reference().map(|key| (value, key)))
    }
    #[inline]
    fn put_word(&mut self, word: Boxed<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        self.write(Input::Packed(word), escapes)
    }
    #[inline]
    fn read(self, escapes: &Escapes<'d>) -> Result<Scalar<'d>, Error> {
        self.read_in(Some(escapes))
    }
    fn read_in(self, escapes: Option<&Escapes<'d>>) -> Result<Scalar<'d>, Error>;
    #[inline]
    fn read_cell(
        cell: Option<Self>,
        escapes: Option<&Escapes<'d>>,
    ) -> Result<Option<Scalar<'d>>, Error> {
        cell.map(|word| word.read_in(escapes)).transpose()
    }
    fn nullish(self) -> bool;
    fn number(self, escapes: &Escapes<'d>) -> Result<Option<f64>, Error>;
    fn assign_to<T: Slot<'d>>(self, dst: &mut T, escapes: &mut Escapes<'d>) -> Result<(), Error>;
    #[inline]
    fn put(&mut self, v: Scalar<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        self.put_in(v, Some(escapes))
    }
    fn put_in(&mut self, v: Scalar<'d>, escapes: Option<&mut Escapes<'d>>) -> Result<(), Error>;
    fn write(&mut self, input: Input<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error>;
}

impl<'d> Slot<'d> for Scalar<'d> {
    const EMPTY: Self = Self::Undefined;
    const PACKED: bool = false;
    fn remap_escape(&mut self, _: &impl Fn(Local<'d>) -> Local<'d>) {}
    #[inline]
    fn read_in(self, _: Option<&Escapes<'d>>) -> Result<Scalar<'d>, Error> {
        Ok(self)
    }
    // An empty cell and a present decoded value already have the output layout.
    #[inline]
    fn read_cell(cell: Option<Self>, _: Option<&Escapes<'d>>) -> Result<Option<Scalar<'d>>, Error> {
        Ok(cell)
    }
    #[inline]
    fn number(self, _: &Escapes<'d>) -> Result<Option<f64>, Error> {
        Ok(crate::numeric::number(self))
    }
    #[inline]
    fn nullish(self) -> bool {
        crate::numeric::nullish(self)
    }
    #[inline]
    fn put_in(&mut self, v: Scalar<'d>, _: Option<&mut Escapes<'d>>) -> Result<(), Error> {
        *self = v;
        Ok(())
    }
    #[inline]
    fn put_word(&mut self, word: Boxed<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        *self = word.decode(escapes).ok_or(Error::Invalid)?;
        Ok(())
    }
    #[inline]
    fn assign_to<T: Slot<'d>>(self, dst: &mut T, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        dst.put(self, escapes)
    }

    #[inline]
    fn input(self) -> Input<'d> {
        Input::Wide(self)
    }

    #[inline]
    fn write(&mut self, input: Input<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        *self = input.decode(escapes)?;
        Ok(())
    }
}

impl<'d> Slot<'d> for Boxed<'d> {
    const EMPTY: Self = Self::from_bits(BASE);
    const PACKED: bool = true;
    fn remap_escape(&mut self, remap: &impl Fn(Local<'d>) -> Local<'d>) {
        if let Some(key) = self.escape() {
            *self = Self::tagged(NAN, remap(key));
        }
    }
    #[inline]
    fn read_in(self, escapes: Option<&Escapes<'d>>) -> Result<Scalar<'d>, Error> {
        self.decode_in(escapes).ok_or(Error::Invalid)
    }
    #[inline]
    fn number(self, escapes: &Escapes<'d>) -> Result<Option<f64>, Error> {
        self.input().number_in(Some(escapes))
    }
    #[inline]
    fn nullish(self) -> bool {
        Boxed::nullish(self)
    }
    #[inline]
    fn put_in(
        &mut self,
        value: Scalar<'d>,
        escapes: Option<&mut Escapes<'d>>,
    ) -> Result<(), Error> {
        // Successful inline encodings never own numeric escape rows.
        let next = Self::inline(value);
        if let Ok(word) = next
            && self.bits() >> 48 != NAN
        {
            *self = word;
            return Ok(());
        }
        self.replace_escape(
            next,
            escapes.and_then(|e| e.0.as_mut()).ok_or(Error::Limit)?,
        )
    }
    #[inline]
    fn assign_to<T: Slot<'d>>(self, dst: &mut T, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        dst.put_word(self, escapes)
    }
    #[inline]
    fn put_word(&mut self, word: Boxed<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        // A plain tagged word has no external root. Only the reserved
        // numerical escape tag needs a reference-count transition.
        if self.bits() >> 48 == NAN || word.bits() >> 48 == NAN {
            return self.replace_escape(Ok(word), escapes.0.as_mut().ok_or(Error::Limit)?);
        }
        *self = word;
        Ok(())
    }
    #[inline]
    fn rooted_value(self, escapes: &Escapes<'d>) -> Result<Option<(Scalar<'d>, Local<'d>)>, Error> {
        let Some(id) = self.root(escapes)? else {
            return Ok(None);
        };
        let value = match self.bits() >> 48 {
            super::OBJ => Scalar::Object(id),
            super::STR => Scalar::String(id),
            super::SYM => Scalar::Symbol(id),
            sign => Scalar::BigInt {
                negative: sign == super::NEG,
                words: id,
            },
        };
        Ok(Some((value, id)))
    }

    #[inline]
    fn input(self) -> Input<'d> {
        Input::Packed(self)
    }

    #[inline]
    fn write(&mut self, input: Input<'d>, escapes: &mut Escapes<'d>) -> Result<(), Error> {
        match input {
            Input::Wide(value) => self.put(value, escapes),
            Input::Packed(word) => self.put_word(word, escapes),
        }
    }
}

impl<'d> Boxed<'d> {
    /// The only stateful word transition. All keys here are internal. Ensure
    /// both owners and generations are current before changing the root count.
    #[cold]
    #[inline(never)]
    fn replace_escape(
        &mut self,
        candidate: Result<Self, u64>,
        table: &mut Heap<'d, Escape>,
    ) -> Result<(), Error> {
        let old = match self.escape() {
            Some(key) => Some((key, *table.get(key).ok_or(Error::Invalid)?)),
            None => None,
        };
        let next = match candidate {
            Ok(word) => {
                if self.bits() == word.bits() {
                    return Ok(());
                }
                if let Some(key) = word.escape() {
                    let entry = table.get_mut(key).ok_or(Error::Invalid)?;
                    entry.roots = entry.roots.checked_add(1).ok_or(Error::Limit)?;
                }
                word
            }
            Err(bits) => {
                let replacement = Escape { bits, roots: 1 };
                if let Some((key, entry)) = old {
                    if entry.bits == bits {
                        return Ok(());
                    }
                    if entry.roots == 1 {
                        // Reuse a full table's last live row without making a
                        // previously observed word name the new payload.
                        match table.renew(key, replacement) {
                            Ok(fresh) => {
                                *self = Self::tagged(NAN, fresh);
                                return Ok(());
                            }
                            Err(Error::Limit) => {} // Try another row before retiring this one.
                            Err(error) => return Err(error),
                        }
                    }
                }
                Self::tagged(NAN, table.insert(replacement)?)
            }
        };
        // Acquisition cannot remove the previous row. Releasing it is now
        // infallible, even when insertion moved the backing allocation.
        if let Some((key, entry)) = old {
            if entry.roots == 1 {
                table.remove(key).expect("old escape must still be live");
            } else {
                table.get_mut(key).expect("live escape").roots -= 1;
            }
        }
        *self = next;
        Ok(())
    }
}
