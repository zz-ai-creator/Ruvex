//! Structured control lowers to ordinary register branches. A finally clause
//! is emitted once. Two reserved registers per nested clause hold the payload
//! and the normal (undefined), return (false), throw (true), break (null)
//! or continue (numeric zero) completion.
use super::*;

struct Cleanup {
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
    step: Option<usize>,
    renew: Option<(u8, u8)>,
    switches: usize,
    outer_regions: usize,
    stop: Option<(usize, u8)>,
    advances: Vec<usize>,
    exits: Vec<usize>,
}
pub(super) struct Control {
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

fn marker(words: &mut Vec<u32>) -> usize {
    let pos = words.len();
    words.push(0);
    pos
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
                Statement::If(_) => branch_count += 1,
                Statement::Loop { .. } | Statement::Enumerate { .. } => {
                    if matches!(statement, Statement::Enumerate { .. }) {
                        cursors += 1;
                        max_cursors = max_cursors.max(cursors);
                    }
                    loops += 1;
                    max_loops = max_loops.max(loops);
                }
                Statement::EndLoop(_) => loops -= 1,
                Statement::EndEnumeration => {
                    loops -= 1;
                    cursors -= 1;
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
    fn patch(&self, words: &mut [u32], at: usize, op: Op, reg: u8) -> Result<(), Error> {
        let offset = i32::try_from(words.len() - at - 1).map_err(|_| Error::Limit(self.area))?;
        words[at] = op.branch(reg, offset).ok_or(Error::Limit(self.area))?;
        Ok(())
    }

    pub fn branch(&mut self, words: &mut Vec<u32>, test: u8) {
        let pc = marker(words);
        // Keep the source register in the pending word until its destination is known.
        words[pc] = Op::IfFalse.abc(test, 0, 0);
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
            step,
            renew,
            switches: self.selections.len(),
            outer_regions: self.regions.len(),
            stop: None,
            advances: Vec::new(),
            exits: Vec::new(),
        })
    }

    pub fn condition(&mut self, words: &mut Vec<u32>, test: u8) {
        self.loops.last_mut().expect("loop").stop = Some((marker(words), test));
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

    pub fn end_loop(&mut self, words: &mut Vec<u32>) -> Result<(), Error> {
        let i = self.loops.pop().expect("loop");
        let back =
            i32::try_from(words.len() + 1 - i.header).map_err(|_| Error::Limit(self.area))?;
        words.push(Op::Jump.branch(0, -back).ok_or(Error::Limit(self.area))?);
        if let Some((pc, test)) = i.stop {
            self.patch(words, pc, Op::IfFalse, test)?
        }
        for pc in i.exits {
            self.patch(words, pc, Op::Jump, 0)?
        }
        Ok(())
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
                i.outer_regions,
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

    pub fn boundary(
        &mut self,
        words: &mut Vec<u32>,
        stmt: Statement,
        out: u8,
    ) -> Result<(), Error> {
        match stmt {
            Statement::Else | Statement::EndIf => {
                let pc = self.branches.pop().expect("if");
                let op = if words[pc] == 0 {
                    Op::Jump
                } else {
                    Op::IfFalse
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
                        breaks: false,
                        continues: false,
                    }
                });
                let handler = handler.then(|| marker(words));
                words.push(Op::Empty.abc(out, 0, 0));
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
                    if !c.has_return && !c.breaks && !c.continues {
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
