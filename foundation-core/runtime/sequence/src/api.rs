//! Fallible, bounded vector operations shared by the native components.
use super::Error;
use ruvex_memory::StdVec;

#[inline]
pub(crate) fn required(len: usize, additional: usize, limit: usize) -> Result<usize, Error> {
    len.checked_add(additional)
        .filter(|&n| n <= limit)
        .ok_or(Error::Limit)
}

#[inline]
pub(crate) fn reserve<T>(
    data: &mut StdVec<T>,
    additional: usize,
    limit: usize,
) -> Result<(), Error> {
    let need = required(data.len(), additional, limit)?;
    if need > data.capacity() {
        let target = ruvex_memory::grow_to::<T>(data.capacity(), need.max(4.min(limit)), limit)?;
        ruvex_memory::reserve_to(data, target, limit)?;
    }
    Ok(())
}

// Deref targets a slice, so mutation cannot bypass the length limit.
macro_rules! slice_traits {
    ([$($params:tt)*] $name:ty) => {
        impl<$($params)*> AsRef<[T]> for $name {
            fn as_ref(&self) -> &[T] { self }
        }
        impl<$($params)*> AsMut<[T]> for $name {
            fn as_mut(&mut self) -> &mut [T] { self }
        }
        impl<'a, $($params)*> IntoIterator for &'a $name {
            type Item = &'a T;
            type IntoIter = core::slice::Iter<'a, T>;
            fn into_iter(self) -> Self::IntoIter { self.iter() }
        }
        impl<'a, $($params)*> IntoIterator for &'a mut $name {
            type Item = &'a mut T;
            type IntoIter = core::slice::IterMut<'a, T>;
            fn into_iter(self) -> Self::IntoIter { self.iter_mut() }
        }
    };
}
pub(crate) use slice_traits;
