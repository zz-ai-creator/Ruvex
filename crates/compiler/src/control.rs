//! Structured control lowers to ordinary register branches. A finally clause
//! is emitted once. Two reserved registers per nested clause hold the payload
//! and the normal (undefined), return (false), throw (true), break (null)
//! or continue (numeric zero) completion. Positive numbers identify labelled
//! transfers which must resume at a specific enclosing statement.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Destination {
    pub target: u16,
    pub advance: bool,
    pub constant: u16,
}
struct Label {
    regions: usize,
    loops: usize,
    exits: Vec<usize>,
}
struct Cleanup {
    destinations: Vec<Destination>,
    saved: u8,
    guard: usize,
    returns: Vec<usize>,
    executing: bool,
    has_return: bool,
    breaks: bool,
    continues: bool,
}
struct Protected {
    handler: Option<usize>,
    success: Option<usize>,
    cleanup: Option<Cleanup>,
}
struct Selection {
    input: u8,
    outer_regions: usize,
    miss: Option<(usize, Op, u8)>,
    default: Option<usize>,
    exits: Vec<usize>,
}
struct Iteration {
    header: usize,
    closes: bool,
    step: Option<usize>,
    renew: Option<(u8, u8)>,
    switches: usize,
    outer_regions: usize,
    stop: Option<(usize, u8, Op)>,
    advances: Vec<usize>,
    exits: Vec<usize>,
}
pub(super) struct Control {
    labels: Vec<Label>,
    loops: Vec<Iteration>,
    selectors: u16,
    pub cursors: u16,
    selections: Vec<Selection>,
    base: u16,
    pub width: u16,
    area: Span,
    branches: Vec<usize>,
    regions: Vec<Protected>,
    nesting: u16,
}

// The first test dominates every entry into the body. Reserve a scratch
// register above the loop's actual operands, so sequential loops reuse
// storage. Reject implicit register ranges and unbounded scan costs.
fn invariant_bound(
    test: &[u32],
    body: &[u32],
    base: u16,
) -> Option<(ruvex_bytecode::Decoded, ruvex_bytecode::Decoded, u16)> {
    use ruvex_bytecode::{Decoded, Op::*};
    let &[load, compare] = test else { return None };
    let load = Decoded::decode(load)?;
    let cmp = Decoded::decode(compare)?;
    if load.op != Constant
        || !matches!(
            cmp.op,
            Less | Greater | AtMost | AtLeast | StrictEq | StrictNe
        )
        || (cmp.b == load.a) == (cmp.c == load.a)
        || cmp.a != load.a
        || u16::from(load.a) <= base
        || body.len() > 64
    {
        return None;
    }
    let mut high = cmp.a.max(cmp.b).max(cmp.c);
    for &word in body {
        let i = Decoded::decode(word)?;
        high = high.max(match i.op {
            Constant | Text | Empty | Null | True | False | IfTrue | IfFalse => i.a,
            Copy | Negate | Positive | Not | ToNumeric | Increment | Decrement | BitNot => {
                i.a.max(i.b)
            }
            Plus | Minus | Times | Quotient | Rem | Less | Greater | AtMost | AtLeast
            | StrictEq | StrictNe | Equal | NotEqual | BitAnd | BitOr | BitXor | ShiftLeft
            | ShiftRight | LogicalRight | Set | StrictSet | Get => i.a.max(i.b).max(i.c),
            _ => return None,
        });
    }
    Some((load, cmp, u16::from(high) + 1))
}

pub(super) fn marker(words: &mut Vec<u32>) -> usize {
    let pos = words.len();
    words.push(0);
    pos
}

pub(super) enum SyncClose {
    Next,
    Delegate { kind: u8, one: u32, number: u8 },
    Return,
}

pub(super) fn await_step(
    words: &mut Vec<u32>,
    cursor: u8,
    out: u8,
    tmp: u8,
    done: u32,
    value: u32,
    close: SyncClose,
) {
    let call = Op::Call.abc(
        out,
        cursor,
        u8::from(matches!(close, SyncClose::Delegate { .. })),
    );
    let direct = marker(words);
    let reject = marker(words);
    words.push(call);
    words.push(Op::RequireObject.abc(out, 0, 0));
    words.push(done);
    words.push(Op::Get.abc(tmp, out, tmp));
    words.push(Op::Not.abc(tmp, tmp, 0));
    words.push(Op::Not.abc(cursor + 6, tmp, 0));
    words.push(value);
    words.push(Op::Get.abc(cursor + 7, out, tmp));
    // The private receiver is true for done, false for a non-closing
    // return, or the original iterator for a pending next/throw result.
    if !matches!(close, SyncClose::Return) {
        let skip = marker(words);
        if let SyncClose::Delegate { kind, one, number } = close {
            words.push(one);
            words.push(Op::StrictNe.abc(tmp, kind, number));
            words.push(Op::IfFalse.branch(tmp, 1).expect("return"));
        }
        words.push(Op::Copy.abc(cursor + 6, cursor + 1, 0));
        words[skip] = Op::IfTrue
            .branch(cursor + 6, (words.len() - skip - 1) as i32)
            .expect("done");
    }
    words.push(Op::SyncContinuation.abc(cursor + 5, 0, 0));
    words.push(Op::Call.abc(out, cursor + 5, 1));
    let ready = marker(words);
    reject_after_await(words, reject, cursor, out, tmp);
    words[direct] = Op::IfFalse
        .branch(cursor + 4, (words.len() - direct - 1) as i32)
        .expect("direct");
    words.push(call);
    words[ready] = Op::Jump
        .branch(0, (words.len() - ready - 1) as i32)
        .expect("await result");
    await_value(words, out, tmp);
}

fn reject_after_await(words: &mut Vec<u32>, reject: usize, cursor: u8, out: u8, tmp: u8) {
    // Abrupt completion inside the sync adapter rejects its promise.
    // Suspend before propagating the original reason, without assimilating it.
    words[reject] = Op::Guard
        .branch(cursor + 5, (words.len() - reject - 1) as i32)
        .expect("sync rejection");
    words.push(Op::Empty.abc(out, 0, 0));
    await_value(words, out, tmp);
    words.push(Op::Throw.abc(cursor + 5, 0, 0));
}

/// A sync adapter looks up return and throw inside the promise operation.
/// The next method, by contrast, is acquired before the adapter exists.
pub(super) fn async_resume_method(words: &mut Vec<u32>, cursor: u8, key: u8) {
    let get = Op::Get.abc(cursor, cursor + 1, key);
    let direct = marker(words);
    let reject = marker(words);
    words.push(get);
    let ready = marker(words);
    reject_after_await(words, reject, cursor, key, cursor);
    words[direct] = Op::IfFalse
        .branch(cursor + 4, (words.len() - direct - 1) as i32)
        .expect("direct lookup");
    words.push(get);
    words[ready] = Op::Jump
        .branch(0, (words.len() - ready - 1) as i32)
        .expect("method ready");
}

pub(super) fn await_value(words: &mut Vec<u32>, value: u8, mode: u8) {
    words.push(Op::Yield.abc(value, 0, 0));
    words.push(Op::ResumeKind.abc(mode, 0, 0));
    words.push(Op::IfFalse.branch(mode, 1).expect("resume"));
    words.push(Op::Throw.abc(value, 0, 0));
}

// Undefined: no outstanding wait. False: pending. True: an async method was awaited.
pub(super) fn flush_disposal(words: &mut Vec<u32>, state: u8, out: u8) {
    words.push(Op::False.abc(out, 0, 0));
    words.push(Op::StrictEq.abc(out, state, out));
    let skip = marker(words);
    words.push(Op::Empty.abc(state, 0, 0));
    await_value(words, state, out);
    words[skip] = Op::IfFalse
        .branch(out, (words.len() - skip - 1) as i32)
        .expect("bounded wait");
}

pub(super) fn close_iterator(
    words: &mut Vec<u32>,
    method: u8,
    out: u8,
    return_key: u32,
    throwing: bool,
) {
    close_protocol(words, method, out, return_key, throwing, CloseMode::Sync);
}

pub(super) enum CloseMode {
    Sync,
    AsyncIteration([u32; 2]),
    MissingAsyncThrow,
}

pub(super) fn close_protocol(
    words: &mut Vec<u32>,
    method: u8,
    out: u8,
    return_key: u32,
    throwing: bool,
    mode: CloseMode,
) {
    let owner = method + 1;
    words.push(return_key);
    if matches!(mode, CloseMode::AsyncIteration(_)) {
        async_resume_method(words, method, out);
    } else {
        words.push(Op::Get.abc(method, owner, out));
    }
    words.push(Op::IsNullish.abc(out, method, 0));
    let present = marker(words);
    let skip = marker(words);
    let completed = if let CloseMode::AsyncIteration([done, value]) = mode {
        // The adapter has a return method even when the sync iterator does
        // not. Resolve its ordinary iterator result, observing inherited then.
        let scratch = method + 5;
        words.push(Op::NewObject.abc(out, 2, 0));
        words.push(value);
        words.push(Op::Empty.abc(scratch, 0, 0));
        words.push(Op::Define.abc(out, method, scratch));
        words.push(done);
        words.push(Op::True.abc(scratch, 0, 0));
        words.push(Op::Define.abc(out, method, scratch));
        await_value(words, out, method);
        Some(marker(words))
    } else {
        None
    };
    words[present] = Op::IfFalse
        .branch(out, (words.len() - present - 1) as i32)
        .expect("present");
    match mode {
        CloseMode::Sync => words.push(Op::Call.abc(out, method, 0)),
        CloseMode::AsyncIteration([done, value]) => {
            await_step(words, method, out, method, done, value, SyncClose::Return);
        }
        CloseMode::MissingAsyncThrow => {
            words.push(Op::Call.abc(out, method, 0));
            await_value(words, out, method);
        }
    }
    if let Some(at) = completed {
        words[at] = Op::Jump
            .branch(0, (words.len() - at - 1) as i32)
            .expect("closed");
    }
    // An existing throw wins before the result type is examined.
    // Avoid allocating a discarded TypeError at the heap limit.
    if !throwing {
        words.push(Op::RequireObject.abc(out, 0, 0));
    }
    let branch = if completed.is_some() {
        Op::IfFalse
    } else {
        Op::Jump
    };
    words[skip] = branch
        .branch(
            if completed.is_some() { method + 4 } else { 0 },
            (words.len() - skip - 1) as i32,
        )
        .expect("absent");
}

pub(super) fn patch(
    area: Span,
    words: &mut [u32],
    at: usize,
    op: Op,
    reg: u8,
) -> Result<(), Error> {
    let offset = i32::try_from(words.len() - at - 1).map_err(|_| Error::Limit(area))?;
    words[at] = op.branch(reg, offset).ok_or(Error::Limit(area))?;
    Ok(())
}

impl Control {
    pub fn new(base: u16, area: Span, body: &[Statement]) -> Result<Self, Error> {
        let mut peak = 0;
        let mut depth = 0;
        let mut nesting = 0;
        let mut regions = 0;
        let mut branch_count = 0;
        let mut loops = 0;
        let mut max_loops = 0;
        let mut selectors = 0u16;
        let mut max_selectors = 0;
        let (mut cursors, mut max_cursors) = (0u16, 0u16);
        let mut cleanup = [false; 128];
        for statement in body {
            match *statement {
                Statement::Resource(_, first) => {
                    cursors += 1 + u16::from(first);
                    max_cursors = max_cursors.max(cursors);
                }
                Statement::Release(_, offset) => cursors -= 1 + u16::from(offset == Some(0)),
                Statement::If(_) => branch_count += 1,
                Statement::Loop { .. } | Statement::Enumerate { .. } => {
                    if let Statement::Enumerate {
                        values,
                        asynchronous,
                        ..
                    } = *statement
                    {
                        cursors += if asynchronous {
                            8
                        } else if values {
                            4
                        } else {
                            1
                        };
                        if values {
                            *cleanup.get_mut(depth).ok_or(Error::Limit(area))? = false;
                            depth += 1;
                            regions = regions.max(depth);
                        }
                        max_cursors = max_cursors.max(cursors);
                    }
                    loops += 1;
                    max_loops = max_loops.max(loops);
                }
                Statement::EndLoop(_) => loops -= 1,
                Statement::EndEnumeration {
                    values,
                    asynchronous,
                } => {
                    loops -= 1;
                    cursors -= if asynchronous {
                        8
                    } else if values {
                        4
                    } else {
                        1
                    };
                    depth -= usize::from(values);
                }
                Statement::Switch(_) => {
                    selectors += 1;
                    max_selectors = max_selectors.max(selectors)
                }
                Statement::EndSwitch => selectors -= 1,
                Statement::Try { cleanup: has, .. } => {
                    *cleanup.get_mut(depth).ok_or(Error::Limit(area))? = has;
                    depth += 1;
                    regions = regions.max(depth);
                    nesting += u16::from(has);
                    peak = peak.max(nesting);
                }
                Statement::EndTry => {
                    depth -= 1;
                    nesting -= u16::from(cleanup[depth]);
                }
                _ => {}
            }
        }
        let mut control = Self {
            base,
            width: base + 2 * peak + max_selectors + max_cursors,
            cursors: base + 2 * peak + max_selectors,
            selectors: base + 2 * peak,
            labels: Vec::new(),
            loops: Vec::new(),
            selections: Vec::new(),
            area,
            branches: Vec::new(),
            regions: Vec::new(),
            nesting: 0,
        };
        control
            .branches
            .try_reserve(branch_count.min(cleanup.len()))
            .map_err(|_| Error::Allocation)?;
        control
            .regions
            .try_reserve(regions)
            .map_err(|_| Error::Allocation)?;
        control
            .selections
            .try_reserve(max_selectors as usize)
            .map_err(|_| Error::Allocation)?;
        control
            .loops
            .try_reserve(max_loops)
            .map_err(|_| Error::Allocation)?;
        Ok(control)
    }
    pub(super) fn patch(&self, words: &mut [u32], at: usize, op: Op, reg: u8) -> Result<(), Error> {
        patch(self.area, words, at, op, reg)
    }

    pub fn branch(&mut self, words: &mut Vec<u32>, op: Op, test: u8) {
        let pc = marker(words);
        // Keep the source register in the pending word until its destination is known.
        words[pc] = op.abc(test, 0, 0);
        self.branches.push(pc);
    }

    pub fn returning(&mut self, words: &mut Vec<u32>, src: u8) -> Result<(), Error> {
        let Some(c) = self
            .regions
            .iter_mut()
            .rev()
            .filter_map(|r| r.cleanup.as_mut())
            .find(|c| !c.executing)
        else {
            words.push(Op::Return.abc(src, 0, 0));
            return Ok(());
        };
        words.push(Op::Copy.abc(c.saved, src, 0));
        words.push(Op::False.abc(c.saved + 1, 0, 0));
        c.has_return = true;
        c.returns.try_reserve(1).map_err(|_| Error::Allocation)?;
        c.returns.push(marker(words));
        Ok(())
    }

    pub fn repeating(&self) -> bool {
        !self.loops.is_empty()
    }

    pub fn iteration(
        &mut self,
        words: &mut Vec<u32>,
        out: u8,
        step: Option<usize>,
        renew: Option<(u8, u8)>,
    ) {
        words.push(Op::Empty.abc(out, 0, 0));
        if let Some((first, last)) = renew {
            words.push(Op::NextCells.abc(0, first, last));
        }
        self.loops.push(Iteration {
            header: words.len(),
            closes: false,
            step,
            renew,
            switches: self.selections.len(),
            outer_regions: self.regions.len(),
            stop: None,
            advances: Vec::new(),
            exits: Vec::new(),
        })
    }

    // Keep the first test in place, so a zero-trip loop or early return
    // never pays for an extra jump. Only duplicate short straight-line
    // tests whose operands are valid at the original loop header.
    pub fn end_pre_test(&mut self, words: &mut Vec<u32>, region: &mut Region) -> Result<(), Error> {
        let state = self.loops.last().expect("loop");
        if let Some((stop, test, Op::IfFalse)) = state.stop {
            let code = &words[state.header..stop];
            if code.len() <= 4
                && words.len() - state.header <= i16::MAX as usize
                && code.iter().all(|&word| {
                    matches!(
                        ruvex_bytecode::Decoded::decode(word).map(|i| i.op),
                        Some(
                            Op::Constant
                                | Op::Copy
                                | Op::Not
                                | Op::Less
                                | Op::Greater
                                | Op::AtMost
                                | Op::AtLeast
                                | Op::StrictEq
                                | Op::StrictNe
                                | Op::LoadCell
                                | Op::True
                                | Op::False
                        )
                    )
                })
            {
                words
                    .try_reserve(stop - state.header + 1)
                    .map_err(|_| Error::Allocation)?;
                let mut repeat = state.header;
                if let Some((literal, comparison, slot)) =
                    invariant_bound(&words[state.header..stop], &words[stop + 1..], self.width)
                    && let Some(place) = region.name(slot, self.area)
                {
                    words[repeat] = Op::Constant.indexed(place.register, literal.bc());
                    repeat += 1;
                    let operand = |r| if r == literal.a { place.register } else { r };
                    words[repeat] = comparison.op.abc(
                        comparison.a,
                        operand(comparison.b),
                        operand(comparison.c),
                    );
                }
                words.extend_from_within(repeat..stop);
                self.branch_back(words, stop + 1, test)?;
                return self.exit_loop(words);
            }
        }
        self.end_loop(words)
    }

    fn branch_back(&self, words: &mut Vec<u32>, header: usize, test: u8) -> Result<(), Error> {
        let distance =
            i32::try_from(words.len() + 1 - header).map_err(|_| Error::Limit(self.area))?;
        if let Some(word) = Op::IfTrue.branch(test, -distance) {
            words.push(word);
        } else {
            words.try_reserve(2).map_err(|_| Error::Allocation)?;
            words.push(Op::IfFalse.branch(test, 1).expect("skip jump"));
            words.push(
                Op::Jump
                    .branch(0, -distance - 1)
                    .ok_or(Error::Limit(self.area))?,
            );
        }
        Ok(())
    }

    pub fn end_post_test(&mut self, words: &mut Vec<u32>, test: u8) -> Result<(), Error> {
        let header = self.loops.last().expect("loop").header;
        self.branch_back(words, header, test)?;
        self.exit_loop(words)
    }

    pub fn condition(&mut self, words: &mut Vec<u32>, test: u8) {
        self.loops.last_mut().expect("loop").stop = Some((marker(words), test, Op::IfFalse));
    }

    pub fn iterator_done(&mut self, words: &mut Vec<u32>, test: u8) {
        self.loops.last_mut().expect("loop").stop = Some((marker(words), test, Op::IfTrue));
    }

    pub fn advance(&mut self, words: &mut Vec<u32>) -> Result<Option<usize>, Error> {
        let i = self.loops.last_mut().expect("loop");
        let step = i.step;
        let renew = i.renew;
        for pc in core::mem::take(&mut i.advances) {
            self.patch(words, pc, Op::Jump, 0)?
        }
        if let Some((first, last)) = renew {
            words.push(Op::NextCells.abc(0, first, last));
        }
        Ok(step)
    }

    fn repeat(&self, words: &mut Vec<u32>) -> Result<(), Error> {
        let i = self.loops.last().expect("loop");
        let back =
            i32::try_from(words.len() + 1 - i.header).map_err(|_| Error::Limit(self.area))?;
        words.push(Op::Jump.branch(0, -back).ok_or(Error::Limit(self.area))?);
        Ok(())
    }

    pub fn end_loop(&mut self, words: &mut Vec<u32>) -> Result<(), Error> {
        self.repeat(words)?;
        self.exit_loop(words)
    }

    fn exit_loop(&mut self, words: &mut [u32]) -> Result<(), Error> {
        let i = self.loops.pop().expect("loop");
        if let Some((pc, test, branch)) = i.stop {
            self.patch(words, pc, branch, test)?
        }
        for pc in i.exits {
            self.patch(words, pc, Op::Jump, 0)?
        }
        Ok(())
    }

    /// The iterator and its cached next method precede two completion slots.
    /// Exclude acquisition, next(), done and value from the protected body.
    pub fn protect_iterator(&mut self, words: &mut Vec<u32>, saved: u8) {
        self.loops.last_mut().expect("loop").closes = true;
        self.protect_close(marker(words), saved);
    }

    pub fn protect_pattern(&mut self, guard: usize, saved: u8) -> Result<(), Error> {
        self.regions.try_reserve(1).map_err(|_| Error::Allocation)?;
        self.protect_close(guard, saved);
        Ok(())
    }

    fn protect_close(&mut self, guard: usize, saved: u8) {
        self.regions.push(Protected {
            handler: None,
            success: None,
            cleanup: Some(Cleanup {
                saved,
                guard,
                returns: Vec::new(),
                executing: false,
                has_return: false,
                destinations: Vec::new(),
                breaks: false,
                continues: false,
            }),
        });
    }

    /// A return sent to a yield inside a destructuring target exits this
    /// pattern first. Close errors replace that return but never close twice.
    pub fn return_from_pattern(
        &mut self,
        words: &mut Vec<u32>,
        method: u8,
        key: u32,
    ) -> Result<(), Error> {
        let c = self.regions.pop().expect("pattern").cleanup.expect("close");
        if !c.has_return {
            return Ok(());
        }
        words.try_reserve(16).map_err(|_| Error::Allocation)?;
        for j in c.returns {
            self.patch(words, j, Op::Jump, 0)?;
        }
        let skip = marker(words);
        close_iterator(words, method, method + 3, key, false);
        self.patch(words, skip, Op::IfFalse, method + 2)?;
        self.returning(words, c.saved)
    }

    /// Normal advancement goes straight to the header. A throw preserves its
    /// original payload even if retrieving or calling return also throws.
    pub fn finish_iterator(
        &mut self,
        words: &mut Vec<u32>,
        out: u8,
        return_key: u32,
        sync_keys: Option<[u32; 2]>,
    ) -> Result<(), Error> {
        self.repeat(words)?;
        let c = self
            .regions
            .pop()
            .expect("iterator")
            .cleanup
            .expect("close");
        let method = c.saved - 2;
        self.patch(words, c.guard, Op::Guard, c.saved)?;
        let ignore = marker(words);
        close_protocol(
            words,
            method,
            out,
            return_key,
            true,
            sync_keys.map_or(CloseMode::Sync, CloseMode::AsyncIteration),
        );
        self.patch(words, ignore, Op::Guard, out)?;
        words.push(Op::Throw.abc(c.saved, 0, 0));

        if c.breaks || c.has_return || !c.destinations.is_empty() {
            for jump in c.returns {
                self.patch(words, jump, Op::Jump, 0)?;
            }
            close_protocol(
                words,
                method,
                out,
                return_key,
                false,
                sync_keys.map_or(CloseMode::Sync, CloseMode::AsyncIteration),
            );
            self.resume_labels(words, out, c.saved, &c.destinations)?;
            if c.has_return {
                if c.breaks {
                    // False denotes return and null denotes break.
                    words.push(Op::Null.abc(out, 0, 0));
                    words.push(Op::StrictNe.abc(out, c.saved + 1, out));
                    let skip = marker(words);
                    self.returning(words, c.saved)?;
                    self.patch(words, skip, Op::IfFalse, out)?;
                } else {
                    self.returning(words, c.saved)?;
                }
            }
            if c.breaks {
                words.push(Op::Copy.abc(out, c.saved, 0));
            }
        }
        self.exit_loop(words)
    }

    pub fn selection(&mut self, words: &mut Vec<u32>, out: u8) {
        let input = (self.selectors + self.selections.len() as u16) as u8;
        words.push(Op::Copy.abc(input, out, 0));
        words.push(Op::Empty.abc(out, 0, 0));
        self.selections.push(Selection {
            input,
            outer_regions: self.regions.len(),
            miss: None,
            default: None,
            exits: Vec::new(),
        });
    }
    // Fallthrough enters the next body without evaluating its selector.
    // A miss enters the next test. Defer default until all tests miss.
    pub fn next_case(&mut self, words: &mut Vec<u32>) -> Result<Option<usize>, Error> {
        if let Some((pc, op, test)) = self.selections.last_mut().expect("switch").miss.take() {
            let through = marker(words);
            self.patch(words, pc, op, test)?;
            return Ok(Some(through));
        }
        Ok(None)
    }
    pub fn case_body(
        &mut self,
        words: &mut Vec<u32>,
        through: Option<usize>,
        test: Option<u8>,
    ) -> Result<(), Error> {
        let s = self.selections.last_mut().expect("switch");
        if let Some(test) = test {
            words.push(Op::StrictEq.abc(test, s.input, test));
            s.miss = Some((marker(words), Op::IfFalse, test));
        } else {
            s.miss = Some((marker(words), Op::Jump, 0));
            s.default = Some(words.len());
        }
        if let Some(pc) = through {
            self.patch(words, pc, Op::Jump, 0)?
        }
        Ok(())
    }
    // A switch handles break but never continue. Only cleanups opened
    // inside the selected target are crossed by the transfer.
    pub fn begin_label(&mut self) -> Result<(), Error> {
        self.labels.try_reserve(1).map_err(|_| Error::Allocation)?;
        self.labels.push(Label {
            regions: self.regions.len(),
            loops: self.loops.len(),
            exits: Vec::new(),
        });
        Ok(())
    }
    pub fn end_label(&mut self, words: &mut [u32]) -> Result<(), Error> {
        for pc in self
            .labels
            .pop()
            .ok_or(Error::Unsupported(self.area))?
            .exits
        {
            self.patch(words, pc, Op::Jump, 0)?;
        }
        Ok(())
    }
    pub fn labeled(&mut self, words: &mut Vec<u32>, out: u8, d: Destination) -> Result<(), Error> {
        let label = self
            .labels
            .get_mut(d.target as usize)
            .ok_or(Error::Unsupported(self.area))?;
        let (outside, exits) = if d.advance {
            let i = self
                .loops
                .get_mut(label.loops)
                .ok_or(Error::Unsupported(self.area))?;
            (i.outer_regions + usize::from(i.closes), &mut i.advances)
        } else {
            (label.regions, &mut label.exits)
        };
        let jumps = if let Some(c) = self
            .regions
            .get_mut(outside..)
            .ok_or(Error::Unsupported(self.area))?
            .iter_mut()
            .rev()
            .filter_map(|r| r.cleanup.as_mut())
            .find(|c| !c.executing)
        {
            let constant = if let Some(existing) = c
                .destinations
                .iter()
                .find(|x| x.target == d.target && x.advance == d.advance)
            {
                existing.constant
            } else {
                c.destinations
                    .try_reserve(1)
                    .map_err(|_| Error::Allocation)?;
                c.destinations.push(d);
                d.constant
            };
            words.push(Op::Copy.abc(c.saved, out, 0));
            words.push(Op::Constant.indexed(c.saved + 1, constant));
            &mut c.returns
        } else {
            exits
        };
        jumps.try_reserve(1).map_err(|_| Error::Allocation)?;
        jumps.push(marker(words));
        Ok(())
    }
    fn resume_labels(
        &mut self,
        words: &mut Vec<u32>,
        out: u8,
        saved: u8,
        targets: &[Destination],
    ) -> Result<(), Error> {
        for &d in targets {
            if words.len() >= ruvex_bytecode::MAX_WORDS {
                return Err(Error::Limit(self.area));
            }
            words.try_reserve(8).map_err(|_| Error::Allocation)?;
            words.push(Op::Constant.indexed(out, d.constant));
            words.push(Op::StrictEq.abc(out, saved + 1, out));
            let skip = marker(words);
            words.push(Op::Copy.abc(out, saved, 0));
            self.labeled(words, out, d)?;
            self.patch(words, skip, Op::IfFalse, out)?;
        }
        Ok(())
    }

    pub fn transfer(
        &mut self,
        words: &mut Vec<u32>,
        out: u8,
        span: Span,
        advance: bool,
    ) -> Result<(), Error> {
        let target_loop = advance
            || self
                .loops
                .last()
                .is_some_and(|i| i.switches == self.selections.len());
        let (outside, exits) = if target_loop && !self.loops.is_empty() {
            let i = self.loops.last_mut().expect("loop");
            (
                i.outer_regions + usize::from(i.closes && advance),
                if advance {
                    &mut i.advances
                } else {
                    &mut i.exits
                },
            )
        } else if !advance && !self.selections.is_empty() {
            let s = self.selections.last_mut().expect("switch");
            (s.outer_regions, &mut s.exits)
        } else {
            return Err(Error::Syntax(ruvex_syntax::Error {
                kind: ruvex_syntax::ErrorKind::InvalidToken,
                at: span.start,
            }));
        };
        let jumps = if let Some(c) = self.regions[outside..]
            .iter_mut()
            .rev()
            .filter_map(|r| r.cleanup.as_mut())
            .find(|c| !c.executing)
        {
            words.push(Op::Copy.abc(c.saved, out, 0));
            if advance {
                c.continues = true;
                words.push(Op::False.abc(c.saved + 1, 0, 0));
                words.push(Op::Positive.abc(c.saved + 1, c.saved + 1, 0));
            } else {
                c.breaks = true;
                words.push(Op::Null.abc(c.saved + 1, 0, 0));
            }
            &mut c.returns
        } else {
            exits
        };
        jumps.try_reserve(1).map_err(|_| Error::Allocation)?;
        jumps.push(marker(words));
        Ok(())
    }
    pub fn end_selection(&mut self, words: &mut Vec<u32>) -> Result<(), Error> {
        let s = self.selections.pop().expect("switch");
        if let Some((pc, op, test)) = s.miss {
            if let Some(start) = s.default {
                words.push(Op::Jump.branch(0, 1).expect("past default transfer"));
                self.patch(words, pc, op, test)?;
                let delta =
                    i32::try_from(words.len() + 1 - start).map_err(|_| Error::Limit(self.area))?;
                words.push(Op::Jump.branch(0, -delta).ok_or(Error::Limit(self.area))?);
            } else {
                self.patch(words, pc, op, test)?
            }
        }
        for jump in s.exits {
            self.patch(words, jump, Op::Jump, 0)?
        }
        Ok(())
    }

    fn finish_catch(&self, words: &mut [u32]) -> Result<(), Error> {
        if let Some(jump) = self.regions.last().expect("try").success {
            self.patch(words, jump, Op::Jump, 0)?;
        }
        Ok(())
    }

    pub fn cleanup_register(&self) -> Result<u8, Error> {
        self.regions
            .last()
            .and_then(|r| r.cleanup.as_ref())
            .filter(|c| c.executing)
            .map(|c| c.saved)
            .ok_or(Error::Unsupported(self.area))
    }
    pub fn boundary(
        &mut self,
        words: &mut Vec<u32>,
        stmt: Statement,
        out: u8,
        preserve_completion: bool,
    ) -> Result<(), Error> {
        match stmt {
            Statement::Else | Statement::EndIf => {
                let pc = self.branches.pop().expect("if");
                let op = if words[pc] == 0 {
                    Op::Jump
                } else {
                    ruvex_bytecode::Decoded::decode(words[pc])
                        .expect("pending branch")
                        .op
                };
                let register = (words[pc] >> 8) as u8;
                if matches!(stmt, Statement::Else) {
                    self.branches.push(marker(words));
                }
                self.patch(words, pc, op, register)?;
            }
            Statement::Try { handler, cleanup } => {
                let cleanup = cleanup.then(|| {
                    let saved = (self.base + 2 * self.nesting) as u8;
                    self.nesting += 1;
                    Cleanup {
                        saved,
                        guard: marker(words),
                        returns: Vec::new(),
                        executing: false,
                        has_return: false,
                        destinations: Vec::new(),
                        breaks: false,
                        continues: false,
                    }
                });
                let handler = handler.then(|| marker(words));
                if !preserve_completion {
                    words.push(Op::Empty.abc(out, 0, 0));
                }
                self.regions.push(Protected {
                    handler,
                    success: None,
                    cleanup,
                });
            }
            Statement::Catch => {
                let region = self.regions.last_mut().expect("try");
                let handler = region.handler.take().expect("catch");
                if let Some(n) = ruvex_flow::direct_catch(&mut words[handler..], out) {
                    words.truncate(handler + n);
                } else {
                    region.success = Some(marker(words));
                    self.patch(words, handler, Op::Guard, out)?;
                }
            }
            Statement::Finally => {
                self.finish_catch(words)?;
                let region = self.regions.last_mut().expect("try");
                region.success = None;
                let c = region.cleanup.as_mut().expect("finally");
                c.executing = true;
                let (saved, guard) = (c.saved, c.guard);
                let returns = core::mem::take(&mut c.returns);
                words.push(Op::Copy.abc(saved, out, 0));
                words.push(Op::Empty.abc(saved + 1, 0, 0));
                let normal = marker(words);
                self.patch(words, guard, Op::Guard, saved)?;
                words.push(Op::True.abc(saved + 1, 0, 0));
                self.patch(words, normal, Op::Jump, 0)?;
                for jump in returns {
                    self.patch(words, jump, Op::Jump, 0)?;
                }
                words.push(Op::Empty.abc(out, 0, 0));
            }
            Statement::EndTry => {
                self.finish_catch(words)?;
                if let Some(c) = self.regions.pop().expect("try").cleanup {
                    self.nesting -= 1;
                    // No pending non-local control transfer. Only the tag can
                    // distinguish normal completion from throwing a falsy value.
                    if !c.has_return && !c.breaks && !c.continues && c.destinations.is_empty() {
                        words.push(Op::IfFalse.branch(c.saved + 1, 1).expect("normal cleanup"));
                        words.push(Op::Throw.abc(c.saved, 0, 0));
                        words.push(Op::Copy.abc(out, c.saved, 0));
                        return Ok(());
                    }
                    // A normal finally discards its own completion. An abrupt
                    // finally already left by a return branch or exceptional edge.
                    words.push(Op::Empty.abc(out, 0, 0));
                    words.push(Op::StrictEq.abc(out, c.saved + 1, out));
                    words.push(Op::IfFalse.branch(out, 2).expect("abrupt"));
                    words.push(Op::Copy.abc(out, c.saved, 0));
                    let done = marker(words);
                    self.resume_labels(words, out, c.saved, &c.destinations)?;
                    if c.breaks {
                        words.push(Op::Null.abc(out, 0, 0));
                        words.push(Op::StrictEq.abc(out, c.saved + 1, out));
                        let other = marker(words);
                        words.push(Op::Copy.abc(out, c.saved, 0));
                        self.transfer(words, out, self.area, false)?;
                        self.patch(words, other, Op::IfFalse, out)?;
                    }
                    if c.continues {
                        words.push(Op::False.abc(out, 0, 0));
                        words.push(Op::Positive.abc(out, out, 0));
                        words.push(Op::StrictEq.abc(out, c.saved + 1, out));
                        let other = marker(words);
                        words.push(Op::Copy.abc(out, c.saved, 0));
                        self.transfer(words, out, self.area, true)?;
                        self.patch(words, other, Op::IfFalse, out)?;
                    }
                    words.push(Op::IfFalse.branch(c.saved + 1, 1).expect("return"));
                    words.push(Op::Throw.abc(c.saved, 0, 0));
                    self.returning(words, c.saved)?;
                    self.patch(words, done, Op::Jump, 0)?;
                }
            }
            _ => unreachable!("structural boundary"),
        }
        Ok(())
    }
}
