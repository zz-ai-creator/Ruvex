//! Foreign entry points. No borrowed VM values escape the receive callback.
#![deny(unsafe_op_in_unsafe_fn)]
mod grants;
mod session;

use ruvex_engine::{CompileLimits, Progress, Task, Value};
use std::{ffi::c_void, num::NonZeroU64, ops::ControlFlow, panic::catch_unwind};

#[repr(i32)]
#[derive(Clone, Copy)]
pub enum Status {
    Ok = 0,
    Invalid = 1,
    Compile = 2,
    Image = 3,
    Exhausted = 4,
    Cancelled = 5,
    Exception = 6,
    Unsupported = 7,
    Storage = 8,
    Panic = 9,
    TooLarge = 10,
    Busy = 11,
    Finished = 12,
    Missing = 13,
    Waiting = 14,
}

#[repr(C)]
#[derive(Default)]
pub struct Output {
    kind: u32,
    negative: u32,
    number: f64,
    data: *const c_void,
    length: usize,
}

type Poll = extern "C" fn(*mut c_void) -> i32;
type Receive = extern "C" fn(*mut c_void, *const Output);

/// Evaluate one UTF-8 script (0) or verified RVBC image (1).
///
/// # Safety
/// A nonempty input must be a live, readable, immutable allocation of at
/// least length bytes for the entire call. Callbacks must match the header,
/// return normally, and never retain or modify the borrowed output or data.
/// The caller must keep context valid for the callbacks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_eval(
    format: u32,
    input: *const u8,
    length: usize,
    fuel: u64,
    context: *mut c_void,
    poll: Option<Poll>,
    receive: Option<Receive>,
) -> Status {
    boundary(|| {
        // SAFETY: the caller supplies an immutable input as documented above.
        let program = match unsafe { load(format, input, length) } {
            Ok(p) => p,
            Err(status) => return status,
        };
        let Ok(mut task) = Task::start(&program, 65536) else {
            return Status::Storage;
        };
        drive(&mut task, fuel, context, poll, receive, false)
    })
}

unsafe fn load(
    format: u32,
    input: *const u8,
    length: usize,
) -> Result<ruvex_engine::Program, Status> {
    let max = match format {
        0 => CompileLimits::standard().source_bytes(),
        1 => ruvex_image::MAX_BYTES,
        _ => return Err(Status::Invalid),
    };
    if length > max || length > isize::MAX as usize {
        return Err(Status::TooLarge);
    }
    let bytes = if length == 0 {
        &[]
    } else if input.is_null() {
        return Err(Status::Invalid);
    } else {
        // SAFETY: the caller guarantees a readable immutable buffer. Length
        // is bounded above and u8 has no additional alignment requirement.
        unsafe { std::slice::from_raw_parts(input, length) }
    };

    let program = if format == 0 {
        let Ok(source) = std::str::from_utf8(bytes) else {
            return Err(Status::Invalid);
        };
        let Ok(program) = ruvex_engine::compile_script(source) else {
            return Err(Status::Compile);
        };
        program
    } else {
        let Ok(program) = ruvex_image::decode(bytes) else {
            return Err(Status::Image);
        };
        program
    };
    Ok(program)
}

fn drive(
    task: &mut Task<'_>,
    fuel: u64,
    context: *mut c_void,
    poll: Option<Poll>,
    receive: Option<Receive>,
    persistent: bool,
) -> Status {
    let mut remaining = fuel;
    let progress = if let Some(check) = poll {
        match task.resume_interruptible(&mut remaining, NonZeroU64::new(1024).unwrap(), || {
            check(context) != 0
        }) {
            ControlFlow::Break(()) => return Status::Cancelled,
            ControlFlow::Continue(p) => p,
        }
    } else {
        task.resume(&mut remaining)
    };
    deliver(progress, context, receive, persistent)
}

fn deliver(
    progress: Progress<'_>,
    context: *mut c_void,
    receive: Option<Receive>,
    persistent: bool,
) -> Status {
    let mut result = Output::default();
    result.kind = match progress {
        Progress::Done(Value::Undefined) => 0,
        Progress::Done(Value::Null) => 1,
        Progress::Done(Value::Boolean(b)) => {
            result.number = f64::from(b);
            2
        }
        Progress::Done(Value::Number(n)) => {
            result.number = n;
            3
        }
        Progress::Done(Value::String(units)) => {
            result.data = units.as_ptr().cast();
            result.length = units.len();
            4
        }
        Progress::Done(Value::BigInt { negative, words }) => {
            result.negative = u32::from(negative);
            result.data = words.as_ptr().cast();
            result.length = words.len();
            5
        }
        Progress::Object if persistent => 6,
        Progress::Paused => return Status::Exhausted,
        Progress::Failed(_) => return Status::Storage,
        Progress::Thrown(_) | Progress::Raised(_) | Progress::RaisedObject => {
            return Status::Exception;
        }
        _ => return Status::Unsupported,
    };
    if let Some(send) = receive {
        send(context, &result);
    }
    Status::Ok
}

fn boundary(f: impl FnOnce() -> Status + std::panic::UnwindSafe) -> Status {
    match catch_unwind(f) {
        Ok(status) => status,
        Err(payload) => {
            // A custom panic payload may itself panic when dropped.
            std::mem::forget(payload);
            Status::Panic
        }
    }
}
