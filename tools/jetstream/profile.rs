//! Separate diagnostic process. Never resume a paused evaluation for profiling.
use ruvex_engine::{Task, compile_script};

fn main() {
    let source = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let code = compile_script(&source).unwrap();
    let mut task = Task::start(&code, 65536).unwrap();
    if std::env::args().any(|arg| arg == "--clock") {
        task.set_wall_clock(Some(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64
        }));
    }
    let mut fuel = 1_000_000;
    let work = task.remaining_integer_work();
    let outcome = format!("{:?}", task.resume(&mut fuel));
    println!("work_initial {work}");
    println!("work_left {}", task.remaining_integer_work());
    let stats = task.heap_stats();
    println!("outcome {outcome}");
    println!("fuel {}", 1_000_000 - fuel);
    println!("integer_work {}", work - task.remaining_integer_work());
    println!("allocations {}", stats.allocations);
    println!("requested_bytes {}", stats.requested_bytes);
    println!("peak_bytes {}", stats.peak_bytes);
    println!("collections {}", stats.collections);
    for (op, count) in task.dispatch_counts() {
        if count != 0 {
            println!("op.{op:?} {count}");
        }
    }

    if std::env::args().any(|arg| arg == "--restart") && outcome.starts_with("Done(") {
        task.restart().unwrap();
        println!("restart_work {}", task.remaining_integer_work());
        let mut remaining = 1_000_000;
        println!("restart_outcome {:?}", task.resume(&mut remaining));
        println!("restart_work_left {}", task.remaining_integer_work());
    }
}
