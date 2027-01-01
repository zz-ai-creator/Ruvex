//! Keep the first slice's wall-clock inputs identical across fresh diagnostic
//! tasks. The normal host and all later slices always use the system clock.
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

#[derive(Default)]
struct Trace {
    samples: Vec<i64>,
    cursor: usize,
    failed: bool,
}

// Task's clock is a function pointer. Each driver thread owns its own trace,
// and each packet resets the trace before its first fresh task.
thread_local! {
    static TRACE: RefCell<Trace> = RefCell::new(Trace::default());
}

pub(super) fn reset() {
    TRACE.with_borrow_mut(|t| *t = Trace::default());
}

pub(super) fn record() -> i64 {
    let value = now();
    TRACE.with_borrow_mut(|t| {
        if t.samples.len() >= super::SLICE as usize || t.samples.try_reserve(1).is_err() {
            t.failed = true;
        } else {
            t.samples.push(value);
        }
    });
    value
}

pub(super) fn rewind() -> std::io::Result<()> {
    TRACE.with_borrow_mut(|t| {
        t.cursor = 0;
        if t.failed {
            Err(std::io::ErrorKind::InvalidData.into())
        } else {
            Ok(())
        }
    })
}

pub(super) fn replay() -> i64 {
    TRACE.with_borrow_mut(|t| {
        if let Some(&value) = t.samples.get(t.cursor) {
            t.cursor += 1;
            value
        } else {
            t.failed = true;
            now()
        }
    })
}

pub(super) fn complete() -> bool {
    TRACE.with_borrow(|t| !t.failed && t.cursor == t.samples.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_slice_must_consume_the_exact_trace() {
        reset();
        let values = [record(), record()];
        rewind().unwrap();
        assert!(!complete());
        assert_eq!(replay(), values[0]);
        assert!(!complete());
        assert_eq!(replay(), values[1]);
        assert!(complete());
        rewind().unwrap();
        assert_eq!([replay(), replay()], values);
        replay();
        assert!(!complete());
        reset();
        assert!(complete());
    }
}
