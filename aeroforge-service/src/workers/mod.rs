mod capability;
mod control;
pub(crate) mod gaming;
pub(crate) use control::{signal_resume, release_custom_on_stop};
mod ipc;
mod lowlevel;
mod persistence;
mod telemetry;

use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver, Sender},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use crate::paths::{write_log_line, ServicePaths};

const WORKER_RESTART_DELAY: Duration = Duration::from_secs(2);

pub struct ServiceHost {
    paths: ServicePaths,
    stop_flag: Arc<AtomicBool>,
}

impl ServiceHost {
    pub fn new(paths: ServicePaths, stop_flag: Arc<AtomicBool>) -> Self {
        Self { paths, stop_flag }
    }

    pub fn start(self) -> Result<Vec<JoinHandle<()>>, Box<dyn std::error::Error + Send + Sync>> {
        let mut handles = Vec::new();
        let (event_tx, event_rx) = mpsc::channel();

        handles.push(spawn_worker(
            capability::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            control::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            persistence::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            lowlevel::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            telemetry::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            gaming::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);

        handles.push(spawn_worker(
            ipc::registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);


        handles.push(spawn_worker(
            telemetry::gpu_registration(),
            self.paths.clone(),
            self.stop_flag.clone(),
            event_tx.clone(),
        )?);
        drop(event_tx);
        let power_paths = self.paths.clone();
        let power_stop = self.stop_flag.clone();
        if let Ok(handle) = thread::Builder::new().name("startup-power".into())
            .spawn(move || control::restore_optional_power(power_paths, power_stop)) {
            handles.push(handle);
        }

        handles.push(spawn_supervisor(
            self.paths.clone(),
            event_rx,
        )?);

        Ok(handles)
    }
}

pub struct WorkerRegistration {
    pub name: &'static str,
    pub runner: fn(
        ServicePaths,
        Arc<AtomicBool>,
        WorkerEventSender,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
}

impl WorkerRegistration {
    pub const fn new(
        name: &'static str,
        runner: fn(
            ServicePaths,
            Arc<AtomicBool>,
            WorkerEventSender,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self { name, runner }
    }
}

#[derive(Clone)]
pub struct WorkerEvent {
    pub worker: &'static str,
    pub state: WorkerState,
    pub message: Option<String>,
    pub interval_seconds: u64,
    pub timestamp_unix: u64,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkerState {
    Starting,
    Running,
    Failed,
    Stopped,
}

pub type WorkerEventSender = Sender<WorkerEvent>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SupervisorSnapshot {
    service: &'static str,
    worker_count: usize,
    updated_at_unix: u64,
    workers: Vec<WorkerStatusSnapshot>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerStatusSnapshot {
    name: String,
    state: WorkerState,
    interval_seconds: u64,
    last_update_unix: u64,
    last_error: Option<String>,
}

fn spawn_worker(
    registration: WorkerRegistration,
    paths: ServicePaths,
    stop_flag: Arc<AtomicBool>,
    event_tx: WorkerEventSender,
) -> Result<JoinHandle<()>, Box<dyn std::error::Error + Send + Sync>> {
    let name = registration.name;
    write_log_line(&paths.service_log(), "INFO", &format!("Starting {name}."))?;
    write_log_line(
        &paths.component_log(name),
        "INFO",
        &format!("Starting {name}."),
    )?;

    Ok(thread::Builder::new().name(name.into()).spawn(move || {
        let mut restart_count = 0u64;

        while !stop_flag.load(Ordering::SeqCst) {
            let starting_message = if restart_count == 0 {
                None
            } else {
                Some(format!("Restart attempt {restart_count}."))
            };
            let _ = event_tx.send(WorkerEvent {
                worker: name,
                state: WorkerState::Starting,
                message: starting_message,
                interval_seconds: 0,
                timestamp_unix: unix_timestamp(),
            });

            match (registration.runner)(paths.clone(), stop_flag.clone(), event_tx.clone()) {
                Ok(()) if stop_flag.load(Ordering::SeqCst) => break,
                Ok(()) => {
                    let message =
                        format!("{name} exited before shutdown; supervisor will restart it.");
                    let _ = write_log_line(&paths.service_log(), "WARN", &message);
                    let _ = write_log_line(&paths.component_log(name), "WARN", &message);
                    let _ = event_tx.send(WorkerEvent {
                        worker: name,
                        state: WorkerState::Failed,
                        message: Some(message),
                        interval_seconds: 0,
                        timestamp_unix: unix_timestamp(),
                    });
                }
                Err(error) => {
                    let message = error.to_string();
                    let _ = write_log_line(
                        &paths.service_log(),
                        "ERROR",
                        &format!("{name} failed: {message}"),
                    );
                    let _ = write_log_line(
                        &paths.component_log(name),
                        "ERROR",
                        &format!("{name} failed: {message}"),
                    );
                    let _ = event_tx.send(WorkerEvent {
                        worker: name,
                        state: WorkerState::Failed,
                        message: Some(message),
                        interval_seconds: 0,
                        timestamp_unix: unix_timestamp(),
                    });
                }
            }

            if stop_flag.load(Ordering::SeqCst) {
                break;
            }

            restart_count += 1;
            let _ = write_log_line(
                &paths.component_log(name),
                "INFO",
                &format!(
                    "Restarting {name} in {} seconds after worker exit.",
                    WORKER_RESTART_DELAY.as_secs()
                ),
            );
            sleep_until_next_tick(WORKER_RESTART_DELAY, &stop_flag);
        }

        let _ = event_tx.send(WorkerEvent {
            worker: name,
            state: WorkerState::Stopped,
            message: None,
            interval_seconds: 0,
            timestamp_unix: unix_timestamp(),
        });
        let _ = write_log_line(
            &paths.component_log(name),
            "INFO",
            &format!("{name} stopped."),
        );
    })?)
}

fn spawn_supervisor(
    paths: ServicePaths,
    event_rx: Receiver<WorkerEvent>,
) -> Result<JoinHandle<()>, Box<dyn std::error::Error + Send + Sync>> {
    write_log_line(
        &paths.service_log(),
        "INFO",
        "Starting supervisor snapshot loop.",
    )?;

    Ok(thread::Builder::new()
        .name("supervisor-worker".into())
        .spawn(move || {
            let mut workers = BTreeMap::<String, WorkerStatusSnapshot>::new();

            let mut last_publish = None::<std::time::Instant>;
            loop {
                let urgent;
                match event_rx.recv() {
                    Ok(event) => {
                        urgent = !matches!(event.state, WorkerState::Running)
                            || !workers.get(event.worker).is_some_and(|v| matches!(v.state, WorkerState::Running));
                        workers.insert(
                            event.worker.to_string(),
                            WorkerStatusSnapshot {
                                name: event.worker.to_string(),
                                state: event.state,
                                interval_seconds: event.interval_seconds,
                                last_update_unix: event.timestamp_unix,
                                last_error: matches!(event.state, WorkerState::Failed)
                                    .then_some(event.message)
                                    .flatten(),
                            },
                        );
                    }
                    // The last worker dropping its sender ends the supervisor.
                    Err(_) => {
                        let _ = persist_supervisor_snapshot(&paths, &workers);
                        break;
                    }
                }

                if urgent || last_publish.map_or(true, |at| at.elapsed() >= Duration::from_secs(5)) {
                    let _ = persist_supervisor_snapshot(&paths, &workers);
                    last_publish = Some(std::time::Instant::now());
                }
            }
        })?)
}

fn persist_supervisor_snapshot(
    paths: &ServicePaths,
    workers: &BTreeMap<String, WorkerStatusSnapshot>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let snapshot = SupervisorSnapshot {
        service: "PowerForgeService",
        worker_count: workers.len(),
        updated_at_unix: unix_timestamp(),
        workers: workers.values().cloned().collect(),
    };

    paths.publish("supervisor", &snapshot)?;

    Ok(())
}

static STOP_WAKE: std::sync::Condvar = std::sync::Condvar::new();
static WAIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn notify_workers() {
    let _guard = WAIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    STOP_WAKE.notify_all();
}

// No timed wakeups when firmware owns cooling and the dashboard has no readers.
// Recheck the predicate under the same mutex used by notify_workers to avoid lost wakes.
pub fn wait_for_work(stop: &AtomicBool, ready: impl Fn() -> bool) -> bool {
    if !ready() {
        let guard = WAIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        drop(STOP_WAKE.wait_while(guard, |_| !stop.load(Ordering::SeqCst) && !ready()));
    }
    !stop.load(Ordering::SeqCst)
}

pub fn wake_ipc_listener() {
    notify_workers();
    ipc::wake_listener();
}

pub fn run_periodic_worker(
    name: &'static str,
    interval: Duration,
    paths: ServicePaths,
    stop_flag: Arc<AtomicBool>,
    event_tx: WorkerEventSender,
    tick: fn(&ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut last_event = None::<std::time::Instant>;
    let needed = || match name {
        "control-worker" => control::work_needed(&paths),
        "telemetry-worker" => gaming::sample_hardware(&paths),
        "gpu-worker" => telemetry::gpu_needed(&paths),
        _ => true,
    };
    while !stop_flag.load(std::sync::atomic::Ordering::SeqCst) {
        if !needed() {
            if last_event.is_none() {
                let _ = event_tx.send(WorkerEvent { worker: name, state: WorkerState::Running,
                    message: Some("Idle until needed".into()), interval_seconds: 0,
                    timestamp_unix: unix_timestamp() });
                last_event = Some(std::time::Instant::now());
            }
            if !wait_for_work(&stop_flag, &needed) { break; }
        }
        let started = std::time::Instant::now();
        let result = tick(&paths);
        paths.record_timing(name, started.elapsed());
        result?;
        let next_interval = if matches!(name, "gpu-worker" | "telemetry-worker")
            && gaming::reduced_polling(&paths) && gaming::demand(&paths) {
            Duration::from_secs(2)
        } else { interval };
        if last_event.map_or(true, |at| at.elapsed() >= Duration::from_secs(5)) {
            let _ = event_tx.send(WorkerEvent {
                worker: name, state: WorkerState::Running, message: None,
                interval_seconds: next_interval.as_secs(), timestamp_unix: unix_timestamp(),
            });
            last_event = Some(std::time::Instant::now());
        }
        if !needed() { continue; }
        sleep_until_next_tick(next_interval, &stop_flag);
    }

    Ok(())
}

pub fn sleep_until_next_tick(interval: Duration, stop_flag: &Arc<AtomicBool>) {
    let guard = WAIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    drop(STOP_WAKE.wait_timeout_while(guard, interval, |_| !stop_flag.load(Ordering::SeqCst)));
}

pub fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn parked_workers_resume_on_demand_custom_or_stop() {
        let paths = ServicePaths::test_store();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let mut handles = Vec::new();
        for kind in ["sensors", "control", "shutdown"] {
            let (paths, stop, tx) = (paths.clone(), stop.clone(), tx.clone());
            handles.push(thread::spawn(move || {
                let running = wait_for_work(&stop, || match kind {
                    "sensors" => gaming::sample_hardware(&paths),
                    "control" => gaming::custom(&paths),
                    _ => false,
                });
                tx.send((kind, running)).unwrap();
            }));
        }
        let timeout = Duration::from_secs(3);
        paths.publish("telemetryDemand", &true).unwrap();
        notify_workers();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), ("sensors", true));
        paths.publish("control", &serde_json::json!({"activeFanProfile":"custom"})).unwrap();
        notify_workers();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), ("control", true));
        stop.store(true, Ordering::SeqCst);
        notify_workers();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), ("shutdown", false));
        for worker in handles { worker.join().unwrap(); }
    }
}
