//! Yield resumes in the same verified register. Abrupt inputs take ordinary
//! throw and return paths, including enclosing iterator and finally cleanups.
use super::*;
use ruvex_bytecode::Exception;

impl Emitter<'_> {
    #[inline(never)]
    pub(super) fn yield_expression(
        &mut self,
        value: Option<usize>,
        delegate: bool,
        span: Span,
        depth: u16,
        dst: u8,
    ) -> Result<u8, Error> {
        if let Some(expr) = value {
            self.emit(expr, depth)?;
        } else {
            self.words.push(Op::Empty.abc(dst, 0, 0));
        }
        self.words
            .try_reserve(if self.async_generator { 192 } else { 64 })
            .map_err(|_| Error::Allocation)?;
        if delegate {
            return self.delegate_yield(span, depth, dst);
        }
        self.resume_expression(span, depth, dst, Op::Yield)
    }

    pub(super) fn resume_expression(
        &mut self,
        span: Span,
        depth: u16,
        dst: u8,
        op: Op,
    ) -> Result<u8, Error> {
        let tmp = self
            .region
            .name(depth + 2, span)
            .ok_or(Error::Limit(span))?
            .register;
        let mode = dst + 1;
        let one = self.constant(span, tmp, 1.)?;
        self.words.push(op.abc(dst, 0, 0));
        self.words.push(Op::ResumeKind.abc(mode, 0, 0));
        let next = control::marker(&mut self.words);
        self.words.push(one);
        self.words.push(Op::StrictEq.abc(tmp, mode, tmp));
        let thrown = control::marker(&mut self.words);
        self.control.returning(&mut self.words, dst)?;
        control::patch(span, &mut self.words, thrown, Op::IfFalse, tmp)?;
        self.words.push(Op::Throw.abc(dst, 0, 0));
        control::patch(span, &mut self.words, next, Op::IfFalse, mode)?;
        Ok(dst)
    }

    /// Cache next once. Re-read return and throw only when that completion
    /// arrives. An unfinished delegate result crosses the boundary unchanged.
    fn delegate_yield(&mut self, span: Span, depth: u16, dst: u8) -> Result<u8, Error> {
        let extra = if self.async_generator { 4 } else { 0 };
        let tmp = self
            .region
            .name(depth + 7 + extra, span)
            .ok_or(Error::Limit(span))?
            .register;
        let (next, callee, arg, kind, test) = (dst + 1, dst + 2, dst + 4, dst + 5, tmp - 1);
        let one = self.constant(span, tmp, 1.)?;
        let return_key = self.text_word(span, Op::Text, test, "return")?;
        let throw_key = self.text_word(span, Op::Text, test, "throw")?;
        let done = self.text_word(span, Op::Text, test, "done")?;
        let value = self.text_word(span, Op::Text, test, "value")?;
        if self.async_generator {
            self.acquire_async_iterator(span, callee, tmp, dst)?;
        } else {
            self.acquire_iterator(span, callee, tmp, dst)?;
        }
        self.words.push(Op::Copy.abc(next, callee, 0));
        self.words.push(Op::Empty.abc(arg, 0, 0));
        self.words.push(Op::Empty.abc(kind, 0, 0));
        let call = self.words.len();
        if self.async_generator {
            control::await_step(
                &mut self.words,
                callee,
                dst,
                test,
                done,
                value,
                control::SyncClose::Delegate {
                    kind,
                    one,
                    number: tmp,
                },
            );
        } else {
            self.words.push(Op::Call.abc(dst, callee, 1));
        }
        self.words.push(Op::RequireObject.abc(dst, 0, 0));
        self.words.push(done);
        self.words.push(Op::Get.abc(test, dst, test));
        let pending = control::marker(&mut self.words);
        self.words.push(value);
        self.words.push(Op::Get.abc(dst, dst, test));
        self.words.push(one);
        self.words.push(Op::StrictEq.abc(test, kind, tmp));
        let finished = control::marker(&mut self.words);
        self.control.returning(&mut self.words, dst)?;
        control::patch(span, &mut self.words, pending, Op::IfFalse, test)?;
        if self.async_generator {
            self.words.push(value);
            self.words.push(Op::Get.abc(dst, dst, test));
            // A delegated async iterator already owns the value protocol.
        }
        self.words.push(Op::YieldResult.abc(dst, 0, 0));
        self.words.push(Op::Copy.abc(arg, dst, 0));
        self.words.push(Op::ResumeKind.abc(kind, 0, 0));
        self.words.push(Op::Copy.abc(callee, next, 0));
        let branch = |pc: usize, reg: u8| {
            Op::IfFalse
                .branch(reg, call as i32 - pc as i32 - 1)
                .ok_or(Error::Limit(span))
        };
        self.words.push(branch(self.words.len(), kind)?);
        self.words.push(one);
        self.words.push(Op::StrictEq.abc(test, kind, tmp));
        let on_throw = control::marker(&mut self.words);
        for (key, abrupt) in [(return_key, false), (throw_key, true)] {
            if abrupt {
                control::patch(span, &mut self.words, on_throw, Op::IfFalse, test)?;
            }
            self.words.push(key);
            if self.async_generator {
                control::async_resume_method(&mut self.words, callee, test);
            } else {
                self.words.push(Op::Get.abc(callee, callee + 1, test));
            }
            self.words.push(Op::IsNullish.abc(test, callee, 0));
            self.words.push(branch(self.words.len(), test)?);
            if abrupt {
                let mode = if self.async_generator {
                    // Async-from-sync throw closes synchronously, but the
                    // caller observes its rejection only after an await.
                    // Keep the reason out of Promise resolution: a thrown
                    // thenable must never be assimilated here.
                    let native = control::marker(&mut self.words);
                    let reject = control::marker(&mut self.words);
                    control::close_iterator(&mut self.words, callee, test, return_key, false);
                    self.words.push(Exception::TypeError.raise());
                    control::patch(span, &mut self.words, reject, Op::Guard, tmp)?;
                    self.words.push(Op::Empty.abc(dst, 0, 0));
                    control::await_value(&mut self.words, dst, test);
                    self.words.push(Op::Throw.abc(tmp, 0, 0));
                    control::patch(span, &mut self.words, native, Op::IfFalse, callee + 4)?;
                    control::CloseMode::MissingAsyncThrow
                } else {
                    control::CloseMode::Sync
                };
                control::close_protocol(&mut self.words, callee, test, return_key, false, mode);
                self.words.push(Exception::TypeError.raise());
            } else {
                if self.async_generator {
                    control::await_value(&mut self.words, dst, test);
                }
                self.control.returning(&mut self.words, dst)?;
            }
        }
        control::patch(span, &mut self.words, finished, Op::IfFalse, test)?;
        Ok(dst)
    }
}
