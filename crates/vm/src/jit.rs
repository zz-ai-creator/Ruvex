//! Optional host compiler for closed, single-backedge numeric regions.
//! Kernels receive numeric copies or a bounded immutable Float64 window.
use super::*;
mod flow;
mod fusion;
mod shape;
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use ruvex_bytecode::Decoded;

/// Machine code is task local. Hosts must not reuse it across different regions.
pub trait Compiler {
    /// Only the embedding knows the identity of its own native builtins.
    fn unary_builtin(&self, _code: core::num::NonZeroU16) -> Option<u8> {
        None
    }
    /// Repack already frozen, backend-owned kernels. Report released bytes.
    fn repack(&mut self, _kernels: &mut [&mut dyn Kernel]) -> usize {
        0
    }
    fn compile(&mut self, region: &Region) -> Option<Box<dyn Kernel>>;
}

/// Fixed tags for checked read-only numeric windows. Layout is shared
/// by the guarded VM entry and the native load generator.
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum ViewKind {
    I8 = 1,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
}
impl ViewKind {
    pub const ALL: [Self; 7] = [
        Self::I8,
        Self::U8,
        Self::I16,
        Self::U16,
        Self::I32,
        Self::U32,
        Self::F32,
    ];
    pub fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            _ => 4,
        }
    }
}
/// Execute at most limit whole iterations. Return (iterations, backedge taken).
pub trait Kernel {
    fn packable(&mut self) -> Option<&mut dyn core::any::Any> {
        None
    }
    fn run(&self, values: &mut [f64; 256], cells: &[f64; 96], limit: u64) -> (u64, bool);
    /// Optional direct loads. The slice cannot escape this synchronous call.
    fn run_window(&self, _values: &mut [f64; 256], _bytes: &[u8; 512]) -> Option<(u64, bool)> {
        None
    }
    /// Optional validated whole groups of 64 unaligned Float64 values.
    fn run_span(&self, values: &mut [f64; 256], bytes: &[u8]) -> Option<(u64, bool)> {
        self.run_window(values, bytes.try_into().ok()?)
    }
    fn typed_windows(&self) -> bool {
        false
    }
    fn run_typed(
        &self,
        _regs: &mut [f64; 256],
        _bytes: &[u8],
        _kind: ViewKind,
    ) -> Option<(u64, bool)> {
        None
    }
    fn wide_windows(&self) -> bool {
        false
    }
    /// Report completed iterations, or drain all pending compilation
    /// when the host freezes this task. Returns successful promotion time.
    fn trace_selected(&self) -> bool {
        false
    }
    fn observe(&mut self, _n: u64, _freeze: bool) -> Option<u64> {
        None
    }
    /// Executable memory, including page rounding.
    fn bytes(&self) -> usize;
    /// Current installed entry, available only to an opt-in diagnostic visitor.
    fn image(&self) -> &[u8] {
        &[]
    }
    fn compile_ns(&self) -> u64 {
        0
    }
}

/// Per-task ablation controls. Cloned with the region for background tiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Disabled {
    pub phases: u64,
    pub experimental: u64,
    pub reload: bool,
    pub compact: bool,
    pub pair_loop: bool,
    pub fold_loop: bool,
    pub offset: bool,
    pub stride: bool,
    pub hybrid: bool,
    pub promotion: bool,
    pub small_inline: bool,
    pub parent: bool,
    pub unroll: bool,
    pub simd: bool,
    pub abi: bool,
    pub linked: bool,
    pub inline: bool,
    pub closure: bool,
    pub integer: bool,
    pub constants: bool,
    pub ranges: bool,
    pub property: bool,
    pub pic: bool,
}
#[inline(never)]
fn math_target(
    compiler: &dyn Compiler,
    code: core::num::NonZeroU16,
    disabled: Disabled,
    check: fn(core::num::NonZeroU16, f64) -> Option<Slot>,
) -> Option<usize> {
    let id = compiler.unary_builtin(code)?;
    if id > 6 || (id > 3 && !disabled.enabled(34)) {
        return None;
    }
    check(code, 1.)?;
    Some(usize::MAX - usize::from(id))
}
impl Disabled {
    pub fn enabled(self, phase: u32) -> bool {
        (20..=80).contains(&phase)
            && (!matches!(
                phase,
                31 | 32
                    | 36
                    | 38
                    | 39
                    | 42
                    | 44
                    | 47
                    | 53
                    | 54
                    | 56
                    | 58..=64
                    | 66..=68
                    | 75..=79
            ) || self.experimental & (1 << (phase - 20)) != 0)
            && (self.phases & (1 << (phase - 20))) == 0
    }
}
impl core::str::FromStr for Disabled {
    type Err = &'static str;
    fn from_str(list: &str) -> Result<Self, Self::Err> {
        let mut flags = Self::default();
        if !list.is_empty() {
            for name in list.split(',') {
                match name {
                    name if name.starts_with("+p") => {
                        let p = name[2..]
                            .parse::<u32>()
                            .ok()
                            .filter(|p| (20..=80).contains(p))
                            .ok_or("unknown experimental phase")?;
                        flags.experimental |= 1 << (p - 20);
                    }
                    "reload" => flags.reload = true,
                    "compact" => flags.compact = true,
                    "pair_loop" => flags.pair_loop = true,
                    "fold_loop" => flags.fold_loop = true,
                    "offset" => flags.offset = true,
                    "stride" => flags.stride = true,
                    "hybrid" => flags.hybrid = true,
                    "promotion" => flags.promotion = true,
                    "small_inline" => flags.small_inline = true,
                    "parent" => flags.parent = true,
                    "unroll" => flags.unroll = true,
                    "simd" => flags.simd = true,
                    "abi" => flags.abi = true,
                    "linked" => flags.linked = true,
                    "inline" => flags.inline = true,
                    "closure" => flags.closure = true,
                    "integer" => flags.integer = true,
                    "constants" => flags.constants = true,
                    "ranges" => flags.ranges = true,
                    "property" => flags.property = true,
                    "pic" => flags.pic = true,
                    name => {
                        let phase = name
                            .strip_prefix('p')
                            .and_then(|s| s.parse::<u32>().ok())
                            .filter(|p| (20..=80).contains(p))
                            .ok_or("unknown JIT optimization")?;
                        flags.phases |= 1 << (phase - 20);
                    }
                }
            }
        }
        Ok(flags)
    }
}

#[derive(Clone)]
pub struct Region {
    disabled: Disabled,
    ops: Vec<Decoded>,
    constants: Vec<f64>,
    inputs: Vec<u8>,
    outputs: Vec<u8>,
    cells: Vec<usize>,
    captured: Vec<usize>,
    undefined: Option<u8>,
    store: Option<Decoded>,
    inner_counter: Option<u8>,
    period: u8,
    field_update: bool,
    two_fields: bool,
    property_cell: bool,
    single_capture: bool,
    chain: bool,
    side_exit: bool,
    virtual_body: Option<u16>,
    update: Option<Decoded>,
    receiver: Option<Decoded>,
    integer: bool,
    control_flow: bool,
    cyclic: bool,
    booleans: Vec<u8>,
    linked: Option<Box<Region>>,
    inline: Option<(usize, usize)>,
}
impl Region {
    pub fn disabled(&self) -> Disabled {
        self.disabled
    }
    pub fn linked(&self) -> Option<&Region> {
        self.linked.as_deref()
    }
    pub fn writes_capture(&self) -> bool {
        self.store.is_some()
    }
    pub fn period(&self) -> u8 {
        self.period
    }
    pub fn integer(&self) -> bool {
        self.integer
    }
    pub fn side_exit(&self) -> bool {
        self.side_exit
    }
    pub fn cyclic(&self) -> bool {
        self.cyclic
    }
    pub fn control_flow(&self) -> bool {
        self.control_flow
    }
    pub fn instructions(&self) -> &[Decoded] {
        &self.ops
    }
    pub fn constants(&self) -> &[f64] {
        &self.constants
    }
    pub fn inputs(&self) -> &[u8] {
        &self.inputs
    }
    pub fn outputs(&self) -> &[u8] {
        &self.outputs
    }

    fn nested_counters(program: &Code<'_>, start: usize, rectangular: bool) -> Option<(u8, u8)> {
        use Op::*;
        let at = |i| program.at(start + i);
        let zero = at(0)?;
        let copy = at(1)?;
        let clear = at(2)?;
        let bound = at(3)?;
        let inner = copy.a;
        let outer = at(10)?.a;
        let slots = [inner, outer, zero.a, bound.a];
        if slots
            .iter()
            .enumerate()
            .any(|(i, x)| slots[..i].contains(x))
            || zero.op != Constant
            || program.constant(zero.bc())? != 0.
            || copy.op != Copy
            || copy.b != zero.a
            || clear.op != Empty
            || clear.a != zero.a
            || bound.op != LoadCell
        {
            return None;
        }
        for (pc, index, op, delta) in [
            (3, inner, IfFalse, 4),
            (7, inner, IfTrue, -4),
            (11, outer, IfTrue, -14),
        ] {
            let load = at(pc)?;
            let cmp = at(pc + 1)?;
            let jump = at(pc + 2)?;
            if load.op != LoadCell
                || ((pc != 11 || !rectangular) && load.bc() != bound.bc())
                || load.a != bound.a
                || cmp.op != Less
                || cmp.a != bound.a
                || cmp.b != index
                || cmp.c != bound.a
                || jump.op != op
                || jump.a != bound.a
                || jump.displacement() != delta
            {
                return None;
            }
            if pc != 3 {
                let inc = at(pc - 1)?;
                if inc.op != Increment || inc.a != index || inc.b != index {
                    return None;
                }
            }
        }
        Some((inner, zero.a))
    }

    fn decode(
        program: &Code<'_>,
        start: usize,
        end: usize,
        leaf: bool,
        callee: Option<usize>,
        disabled: Disabled,
    ) -> Option<Self> {
        use Op::*;
        let mut region = Self {
            disabled,
            ops: Vec::new(),
            constants: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            cells: Vec::new(),
            integer: false,
            control_flow: false,
            cyclic: false,
            captured: Vec::new(),
            undefined: None,
            store: None,
            inner_counter: None,
            period: 0,
            field_update: false,
            two_fields: false,
            property_cell: false,
            single_capture: false,
            chain: false,
            side_exit: false,
            virtual_body: None,
            update: None,
            receiver: None,
            booleans: Vec::new(),
            inline: None,
            linked: None,
        };
        let branch = program.at(end - 1)?;
        let cmp = program.at(end - 2)?;
        if !leaf
            && (!matches!(branch.op, IfTrue | IfFalse)
                || cmp.a != branch.a
                || !matches!(
                    cmp.op,
                    Less | AtMost | Greater | AtLeast | Equal | StrictEq | NotEqual | StrictNe
                ))
        {
            return None;
        }
        if !leaf
            && disabled.enabled(22)
            && !disabled.closure
            && !disabled.inline
            && program.at(start)?.op == FreshCells
        {
            if end - start == 16 && disabled.enabled(72) {
                return region.single_capture(program, start);
            }
            return region.virtual_capture(program, start, end);
        }
        if !leaf
            && end - start == 21
            && disabled.enabled(23)
            && !disabled.closure
            && !disabled.property
            && !disabled.inline
            && program.at(start)?.op == LoadCell
            && program.at(start + 2)?.op == Get
        {
            return region.chain(program, start);
        }
        if !leaf
            && !disabled.property
            && callee.is_none()
            && disabled.enabled(49)
            && (end - start == 8 || disabled.enabled(70) && end - start == 12)
            && program.at(start)?.op == Text
        {
            if end - start == 12 {
                return region.double_write(program, start);
            }
            return region.field_write(program, start);
        }
        if !leaf
            && !disabled.property
            && !disabled.pic
            && disabled.enabled(48)
            && matches!(end - start, 11 | 12)
            && program.at(end - 7)?.op == Get
            && let Some(target) = callee
        {
            return region.periodic(program, start, end, target);
        }
        // Fold a side-effect-free inner count into the outer stride.
        // Both loads must stay invariant for the entire entry.
        if !leaf
            && !disabled.stride
            && end - start == 14
            && callee.is_none()
            && let Some((counter, temp)) =
                Self::nested_counters(program, start, disabled.enabled(45))
        {
            let mut outer = Self::decode(program, end - 4, end, false, None, disabled)?;
            outer.inner_counter = Some(counter);
            outer.undefined = Some(temp);
            return Some(outer);
        }
        if (start..end - 2).any(|pc| {
            program
                .at(pc)
                .is_some_and(|d| matches!(d.op, IfTrue | IfFalse | Jump))
        }) {
            return region.forward(program, start, end);
        }
        let mut first = start;
        // A cell receiver is consumed immediately. The same temporary holds
        // the resulting number at every observable loop boundary.
        if !leaf
            && callee.is_none()
            && !disabled.property
            && (disabled.enabled(69) || disabled.enabled(74))
            && end - start >= 5
        {
            let load = program.at(start)?;
            let get = program.at(start + 1)?;
            if load.op == LoadCell && get.op == GetLiteral && get.b == load.a && get.a == load.a {
                region.property_cell = true;
                region.ops.push(Decoded {
                    op: LoadCell,
                    ..load
                });
                region.constants.push(0.);
                region.outputs.push(get.a);
                first += 2;
            }
        }
        if let Some(target) = callee {
            // The implicit receiver is overwritten by the final comparison.
            // No generated instruction may observe its temporary undefined value.
            let load = program.at(start)?;
            let method = load.op == Copy;
            let base = start + usize::from(method);
            let empty = program.at(start + 1)?;
            let a = if method {
                let get = program.at(start + 2)?;
                // Receiver and key are dead by the backedge. No other
                // writes to the source object or observable calls are allowed.
                if get.op != Get
                    || get.a >= 237
                    || get.b != get.a + 1
                    || get.c != get.a + 2
                    || load.a != get.b
                    || empty.op != Text
                    || empty.a != get.c
                    || (start..end - 1).any(|i| program.at(i).is_none_or(|d| d.a == load.b))
                {
                    return None;
                }
                get.a
            } else {
                load.a
            };
            // Up to six register arguments share the private ABI window.
            // Reject reads from any temporary overwritten during setup.
            let (pc, argc) = Self::arguments(program, base + 2, end, method, disabled)?;
            let call = program.at(pc)?;
            first = pc + 1;
            if (disabled.abi && argc > 1)
                || a >= 234
                || (argc > 4 && a > 232)
                || (!method && (empty.op != Empty || empty.a != a + 1))
                || (method && argc == 0)
                || branch.a != a + 1
                || call.op != Call
                || call.a != a
                || call.b != a
                || call.c != argc
                || first > end - 2
            {
                return None;
            }
            let mut pos = base + 2;
            for i in 0..argc {
                let mut arg = program.at(pos)?;
                pos += 1;
                if arg.op == LoadCell {
                    // A cell-loaded receiver is invariant for this pure call.
                    // Keep the object out of the numeric ABI.
                    if argc != 1
                        || arg.a != a + 2
                        || load.op != LoadCell
                        || target >= usize::MAX - 8
                        || first + 5 != end
                        || program.at(first)?.op != Plus
                        || program.at(first)?.c != a
                        || program.at(first)?.b != program.at(first)?.a
                        || program.at(first + 1)?.op != Increment
                        || (first..end).any(|pc| {
                            program.at(pc).is_none_or(|d| {
                                [d.a, d.b, d.c].contains(&arg.a) && d.op != LoadCell || d.a == arg.a
                            })
                        })
                    {
                        return None;
                    }
                    region.receiver = Some(arg);
                    continue;
                }
                if arg.op == Constant
                    && disabled.enabled(71)
                    && matches!(program.at(pos)?.op, Call | Copy | Constant)
                {
                    if arg.a != a + 2 + i {
                        return None;
                    }
                    region.ops.extend([
                        arg,
                        Decoded {
                            op: Copy,
                            a: 242 + i,
                            b: arg.a,
                            c: 0,
                        },
                    ]);
                    region.constants.extend([program.constant(arg.bc())?, 0.]);
                    region.outputs.push(arg.a);
                    continue;
                }
                if arg.op == Constant {
                    let add = program.at(pos)?;
                    pos += 1;
                    if arg.a != a + 2 + i || add.a != arg.a || add.c != arg.a {
                        return None;
                    }
                    region.ops.push(arg);
                    region.constants.push(program.constant(arg.bc())?);
                    arg = add;
                }
                if arg.a != a + 2 + i || arg.b >= 240 || (a..a + 2 + argc).contains(&arg.b) {
                    return None;
                }
                if !region.inputs.contains(&arg.b) {
                    region.inputs.push(arg.b)
                }
                region.outputs.push(arg.a);
                region.ops.extend([
                    arg,
                    Decoded {
                        op: Copy,
                        a: 242 + i,
                        b: arg.a,
                        c: 0,
                    },
                ]);
                region.constants.extend([0.; 2]);
            }
            region.outputs.push(a);
            // High sentinels are outside the u32 bytecode address space
            // on a 64-bit host. No guest value is used as a code address.
            if target >= usize::MAX - 6 {
                if argc != 1 {
                    return None;
                }
                region.inline = Some((target, 0));
                region.ops.push(Decoded {
                    op: Call,
                    a,
                    b: 242,
                    c: (usize::MAX - target) as u8,
                });
                region.constants.push(0.);
            } else {
                let ret = (target..target + 32)
                    .find(|&i| program.at(i).is_some_and(|d| d.op == Return))?;
                region.inline = Some((target, ret + 1 - target));
                if ret == target + 1
                    && program.at(target)?.op == Empty
                    && program.at(target)?.a == program.at(ret)?.a
                {
                    if region.receiver.is_some() {
                        return None;
                    }
                    region.undefined = Some(a);
                } else {
                    let inner = Self::decode(program, target, ret + 1, true, None, disabled)?;
                    if inner.store.is_some()
                        && disabled.enabled(23)
                        && !disabled.closure
                        && load.op == LoadCell
                    {
                        return region.mutable_capture(program, first, end, &inner);
                    }
                    if ((load.op == Closure || disabled.closure) && !inner.cells.is_empty())
                        || (region.receiver.is_none()
                            && inner.ops.iter().any(|d| d.op == GetLiteral))
                        || (region.receiver.is_some()
                            && (!inner.inputs.is_empty()
                                || inner.cells.is_empty()
                                || inner.cells.iter().any(|&i| {
                                    inner.ops[i].op != GetLiteral || inner.ops[i].b != 2
                                })))
                        || inner.control_flow
                        || inner.store.is_some()
                        || inner.inputs.iter().any(|x| !(2..2 + argc).contains(x))
                        || inner.ops.len() + end - start > 96
                    {
                        return None;
                    }
                    // Keep larger closed numeric functions out of line. The
                    // last 16 numeric slots form the private child ABI window.
                    let inline_limit = if disabled.enabled(46)
                        && (2..=3).contains(&argc)
                        && !disabled.small_inline
                        && !inner.control_flow
                        && inner.cells.is_empty()
                        && inner.ops.iter().all(|d| {
                            matches!(d.op, Plus | Minus | Times | Copy | Constant | Return)
                        }) {
                        32
                    } else if argc > 1 && !disabled.small_inline {
                        16
                    } else {
                        8
                    };
                    if !disabled.linked
                        && argc > 0
                        // Avoid marshalling a multi-argument call for a small body.
                        && inner.ops.len() > inline_limit
                        && inner.cells.is_empty()
                        && !inner.inputs.is_empty()
                        && inner.outputs[0] < 16
                    {
                        region.ops.push(Decoded {
                            op: Call,
                            a,
                            b: 242,
                            c: inner.outputs[0],
                        });
                        region.constants.push(0.);
                        region.linked = Some(Box::new(inner));
                    } else {
                        for (&word, &k) in inner.ops.iter().zip(&inner.constants) {
                            let mut d = word;
                            d.a = d.a.checked_add(240)?;
                            match d.op {
                                Constant => (),
                                GetLiteral if region.receiver.is_some() => {
                                    d.op = LoadCell;
                                    region.captured.push(region.ops.len());
                                }
                                LoadCell => region.captured.push(region.ops.len()),
                                _ => {
                                    d.b = d.b.checked_add(240)?;
                                    d.c = d.c.checked_add(240)?
                                }
                            }
                            region.ops.push(d);
                            region.constants.push(k);
                        }
                        region.ops.push(Decoded {
                            op: Copy,
                            a,
                            b: inner.outputs[0].checked_add(240)?,
                            c: 0,
                        });
                        region.constants.push(0.);
                    }
                }
            }
        }
        for pc in first..end - 1 {
            let mut d = program.at(pc)?;
            // A successful store followed by an immediate read of the same
            // cell yields the stored number. Keep a copy for exact fuel.
            if leaf
                && pc == end - 2
                && let Some(store) = region.store
            {
                if d.op != LoadCell || d.bc() != store.bc() || d.a != store.a {
                    return None;
                }
                d.op = Copy;
                d.b = store.a;
            }
            if callee.is_some() && d.a.max(d.b).max(d.c) >= 240 {
                return None;
            }
            let mut constant = 0.;
            let reads = match d.op {
                GetLiteral
                    if !disabled.property && leaf && d.b >= 2 && !region.outputs.contains(&d.b) =>
                {
                    // A property may only read an unmodified argument. It is
                    // checked afresh before the side-effect-free kernel runs.
                    region.cells.push(region.ops.len());
                    0
                }
                GetLiteral if !disabled.property && !leaf && pc == start && callee.is_none() => {
                    // The region is effect-free and must not reassign the receiver.
                    if (start..end - 1).any(|i| program.at(i).is_none_or(|op| op.a == d.b)) {
                        return None;
                    }
                    0
                }
                Get if !leaf && pc == start && end - start == 5 => {
                    let inc = program.at(start + 2)?;
                    if program.at(start + 1)?.op != Plus
                        || inc.op != Increment
                        || inc.a != inc.b
                        || inc.a != d.c
                        || cmp.op != Less
                        || cmp.b != inc.a
                        || branch.op != IfTrue
                        || [d.a, program.at(start + 1)?.a, cmp.a]
                            .iter()
                            .any(|x| [d.b, inc.a, cmp.c].contains(x))
                        || [d.b, cmp.c].contains(&inc.a)
                    {
                        return None;
                    }
                    0
                }
                Constant => {
                    constant = program.constant(d.bc())?;
                    0
                }
                // Only a terminal store of the result can be committed atomically.
                StoreCell
                    if leaf
                        && region.store.is_none()
                        && d.a == branch.a
                        && (pc == end - 2
                            || (!disabled.reload
                                && pc == end - 3
                                && cmp.op == LoadCell
                                && cmp.bc() == d.bc())) =>
                {
                    region.store = Some(d);
                    continue;
                }
                LoadCell => {
                    region.cells.push(region.ops.len());
                    0
                }
                BitNot | Copy | ToNumeric | Positive | Increment | Decrement | Negate => 1,
                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight | LogicalRight | Plus | Minus
                | Times | Quotient => 2,
                _ if !leaf && pc == end - 2 => 2,
                _ => return None,
            };
            if let Some(a) = region.undefined
                && (a == d.a || [d.b, d.c].into_iter().take(reads).any(|b| b == a))
            {
                return None;
            }
            for r in [d.b, d.c].into_iter().take(reads) {
                if !region.outputs.contains(&r) && !region.inputs.contains(&r) {
                    region.inputs.push(r);
                }
            }
            if !matches!(d.op, IfFalse | Jump)
                && (leaf || pc != end - 2)
                && !region.outputs.contains(&d.a)
            {
                region.outputs.push(d.a);
            }
            region.ops.push(d);
            region.constants.push(constant);
        }
        // The comparison writes a Boolean, never a numeric loop-carried input.
        if leaf {
            if !region.outputs.contains(&branch.a) && !region.inputs.contains(&branch.a) {
                region.inputs.push(branch.a)
            }
            region.outputs.clear();
            region.outputs.push(branch.a);
            region.ops.push(branch);
            return Some(region);
        }
        if region.inputs.contains(&branch.a) {
            return None;
        }
        region.outputs.retain(|r| *r != branch.a);
        region.ops.push(branch);
        Some(region)
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub compiled: u64,
    pub compile_ns: u64,
    pub rejected: u64,
    pub guard_misses: u64,
    pub entries: u64,
    pub iterations: u64,
    pub code_bytes: usize,
    pub fuel_exits: u64,
    pub leaf_calls: u64,
    /// Guest fuel actually charged by successful native executions.
    pub native_fuel: u64,
    /// Exits after a kernel has begun, separate from entry guard failures.
    pub deopts: u64,
    /// Committed loop backedges returned to the VM for a fresh guard check.
    pub safepoints: u64,
    pub integer_calls: u64,
    pub direct_windows: u64,
    pub converted_windows: u64,
    pub dense_windows: u64,
    pub promotions: u64,
    pub linked_calls: u64,
    pub method_calls: u64,
    pub cfg_calls: u64,
    pub virtual_calls: u64,
    pub parent_calls: u64,
    pub builtin_calls: u64,
    pub string_lengths: u64,
    pub widenings: u64,
    pub evictions: u64,
    pub packed_saved: usize,
    pub region_links: u64,
    pub precise_exits: u64,
    pub version_skips: u64,
    pub trace_promotions: u64,
}
impl Stats {
    fn observe(&mut self, kernel: &mut dyn Kernel, n: u64, freeze: bool) {
        if let Some(ns) = kernel.observe(n, freeze) {
            if kernel.trace_selected() {
                self.trace_promotions += 1;
            }
            self.promotions += 1;
            self.compile_ns = self.compile_ns.saturating_add(ns);
        }
    }
}
struct Site {
    parent_safe: bool,
    last_used: u64,
    // Four independent polymorphic probes. Only positions survive calls.
    fields: [[u16; 4]; 4],
    exits: u8,
    integer_hits: u8,
    version_cooldown: u8,
    version_penalty: u8,
    region: Region,
    hints: [u16; 4],
    heat: u32,
    kernel: Option<Box<dyn Kernel>>,
    int_version: Option<Box<dyn Kernel>>,
}
#[derive(Debug, Default)]
pub struct Hotspot {
    pub kernel_ns: u64,
    pub before_ns: u64,
    pub after_ns: u64,
    pub periodic: u8,
    pub field_write: bool,
    pub folded_rows: bool,
    pub linked: bool,
    pub instructions: usize,
    pub calls: usize,
    pub jumps: usize,
    pub side_exit: bool,
    pub integer: bool,
    pub misses: u64,
    pub attempts: u64,
    pub hits: u64,
    pub guards: u64,
    pub deopts: u64,
    pub native_fuel: u64,
    pub compile_ns: u64,
    pub total_ns: u64,
}
type Profile = (
    fn() -> u64,
    BTreeMap<(bool, usize), Hotspot>,
    Option<(u64, u64)>,
);
pub(super) struct State {
    chain_cache: Option<Box<fusion::ChainCache>>,
    profile: Option<Box<Profile>>,
    disabled: Disabled,
    compiler: Box<dyn Compiler>,
    shapes: shape::Shapes,
    successors: BTreeMap<usize, usize>,
    sites: BTreeMap<usize, Option<Site>>,
    leaves: BTreeMap<usize, Option<Site>>,
    scratch: [f64; 256],
    converted: Option<Box<[u8; 8192]>>,
    // Numeric copies only. Every referenced cell is refreshed on entry;
    // no handle, borrowed reference or live guest value is retained.
    inputs: [f64; 96],
    stats: Stats,
    poll_iterations: u32,
    threshold: u32,
    cap: usize,
    frozen: bool,
    report: Option<fn(Stats)>,
}
impl Task<'_> {
    /// Install a fresh compiler/cache. Dropping the task releases the cache.
    pub fn install_jit(&mut self, compiler: Box<dyn Compiler>, threshold: u32, cap: usize) {
        self.jit = Some(Box::new(State {
            chain_cache: None,
            profile: None,
            disabled: Disabled::default(),
            compiler,
            successors: BTreeMap::new(),
            sites: BTreeMap::new(),
            shapes: shape::Shapes::default(),
            leaves: BTreeMap::new(),
            scratch: [0.; 256],
            converted: None,
            inputs: [0.; 96],
            stats: Stats::default(),
            poll_iterations: 65536,
            threshold,
            cap,
            frozen: false,
            report: None,
        }));
    }
    /// Configure before the first site is decoded. Cached code and profile
    /// data must never outlive the policy under which they were created.
    pub fn set_jit_disabled(&mut self, flags: Disabled) -> bool {
        let Some(s) = self.jit.as_mut() else {
            return false;
        };
        if s.frozen || !s.sites.is_empty() || !s.leaves.is_empty() {
            return false;
        }
        s.disabled = flags;
        true
    }
    /// Enable separate diagnostic runs. No timer or map is used normally.
    pub fn profile_jit(&mut self, clock: fn() -> u64) {
        if let Some(s) = self.jit.as_mut()
            && s.disabled.enabled(20)
        {
            s.profile = Some(Box::new((clock, BTreeMap::new(), None)));
        }
    }
    pub fn visit_jit_profile(&self, mut f: impl FnMut(bool, usize, &Hotspot, usize, &str)) {
        if let Some(s) = &self.jit
            && let Some(p) = &s.profile
        {
            for (&(leaf, pc), h) in &p.1 {
                let site = if leaf { &s.leaves } else { &s.sites }.get(&pc);
                let (bytes, reason) = match site {
                    None => (0, "unavailable"),
                    Some(None) => (0, "unsupported_or_rejected"),
                    Some(Some(site)) => site
                        .kernel
                        .as_ref()
                        .map_or((0, "cold_or_evicted"), |k| (k.bytes(), "compiled")),
                };
                f(leaf, pc, h, bytes, reason)
            }
        }
    }
    pub fn visit_jit_images(&self, mut visit: impl FnMut(bool, usize, bool, &[u8])) {
        if let Some(s) = &self.jit
            && s.profile.is_some()
            && s.disabled.enabled(57)
        {
            for (leaf, sites) in [(false, &s.sites), (true, &s.leaves)] {
                for (&pc, site) in sites {
                    if let Some(site) = site {
                        for (alt, k) in [(false, &site.kernel), (true, &site.int_version)] {
                            if let Some(k) = k {
                                visit(leaf, pc, alt, k.image());
                            }
                        }
                    }
                }
            }
        }
    }
    pub fn jit_stats(&self) -> Stats {
        self.jit.as_ref().map_or_else(Stats::default, |s| s.stats)
    }
    /// For steady-state measurement, prevent any further compilation.
    pub fn freeze_jit(&mut self) {
        if let Some(s) = &mut self.jit {
            for site in s.sites.values_mut().chain(s.leaves.values_mut()).flatten() {
                if s.disabled.enabled(77) {
                    let r = &mut site.region;
                    r.ops.shrink_to_fit();
                    r.constants.shrink_to_fit();
                    r.inputs.shrink_to_fit();
                    r.outputs.shrink_to_fit();
                    r.cells.shrink_to_fit();
                    r.captured.shrink_to_fit();
                    r.booleans.shrink_to_fit();
                }
                if let Some(kernel) = &mut site.kernel {
                    s.stats.observe(kernel.as_mut(), 0, true)
                }
                if let Some(kernel) = &mut site.int_version {
                    s.stats.observe(kernel.as_mut(), 0, true);
                }
            }
            if !s.frozen && s.disabled.enabled(77) {
                let mut kernels: Vec<&mut dyn Kernel> = Vec::new();
                for site in s.sites.values_mut().chain(s.leaves.values_mut()).flatten() {
                    if let Some(k) = site.kernel.as_mut() {
                        kernels.push(k.as_mut());
                    }
                    if let Some(k) = site.int_version.as_mut() {
                        kernels.push(k.as_mut());
                    }
                }
                s.stats.packed_saved = s.compiler.repack(&mut kernels);
            }
            s.frozen = true
        }
    }
    pub fn report_jit_on_drop(&mut self, f: fn(Stats)) {
        if let Some(s) = &mut self.jit {
            s.report = Some(f)
        }
    }
    /// Cap the duration of one native loop dispatch. The host interrupt
    /// slice and the remaining fuel still provide tighter bounds.
    pub fn set_jit_poll_iterations(&mut self, n: core::num::NonZeroU32) {
        if let Some(state) = &mut self.jit {
            state.poll_iterations = n.get().min(1 << 24)
        }
    }
    pub fn disable_jit(&mut self) {
        self.jit = None;
    }

    // The fused comparison and branch are already paid. Enter at the next
    // loop header. Partial iterations always stay in ordinary dispatch.
    #[inline(never)]
    pub(super) fn native_loop(&mut self, end: usize, budget: &mut u64) -> bool {
        let ok = self.profiled_loop(end, budget);
        if ok
            && self.pc == end
            && *budget > 1
            && self.jit.as_ref().is_some_and(|s| s.disabled.enabled(78))
            && (!self.recycle || self.calls.depth() > 0)
        {
            // Follow one cached PC link. The next site is re-resolved after
            // eviction. Every register is materialized before either guard.
            let bridge = self.program.at(end).filter(|d| d.op == Op::Empty);
            let start = end + usize::from(bridge.is_some());
            let next = self.jit.as_ref().and_then(|s| {
                s.successors.get(&start).copied().filter(|key| {
                    s.sites
                        .get(key)
                        .and_then(Option::as_ref)
                        .is_some_and(|x| x.kernel.is_some())
                })
            });
            if let Some(next) = next
                && *budget >= (next - end) as u64
            {
                if let Some(d) = bridge {
                    self.frame.slots()[d.a as usize] = Value::Undefined;
                    self.pc = start;
                    *budget -= 1;
                }
                if self.profiled_loop(next, budget) {
                    self.jit.as_mut().unwrap().stats.region_links += 1;
                }
            }
        }
        ok
    }
    fn profiled_loop(&mut self, end: usize, budget: &mut u64) -> bool {
        if let Some(s) = self.jit.as_ref()
            && s.profile.is_some()
        {
            let prev = s.stats;
            let t = s.tick();
            let ok = self.native_loop_inner(end, budget);
            self.jit.as_mut().unwrap().record(false, end, prev, t, ok);
            return ok;
        }
        self.native_loop_inner(end, budget)
    }
    fn native_loop_inner(&mut self, end: usize, budget: &mut u64) -> bool {
        let start = self.pc;
        let width = end - start;
        if !(2..=runs::REGION_LIMIT).contains(&width)
            || *budget < width as u64
            || self.calls.in_callback()
            || self.calls.jit_env().0
            || self.strings.collection_due()
        {
            return false;
        }
        let frame_size = core::mem::size_of_val(self.frame.slots());
        let chain = if width == 21
            && self
                .jit
                .as_ref()
                .unwrap()
                .sites
                .get(&end)
                .and_then(Option::as_ref)
                .is_some_and(|site| site.region.chain && site.kernel.is_some())
        {
            let Some((pair, values, bound)) = self.guard_chain(start, frame_size) else {
                return false;
            };
            self.jit.as_mut().unwrap().scratch[232..237].copy_from_slice(&values);
            Some((pair, bound))
        } else {
            None
        };
        let s = self.jit.as_mut().unwrap();
        let fast = s.frozen && s.disabled.enabled(43);
        if !fast && (s.frozen || s.sites.len() >= 1024) && !s.sites.contains_key(&end) {
            return false;
        }
        s.admit(false, end);

        let resolve = |hint: &mut [u16; 4]| {
            if s.disabled.inline {
                return None;
            }
            let load = self.program.at(start)?;
            if (s.disabled.closure && load.op == Op::Closure)
                || (s.disabled.property && load.op == Op::Copy)
            {
                return None;
            }
            let method = load.op == Op::Copy;
            if !method && !matches!(load.op, Op::LoadCell | Op::Closure) {
                return None;
            }
            let arg = start + 2 + usize::from(method);
            let (at, _) = Region::arguments(&self.program, arg, end, method, s.disabled)?;
            let call = self.program.at(at)?;
            if at >= end - 2 || call.op != Op::Call || self.program.tail_call(at) {
                return None;
            }
            if load.op == Op::Closure {
                // The immediately consumed closure cannot escape. Region
                // decoding also excludes this, callee and environment reads.
                let body = self.program.functions().get(usize::from(load.bc()))?;
                if usize::from(body.parameters) != usize::from(call.c)
                    || self.strings.has_realms()
                    || !self
                        .calls
                        .virtual_leaf(&self.program, load.bc(), frame_size)
                {
                    return None;
                }
                return Some((body.start as usize, None));
            }
            let value = if method {
                let key = self.program.at(start + 1)?;
                if key.op != Op::Text || self.program.at(start + 2)?.op != Op::Get {
                    return None;
                }
                let Value::Object(receiver) = self.frame.slots()[load.b as usize] else {
                    return None;
                };
                if self.calls.global == Some(receiver) {
                    return None;
                }
                let key = self.program.text(key.bc())?;
                if s.disabled.pic {
                    self.strings
                        .load_literal(receiver, key, &mut hint[0], self.calls.global)
                } else {
                    self.strings
                        .load_cached_literal(receiver, key, hint, self.calls.global)
                }
                .ok()??
            } else {
                self.strings
                    .cell(self.calls.jit_env().1?, load.b, load.c)
                    .ok()??
            };
            let Value::Object(h) = value else { return None };
            if call.c == 1
                && self.calls.forwarded().is_none()
                && !self.strings.has_realms()
                && self.calls.current_effects().native_phase == 0
                && self.calls.current_effects().saved.is_none()
                && let ruvex_heap::CallTarget::Native(code) = self.strings.call_target(h).ok()?
            {
                if s.disabled.enabled(38) {
                    return Some((
                        math_target(&*s.compiler, code, s.disabled, self.library?.unary_number)?,
                        None,
                    ));
                }
                let id = s.compiler.unary_builtin(code)?;
                if id > 6
                    || (id > 3 && !s.disabled.enabled(34))
                    || (self.library?.unary_number)(code, 1.).is_none()
                {
                    return None;
                }
                return Some((usize::MAX - usize::from(id), None));
            }
            if s.disabled.enabled(23)
                && !method
                && !s.disabled.closure
                && let ruvex_heap::CallTarget::Guest(f) = self.strings.call_target(h).ok()?
                && self.program.writes_cell(f.index)
            {
                let body = &self.program.functions()[usize::from(f.index)];
                if body.parameters != call.c
                    || body.cells != 0
                    || body.generator
                    || body.asynchronous
                    || body.derived
                    || body.class_constructor
                    || body.slots > 16
                    || self.program.observes_arguments(f.index)
                    || self.strings.has_realms()
                    || self.calls.forwarded().is_some()
                    || !self.calls.jit_frame_ok(body.slots, frame_size)
                {
                    return None;
                }
                return Some((body.start as usize, Some(f.environment?)));
            }
            let (pc, count, env) =
                self.calls
                    .scalar_callback_body(&self.strings, &self.program, h, frame_size)?;
            let count = if call.c > 4 && s.disabled.enabled(46) {
                let ruvex_heap::CallTarget::Guest(f) = self.strings.call_target(h).ok()? else {
                    return None;
                };
                usize::from(self.program.functions()[usize::from(f.index)].parameters)
            } else {
                count
            };
            (count == usize::from(call.c)).then_some((pc, env))
        };
        let mut resolve = resolve;
        let entry = if fast {
            let Some(site) = s.sites.get_mut(&end) else {
                return false;
            };
            site
        } else {
            s.sites.entry(end).or_insert_with(|| {
                let Some(region) = Region::decode(
                    &self.program,
                    start,
                    end,
                    false,
                    resolve(&mut [0; 4]).map(|x| x.0),
                    s.disabled,
                ) else {
                    s.stats.rejected += 1;
                    return None;
                };
                Some(Site {
                    parent_safe: false,
                    last_used: 0,
                    fields: [[0; 4]; 4],
                    exits: 0,
                    integer_hits: 0,
                    version_cooldown: 0,
                    version_penalty: 0,
                    region,
                    heat: 0,
                    hints: [0; 4],
                    kernel: None,
                    int_version: None,
                })
            })
        };
        let Some(site) = entry else { return false };
        let r = &site.region;
        let mut width = width;
        let mut closure = None;
        if let Some(index) = r.virtual_body {
            if self.strings.has_realms()
                || !self.calls.virtual_leaf(&self.program, index, frame_size)
            {
                return false;
            }
            width += if r.single_capture { 3 } else { 5 };
            if *budget < width as u64 {
                return false;
            }
        }
        if let Some((target, extra)) = r.inline {
            let actual = resolve(&mut site.fields[0]);
            closure = actual.and_then(|x| x.1);
            if actual.map(|x| x.0) != Some(target) {
                s.stats.guard_misses += 1;
                return false;
            }
            width += extra;
            if *budget < width as u64 {
                return false;
            }
        }
        if site.kernel.is_none() {
            if s.frozen {
                return false;
            }
            site.heat = site.heat.saturating_add(1);
            if site.heat < s.threshold {
                // Give existing scalar batching only enough fuel to reach
                // the threshold. Cell loads fall back to ordinary dispatch.
                if !matches!(r.ops[0].op, Op::Get | Op::GetLiteral)
                    && !r.control_flow
                    && r.inline.is_none()
                    && r.cells.is_empty()
                {
                    let mut part = (*budget).min(u64::from(s.threshold - site.heat) * width as u64);
                    let before = part;
                    let branch = *r.ops.last().unwrap();
                    self.run_numeric_region(end, branch, &mut part);
                    let used = before - part;
                    *budget -= used;
                    if let Some(Some(site)) = self.jit.as_mut().unwrap().sites.get_mut(&end) {
                        site.heat = site.heat.saturating_add((used / width as u64) as u32);
                    }
                }
                return true;
            }
            if s.stats.compiled < 256 && s.stats.code_bytes < s.cap {
                site.kernel = s
                    .compiler
                    .compile(r)
                    .filter(|k| k.bytes() <= 65536 && k.bytes() <= s.cap - s.stats.code_bytes);
            }
            let Some(k) = &site.kernel else {
                *entry = None;
                s.stats.rejected += 1;
                return false;
            };
            s.stats.compiled += 1;
            s.stats.compile_ns = s.stats.compile_ns.saturating_add(k.compile_ns());
            s.stats.code_bytes += k.bytes();
            if s.disabled.enabled(78)
                && !r.control_flow
                && !r.chain
                && r.inline.is_none()
                && r.inner_counter.is_none()
                && !r.field_update
                && r.virtual_body.is_none()
                && r.ops.iter().all(|d| {
                    matches!(
                        d.op,
                        Op::Constant
                            | Op::Plus
                            | Op::Minus
                            | Op::Times
                            | Op::Increment
                            | Op::Less
                            | Op::IfTrue
                    )
                })
            {
                s.successors.insert(start, end);
            }
        }
        if r.chain {
            width += 14;
            if *budget < width as u64 {
                return false;
            }
        }
        if r.chain && chain.is_none() {
            return false;
        }
        let slots = self.frame.slots();
        let branch = r.ops.last().unwrap();
        // All live-ins are checked below. Each remaining slot is defined by
        // the kernel before use. Reuse the per-task private numeric window.
        let values = &mut s.scratch;
        let cells = &mut s.inputs;
        if let Some(d) = r.update {
            let Some(env) = closure else {
                return false;
            };
            let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b - 1, d.c) else {
                return false;
            };
            values[239] = v;
        }
        if r.property_cell {
            let load = r.ops[0];
            let get = self.program.at(start + 1).unwrap();
            let Some(env) = self.calls.jit_env().1 else {
                return false;
            };
            let Some(key) = self.program.text(self.program.literal(start + 1, get.c)) else {
                return false;
            };
            let Ok(Some(receiver)) = self.strings.cell(env, load.b, load.c) else {
                return false;
            };
            cells[0] = match receiver {
                Value::Object(h)
                    if r.disabled.enabled(69)
                        && Some(h) != self.calls.global
                        && !self.strings.has_realms() =>
                {
                    let Ok(Some(Value::Number(v))) = self.strings.load_cached_literal(
                        h,
                        key,
                        &mut site.fields[0],
                        self.calls.global,
                    ) else {
                        return false;
                    };
                    v
                }
                Value::String(k) if r.disabled.enabled(74) && key == b"length".map(u16::from) => {
                    s.stats.string_lengths += 1;
                    text::string(k, &self.program, &self.strings).len() as f64
                }
                _ => return false,
            };
        }
        let mut second = None;
        let mut field = None;
        if r.field_update {
            let get = self.program.at(start + 1).unwrap();
            let Value::Object(h) = slots[get.b as usize] else {
                return false;
            };
            if Some(h) == self.calls.global || self.strings.has_realms() || self.calls.depth() == 0
            {
                return false;
            }
            let Some(key) = self.program.text(self.program.at(start).unwrap().bc()) else {
                return false;
            };
            let Ok(Some(data)) = self.strings.own_hint(h, key, &mut site.hints[0]) else {
                return false;
            };
            let Value::Number(x) = data.value else {
                return false;
            };
            if r.two_fields {
                let Some(key2) = self.program.text(self.program.at(start + 4).unwrap().bc()) else {
                    return false;
                };
                if key == key2
                    || self
                        .strings
                        .writable_number(h, key, &mut site.hints[0])
                        .is_none()
                {
                    return false;
                }
                let Some(y) = self.strings.writable_number(h, key2, &mut site.hints[1]) else {
                    return false;
                };
                values[238] = x;
                values[get.a as usize] = *y;
                field = Some((h, key, 238u8));
                second = Some((h, key2, get.a));
            } else {
                values[get.a as usize] = x;
                field = Some((h, key, get.a));
            }
        }
        // The chain ABI reserves the final five live-ins and first two
        // outputs. Only the sum and index cross the VM register boundary.
        let slim = r.chain && r.disabled.enabled(61);
        let live = if slim { &r.inputs[..2] } else { &r.inputs };
        for &i in live {
            if r.field_update && (i == r.ops[0].a || r.two_fields && i == r.ops[1].a) {
                continue;
            }
            if (i == 239 && r.update.is_some()) || (r.chain && i >= 232) {
                continue;
            }
            let Value::Number(v) = slots[i as usize] else {
                s.stats.guard_misses += 1;
                return false;
            };
            values[i as usize] = v;
        }
        let mut receiver = None;
        if let Some(arg) = r.receiver {
            let Some(env) = self.calls.jit_env().1 else {
                return false;
            };
            let Ok(Some(Value::Object(h))) = self.strings.cell(env, arg.b, arg.c) else {
                return false;
            };
            if Some(h) == self.calls.global || self.calls.depth() == 0 {
                return false;
            }
            receiver = Some((arg.a, h));
        }
        for &i in &r.captured {
            let d = r.ops[i];
            if let Some((_, h)) = receiver {
                let Some((target, _)) = r.inline else {
                    return false;
                };
                let Some(key) = self.program.text(self.program.literal(target + i, d.c)) else {
                    return false;
                };
                let Ok(Some(Value::Number(v))) = self.strings.load_cached_literal(
                    h,
                    key,
                    &mut site.fields[i % 4],
                    self.calls.global,
                ) else {
                    s.stats.guard_misses += 1;
                    return false;
                };
                cells[i] = v;
                continue;
            }
            let Some(env) = closure else { return false };
            let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b, d.c) else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[i] = v;
        }
        for (pos, &i) in r.cells.iter().enumerate() {
            if r.disabled.enabled(66)
                && pos > 0
                && r.cells.len() <= 8
                && let Some(&prev) = r.cells[..pos]
                    .iter()
                    .find(|&&prev| r.ops[prev].bc() == r.ops[i].bc())
            {
                cells[i] = cells[prev];
                continue;
            }
            if let Some((_, bound)) = chain
                && r.disabled.enabled(59)
            {
                cells[i] = bound;
                continue;
            }
            let d = r.ops[i];
            let Some(env) = self.calls.jit_env().1 else {
                return false;
            };
            let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b, d.c) else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[i] = v;
        }
        if self.recycle && r.update.is_some() && self.calls.depth() == 0 {
            return false;
        }
        if self.recycle
            && self.calls.depth() == 0
            && r.outputs
                .iter()
                .chain([&branch.a])
                .any(|&a| matches!(slots[a as usize], Value::String(Key::Dynamic(_))))
        {
            return false;
        }
        let mut poll = u64::from(s.poll_iterations);
        let mut row_bound = cells[1];
        if r.inner_counter.is_some() {
            if r.disabled.enabled(45) {
                let Some(d) = self.program.at(start + 3) else {
                    return false;
                };
                if d.bc() != r.ops[1].bc() {
                    let Some(env) = self.calls.jit_env().1 else {
                        return false;
                    };
                    let Ok(Some(Value::Number(v))) = self.strings.cell(env, d.b, d.c) else {
                        return false;
                    };
                    row_bound = v;
                }
            }
            let bound = row_bound;
            // Six setup words, four words per inner iteration, four
            // outer words. Only enter for whole rows within both limits.
            if !exact_int(bound) || bound < 1. || (self.recycle && self.calls.depth() == 0) {
                return false;
            }
            let trips = bound as u64;
            poll /= trips + 1;
            if poll == 0 || *budget < 10 + 4 * trips {
                return false;
            }
            width = (10 + 4 * trips) as usize;
        }
        // Most entries can afford the entire safety interval. Do not
        // widen it or charge speculative work before the kernel returns.
        let mut limit = if r.disabled.enabled(63) && *budget >= poll.saturating_mul(width as u64) {
            poll
        } else {
            (*budget / width as u64).min(poll)
        };
        let mut periodic = None;
        if r.period != 0 {
            let Some((target, _)) = r.inline else {
                return false;
            };
            let index = values[r.inputs[0] as usize];
            let period = usize::from(r.period);
            if !exact_int(index) || index < 0. || self.calls.depth() == 0 {
                return false;
            }
            let k = self.program.at(end - 9).unwrap();
            let get = self.program.at(end - 7).unwrap();
            let array = if k.a == get.a {
                slots[get.b as usize]
            } else {
                let load = self.program.at(start + 2).unwrap();
                let Some(env) = self.calls.jit_env().1 else {
                    return false;
                };
                let Ok(Some(v)) = self.strings.cell(env, load.b, load.c) else {
                    return false;
                };
                v
            };
            let Value::Object(array) = array else {
                return false;
            };
            let Some(items) = self.strings.dense_elements(array, 0..period) else {
                return false;
            };
            let mut handles = [None; 32];
            let initial = index as usize % period;
            for (i, item) in items.enumerate() {
                let Some(Value::Object(h)) = item else {
                    return false;
                };
                if self.calls.global == Some(h) {
                    return false;
                }
                let offset = (i + period - initial) % period;
                handles[offset] = Some(h);
                for col in 0..2 {
                    let pc = target + col;
                    let op = self.program.at(pc).unwrap();
                    let Some(name) = self.program.text(self.program.literal(pc, op.c)) else {
                        return false;
                    };
                    let Ok(Some(Value::Number(v))) = self.strings.load_cached_literal(
                        h,
                        name,
                        &mut site.fields[col],
                        self.calls.global,
                    ) else {
                        return false;
                    };
                    cells[16 + col * 32 + offset] = v;
                }
            }
            if handles[..period].contains(&None) {
                return false;
            }
            periodic = Some((handles, get.a, k.a, initial, period));
        }
        let mut side_exit = false;
        let first = r.ops[0];
        if first.op == Op::GetLiteral
            && r.disabled.enabled(52)
            && let Value::String(key) = slots[first.b as usize]
            && self.program.text(self.program.literal(start, first.c))
                == Some(&b"length".map(u16::from)[..])
        {
            cells[0] = text::string(key, &self.program, &self.strings).len() as f64;
            s.stats.string_lengths += 1;
        } else if first.op == Op::GetLiteral {
            let Value::Object(h) = slots[first.b as usize] else {
                s.stats.guard_misses += 1;
                return false;
            };
            if self.calls.global == Some(h) {
                return false;
            }
            let key = self
                .program
                .text(self.program.literal(start, first.c))
                .expect("verified literal");
            // Four position hints per site. Never retain a guest handle or
            // value. Recheck descriptor, name and type before each native entry.
            let shape = if s.disabled.pic {
                Some(0)
            } else {
                s.shapes.identify(&self.strings, h, s.frozen)
            };
            let hint = &mut site.hints[shape.unwrap_or_else(|| h.cache_hint()) as usize % 4];
            let Ok(Some(Value::Number(x))) =
                self.strings.load_literal(h, key, hint, self.calls.global)
            else {
                s.stats.guard_misses += 1;
                return false;
            };
            cells[0] = x;
        }
        let kernel = site.kernel.as_ref().unwrap();
        let mut typed = None;
        let mut direct: Option<&[u8]> = None;
        let mut converted = 0;
        if first.op == Op::Get {
            // Only a full Float64 window may bypass the numeric scratch copy.
            let fill = || {
                let Value::Object(h) = slots[first.b as usize] else {
                    return None;
                };
                let index = values[first.c as usize];
                let bound = values[r.ops[3].c as usize];
                let i = index as u32;
                if index != f64::from(i) || bound <= index {
                    return None;
                }
                // OSR can execute the valid prefix. Reconstruct the exact
                // loop header before the first potentially effectful read.
                let wanted = limit.min(64).min((bound - index) as u64);
                let Some(len) = self.strings.indexed_length(h).ok()? else {
                    let start = i as usize;
                    let end = start.checked_add(wanted as usize)?;
                    if wanted == 0 {
                        return None;
                    }
                    let dense = self.strings.dense_numbers(h, start..end)?;
                    for (v, out) in dense.zip(cells.iter_mut()) {
                        *out = v?
                    }
                    s.stats.dense_windows += 1;
                    return Some(wanted);
                };
                let remaining = len.checked_sub(i)?;
                let count = wanted.min(u64::from(remaining)) as usize;
                side_exit = (count as u64) < wanted;
                if count == 0 {
                    return None;
                }
                if count == 64
                    && let Some(bytes) = self.strings.float_window(h, i as usize)
                {
                    if r.disabled.enabled(29) && kernel.wide_windows() && !r.disabled.unroll {
                        let n = limit
                            .min(1024)
                            .min((bound - index) as u64)
                            .min(u64::from(remaining)) as usize
                            / 64
                            * 64;
                        if n > 64 {
                            // The first validated window proves Float64 kind. Reborrow
                            // only the checked extent of the view, never its entire owner.
                            let buffer = self.strings.view_buffer(h).ok()??;
                            let range = self.strings.view_range(h).ok()??;
                            let view =
                                self.strings.block(buffer).ok()??.bytes().ok()?.get(range)?;
                            let begin = (i as usize).checked_mul(8)?;
                            direct = Some(view.get(begin..begin.checked_add(n * 8)?)?);
                            return Some(n as u64);
                        }
                    }
                    direct = Some(bytes);
                    return Some(64);
                }
                // A private conversion window amortizes dispatch for
                // 8-, 16- and 32-bit views. Never borrow a detached/shared backing store.
                if count == 64
                    && r.disabled.enabled(29)
                    && kernel.wide_windows()
                    && !r.disabled.unroll
                {
                    use ruvex_heap::Element;
                    let n = limit
                        .min(1024)
                        .min((bound - index) as u64)
                        .min(u64::from(remaining)) as usize
                        / 64
                        * 64;
                    if n > 64
                        && let Some(kind) = self.strings.element(h).ok()?
                        && (matches!(kind, Element::Int32 | Element::Uint32 | Element::Float32)
                            || r.disabled.enabled(51)
                                && matches!(
                                    kind,
                                    Element::Uint8
                                        | Element::Int8
                                        | Element::Uint8Clamped
                                        | Element::Int16
                                        | Element::Uint16
                                ))
                    {
                        let buffer = self.strings.view_buffer(h).ok()??;
                        let range = self.strings.view_range(h).ok()??;
                        let view = self.strings.block(buffer).ok()??.bytes().ok()?.get(range)?;
                        let size = kind.size();
                        let begin = (i as usize).checked_mul(size)?;
                        let bytes = view.get(begin..begin.checked_add(n * size)?)?;
                        if kernel.typed_windows() {
                            let tag = match kind {
                                Element::Int8 => ViewKind::I8,
                                Element::Uint8 | Element::Uint8Clamped => ViewKind::U8,
                                Element::Int16 => ViewKind::I16,
                                Element::Uint16 => ViewKind::U16,
                                Element::Int32 => ViewKind::I32,
                                Element::Uint32 => ViewKind::U32,
                                Element::Float32 => ViewKind::F32,
                                _ => return None,
                            };
                            typed = Some((bytes, tag));
                            return Some(n as u64);
                        }
                        let out = s.converted.get_or_insert_with(|| Box::new([0; 8192]));
                        for (src, dst) in bytes.chunks_exact(size).zip(out.chunks_exact_mut(8)) {
                            if size < 4 {
                                let v = match kind {
                                    Element::Int8 => f64::from(src[0] as i8),
                                    Element::Uint8 | Element::Uint8Clamped => f64::from(src[0]),
                                    Element::Int16 => {
                                        f64::from(i16::from_le_bytes(src.try_into().ok()?))
                                    }
                                    Element::Uint16 => {
                                        f64::from(u16::from_le_bytes(src.try_into().ok()?))
                                    }
                                    _ => return None,
                                };
                                dst.copy_from_slice(&v.to_le_bytes());
                                continue;
                            }
                            let raw = src.try_into().ok()?;
                            let v = match kind {
                                Element::Int32 => f64::from(i32::from_le_bytes(raw)),
                                Element::Uint32 => f64::from(u32::from_le_bytes(raw)),
                                _ => f64::from(f32::from_le_bytes(raw)),
                            };
                            dst.copy_from_slice(&v.to_le_bytes());
                        }
                        converted = n * 8;
                        return Some(n as u64);
                    }
                }
                let read = self
                    .strings
                    .numeric_view(h, (i as usize).checked_add(count)?)?;
                for (j, out) in cells[..count].iter_mut().enumerate() {
                    *out = read(i as usize + j)?;
                }
                Some(count as u64)
            };
            let mut fill = fill;
            let Some(n) = fill() else {
                s.stats.guard_misses += 1;
                return false;
            };
            limit = n;
        }
        let timing = s
            .profile
            .as_ref()
            .filter(|_| s.disabled.enabled(57))
            .map(|p| (p.0)());
        let (n, taken) = if let Some((bytes, tag)) = typed {
            let Some(result) = kernel.run_typed(values, bytes, tag) else {
                return false;
            };
            s.stats.direct_windows += 1;
            result
        } else if converted > 0 {
            let Some(result) = kernel.run_span(values, &s.converted.as_ref().unwrap()[..converted])
            else {
                return false;
            };
            s.stats.converted_windows += 1;
            result
        } else if let Some(bytes) = direct {
            let Some(result) = kernel.run_span(values, bytes) else {
                return false;
            };
            s.stats.direct_windows += 1;
            result
        } else {
            kernel.run(values, cells, limit)
        };
        if let (Some(begin), Some(p)) = (timing, &mut s.profile) {
            p.2 = Some((begin, (p.0)()));
        }
        if r.side_exit && taken && n < limit {
            side_exit = true;
        }
        if n == 0 || n > limit || (taken && n != limit && !r.side_exit) {
            return false;
        }
        if let Some((h, key, a)) = field
            && !matches!(
                self.strings.replace_cached_literal(
                    h,
                    key,
                    Value::Number(values[a as usize]),
                    &mut site.fields[0]
                ),
                Ok(true)
            )
        {
            return false;
        }
        if let Some((h, key, a)) = second {
            // Both ordinary data fields were checked while exclusively borrowed.
            // A numeric replacement cannot change the second descriptor.
            *self
                .strings
                .writable_number(h, key, &mut site.hints[1])
                .expect("stable writable field") = values[a as usize];
        }
        if let Some((handles, obj, tmp, initial, period)) = periodic {
            let offset = (n as usize - 1) % period;
            slots[obj as usize] = Value::Object(handles[offset].unwrap());
            if tmp != obj {
                slots[tmp as usize] = Value::Number(((initial + offset) % period) as f64);
            }
        }
        if let Some(d) = r.update {
            let Some(env) = closure else {
                return false;
            };
            if !matches!(
                self.strings
                    .set_cell(env, d.b - 1, d.c, Value::Number(values[239]), false),
                Ok(true)
            ) {
                return false;
            }
        }
        if let Some((pair, _)) = chain {
            if !fusion::Capture::commit(pair, &mut self.strings, values) {
                return false;
            }
            s.stats.method_calls += 3 * n;
        }
        let writes = if slim { &r.outputs[2..] } else { &r.outputs };
        for &a in writes {
            if (r.two_fields && a == 238)
                || (a == 239 && r.update.is_some())
                || (r.chain && a >= 232)
            {
                continue;
            }
            slots[a as usize] = Value::Number(values[a as usize]);
        }
        if let Some((a, h)) = receiver {
            slots[a as usize] = Value::Object(h);
        }
        if let Some(a) = r.inner_counter {
            slots[a as usize] = Value::Number(row_bound);
        }
        if let Some(a) = r.undefined {
            slots[a as usize] = Value::Undefined;
        }
        let before = *budget;
        if r.control_flow {
            for &a in &r.booleans {
                slots[a as usize] = Value::Boolean(values[a as usize] != 0.)
            }
            let skipped = values[255] as u64;
            *budget -= n * width as u64 - skipped.min(n * (width as u64 - 2));
        } else {
            *budget -= n * width as u64;
        }
        slots[branch.a as usize] = Value::Boolean(taken == (branch.op == Op::IfTrue));

        self.pc = if taken { start } else { end };
        // A guard-only prefix ending in a break has overwritten only its
        // comparison temporary. The kernel saved the preceding full header.
        // Materialize the Boolean and charge the four words exactly once.
        if r.disabled.enabled(79)
            && r.side_exit
            && side_exit
            && n < limit
            && taken
            && let [k, test, cond, jump, rest @ ..] = r.ops.as_slice()
            && k.op == Op::Constant
            && matches!(
                test.op,
                Op::Less
                    | Op::Greater
                    | Op::AtLeast
                    | Op::AtMost
                    | Op::StrictEq
                    | Op::StrictNe
                    | Op::Equal
                    | Op::NotEqual
            )
            && test.a == k.a
            && cond.a == test.a
            && matches!(cond.op, Op::IfTrue | Op::IfFalse)
            && cond.displacement() == 1
            && jump.op == Op::Jump
            && jump.displacement() as usize == rest.len()
            && !rest.iter().any(|d| d.op == Op::Jump)
            && *budget >= 4
        {
            slots[test.a as usize] = Value::Boolean(cond.op == Op::IfFalse);
            *budget -= 4;
            self.pc = end;
            s.stats.precise_exits += 1;
        }
        s.stats.native_fuel = s.stats.native_fuel.saturating_add(before - *budget);
        if !s.frozen {
            s.stats
                .observe(site.kernel.as_deref_mut().unwrap(), n, false);
        }
        if r.virtual_body.is_some()
            || (r.inline.is_some() && self.program.at(start).unwrap().op == Op::Closure)
        {
            s.stats.virtual_calls = s.stats.virtual_calls.saturating_add(n)
        }
        if r.inline.is_some() && self.program.at(start).unwrap().op == Op::Copy {
            s.stats.method_calls = s.stats.method_calls.saturating_add(n)
        }
        if r.inline.is_some_and(|(_, extra)| extra == 0) {
            s.stats.builtin_calls = s.stats.builtin_calls.saturating_add(n)
        }
        if r.linked.is_some() {
            s.stats.linked_calls = s.stats.linked_calls.saturating_add(n)
        }
        site.last_used = s.stats.entries.saturating_add(s.stats.leaf_calls);
        s.stats.entries += 1;
        s.stats.iterations = s.stats.iterations.saturating_add(n);
        if taken {
            s.stats.safepoints += 1;
            if side_exit {
                s.stats.deopts += 1;
            }
        }
        if taken && *budget < width as u64 {
            s.stats.fuel_exits += 1
        }
        true
    }
}
impl Drop for State {
    fn drop(&mut self) {
        if let Some(report) = self.report {
            report(self.stats)
        }
    }
}

// Round trips exclude negative zero, non-finite numbers and overflow.
fn exact_int(x: f64) -> bool {
    f64::from(x as i32).to_bits() == x.to_bits()
}
impl State {
    // No kernel can be running at this boundary. Drop only an inactive
    // mapping, preserving the verified plan and its field hints.
    fn admit(&mut self, leaf: bool, pc: usize) {
        if self.frozen || self.stats.code_bytes < self.cap || self.stats.compiled >= 256 {
            return;
        }
        let map = if leaf { &self.leaves } else { &self.sites };
        let now = self.stats.entries.saturating_add(self.stats.leaf_calls);
        match map.get(&pc) {
            Some(None) => return,
            Some(Some(s)) if s.kernel.is_some() || s.heat.saturating_add(1) < self.threshold => {
                return;
            }
            None => return,
            _ => (),
        }
        // Prefer retiring a cold secondary version to dropping the primary.
        if self.disabled.enabled(77)
            && let Some(site) = self
                .leaves
                .values_mut()
                .flatten()
                .filter(|x| x.int_version.is_some() && now.saturating_sub(x.last_used) >= 16)
                .min_by_key(|x| x.last_used)
            && let Some(k) = site.int_version.take()
        {
            self.stats.code_bytes -= k.bytes();
            self.stats.evictions += 1;
            return;
        }
        let cold = self
            .leaves
            .values_mut()
            .chain(self.sites.values_mut())
            .flatten()
            .filter(|s| s.kernel.is_some() && now.saturating_sub(s.last_used) >= 16)
            .min_by_key(|s| s.last_used);
        if let Some(s) = cold
            && let Some(k) = s.kernel.take()
        {
            self.stats.code_bytes -= k.bytes();
            if let Some(v) = s.int_version.take() {
                self.stats.code_bytes -= v.bytes();
            }
            self.stats.evictions += 1;
            s.heat = 0;
            s.exits = 0;
            s.integer_hits = 0;
            s.version_cooldown = 0;
            s.version_penalty = 0;
        }
    }
    fn tick(&self) -> u64 {
        (self.profile.as_ref().unwrap().0)()
    }
    fn record(&mut self, leaf: bool, pc: usize, before: Stats, t: u64, hit: bool) {
        let elapsed = self.tick().saturating_sub(t);
        let (_, map, times) = self.profile.as_deref_mut().unwrap();
        let span = times.take();
        if map.len() >= 2048 && !map.contains_key(&(leaf, pc)) {
            return;
        }
        let h = map.entry((leaf, pc)).or_default();
        if let Some((begin, end)) = span {
            h.before_ns += begin.saturating_sub(t);
            h.kernel_ns += end.saturating_sub(begin);
            h.after_ns += (t + elapsed).saturating_sub(end);
        }
        if self.disabled.enabled(37) {
            h.misses += u64::from(!hit);
            if let Some(Some(site)) = (if leaf { &self.leaves } else { &self.sites }).get(&pc) {
                let r = &site.region;
                h.periodic = r.period;
                h.field_write = r.field_update;
                h.folded_rows = r.inner_counter.is_some();
                h.linked = r.linked.is_some();
                h.instructions = r.instructions().len();
                h.calls = r.instructions().iter().filter(|d| d.op == Op::Call).count();
                h.jumps = r
                    .instructions()
                    .iter()
                    .filter(|d| matches!(d.op, Op::Jump | Op::IfTrue | Op::IfFalse))
                    .count();
                h.side_exit = r.side_exit();
                h.integer = r.integer();
            }
        }
        h.attempts += 1;
        h.hits += u64::from(hit);
        h.total_ns += elapsed;
        h.guards += self.stats.guard_misses - before.guard_misses;
        h.deopts += self.stats.deopts - before.deopts;
        h.native_fuel += self.stats.native_fuel - before.native_fuel;
        h.compile_ns += self.stats.compile_ns - before.compile_ns;
    }
    pub(super) fn leaf(
        &mut self,
        program: &Code<'_>,
        start: usize,
        args: &[Slot],
        closure: (&mut Heap, Option<Handle>, Option<Handle>),
        from_parent: bool,
        budget: u64,
    ) -> Option<(f64, u64)> {
        if self.profile.is_some() {
            let prev = self.stats;
            let t = self.tick();
            let v = self.leaf_inner(program, start, args, closure, from_parent, budget);
            self.record(true, start, prev, t, v.is_some());
            return v;
        }
        self.leaf_inner(program, start, args, closure, from_parent, budget)
    }
    fn leaf_inner(
        &mut self,
        program: &Code<'_>,
        start: usize,
        args: &[Slot],
        closure: (&mut Heap, Option<Handle>, Option<Handle>),
        from_parent: bool,
        budget: u64,
    ) -> Option<(f64, u64)> {
        let entry = if self.frozen {
            self.leaves.get_mut(&start)?
        } else {
            if self.leaves.len() >= 512 && !self.leaves.contains_key(&start) {
                return None;
            }
            self.admit(true, start);
            self.leaves.entry(start).or_insert_with(|| {
                // Stop at the first return beyond all outstanding forward
                // edges. Function CFGs account for repeated words on each backedge.
                let mut frontier = start;
                let mut ret = None;
                for pc in start..start + 64 {
                    let d = program.at(pc)?;
                    match d.op {
                        Op::IfTrue | Op::IfFalse | Op::Jump => {
                            frontier = frontier
                                .max((pc + 1).checked_add_signed(d.displacement() as isize)?)
                        }
                        Op::Return if pc >= frontier => {
                            ret = Some(pc);
                            break;
                        }
                        _ => (),
                    }
                }
                let ret = ret?;
                let region = Region::decode(program, start, ret + 1, true, None, self.disabled)?;
                if self.disabled.closure
                    && (region.store.is_some() || region.ops.iter().any(|d| d.op == Op::LoadCell))
                {
                    return None;
                }
                // Prefer the existing OSR kernel for a single loop and exit.
                if region.cyclic
                    && !(self.disabled.enabled(27)
                        && region
                            .ops
                            .iter()
                            .filter(|d| matches!(d.op, Op::IfTrue | Op::IfFalse))
                            .count()
                            >= 4)
                    && region
                        .ops
                        .iter()
                        .filter(|d| {
                            d.op == Op::Return
                                || (matches!(d.op, Op::IfTrue | Op::IfFalse | Op::Jump)
                                    && d.displacement() < 0)
                        })
                        .count()
                        <= 2
                {
                    return None;
                }
                // Check once per immutable leaf. A missing empty activation
                // can only be skipped for reads from outer environments.
                let parent_safe = !self.disabled.parent
                    && region.store.is_none()
                    && !region.cells.is_empty()
                    && region
                        .cells
                        .iter()
                        .all(|&i| region.ops[i].op == Op::LoadCell && region.ops[i].b != 0);
                Some(Site {
                    parent_safe,
                    last_used: 0,
                    fields: [[0; 4]; 4],
                    exits: 0,
                    integer_hits: 0,
                    version_cooldown: 0,
                    version_penalty: 0,
                    region,
                    heat: 0,
                    hints: [0; 4],
                    kernel: None,
                    int_version: None,
                })
            })
        };
        let site = entry.as_mut()?;
        // Failed integer kernels never commit stores. The caller's argument
        // window and PC form the deopt snapshot. Recompile at the next safe
        // entry after repeated exits, retaining the old mapping on failure.
        if !self.frozen && site.exits >= 3 && site.region.integer && self.stats.compiled < 256 {
            site.exits = 0;
            let old = site.kernel.as_ref()?.bytes();
            let mut wide = site.region.clone();
            wide.integer = false;
            if let Some(k) = self.compiler.compile(&wide).filter(|k| {
                k.bytes() <= 65536 && k.bytes() <= self.cap - (self.stats.code_bytes - old)
            }) {
                self.stats.code_bytes = self.stats.code_bytes - old + k.bytes();
                self.stats.compiled += 1;
                self.stats.widenings += 1;
                self.stats.compile_ns = self.stats.compile_ns.saturating_add(k.compile_ns());
                if self.disabled.enabled(31)
                    && (!self.disabled.enabled(53)
                        || site.integer_hits >= 16 && old <= self.cap / 8)
                    && self.stats.code_bytes + old <= self.cap
                {
                    site.int_version = site.kernel.take();
                    self.stats.code_bytes += old;
                }
                site.kernel = Some(k);
                site.region = wide;
            }
        }
        let r = &mut site.region;
        if from_parent && !site.parent_safe {
            return None;
        }
        let spent = r.ops.len() as u64 + u64::from(r.store.is_some());
        if spent > budget {
            return None;
        }
        if site.kernel.is_none() {
            if self.frozen {
                return None;
            }
            use Op::*;
            if site.heat == 0 {
                r.integer = !r.disabled.integer
                    && r.cells.is_empty()
                    && r.store.is_none()
                    && r.ops.iter().all(|d| {
                        matches!(
                            d.op,
                            Constant
                                | Copy
                                | Plus
                                | Minus
                                | Times
                                | BitAnd
                                | BitOr
                                | BitXor
                                | BitNot
                                | ShiftLeft
                                | ShiftRight
                                | Return
                        )
                    })
                    && r.constants.iter().copied().all(exact_int);
            }
            r.integer &= r
                .inputs
                .iter()
                .all(|&a| matches!(args.get(a as usize),Some(Value::Number(x)) if exact_int(*x)));
            site.heat = site.heat.saturating_add(1);
            if site.heat < self.threshold {
                return None;
            }
            if self.stats.compiled < 256 && self.stats.code_bytes < self.cap {
                site.kernel = self.compiler.compile(r).filter(|k| {
                    k.bytes() <= 65536 && k.bytes() <= self.cap - self.stats.code_bytes
                });
            }
            let Some(k) = &site.kernel else {
                *entry = None;
                self.stats.rejected += 1;
                return None;
            };
            self.stats.compiled += 1;
            self.stats.code_bytes += k.bytes();
            self.stats.compile_ns = self.stats.compile_ns.saturating_add(k.compile_ns());
        }
        for &a in &r.inputs {
            let Some(Value::Number(x)) = args.get(a as usize) else {
                self.stats.guard_misses += 1;
                return None;
            };
            if r.integer && !exact_int(*x) {
                site.exits = site.exits.saturating_add(1);
                self.stats.guard_misses += 1;
                return None;
            }
            self.scratch[a as usize] = *x;
        }
        let (heap, env, global) = closure;
        let cells = &mut self.inputs;
        for (pos, &i) in r.cells.iter().enumerate() {
            let d = r.ops[i];
            if r.disabled.enabled(26) && pos > 0 {
                let prev = r.cells[pos - 1];
                let other = r.ops[prev];
                if d.op == other.op
                    && d.bc() == other.bc()
                    && (d.op == Op::LoadCell
                        || program.literal(start + i, d.c)
                            == program.literal(start + prev, other.c))
                {
                    cells[i] = cells[prev];
                    continue;
                }
            }
            let value = if d.op == Op::GetLiteral {
                let receiver = *args.get(d.b as usize)?;
                if let Value::String(key) = receiver
                    && program.text(program.literal(start + i, d.c))? == b"length".map(u16::from)
                {
                    cells[i] = text::string(key, program, heap).len() as f64;
                    self.stats.string_lengths += 1;
                    continue;
                }
                let Value::Object(h) = receiver else {
                    self.stats.guard_misses += 1;
                    return None;
                };
                if Some(h) == global {
                    return None;
                }
                let key = program.text(program.literal(start + i, d.c))?;
                if r.disabled.pic {
                    heap.load_literal(h, key, &mut site.hints[i % 4], global)
                } else {
                    heap.load_cached_literal(h, key, &mut site.fields[i % 4], global)
                }
                .ok()?
            } else {
                heap.cell(env?, d.b.checked_sub(u8::from(from_parent))?, d.c)
                    .ok()?
            };
            let Some(Value::Number(x)) = value else {
                self.stats.guard_misses += 1;
                return None;
            };
            cells[i] = x;
        }
        // Specialized dispatch is bounded even for long runs of fractions.
        let adaptive = self.disabled.enabled(53) && site.int_version.is_some();
        let probe = !adaptive || site.version_cooldown == 0;
        let narrow = site.int_version.as_ref().filter(|_| {
            probe && {
                r.inputs
                    .iter()
                    .all(|&a| exact_int(self.scratch[a as usize]))
            }
        });
        let timing = self
            .profile
            .as_ref()
            .filter(|_| self.disabled.enabled(57))
            .map(|p| (p.0)());
        let int_hit = narrow.is_some_and(|k| k.run(&mut self.scratch, cells, 1) == (1, false));
        if adaptive && self.disabled.enabled(75) {
            // Back off geometrically for long fractional runs. Resume probing
            // immediately after the first successful integer invocation.
            if int_hit {
                site.version_penalty = 0;
                site.version_cooldown = 0;
            } else if probe {
                site.version_penalty = (site.version_penalty + 1).min(6);
                site.version_cooldown = (1u8 << site.version_penalty) - 1;
            } else {
                site.version_cooldown -= 1;
                self.stats.version_skips += 1;
            }
        } else if adaptive {
            site.version_cooldown = if int_hit {
                0
            } else if probe {
                15
            } else {
                site.version_cooldown - 1
            };
        }
        if r.integer && self.disabled.enabled(53) {
            site.integer_hits = site.integer_hits.saturating_add(1);
        }
        // The integer backend stores only on success. Overflow can retry
        // the wide mapping without re-entering guest dispatch.
        let failed =
            !int_hit && site.kernel.as_ref()?.run(&mut self.scratch, cells, 1) != (1, false);
        if let (Some(begin), Some(p)) = (timing, &mut self.profile) {
            p.2 = Some((begin, (p.0)()));
        }
        if failed {
            site.exits = site.exits.saturating_add(1);
            self.stats.deopts += 1;
            return None;
        }
        site.exits = 0;
        if let Some(store) = r.store {
            let value = Value::Number(self.scratch[store.a as usize]);
            if !heap.set_cell(env?, store.b, store.c, value, false).ok()? {
                self.stats.deopts += 1;
                return None;
            }
        }
        let spent = if r.cyclic {
            let cost = spent.checked_add_signed(-(self.scratch[255] as i64))?;
            if cost > budget {
                self.stats.deopts += 1;
                return None;
            }
            self.stats.cfg_calls += 1;
            cost
        } else if r.control_flow {
            spent
                .checked_sub(self.scratch[255] as u64)
                .filter(|&n| n > 0)?
        } else {
            spent
        };
        self.stats.native_fuel = self.stats.native_fuel.saturating_add(spent);
        self.stats.integer_calls += u64::from(r.integer || int_hit);
        if !self.frozen {
            if int_hit {
                self.stats
                    .observe(site.int_version.as_deref_mut()?, 1, false);
            } else {
                self.stats.observe(site.kernel.as_deref_mut()?, 1, false);
            }
        }
        site.last_used = self.stats.entries.saturating_add(self.stats.leaf_calls);
        self.stats.parent_calls += u64::from(from_parent);
        self.stats.leaf_calls += 1;
        Some((self.scratch[r.outputs[0] as usize], spent))
    }
}
