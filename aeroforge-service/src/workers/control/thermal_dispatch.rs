// A single COM-owning thread serializes Acer firmware communication.
// Waiters sleep; a queued control transaction runs before queued dashboard reads.
// A request already executing is never interrupted or replayed.
use std::{
    collections::VecDeque,
    sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc, Condvar, Mutex, OnceLock},
    thread,
    time::Instant,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Job = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct Queue {
    control: VecDeque<Job>,
    monitoring: VecDeque<Job>,
}
impl Queue {
    fn pop(&mut self) -> Option<Job> {
        self.control.pop_front().or_else(|| self.monitoring.pop_front())
    }
}
#[derive(Default)]
struct Dispatcher {
    queue: Mutex<Queue>,
    available: Condvar,
}
static OWNER: OnceLock<Result<Arc<Dispatcher>, String>> = OnceLock::new();
static REQUESTS: AtomicU64 = AtomicU64::new(0);
static WAIT_US: AtomicU64 = AtomicU64::new(0);
static EXEC_US: AtomicU64 = AtomicU64::new(0);
static FAILURES: AtomicU64 = AtomicU64::new(0);
static METHODS: AtomicU64 = AtomicU64::new(0);

fn owner() -> Result<&'static Arc<Dispatcher>, Error> {
    match OWNER.get_or_init(|| {
        let state = Arc::new(Dispatcher::default());
        let worker = state.clone();
        thread::Builder::new().name("native-thermal-engine".into()).spawn(move || loop {
            let job = {
                let queue = worker.queue.lock().unwrap_or_else(|e| e.into_inner());
                let mut queue = worker.available.wait_while(queue, |q|
                    q.control.is_empty() && q.monitoring.is_empty())
                    .unwrap_or_else(|e| e.into_inner());
                queue.pop().expect("nonempty firmware queue")
            };
            job();
        }).map_err(|e| e.to_string())?;
        Ok(state)
    }) {
        Ok(owner) => Ok(owner),
        Err(error) => Err(error.clone().into()),
    }
}

pub(super) fn execute<T: Send + 'static>(
    control: bool, operation: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let owner = owner()?;
    let (tx, rx) = mpsc::sync_channel(1);
    let queued = Instant::now();
    let job = Box::new(move || {
        WAIT_US.fetch_add(queued.elapsed().as_micros() as u64, Ordering::Relaxed);
        let start = Instant::now();
        // Protect the owner from a Rust panic. COM proxies are never moved between threads.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
            .unwrap_or_else(|_| Err("Firmware operation panicked".into()));
        EXEC_US.fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
        REQUESTS.fetch_add(1, Ordering::Relaxed);
        if result.is_err() { FAILURES.fetch_add(1, Ordering::Relaxed); }
        let _ = tx.send(result);
    });
    {
        let mut queue = owner.queue.lock().map_err(|_| "Firmware queue poisoned")?;
        if control { queue.control.push_back(job); } else { queue.monitoring.push_back(job); }
        owner.available.notify_one();
    }
    // No timeout that could let a queued write execute after being reported failed.
    rx.recv().map_err(|_| "Firmware owner disconnected")?
}

pub(super) fn record_method() { METHODS.fetch_add(1, Ordering::Relaxed); }

pub(super) fn diagnostics() -> serde_json::Value {
    serde_json::json!({
        "requests": REQUESTS.load(Ordering::Relaxed),
        "methodCalls": METHODS.load(Ordering::Relaxed),
        "failures": FAILURES.load(Ordering::Relaxed),
        "queueWaitMicros": WAIT_US.load(Ordering::Relaxed),
        "executionMicros": EXEC_US.load(Ordering::Relaxed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_precede_monitoring_and_fifo_is_preserved() {
        let mut queue = Queue::default();
        let (tx, rx) = mpsc::channel();
        for (priority, id) in [(false,1), (true,2), (true,3), (false,4)] {
            let tx = tx.clone();
            let job: Job = Box::new(move || tx.send(id).unwrap());
            if priority { queue.control.push_back(job); } else { queue.monitoring.push_back(job); }
        }
        while let Some(job) = queue.pop() { job(); }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec![2,3,1,4]);
    }

    #[test]
    fn all_operations_execute_on_one_owner_and_propagate_errors() {
        let a = execute(true, || Ok(thread::current().id())).unwrap();
        let b = execute(false, || Ok(thread::current().id())).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, thread::current().id());
        assert!(execute::<()>(true, || Err("test".into())).is_err());
        assert_eq!(a, execute(true, || Ok(thread::current().id())).unwrap());
    }
}
