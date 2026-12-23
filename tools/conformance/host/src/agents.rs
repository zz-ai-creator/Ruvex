//! Bounded Test262 agents. Only shared byte storage and copied strings
//! cross runtime boundaries. Every test owns and joins its workers.
use super::*;
use ruvex_engine::{AgentHost, SharedBlock};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant},
};

pub const MAIN: &str = r#"
var setTimeout = (function() {
  const clock = new Int32Array(new SharedArrayBuffer(4));
  const wait = Atomics.waitAsync;
  return function(callback, ms) {
    wait(clock, 0, 0, Math.max(1, +ms || 0)).value.then(function(){callback()});
  };
})();
$262.agent={
 start(source){$262.startAgent(String(source))},
 broadcast(buffer,id){$262.broadcast(buffer,id===undefined?0:id|0)},
 getReport(){return $262.readReport()},
 sleep(ms){$262.sleep(+ms)},
 monotonicNow(){return $262.now()}
};
"#;
const WORKER: &str = r#"
$262.agent={
 receiveBroadcast(callback){const m=$262.receive();callback(m.buffer,m.id)},
 report(value){$262.report(String(value))},
 leaving(){$262.leave()},
 sleep(ms){$262.sleep(+ms)},
 monotonicNow(){return $262.now()}
};
"#;

type Message = (SharedBlock, i32);
struct State {
    start: Instant,
    stop: AtomicBool,
    failed: AtomicBool,
    reports: Mutex<VecDeque<Vec<u16>>>,
}
struct Worker {
    sender: mpsc::SyncSender<Message>,
    join: thread::JoinHandle<()>,
}
pub struct Agents {
    state: Arc<State>,
    workers: Mutex<Vec<Worker>>,
    receiver: Option<Mutex<mpsc::Receiver<Message>>>,
    blocking: bool,
    left: AtomicBool,
}
const DEADLINE: Duration = Duration::from_secs(4);
impl Agents {
    pub fn new(blocking: bool) -> Self {
        Self {
            state: Arc::new(State {
                start: Instant::now(),
                stop: AtomicBool::new(false),
                failed: AtomicBool::new(false),
                reports: Mutex::new(VecDeque::new()),
            }),
            workers: Mutex::default(),
            receiver: None,
            blocking,
            left: AtomicBool::new(false),
        }
    }
    fn check(&self) -> Result<(), StorageError> {
        if self.state.stop.load(Ordering::Acquire)
            || self.state.failed.load(Ordering::Acquire)
            || self.state.start.elapsed() > DEADLINE
        {
            return Err(StorageError::Work);
        }
        Ok(())
    }
    pub fn finish(&self) -> bool {
        self.state.stop.store(true, Ordering::Release);
        for w in self.workers.lock().unwrap().drain(..) {
            drop(w.sender);
            if w.join.join().is_err() {
                self.state.failed.store(true, Ordering::Release)
            }
        }
        !self.state.failed.load(Ordering::Acquire)
    }
    fn run(&self, src: &str) -> Result<(), StorageError> {
        let p = ModuleLimits::embedded()
            .scripts(&[WORKER, src])
            .map_err(|_| StorageError::Kind)?;
        let ns = MemoryNamespace {
            name: "$262",
            exports: &[
                ("receive", MemoryOperation::Receive),
                ("report", MemoryOperation::Report),
                ("leave", MemoryOperation::Leave),
                ("sleep", MemoryOperation::Sleep),
                ("now", MemoryOperation::MonotonicNow),
            ],
        };
        let mut task = Task::with_memory(&p, 1 << 20, 8 << 20, &ns)?;
        task.set_agent_host(self);
        task.set_wait_for_timers(true);
        let mut fuel = SLICE;
        loop {
            self.check()?;
            // A spinning worker must yield to its peers. All slices draw
            // from the same per-worker instruction budget.
            let slice = fuel.min(2048);
            let mut remaining = slice;
            let progress = task.resume(&mut remaining);
            fuel -= slice - remaining;
            match progress {
                Progress::Done(_) | Progress::Object => return Ok(()),
                Progress::Paused if fuel > 0 => {
                    if task.waiting_ms().is_some() {
                        self.poll(&mut task)?
                    } else {
                        self.sleep(1.0)?
                    }
                }
                _ => return Err(StorageError::Work),
            }
        }
    }
    pub fn poll(&self, task: &mut Task<'_>) -> Result<(), StorageError> {
        let ms = task.waiting_ms().ok_or(StorageError::Work)?;
        let t = Instant::now();
        self.sleep(ms.min(1.0))?;
        task.advance_waits(t.elapsed())?;
        Ok(())
    }
}
impl Drop for Agents {
    fn drop(&mut self) {
        if self.receiver.is_none() {
            self.finish();
        }
    }
}
impl AgentHost for Agents {
    fn can_block(&self) -> bool {
        self.blocking
    }
    fn now(&self) -> f64 {
        self.state.start.elapsed().as_secs_f64() * 1000.0
    }
    fn sleep(&self, ms: f64) -> Result<(), StorageError> {
        let start = Instant::now();
        loop {
            self.check()?;
            let left = ms - start.elapsed().as_secs_f64() * 1000.0;
            if left <= 0.0 || left.is_nan() {
                return Ok(());
            }
            thread::sleep(Duration::from_secs_f64(left.min(2.0) / 1000.0));
        }
    }
    fn start(&self, script: &[u16]) -> Result<(), StorageError> {
        self.check()?;
        let mut workers = self.workers.lock().unwrap();
        if self.receiver.is_some() || workers.len() >= 16 || script.len() > 1 << 20 {
            return Err(StorageError::Limit);
        }
        let src = String::from_utf16(script).map_err(|_| StorageError::Kind)?;
        let (sender, rx) = mpsc::sync_channel(8);
        let agent = Agents {
            state: self.state.clone(),
            workers: Mutex::default(),
            receiver: Some(Mutex::new(rx)),
            blocking: true,
            left: AtomicBool::new(false),
        };
        let join = thread::Builder::new()
            .stack_size(4 << 20)
            .spawn(move || {
                if agent.run(&src).is_err() && !agent.state.stop.load(Ordering::Acquire) {
                    agent.state.failed.store(true, Ordering::Release)
                }
            })
            .map_err(|_| StorageError::Limit)?;
        workers.push(Worker { sender, join });
        Ok(())
    }
    fn broadcast(&self, b: SharedBlock, id: i32) -> Result<(), StorageError> {
        self.check()?;
        for w in self.workers.lock().unwrap().iter() {
            match w.sender.try_send((b.clone(), id)) {
                Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => (),
                Err(_) => return Err(StorageError::Limit),
            }
        }
        Ok(())
    }
    fn receive(&self) -> Result<Message, StorageError> {
        let rx = self
            .receiver
            .as_ref()
            .ok_or(StorageError::Kind)?
            .lock()
            .unwrap();
        loop {
            self.check()?;
            match rx.recv_timeout(Duration::from_millis(5)) {
                Ok(m) => return Ok(m),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(_) => return Err(StorageError::Work),
            }
        }
    }
    fn report(&self, text: &[u16]) -> Result<(), StorageError> {
        self.check()?;
        let mut reports = self.state.reports.lock().unwrap();
        if text.len() > 4096 || reports.len() >= 1024 || self.left.load(Ordering::Acquire) {
            return Err(StorageError::Limit);
        }
        reports.push_back(text.to_vec());
        Ok(())
    }
    fn read_report(&self) -> Result<Option<Vec<u16>>, StorageError> {
        self.check()?;
        Ok(self.state.reports.lock().unwrap().pop_front())
    }
    fn leave(&self) -> Result<(), StorageError> {
        self.left.store(true, Ordering::Release);
        Ok(())
    }
}
