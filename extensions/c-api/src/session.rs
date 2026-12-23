//! Thread-local handles are never recycled. No registry borrow spans a callback.
use super::{Poll, Receive, Status, boundary, drive, load};
use ruvex_engine::{Program, Task};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

struct Session {
    // Drop the borrower first. Never expose the task or a reference to its program.
    task: Option<Task<'static>>,
    snapshot: Option<ruvex_engine::ResultSnapshot<'static>>,
    _owner: Rc<Program>,
    grants: Option<Rc<super::grants::Grants>>,
    started: bool,
    finished: bool,
    object: bool,
}

impl Session {
    fn new(program: Program) -> Result<Self, Status> {
        let owner = Rc::new(program);
        // SAFETY: the shared allocation is stable, immutable and privately owned.
        // The extended lifetime is confined to this struct. The task is dropped
        // before the Rc, including during unwinding and thread-local teardown.
        let program = unsafe { &*Rc::as_ptr(&owner) };
        let task = Task::start(program, 65536).map_err(|_| Status::Storage)?;
        Ok(Self {
            task: Some(task),
            snapshot: None,
            _owner: owner,
            grants: None,
            started: false,
            finished: false,
            object: false,
        })
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! {
    static TASKS: RefCell<HashMap<u64, Rc<RefCell<Session>>>> = RefCell::default();
}

/// Create a task and return its ID through out. Zero is never a valid ID.
///
/// # Safety
/// The input must satisfy the same requirements as ruvex_eval. The output
/// pointer must be aligned, writable and disjoint from the input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_task_create(
    format: u32,
    input: *const u8,
    length: usize,
    out: *mut u64,
) -> Status {
    if out.is_null() || !out.is_aligned() {
        return Status::Invalid;
    }
    // SAFETY: caller grants exclusive access to one aligned output slot.
    unsafe { out.write(0) };
    boundary(|| {
        // SAFETY: the caller keeps the input valid until creation returns.
        let program = match unsafe { load(format, input, length) } {
            Ok(p) => p,
            Err(status) => return status,
        };
        let task = match Session::new(program) {
            Ok(t) => Rc::new(RefCell::new(t)),
            Err(status) => return status,
        };
        let id = match register(task) {
            Ok(id) => id,
            Err(status) => return status,
        };
        // SAFETY: same caller-owned output slot as above.
        unsafe { out.write(id) };
        Status::Ok
    })
}

fn register(task: Rc<RefCell<Session>>) -> Result<u64, Status> {
    TASKS.with(|tasks| {
        let mut tasks = tasks.borrow_mut();
        tasks.try_reserve(1).map_err(|_| Status::Storage)?;
        let id = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Status::Storage)?;
        tasks.insert(id, task);
        Ok(id)
    })
}

/// Install an immutable host function table before the first resume.
///
/// # Safety
/// All arrays and UTF-8 names must be readable and immutable for this call.
/// Callbacks must match the header, remain callable throughout execution,
/// never unwind, and never retain argument slices or the reply pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_task_register(
    id: u64,
    modules: *const super::grants::Module,
    count: usize,
) -> Status {
    boundary(|| {
        let Some(task) = TASKS.with(|tasks| tasks.borrow().get(&id).cloned()) else {
            return Status::Invalid;
        };
        let Ok(mut state) = task.try_borrow_mut() else {
            return Status::Busy;
        };
        if state.started || state.grants.is_some() {
            return Status::Invalid;
        }
        // SAFETY: caller provides validated lifetimes for the registration descriptors.
        let grants = match unsafe { super::grants::Grants::copy(modules, count) } {
            Ok(table) => Rc::new(table),
            Err(status) => return status,
        };
        state.grants = Some(grants.clone());
        // SAFETY: the session and each retained object hold the grant storage
        // until after both the task and any result snapshots are dropped.
        let table = unsafe { grants.table() };
        let Some(task) = state.task.as_mut() else {
            return Status::Invalid;
        };
        if task.configure_imports(Some(table)).is_err() {
            // configure_imports validates the entire table before assignment.
            state.grants = None;
            return Status::Invalid;
        }
        Status::Ok
    })
}

/// Complete an asynchronous request without running guest code.
///
/// # Safety
/// For strings, data must point to length aligned, initialized UTF-16
/// units that remain readable and unchanged for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_task_complete(
    id: u64,
    request: u64,
    rejected: u32,
    value: super::Output,
) -> Status {
    use ruvex_engine::HostValue;
    boundary(|| {
        let Some(task) = TASKS.with(|tasks| tasks.borrow().get(&id).cloned()) else {
            return Status::Invalid;
        };
        let Ok(mut state) = task.try_borrow_mut() else {
            return Status::Busy;
        };
        if state.object || rejected > 1 {
            return Status::Invalid;
        }
        if state.finished {
            return Status::Finished;
        }
        let Some(grants) = state.grants.clone() else {
            return Status::Invalid;
        };
        let Ok(mut pending) = grants.pending.lock() else {
            return Status::Panic;
        };
        let index = (request & 255) as usize;
        let Some(&(id, ticket)) = pending.get(index).and_then(Option::as_ref) else {
            return Status::Missing;
        };
        if id != request {
            return Status::Missing;
        };
        let payload = match value.kind {
            0 => HostValue::Undefined,
            1 => HostValue::Null,
            2 => HostValue::Boolean(value.number != 0. && !value.number.is_nan()),
            3 => HostValue::Number(value.number),
            4 => {
                // SAFETY: the caller supplies the UTF-16 slice for the duration of completion.
                match unsafe {
                    super::grants::items(value.data.cast::<u16>(), value.length, 4 << 20)
                } {
                    Ok(text) => HostValue::Text(text),
                    Err(e) => return e,
                }
            }
            _ => return Status::Invalid,
        };
        let result = if rejected == 0 {
            Ok(payload)
        } else {
            Err(payload)
        };
        let Some(vm) = state.task.as_mut() else {
            return Status::Invalid;
        };
        match vm.complete_host_call(ticket, result) {
            Ok(true) => {
                pending[index] = None;
                Status::Ok
            }
            Ok(false) => Status::Missing,
            Err(_) => Status::Storage,
        }
    })
}

/// Continue a task on its creating thread. Exhaustion and host waits are resumable.
///
/// # Safety
/// Context and callbacks must satisfy the ruvex_eval contract for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_task_resume(
    id: u64,
    fuel: u64,
    context: *mut c_void,
    poll: Option<Poll>,
    receive: Option<Receive>,
) -> Status {
    boundary(|| {
        let Some(task) = TASKS.with(|tasks| tasks.borrow().get(&id).cloned()) else {
            return Status::Invalid;
        };
        let Ok(mut state) = task.try_borrow_mut() else {
            return Status::Busy;
        };
        if state.object {
            return Status::Invalid;
        }
        if state.finished {
            return Status::Finished;
        }
        // A panicking execution must not become runnable again.
        state.started = true;
        state.finished = true;
        let Some(mut task) = state.task.take() else {
            return Status::Invalid;
        };
        let mut status = drive(&mut task, fuel, context, poll, receive, true);
        if matches!(status, Status::Exhausted) && task.waiting_for_host() {
            status = Status::Waiting;
        }
        match status {
            Status::Exhausted | Status::Waiting => {
                state.task = Some(task);
                state.finished = false;
            }
            Status::Ok => {
                let Ok(root) = task.into_snapshot() else {
                    return Status::Storage;
                };
                state.snapshot = Some(root);
            }
            _ => {}
        }
        status
    })
}

#[repr(C)]
pub struct Key {
    units: *const u16,
    length: usize,
}

/// Inspect a root-relative path of own string keys on a completed task.
///
/// # Safety
/// The key array and each nonempty UTF-16 slice must be aligned, readable,
/// and immutable for this call. Callbacks obey the ruvex_eval contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_task_read(
    id: u64,
    path: *const Key,
    depth: usize,
    context: *mut c_void,
    receive: Option<Receive>,
) -> Status {
    // SAFETY: the caller supplies the key array and callback contract.
    unsafe {
        select(id, path, depth, |_, value| {
            super::deliver(value.value(), context, receive, true)
        })
    }
}

/// Retain an object from a completed task or another retained object.
///
/// # Safety
/// The key array obeys ruvex_task_read's requirements. The output slot must
/// be aligned, writable and disjoint from the key array and its contents.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ruvex_object_retain(
    id: u64,
    path: *const Key,
    depth: usize,
    out: *mut u64,
) -> Status {
    if out.is_null() || !out.is_aligned() {
        return Status::Invalid;
    }
    // SAFETY: caller grants exclusive access to the output slot.
    unsafe { out.write(0) };
    let retain = |state: &Session, value: ruvex_engine::ResultSnapshot<'static>| {
        if !matches!(value.value(), ruvex_engine::Progress::Object) {
            return Status::Unsupported;
        }
        let object = Session {
            task: None,
            snapshot: Some(value),
            _owner: state._owner.clone(),
            grants: state.grants.clone(),
            started: true,
            finished: true,
            object: true,
        };
        match register(Rc::new(RefCell::new(object))) {
            Ok(handle) => {
                // SAFETY: the same output slot remains writable until return.
                unsafe { out.write(handle) };
                Status::Ok
            }
            Err(status) => status,
        }
    };
    // SAFETY: forwarded input contract, with no retained key references.
    unsafe { select(id, path, depth, retain) }
}

unsafe fn select(
    id: u64,
    path: *const Key,
    depth: usize,
    apply: impl FnOnce(&Session, ruvex_engine::ResultSnapshot<'static>) -> Status
    + std::panic::UnwindSafe,
) -> Status {
    boundary(|| {
        let Some(task) = TASKS.with(|tasks| tasks.borrow().get(&id).cloned()) else {
            return Status::Invalid;
        };
        let Ok(state) = task.try_borrow_mut() else {
            return Status::Busy;
        };
        let Some(root) = &state.snapshot else {
            return Status::Invalid;
        };
        let mut keys: [&[u16]; 64] = [&[]; 64];
        if depth > keys.len() {
            return Status::TooLarge;
        }
        if depth > 0 {
            if path.is_null() || !path.is_aligned() {
                return Status::Invalid;
            }
            // SAFETY: caller supplies a valid array, with depth capped above.
            let path = unsafe { std::slice::from_raw_parts(path, depth) };
            let mut remaining = 65536usize;
            for (dest, key) in keys.iter_mut().zip(path) {
                if key.length > remaining {
                    return Status::TooLarge;
                }
                remaining -= key.length;
                if key.length != 0 {
                    if key.units.is_null() || !key.units.is_aligned() {
                        return Status::Invalid;
                    }
                    // SAFETY: caller supplies the immutable storage. The total
                    // number of units is capped and no slice escapes this call.
                    *dest = unsafe { std::slice::from_raw_parts(key.units, key.length) };
                }
            }
        }
        match root.select(&keys[..depth]) {
            Ok(Some(value)) => apply(&state, value),
            Ok(None) => Status::Missing,
            Err(_) => Status::Unsupported,
        }
    })
}

/// Release a paused or terminal task on its creating thread.
#[unsafe(no_mangle)]
pub extern "C" fn ruvex_task_drop(id: u64) -> Status {
    boundary(|| {
        TASKS.with(|tasks| {
            let mut tasks = tasks.borrow_mut();
            let Some(state) = tasks.get(&id) else {
                return Status::Invalid;
            };
            if state.try_borrow_mut().is_err() {
                return Status::Busy;
            }
            tasks.remove(&id);
            Status::Ok
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_object_keeps_program_until_last_release() {
        let source = b"({text:'held'})";
        let mut id = 0;
        let mut child = 0;
        // SAFETY: inputs are immutable and output slots are distinct.
        unsafe {
            assert!(matches!(
                ruvex_task_create(0, source.as_ptr(), source.len(), &mut id),
                Status::Ok
            ));
            assert!(matches!(
                ruvex_task_resume(id, 1024, std::ptr::null_mut(), None, None),
                Status::Ok
            ));
            assert!(matches!(
                ruvex_object_retain(id, std::ptr::null(), 0, &mut child),
                Status::Ok
            ));
        }
        let owner = TASKS.with(|tasks| Rc::downgrade(&tasks.borrow()[&id].borrow()._owner));
        assert!(matches!(ruvex_task_drop(id), Status::Ok));
        assert_eq!(owner.strong_count(), 1);
        assert!(matches!(ruvex_task_drop(child), Status::Ok));
        assert_eq!(owner.strong_count(), 0);
    }

    #[test]
    fn foreign_thread_cannot_access_or_release_paused_task() {
        let source = b"for(;;){}";
        let mut id = 0;
        // SAFETY: source and output are valid independent allocations.
        let status = unsafe { ruvex_task_create(0, source.as_ptr(), source.len(), &mut id) };
        assert!(matches!(status, Status::Ok));
        let step = move || {
            // SAFETY: no callbacks or context are supplied.
            unsafe { ruvex_task_resume(id, 16, std::ptr::null_mut(), None, None) }
        };
        assert!(matches!(step(), Status::Exhausted));
        std::thread::spawn(move || {
            assert!(matches!(step(), Status::Invalid));
            assert!(matches!(ruvex_task_drop(id), Status::Invalid));
        })
        .join()
        .unwrap();
        assert!(matches!(step(), Status::Exhausted));
        assert!(matches!(ruvex_task_drop(id), Status::Ok));
    }
}
