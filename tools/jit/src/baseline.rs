//! Leaf baseline emitter. There are no calls, branches, guest addresses
//! or dynamic displacements. The second buffer is always read-only.
use ruvex_bytecode::Op::{self, *};
use ruvex_vm::jit::Region;

#[cfg(target_arch = "x86_64")]
mod isa {
    use super::*;
    const REGS: u8 = if cfg!(windows) { 1 } else { 7 };
    const CELLS: u8 = if cfg!(windows) { 2 } else { 6 };
    // SSE2 scalar operation with xmm0 and a fixed disp32 memory operand.
    fn mem(v: &mut Vec<u8>, op: u8, base: u8, index: u8) {
        v.extend_from_slice(&[0xf2, 0x0f, op, 0x80 | base]);
        v.extend_from_slice(&(8 * u32::from(index)).to_le_bytes());
    }
    pub fn load(v: &mut Vec<u8>, cell: bool, i: u8) {
        mem(v, 0x10, if cell { CELLS } else { REGS }, i)
    }
    pub fn store(v: &mut Vec<u8>, i: u8) {
        mem(v, 0x11, REGS, i)
    }
    pub fn binary(v: &mut Vec<u8>, op: Op, i: u8) {
        mem(
            v,
            match op {
                Plus => 0x58,
                Minus => 0x5c,
                Times => 0x59,
                Quotient => 0x5e,
                _ => unreachable!(),
            },
            REGS,
            i,
        )
    }
    pub fn finish(v: &mut Vec<u8>) {
        v.extend_from_slice(&[0xb8, 2, 0, 0, 0, 0xc3])
    }
}
#[cfg(target_arch = "aarch64")]
mod isa {
    use super::*;
    fn word(v: &mut Vec<u8>, w: u32) {
        v.extend_from_slice(&w.to_le_bytes())
    }
    // LDR/STR Dn with imm12 scaled by 8. x0 = regs, x1 = cells.
    pub fn load(v: &mut Vec<u8>, cell: bool, i: u8) {
        word(
            v,
            0xfd400000 | (u32::from(i) << 10) | (u32::from(cell) << 5),
        )
    }
    pub fn store(v: &mut Vec<u8>, i: u8) {
        word(v, 0xfd000000 | (u32::from(i) << 10))
    }
    pub fn binary(v: &mut Vec<u8>, op: Op, i: u8) {
        word(v, 0xfd400001 | (u32::from(i) << 10));
        word(
            v,
            match op {
                Plus => 0x1e612800,
                Minus => 0x1e613800,
                Times => 0x1e610800,
                Quotient => 0x1e611800,
                _ => unreachable!(),
            },
        )
    }
    pub fn finish(v: &mut Vec<u8>) {
        word(v, 0x52800040);
        word(v, 0xd65f03c0)
    }
}

pub(super) fn emit(r: &Region) -> Option<Vec<u8>> {
    let (ret, ops) = r.instructions().split_last()?;
    if ret.op != Return
        || r.control_flow()
        || r.integer()
        || r.outputs() != [ret.a]
        || ops.len() > 32
    {
        return None;
    }
    let mut v = Vec::new();
    // The accumulator survives a store on both targets. Reuse it
    // when the very next instruction reads that exact slot.
    let mut last = None;
    for (i, d) in ops.iter().enumerate() {
        match d.op {
            GetLiteral | LoadCell => isa::load(&mut v, true, i as u8),
            Copy | Positive | ToNumeric if last == Some(d.b) => (),
            Copy | Positive | ToNumeric => isa::load(&mut v, false, d.b),
            Plus | Minus | Times | Quotient => {
                if last != Some(d.b) {
                    isa::load(&mut v, false, d.b);
                }
                isa::binary(&mut v, d.op, d.c);
            }
            _ => return None,
        }
        if !(last == Some(d.a) && d.a == d.b && matches!(d.op, Copy | Positive | ToNumeric)) {
            isa::store(&mut v, d.a);
        }
        last = Some(d.a);
    }
    isa::finish(&mut v);
    Some(v)
}

#[cfg(not(feature = "jit"))]
mod standalone {
    use super::emit;
    use crate::platform;
    use ruvex_vm::jit::{Compiler, Kernel, Region};
    pub struct Light;
    struct Page {
        ptr: *mut libc::c_void,
        len: usize,
        ns: u64,
    }
    impl Compiler for Light {
        fn compile(&mut self, r: &Region) -> Option<Box<dyn Kernel>> {
            let start = std::time::Instant::now();
            let (ptr, len) = platform::map(&emit(r)?)?;
            Some(Box::new(Page {
                ptr,
                len,
                ns: start.elapsed().as_nanos() as u64,
            }))
        }
    }
    impl Kernel for Page {
        fn bytes(&self) -> usize {
            self.len
        }
        fn compile_ns(&self) -> u64 {
            self.ns
        }
        fn run(&self, regs: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool) {
            if limit == 0 {
                return (0, false);
            }
            type Entry = unsafe extern "C" fn(*mut f64, *const f64) -> u64;
            // SAFETY: emit produces only straight-line C ABI leaves using
            // fixed in-bounds slots. The RX page and both windows stay live.
            unsafe {
                let f: Entry = core::mem::transmute(self.ptr);
                let result = f(regs.as_mut_ptr(), cells.as_ptr());
                (result >> 1, result & 1 != 0)
            }
        }
    }
    impl Drop for Page {
        fn drop(&mut self) {
            // SAFETY: unique ownership, no call can outlive the page.
            unsafe { platform::release(self.ptr, self.len) }
        }
    }
}
#[cfg(not(feature = "jit"))]
pub(super) use standalone::Light;
