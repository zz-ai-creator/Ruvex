//! Only verified machine-code bytes cross the worker boundary. The VM
//! thread owns the executable mapping throughout compilation and promotion.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Instant,
};
type Job = JoinHandle<Option<(Vec<u8>, u64)>>;
pub(super) struct Tier {
    current: Mapping,
    source: Option<Region>,
    heat: u64,
    // One forward skip has an exact outcome in the existing fuel refund.
    // Multiple branches need separate edge counters, so stay unbiased.
    edge: Option<usize>,
    trace_stride: u64,
    samples: std::cell::Cell<(u64, u64)>,
    job: Option<Job>,
    busy: Arc<AtomicBool>,
}
impl Tier {
    pub(super) fn new(current: Mapping, r: &Region, busy: Arc<AtomicBool>) -> Self {
        let ops = r.instructions();
        let trace = r.disabled().enabled(80)
            && r.control_flow()
            && !r.side_exit()
            && !r.cyclic()
            && ops.last().is_some_and(|d| d.op != Return)
            && ops.len() <= 32
            && ops[..ops.len() - 1]
                .iter()
                .filter(|d| matches!(d.op, Jump | IfTrue | IfFalse))
                .count()
                == 1;
        let edge = if trace {
            ops[..ops.len() - 1]
                .iter()
                .position(|d| matches!(d.op, IfTrue | IfFalse) && d.displacement() > 0)
        } else if r.control_flow()
            && !r.cyclic()
            && ops.last().is_some_and(|d| d.op == Return)
            && ops[..ops.len() - 1]
                .iter()
                .filter(|d| matches!(d.op, IfTrue | IfFalse | Jump | Return))
                .count()
                == 1
        {
            ops.iter()
                .position(|d| matches!(d.op, IfTrue | IfFalse) && d.displacement() > 0)
        } else {
            None
        };
        Self {
            trace_stride: if trace {
                edge.map_or(0, |i| ops[i].displacement() as u64)
            } else {
                0
            },
            edge,
            samples: Default::default(),
            current,
            source: Some(r.clone()),
            heat: 0,
            job: None,
            busy,
        }
    }
    fn join(&mut self) -> Option<u64> {
        let job = self.job.take()?;
        let result = job.join();
        self.busy.store(false, Ordering::Release);
        let (code, ns) = result.ok()??;
        // Keep the original admission budget. A larger optimized mapping
        // would need a new reservation from the task.
        if code.len() > self.current.len {
            return None;
        }
        let mut optimized = Mapping::new(&code)?;
        if optimized.len != self.current.len {
            return None;
        }
        optimized.typed = self.current.typed;
        optimized.window = self.current.window;
        optimized.ns = self.current.ns.saturating_add(ns);
        self.current = optimized;
        Some(ns)
    }
}
impl Kernel for Tier {
    fn packable(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }
    fn image(&self) -> &[u8] {
        self.current.image()
    }
    fn bytes(&self) -> usize {
        self.current.len
    }
    fn compile_ns(&self) -> u64 {
        self.current.ns
    }
    fn run(&self, regs: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool) {
        let result = self.current.run(regs, cells, limit);
        if self.trace_stride > 0 && self.source.is_some() {
            let (count, skips) = self.samples.get();
            let taken = (regs[255] as u64 / self.trace_stride).min(result.0);
            self.samples
                .set((count.saturating_add(result.0), skips.saturating_add(taken)));
        } else if self.edge.is_some() && self.source.is_some() && result == (1, false) {
            let (n, skip) = self.samples.get();
            self.samples.set((
                n.saturating_add(1),
                skip.saturating_add(u64::from(regs[255] > 0.)),
            ));
        }
        result
    }
    fn run_window(&self, regs: &mut [f64; 256], bytes: &[u8; 512]) -> Option<(u64, bool)> {
        self.current.run_window(regs, bytes)
    }
    fn typed_windows(&self) -> bool {
        self.current.typed_windows()
    }
    fn run_typed(
        &self,
        regs: &mut [f64; 256],
        bytes: &[u8],
        kind: ViewKind,
    ) -> Option<(u64, bool)> {
        self.current.run_typed(regs, bytes, kind)
    }
    fn wide_windows(&self) -> bool {
        self.current.wide_windows()
    }
    fn run_span(&self, regs: &mut [f64; 256], bytes: &[u8]) -> Option<(u64, bool)> {
        self.current.run_span(regs, bytes)
    }
    fn trace_selected(&self) -> bool {
        let (n, skips) = self.samples.get();
        self.trace_stride > 0 && n >= 128 && skips.saturating_mul(10) >= n.saturating_mul(9)
    }
    fn observe(&mut self, n: u64, freeze: bool) -> Option<u64> {
        if freeze {
            self.source = None;
            return self.join();
        }
        if let Some(job) = &self.job {
            return if job.is_finished() { self.join() } else { None };
        }
        let source = self.source.as_ref()?;
        self.heat = self.heat.saturating_add(n);
        // Bigger functions amortize optimization after fewer entries.
        let (n, skips) = self.samples.get();
        let cold = self
            .edge
            .filter(|_| n >= 128 && skips.saturating_mul(10) >= n.saturating_mul(9))
            .map(|pc| pc + 1);
        let cold = cold.filter(|i| *i + 2 < source.instructions().len());
        let adaptive = source.disabled().enabled(54);
        let cost = source.disabled().enabled(76);
        let threshold = if cost
            && source.instructions().last().is_some_and(|d| d.op == Return)
            && source.instructions().len() <= 6
            && !source.control_flow()
        {
            // Avoid optimizing tiny compact leaves after a single burst.
            32768
        } else if cost && (source.cyclic() || source.period() > 0) {
            1024
        } else if adaptive && source.writes_capture() {
            32768
        } else if adaptive
            && source.instructions().len() <= 6
            && !source.control_flow()
            && source
                .instructions()
                .last()
                .is_some_and(|op| op.op == Return)
        {
            20000
        } else if adaptive && source.cyclic() {
            750
        } else if source.disabled().enabled(32) && source.writes_capture() {
            // A very short accumulator only amortizes optimizing its
            // register traffic if it recurs thousands of times.
            8192
        } else if cold.is_some() {
            1000
        } else if source.cyclic() {
            1500
        } else {
            5000
        };
        if self.heat < threshold
            && self.heat.saturating_mul(source.instructions().len() as u64)
                < if cost {
                    160000
                } else if adaptive {
                    120000
                } else {
                    50000
                }
        {
            return None;
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return None;
        }
        let r = self.source.take().unwrap();
        self.job = std::thread::Builder::new()
            .name("ruvex-opt".into())
            .spawn(move || {
                let t = Instant::now();
                let code = Backend::with_level(false, "speed")?.lower_linked(&r, None, cold)?;
                Some((code, t.elapsed().as_nanos() as u64))
            })
            .ok();
        if self.job.is_none() {
            self.busy.store(false, Ordering::Release)
        }
        None
    }
}
impl Drop for Tier {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            let _ = job.join();
            self.busy.store(false, Ordering::Release)
        }
    }
}

// Repack only our own verified, relocation-free Tier entries after all
// jobs have drained. No guest code or externally supplied image is used.
// A failed publication leaves the old mappings fully callable.
pub(super) fn repack(kernels: &mut [&mut dyn Kernel]) -> usize {
    fn flush(batch: &mut Vec<(&mut Mapping, usize)>, bytes: &mut Vec<u8>) -> usize {
        let mut saved = 0;
        if batch.len() > 1
            && let Some(mapping) = Mapping::new(bytes)
        {
            let owner = std::rc::Rc::new(mapping);
            saved = batch
                .iter()
                .map(|(k, _)| k.len)
                .sum::<usize>()
                .saturating_sub(owner.len);
            for (k, at) in batch.drain(..) {
                let alias = Mapping {
                    ptr: owner.ptr.wrapping_add(at),
                    owner: Some(owner.clone()),
                    image_len: k.image_len,
                    typed: k.typed,
                    window: k.window,
                    ns: k.ns,
                    len: k.len,
                    child: None,
                };
                *k = alias;
            }
        }
        batch.clear();
        bytes.clear();
        saved
    }
    let mut batch = Vec::new();
    let mut bytes = Vec::<u8>::new();
    let mut saved = 0;
    for k in kernels {
        let Some(tier) = k.packable().and_then(|v| v.downcast_mut::<Tier>()) else {
            continue;
        };
        let m = &mut tier.current;
        if tier.job.is_some()
            || tier.source.is_some()
            || m.owner.is_some()
            || m.child.is_some()
            || m.image_len > 2048
        {
            continue;
        }
        if bytes.len().next_multiple_of(64) + m.image_len > 4096 {
            saved += flush(&mut batch, &mut bytes);
        }
        let offset = bytes.len().next_multiple_of(64);
        bytes.resize(offset, 0);
        bytes.extend_from_slice(m.image());
        batch.push((m, offset));
    }
    saved + flush(&mut batch, &mut bytes)
}
