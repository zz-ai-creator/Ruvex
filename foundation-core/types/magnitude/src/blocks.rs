use super::{BigInt, Digits, Error};
pub use ruvex_memory::compact::*;
#[inline(always)]
pub(super) fn finish<A: Policy>(
    size: usize,
    negative: bool,
    write: impl FnOnce(&mut [u32]) -> usize,
) -> Result<BigInt, Error> {
    let (lease, ()) = Lease::initialize::<A, _>(size, |out| (write(out), ()))?;
    Ok(BigInt {
        negative,
        digits: Digits::Block(lease),
    })
}
