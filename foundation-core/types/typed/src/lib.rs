//! Fixed byte storage with checked, borrowed typed views. Offsets count
//! bytes from the beginning of the supplied buffer. Lengths and indices
//! count elements. Byte order is explicit even on a single target.
//!
//! The caller supplies converted Number or BigInt values. Object coercion,
//! buffer detachment, resizing and shared-memory operations are outside this
//! layer. Exclusive Rust borrows prevent a live reader racing a writer.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use crate::identity::Error;
use crate::primitive::{Binary, to_uint32};
use alloc::vec::Vec;
use core::ops::Range;
use ruvex_identity as identity;
use ruvex_number::primitive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

/// Both BigInt forms carry the low 64 bits without a binary64 conversion.
/// The destination's signedness determines how to interpret them on read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f64),
    BigInt(i64),
    BigUint(u64),
}

// The discriminant is log2(bytes per element). All four widths use the
// same byte-aligned codecs as borrowed lanes, even for unaligned buffers.
#[derive(Clone, Copy)]
enum Width {
    Byte = 0,
    Half = 1,
    Word = 2,
    Double = 3,
}

impl Kind {
    const fn storage(self) -> Width {
        use Kind::*;
        match self {
            Int8 | Uint8 | Uint8Clamped => Width::Byte,
            Int16 | Uint16 | Float16 => Width::Half,
            Int32 | Uint32 | Float32 => Width::Word,
            Float64 | BigInt64 | BigUint64 => Width::Double,
        }
    }

    pub const fn width(self) -> usize {
        1 << self.storage() as usize
    }

    pub const fn is_bigint(self) -> bool {
        matches!(self, Self::BigInt64 | Self::BigUint64)
    }

    #[inline]
    fn read(self, bytes: &[u8], index: usize, endian: Endian) -> Result<Value, Error> {
        use Kind::*;
        #[inline]
        fn load<T: Lane>(bytes: &[u8], index: usize, endian: Endian) -> Result<T, Error> {
            let lane = T::chunks(bytes).get(index).ok_or(Error::Invalid)?;
            Ok(T::read(*lane, endian))
        }
        Ok(Value::Number(match self {
            Int8 => f64::from(load::<i8>(bytes, index, endian)?),
            Uint8 | Uint8Clamped => f64::from(load::<u8>(bytes, index, endian)?),
            Int16 => f64::from(load::<i16>(bytes, index, endian)?),
            Uint16 => f64::from(load::<u16>(bytes, index, endian)?),
            Int32 => f64::from(load::<i32>(bytes, index, endian)?),
            Uint32 => f64::from(load::<u32>(bytes, index, endian)?),
            Float16 => expand_half(load::<Float16Bits>(bytes, index, endian)?.0),
            Float32 => f64::from(load::<f32>(bytes, index, endian)?),
            Float64 => load::<f64>(bytes, index, endian)?,
            BigInt64 => return Ok(Value::BigInt(load::<i64>(bytes, index, endian)?)),
            BigUint64 => return Ok(Value::BigUint(load::<u64>(bytes, index, endian)?)),
        }))
    }

    #[inline]
    fn write(
        self,
        bytes: &mut [u8],
        index: usize,
        endian: Endian,
        value: Value,
    ) -> Result<(), Error> {
        use Kind::*;
        #[inline]
        fn store<T: Lane>(
            bytes: &mut [u8],
            index: usize,
            endian: Endian,
            value: T,
        ) -> Result<(), Error> {
            let lane = T::chunks_mut(bytes).get_mut(index).ok_or(Error::Invalid)?;
            *lane = value.write(endian);
            Ok(())
        }
        let x = match value {
            Value::BigInt(n) if self.is_bigint() => return store(bytes, index, endian, n),
            Value::BigUint(n) if self.is_bigint() => return store(bytes, index, endian, n),
            Value::Number(n) => n,
            _ => return Err(Error::Invalid),
        };
        // Signed and unsigned integers store the same low bits.
        match self {
            Int8 | Uint8 => store(bytes, index, endian, to_uint32(x) as u8),
            Int16 | Uint16 => store(bytes, index, endian, to_uint32(x) as u16),
            Int32 | Uint32 => store(bytes, index, endian, to_uint32(x)),
            Uint8Clamped => store(bytes, index, endian, clamp_byte(x)),
            Float16 => store(bytes, index, endian, Float16Bits(round_half(x))),
            Float32 => store(bytes, index, endian, x as f32),
            Float64 => store(bytes, index, endian, x),
            BigInt64 | BigUint64 => Err(Error::Invalid),
        }
    }
}

fn low_f32(x: f32) -> u32 {
    // Shift a fixed-point significand once. Exponents outside 0..55
    // produce zero after truncation modulo 2^32, including NaN and infinity.
    let bits = x.to_bits();
    let exponent = ((bits >> 23) & 255).wrapping_sub(127);
    let significand = (bits & 0x7f_ffff) | 0x80_0000;
    let shifted = (u64::from(significand) << 32).wrapping_shr(55u32.wrapping_sub(exponent));
    let low = if exponent < 55 { shifted as u32 } else { 0 };
    if bits >> 31 != 0 {
        low.wrapping_neg()
    } else {
        low
    }
}

#[inline]
fn clamp_byte(x: f64) -> u8 {
    // max maps NaN to zero. At 2^52 the binary64 spacing is one,
    // so addition rounds to nearest even and the low byte is the result.
    #[allow(clippy::manual_clamp)]
    let bounded = x.max(0.0).min(255.0);
    (bounded + 4_503_599_627_370_496.0).to_bits() as u8
}

// Round binary64 directly to binary16. Going through binary32 can lose
// which side of a binary16 midpoint the input occupied.
fn round_half(x: f64) -> u16 {
    let bits = x.to_bits();
    let sign = (bits >> 48) as u16 & 0x8000;
    let magnitude = bits & (u64::MAX >> 1);
    if magnitude >= (1039u64 << 52) {
        if magnitude > f64::INFINITY.to_bits() {
            let payload = (magnitude >> 42) as u16 & 1023;
            return sign | 0x7c00 | payload.max(1);
        }
        return sign | 0x7c00;
    }
    // Subtract the bias difference and add half a unit minus one,
    // including the last retained bit so exact ties round to even.
    let odd = (magnitude >> 42) & 1;
    let rounded = (magnitude + odd).wrapping_sub((1008u64 << 52) - ((1u64 << 41) - 1));
    // At 2^28 the spacing is exactly one binary16 subnormal unit.
    let tiny = (f64::from_bits(magnitude) + 268_435_456.0).to_bits() as u16;
    sign | if magnitude < (1009u64 << 52) {
        tiny
    } else {
        (rounded >> 42) as u16
    }
}

fn expand_half(bits: u16) -> f64 {
    let sign = u64::from(bits & 0x8000) << 48;
    let exponent = u64::from((bits >> 10) & 31);
    let fraction = bits & 0x3ff;
    let magnitude = match exponent {
        0 => (f64::from(fraction) / 16_777_216.0).to_bits(),
        31 => (0x7ffu64 << 52) | (u64::from(fraction) << 42),
        _ => ((exponent + 1023 - 15) << 52) | (u64::from(fraction) << 42),
    };
    f64::from_bits(sign | magnitude)
}

impl Endian {
    /// Byte order of this build's target. File and wire formats should
    /// select an explicit order instead.
    pub const NATIVE: Self = if cfg!(target_endian = "little") {
        Self::Little
    } else {
        Self::Big
    };
}

/// Checked against the actual buffer at the point of use.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Region {
    pub kind: Kind,
    pub endian: Endian,
    pub byte_offset: usize,
    pub len: usize,
}

impl Region {
    pub const fn new(kind: Kind, endian: Endian, byte_offset: usize, len: usize) -> Self {
        Self {
            kind,
            endian,
            byte_offset,
            len,
        }
    }

    fn span(self, bytes: usize) -> Result<Range<usize>, Error> {
        let width = self.kind.width();
        if self.byte_offset & (width - 1) != 0 {
            return Err(Error::Invalid);
        }
        let available = bytes.checked_sub(self.byte_offset).ok_or(Error::Invalid)?;
        if self.len > available >> self.kind.storage() as usize {
            return Err(Error::Invalid);
        }
        Ok(self.byte_offset..self.byte_offset + self.len * width)
    }
}

fn reserve(len: usize, limit: usize) -> Result<Vec<u8>, Error> {
    if len > limit || len > isize::MAX as usize {
        return Err(Error::Limit);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| Error::Allocation)?;
    if bytes.capacity() > limit {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

/// Fixed-length, zero-initialized backing store. Only slices can be borrowed.
#[derive(Debug)]
pub struct Buffer(Vec<u8>);

impl Buffer {
    pub fn new(byte_len: usize, byte_limit: usize) -> Result<Self, Error> {
        let mut bytes = reserve(byte_len, byte_limit)?;
        bytes.resize(byte_len, 0);
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    pub fn retained_bytes(&self) -> usize {
        self.0.capacity()
    }

    pub fn view(
        &self,
        kind: Kind,
        endian: Endian,
        byte_offset: usize,
        len: usize,
    ) -> Result<View<'_>, Error> {
        View::new(&self.0, kind, endian, byte_offset, len)
    }

    pub fn view_mut(
        &mut self,
        kind: Kind,
        endian: Endian,
        byte_offset: usize,
        len: usize,
    ) -> Result<ViewMut<'_>, Error> {
        ViewMut::new(&mut self.0, kind, endian, byte_offset, len)
    }

    /// Copy equal element counts using the original source contents. A change
    /// of kind across overlapping byte ranges requires a bounded snapshot.
    /// Same-kind copies preserve every bit, including NaN payloads.
    pub fn copy(&mut self, dst: Region, src: Region, scratch_limit: usize) -> Result<(), Error> {
        let to = dst.span(self.0.len())?;
        let from = src.span(self.0.len())?;
        if dst.len != src.len || dst.kind.is_bigint() != src.kind.is_bigint() {
            return Err(Error::Invalid);
        }
        if dst.kind == src.kind {
            self.0.copy_within(from, to.start);
            reorder(&mut self.0[to], dst.kind, dst.endian, src.endian);
            return Ok(());
        }
        let mut snapshot;
        let (target, source) = if to.end <= from.start {
            let (left, right) = self.0.split_at_mut(from.start);
            (&mut left[to], &right[..from.len()])
        } else if from.end <= to.start {
            let (left, right) = self.0.split_at_mut(to.start);
            (&mut right[..to.len()], &left[from])
        } else {
            snapshot = reserve(from.len(), scratch_limit)?;
            snapshot.extend_from_slice(&self.0[from]);
            (&mut self.0[to], &snapshot[..])
        };
        convert(target, dst.kind, dst.endian, source, src.kind, src.endian)
    }
}

fn reorder(bytes: &mut [u8], kind: Kind, dst: Endian, src: Endian) {
    if dst == src {
        return;
    }
    match kind.storage() {
        Width::Byte => (),
        Width::Half => reverse::<2>(bytes),
        Width::Word => reverse::<4>(bytes),
        Width::Double => reverse::<8>(bytes),
    }
}

#[inline]
fn reverse<const N: usize>(bytes: &mut [u8]) {
    let (lanes, tail) = bytes.as_chunks_mut::<N>();
    debug_assert!(tail.is_empty());
    for lane in lanes {
        lane.reverse();
    }
}

// Both ranges and content families have already been validated. No conversion
// between two Number kinds or two BigInt kinds can fail midway through a copy.
fn convert(
    dst: &mut [u8],
    to: Kind,
    dst_endian: Endian,
    src: &[u8],
    from: Kind,
    src_endian: Endian,
) -> Result<(), Error> {
    use Kind::*;
    // Equal-width integer copies preserve low bits, except when a
    // negative signed byte must clamp to zero.
    if matches!(
        (from, to),
        (Int8 | Uint8 | Uint8Clamped, Int8 | Uint8)
            | (Uint8, Uint8Clamped)
            | (Int16 | Uint16, Int16 | Uint16)
            | (Int32 | Uint32, Int32 | Uint32)
            | (BigInt64 | BigUint64, BigInt64 | BigUint64)
    ) {
        dst.copy_from_slice(src);
        reorder(dst, to, dst_endian, src_endian);
        return Ok(());
    }
    // Dispatch once per span. The codecs use byte arrays even for unaligned slices.
    #[inline]
    fn numbers<S: Lane>(
        src: &[u8],
        dst: &mut [u8],
        (se, de): (Endian, Endian),
        to: Kind,
        decode: impl Fn(S) -> f64,
        low: impl Fn(S) -> u32,
        byte: impl Fn(S) -> u8,
    ) {
        let source = S::chunks(src);
        macro_rules! write {
            ($ty:ty,$encode:expr) => {{
                let target = <$ty as native::Codec>::chunks_mut(dst);
                debug_assert_eq!(target.len(), source.len());
                for (&input, output) in source.iter().zip(target) {
                    let n = S::read(input, se);
                    *output = <$ty as native::Codec>::write(($encode)(n), de);
                }
            }};
        }
        match to {
            Int8 | Uint8 => write!(u8, |x| low(x) as u8),
            Int16 | Uint16 => write!(u16, |x| low(x) as u16),
            Int32 | Uint32 => write!(u32, low),
            Uint8Clamped => write!(u8, byte),
            Float16 => write!(Float16Bits, |x| Float16Bits::from_number(decode(x))),
            Float32 => write!(f32, |x| decode(x) as f32),
            Float64 => write!(f64, decode),
            BigInt64 | BigUint64 => unreachable!(),
        }
    }
    // Integer inputs are exact. Widening to u32 sign-extends signed
    // inputs before narrowing, and clamped destinations need no rounding.
    macro_rules! read_integer {
        ($ty:ty) => {
            numbers::<$ty>(
                src,
                dst,
                (src_endian, dst_endian),
                to,
                f64::from,
                |x| x as u32,
                |x| i64::from(x).clamp(0, 255) as u8,
            )
        };
    }
    match from {
        Int8 => read_integer!(i8),
        Uint8 | Uint8Clamped => read_integer!(u8),
        Int16 => read_integer!(i16),
        Uint16 => read_integer!(u16),
        Int32 => read_integer!(i32),
        Uint32 => read_integer!(u32),
        Float16 => numbers(
            src,
            dst,
            (src_endian, dst_endian),
            to,
            Float16Bits::to_number,
            Float16Bits::low_word,
            |x| clamp_byte(x.to_number()),
        ),
        Float32 => numbers::<f32>(
            src,
            dst,
            (src_endian, dst_endian),
            to,
            f64::from,
            low_f32,
            |x| clamp_byte(f64::from(x)),
        ),
        Float64 => numbers::<f64>(
            src,
            dst,
            (src_endian, dst_endian),
            to,
            core::convert::identity,
            to_uint32,
            clamp_byte,
        ),
        BigInt64 | BigUint64 => unreachable!(),
    }
    Ok(())
}

/// A validated contiguous span. The backing slice fixes the borrow mode.
#[derive(Debug, Clone, Copy)]
pub struct Typed<B> {
    bytes: B,
    kind: Kind,
    endian: Endian,
}
pub type View<'a> = Typed<&'a [u8]>;
pub type ViewMut<'a> = Typed<&'a mut [u8]>;

impl<B: AsRef<[u8]>> Typed<B> {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn endian(&self) -> Endian {
        self.endian
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    pub fn len(&self) -> usize {
        self.as_bytes().len() >> self.kind.storage() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.as_bytes().is_empty()
    }

    fn range(&self, start: usize, len: usize) -> Result<Range<usize>, Error> {
        if start > self.len() || len > self.len() - start {
            return Err(Error::Invalid);
        }
        let width = self.kind.width();
        Ok(start * width..(start + len) * width)
    }

    #[inline]
    pub fn get(&self, index: usize) -> Result<Value, Error> {
        self.kind.read(self.as_bytes(), index, self.endian)
    }

    /// Borrow the same span as native values of the matching lane type.
    /// The original view checked the offset and length. Chunking bytes
    /// needs no alignment guarantee about the address of the allocation.
    pub fn lanes<T: Lane>(&self) -> Result<Lanes<'_, T>, Error> {
        if !T::accepts(self.kind) {
            return Err(Error::Invalid);
        }
        Ok(Lanes {
            chunks: T::chunks(self.as_bytes()),
            endian: self.endian,
        })
    }
}

impl<'a> View<'a> {
    pub fn new(
        bytes: &'a [u8],
        kind: Kind,
        endian: Endian,
        byte_offset: usize,
        len: usize,
    ) -> Result<Self, Error> {
        let span = Region::new(kind, endian, byte_offset, len).span(bytes.len())?;
        Ok(Self {
            bytes: &bytes[span],
            kind,
            endian,
        })
    }
}

impl<'a> ViewMut<'a> {
    pub fn new(
        bytes: &'a mut [u8],
        kind: Kind,
        endian: Endian,
        byte_offset: usize,
        len: usize,
    ) -> Result<Self, Error> {
        let span = Region::new(kind, endian, byte_offset, len).span(bytes.len())?;
        Ok(Self {
            bytes: &mut bytes[span],
            kind,
            endian,
        })
    }

    #[inline]
    pub fn set(&mut self, index: usize, value: Value) -> Result<(), Error> {
        self.kind.write(self.bytes, index, self.endian, value)
    }

    /// Exclusively borrow the span for already converted native values.
    /// For guest Number and BigInt conversions use [`Self::set`].
    pub fn lanes_mut<T: Lane>(&mut self) -> Result<LanesMut<'_, T>, Error> {
        if !T::accepts(self.kind) {
            return Err(Error::Invalid);
        }
        Ok(LanesMut {
            chunks: T::chunks_mut(self.bytes),
            endian: self.endian,
        })
    }

    /// Load both Number operands, apply the primitive operation in binary64
    /// and perform the destination conversion exactly once. BigInt arithmetic
    /// requires an arbitrary-precision operator outside this layer.
    pub fn binary(&mut self, dst: usize, lhs: usize, op: Binary, rhs: usize) -> Result<(), Error> {
        let (Value::Number(a), Value::Number(b)) = (self.get(lhs)?, self.get(rhs)?) else {
            return Err(Error::Invalid);
        };
        self.set(dst, Value::Number(op.apply(a, b)))
    }

    pub fn copy_within(&mut self, src: Range<usize>, dst: usize) -> Result<(), Error> {
        let len = src.end.checked_sub(src.start).ok_or(Error::Invalid)?;
        let from = self.range(src.start, len)?;
        let to = self.range(dst, len)?;
        self.bytes.copy_within(from, to.start);
        Ok(())
    }

    /// Copy a disjoint borrowed source. Use [`Buffer::copy`] for overlapping
    /// views of different kinds in one backing allocation.
    #[inline]
    pub fn copy_from(&mut self, dst: usize, src: View<'_>) -> Result<(), Error> {
        if self.kind == src.kind {
            let offset = dst.checked_mul(self.kind.width()).ok_or(Error::Invalid)?;
            let end = offset.checked_add(src.bytes.len()).ok_or(Error::Invalid)?;
            let target = self.bytes.get_mut(offset..end).ok_or(Error::Invalid)?;
            target.copy_from_slice(src.bytes);
            reorder(target, self.kind, self.endian, src.endian);
            return Ok(());
        }
        if self.kind.is_bigint() != src.kind.is_bigint() {
            return Err(Error::Invalid);
        }
        let to = self.range(dst, src.len())?;
        let target = &mut self.bytes[to];
        convert(
            target,
            self.kind,
            self.endian,
            src.bytes,
            src.kind,
            src.endian,
        )
    }
}

/// Raw binary16 representation, including the sign and every NaN bit.
/// Conversion to and from Number is explicit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Float16Bits(pub u16);

impl Float16Bits {
    pub fn from_number(value: f64) -> Self {
        Self(round_half(value))
    }

    fn low_word(self) -> u32 {
        // A finite binary16 has at most 16 integer bits. Subnormals
        // and magnitudes below one truncate to zero.
        let bits = u32::from(self.0);
        let exponent = (bits >> 10) & 31;
        let significand = (bits & 1023) | 1024;
        let low = if exponent == 31 {
            0
        } else {
            (significand << 5) >> (30 - exponent)
        };
        if bits >> 15 != 0 {
            low.wrapping_neg()
        } else {
            low
        }
    }

    pub fn to_number(self) -> f64 {
        expand_half(self.0)
    }

    fn from_le_bytes(bytes: [u8; 2]) -> Self {
        Self(u16::from_le_bytes(bytes))
    }

    fn from_be_bytes(bytes: [u8; 2]) -> Self {
        Self(u16::from_be_bytes(bytes))
    }

    fn to_le_bytes(self) -> [u8; 2] {
        self.0.to_le_bytes()
    }

    fn to_be_bytes(self) -> [u8; 2] {
        self.0.to_be_bytes()
    }
}

/// Supported native representations are the matching signed and unsigned
/// integer types, f32, f64 and [`Float16Bits`]. The clamped byte view also
/// accepts u8, whose values are all in range. BigInt lanes use i64 and u64.
/// A same-width type with a different interpretation is rejected.
pub trait Lane: native::Codec {}
impl<T: native::Codec> Lane for T {}

// Seal the correspondence between kind, fixed byte width and conversion.
// Only complete spans from validated views reach the chunk constructors.
mod native {
    use super::{Endian, Float16Bits, Kind};

    pub trait Codec: Copy {
        type Bytes: Copy;
        fn accepts(kind: Kind) -> bool;
        fn chunks(bytes: &[u8]) -> &[Self::Bytes];
        fn chunks_mut(bytes: &mut [u8]) -> &mut [Self::Bytes];
        fn read(bytes: Self::Bytes, endian: Endian) -> Self;
        fn write(self, endian: Endian) -> Self::Bytes;
    }

    macro_rules! codec {
        ($ty:ty, $width:literal, $kind:pat) => {
            impl Codec for $ty {
                type Bytes = [u8; $width];

                fn accepts(kind: Kind) -> bool {
                    matches!(kind, $kind)
                }

                #[inline]
                fn chunks(bytes: &[u8]) -> &[Self::Bytes] {
                    let (slots, tail) = bytes.as_chunks::<$width>();
                    debug_assert!(tail.is_empty());
                    slots
                }

                #[inline]
                fn chunks_mut(bytes: &mut [u8]) -> &mut [Self::Bytes] {
                    let (slots, tail) = bytes.as_chunks_mut::<$width>();
                    debug_assert!(tail.is_empty());
                    slots
                }

                #[inline]
                fn read(bytes: Self::Bytes, endian: Endian) -> Self {
                    match endian {
                        Endian::Little => Self::from_le_bytes(bytes),
                        Endian::Big => Self::from_be_bytes(bytes),
                    }
                }

                #[inline]
                fn write(self, endian: Endian) -> Self::Bytes {
                    match endian {
                        Endian::Little => self.to_le_bytes(),
                        Endian::Big => self.to_be_bytes(),
                    }
                }
            }
        };
    }

    codec!(i8, 1, Kind::Int8);
    codec!(u8, 1, Kind::Uint8 | Kind::Uint8Clamped);
    codec!(i16, 2, Kind::Int16);
    codec!(u16, 2, Kind::Uint16);
    codec!(i32, 4, Kind::Int32);
    codec!(u32, 4, Kind::Uint32);
    codec!(i64, 8, Kind::BigInt64);
    codec!(u64, 8, Kind::BigUint64);
    codec!(Float16Bits, 2, Kind::Float16);
    codec!(f32, 4, Kind::Float32);
    codec!(f64, 8, Kind::Float64);
}

/// Shared, allocation-free access to complete lanes in a typed view.
#[derive(Clone, Copy)]
pub struct Lanes<'a, T: Lane> {
    chunks: &'a [T::Bytes],
    endian: Endian,
}

impl<'a, T: Lane> Lanes<'a, T> {
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn endian(&self) -> Endian {
        self.endian
    }

    #[inline]
    pub fn get(&self, index: usize) -> Result<T, Error> {
        let bytes = *self.chunks.get(index).ok_or(Error::Invalid)?;
        Ok(T::read(bytes, self.endian))
    }

    pub fn slice(&self, range: Range<usize>) -> Result<Self, Error> {
        Ok(Self {
            chunks: self.chunks.get(range).ok_or(Error::Invalid)?,
            endian: self.endian,
        })
    }

    /// Fixed-width byte arrays in storage order, including raw NaN payloads.
    pub fn as_chunks(&self) -> &'a [T::Bytes] {
        self.chunks
    }
}

/// Exclusive access to lanes in an existing typed view. Indices and
/// subranges count elements. A failed bounds check leaves all bytes intact.
pub struct LanesMut<'a, T: Lane> {
    chunks: &'a mut [T::Bytes],
    endian: Endian,
}

impl<T: Lane> LanesMut<'_, T> {
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn endian(&self) -> Endian {
        self.endian
    }

    pub fn as_read(&self) -> Lanes<'_, T> {
        Lanes {
            chunks: self.chunks,
            endian: self.endian,
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> Result<T, Error> {
        self.as_read().get(index)
    }

    #[inline]
    pub fn set(&mut self, index: usize, value: T) -> Result<(), Error> {
        let slot = self.chunks.get_mut(index).ok_or(Error::Invalid)?;
        *slot = value.write(self.endian);
        Ok(())
    }

    pub fn slice_mut(&mut self, range: Range<usize>) -> Result<LanesMut<'_, T>, Error> {
        Ok(LanesMut {
            chunks: self.chunks.get_mut(range).ok_or(Error::Invalid)?,
            endian: self.endian,
        })
    }

    /// Mutate complete lanes in storage byte order without numeric conversion.
    pub fn as_chunks_mut(&mut self) -> &mut [T::Bytes] {
        self.chunks
    }
}
