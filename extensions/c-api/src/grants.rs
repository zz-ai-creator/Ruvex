//! Task-local C exports. The VM borrows an immutable import table.
use super::{Output, Status};
use ruvex_engine::{AsyncHostFunction, HostRequest};
use ruvex_engine::{
    DataModule, Exception, ExportValue, HostArgument, HostArguments, HostFunction, HostReturn,
};
use std::rc::Rc;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
type Dispatch = extern "C" fn(u64, u64, u32, *const Output);
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
type Pending = Arc<Mutex<Vec<Option<(u64, HostRequest)>>>>;

#[repr(C)]
#[derive(Default)]
pub struct Reply {
    kind: u32,
    argument: u32,
    number: f64,
}

type Callback = extern "C" fn(u64, u32, *const Output, *mut Reply) -> i32;

#[repr(C)]
pub struct Function {
    name: *const u8,
    length: usize,
    token: u64,
    callback: Option<Callback>,
    arity: u8,
    dispatch: Option<Dispatch>,
}

#[repr(C)]
pub struct Module {
    name: *const u8,
    length: usize,
    functions: *const Function,
    count: usize,
}

pub(super) unsafe fn items<'a, T>(
    ptr: *const T,
    len: usize,
    max: usize,
) -> Result<&'a [T], Status> {
    if len > max {
        return Err(Status::TooLarge);
    }
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() || !ptr.is_aligned() {
        return Err(Status::Invalid);
    }
    // SAFETY: the registration caller provides an immutable array of len items.
    // The small bounds used here ensure the byte span fits in isize.
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

unsafe fn name(ptr: *const u8, len: usize) -> Result<String, Status> {
    // SAFETY: forwarded descriptor contract. No input reference is retained.
    let bytes = unsafe { items(ptr, len, 256) }?;
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| Status::Invalid)?
        .to_owned())
}

fn with_args<T>(
    args: HostArguments<'_, '_>,
    apply: impl FnOnce(&[Output]) -> Result<T, Exception>,
) -> Result<T, Exception> {
    let count = args.len() as usize;
    if count > 256 {
        return Err(Exception::RangeError);
    }
    let mut inline = [const {
        Output {
            kind: 0,
            negative: 0,
            number: 0.,
            data: std::ptr::null(),
            length: 0,
        }
    }; 8];
    let mut extra = Vec::new();
    let values = if count <= inline.len() {
        &mut inline[..count]
    } else {
        extra
            .try_reserve_exact(count)
            .map_err(|_| Exception::RangeError)?;
        extra.resize_with(count, Output::default);
        &mut extra[..]
    };
    for (i, out) in values.iter_mut().enumerate() {
        out.kind = match args.get(i as u32)? {
            HostArgument::Undefined => 0,
            HostArgument::Null => 1,
            HostArgument::Boolean(b) => {
                out.number = f64::from(b);
                2
            }
            HostArgument::Number(n) => {
                out.number = n;
                3
            }
            HostArgument::Text(text) => {
                out.data = text.as_ptr().cast();
                out.length = text.len();
                4
            }
            HostArgument::Opaque => 7,
        };
    }
    apply(values)
}

fn invoke(callback: Callback, token: u64, values: &[Output]) -> Result<HostReturn, Exception> {
    let mut reply = Reply::default();
    match callback(token, values.len() as u32, values.as_ptr(), &mut reply) {
        0 => match reply.kind {
            0 => Ok(HostReturn::Undefined),
            1 => Ok(HostReturn::Null),
            2 => Ok(HostReturn::Boolean(
                reply.number != 0. && !reply.number.is_nan(),
            )),
            3 => Ok(HostReturn::Number(reply.number)),
            8 => Ok(HostReturn::Argument(reply.argument)),
            _ => Err(Exception::TypeError),
        },
        2 => Err(Exception::RangeError),
        _ => Err(Exception::TypeError),
    }
}

enum Handler {
    Sync(Box<HostFunction<'static>>),
    Async(Box<AsyncHostFunction<'static>>),
}
struct Entry {
    name: String,
    arity: u8,
    call: Handler,
}
struct OwnedModule {
    name: String,
    entries: Vec<Entry>,
}

// Declaration order releases the borrowed tables before their backing storage.
// These private Rc allocations never move or change after construction.
pub(super) struct Grants {
    pub(super) pending: Pending,
    table: Rc<Vec<DataModule<'static>>>,
    _exports: Rc<Vec<Vec<(&'static str, ExportValue<'static>)>>>,
    _modules: Rc<Vec<OwnedModule>>,
}

impl Grants {
    pub(super) unsafe fn copy(ptr: *const Module, count: usize) -> Result<Self, Status> {
        let pending = Pending::default();
        let mut modules = Vec::new();
        // SAFETY: all nested arrays and names are valid for registration.
        for module in unsafe { items(ptr, count, 256) }? {
            let mut entries = Vec::new();
            // SAFETY: same descriptor contract, checked length and alignment.
            for f in unsafe { items(module.functions, module.count, 64) }? {
                let token = f.token;
                let call = match (f.callback, f.dispatch) {
                    (Some(callback), None) => Handler::Sync(Box::new(move |args| {
                        with_args(args, |values| invoke(callback, token, values))
                    })),
                    (None, Some(dispatch)) => {
                        let tickets = pending.clone();
                        Handler::Async(Box::new(move |request, args| {
                            with_args(args, |values| {
                                // A non-recycled serial protects the reusable low-byte slot.
                                let serial = NEXT_REQUEST
                                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| {
                                        (x <= u64::MAX >> 8).then(|| x + 1)
                                    })
                                    .map_err(|_| Exception::RangeError)?;
                                let id = (serial << 8) | u64::from(request.slot());
                                {
                                    let mut list =
                                        tickets.lock().map_err(|_| Exception::TypeError)?;
                                    let index = usize::from(request.slot());
                                    if index == list.len() {
                                        list.try_reserve(1).map_err(|_| Exception::RangeError)?;
                                        list.push(None);
                                    }
                                    let cell = list.get_mut(index).ok_or(Exception::TypeError)?;
                                    if cell.is_some() {
                                        return Err(Exception::TypeError);
                                    }
                                    *cell = Some((id, request));
                                }
                                dispatch(token, id, values.len() as u32, values.as_ptr());
                                Ok(())
                            })
                        }))
                    }
                    _ => return Err(Status::Invalid),
                };
                entries.push(Entry {
                    // SAFETY: names are copied before returning to the host.
                    name: unsafe { name(f.name, f.length) }?,
                    arity: f.arity,
                    call,
                });
            }
            modules.push(OwnedModule {
                // SAFETY: same name contract as the export descriptors.
                name: unsafe { name(module.name, module.length) }?,
                entries,
            });
        }
        let modules = Rc::new(modules);
        // SAFETY: Grants keeps both backing allocations alive and immutable
        // until all borrowing tasks and snapshots have dropped.
        let source = unsafe { &*Rc::as_ptr(&modules) };
        let exports = Rc::new(
            source
                .iter()
                .map(|m| {
                    m.entries
                        .iter()
                        .map(|e| {
                            (
                                e.name.as_str(),
                                match &e.call {
                                    Handler::Sync(f) => ExportValue::Function {
                                        arity: e.arity,
                                        call: &**f,
                                    },
                                    Handler::Async(f) => ExportValue::AsyncFunction {
                                        arity: e.arity,
                                        call: &**f,
                                    },
                                },
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>(),
        );
        // SAFETY: the exports allocation is retained under the same invariant.
        let rows = unsafe { &*Rc::as_ptr(&exports) };
        let table = Rc::new(
            source
                .iter()
                .zip(rows)
                .map(|(m, row)| DataModule {
                    specifier: &m.name,
                    exports: row,
                })
                .collect(),
        );
        Ok(Self {
            pending,
            table,
            _exports: exports,
            _modules: modules,
        })
    }

    /// The calling session must retain self until its task and all snapshots drop.
    pub(super) unsafe fn table(&self) -> &'static [DataModule<'static>] {
        // SAFETY: the session owns the immutable table under the contract above.
        unsafe { &*Rc::as_ptr(&self.table) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEEN: AtomicU64 = AtomicU64::new(0);

    extern "C" fn record(token: u64, _: u32, _: *const Output, _: *mut Reply) -> i32 {
        SEEN.fetch_add(token, Ordering::Relaxed);
        0
    }

    #[test]
    fn stripped_image_has_no_ambient_grants() {
        let program = ruvex_engine::compile_script("import('m').then(m=>m.f());42").unwrap();
        let image = ruvex_image::encode(&program.without_function_text()).unwrap();
        for token in [0, 11, 31] {
            let mut id = 0;
            let function = Function {
                name: b"f".as_ptr(),
                length: 1,
                token,
                callback: Some(record),
                dispatch: None,
                arity: 0,
            };
            let module = Module {
                name: b"m".as_ptr(),
                length: 1,
                functions: &function,
                count: 1,
            };
            // SAFETY: all descriptors and image data live through the calls.
            unsafe {
                assert!(matches!(
                    ruvex_task_create(1, image.as_ptr(), image.len(), &mut id),
                    Status::Ok
                ));
                if token != 0 {
                    assert!(matches!(ruvex_task_register(id, &module, 1), Status::Ok));
                }
                assert!(matches!(
                    ruvex_task_resume(id, 1, std::ptr::null_mut(), None, None),
                    Status::Exhausted
                ));
                assert!(matches!(
                    ruvex_task_register(id, &module, 1),
                    Status::Invalid
                ));
                assert!(matches!(
                    ruvex_task_resume(id, 10000, std::ptr::null_mut(), None, None),
                    Status::Ok
                ));
            }
            assert!(matches!(ruvex_task_drop(id), Status::Ok));
            assert_eq!(
                SEEN.load(Ordering::Relaxed),
                if token == 31 { 42 } else { token }
            );
        }
    }
}
