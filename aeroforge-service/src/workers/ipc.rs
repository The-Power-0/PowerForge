mod handlers;
mod models;
mod pipe;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use models::{PipeRequest, PipeResponse};

use crate::{
    paths::ServicePaths,
    workers::{unix_timestamp, WorkerEvent, WorkerEventSender, WorkerRegistration, WorkerState},
};

const PIPE_PATH: &str = r"\\.\pipe\PowerForgeService";

pub fn registration() -> WorkerRegistration {
    WorkerRegistration::new("ipc-worker", run)
}

pub fn wake_listener() {
    let _ = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_PATH);
}

pub fn run(
    paths: ServicePaths,
    stop_flag: Arc<AtomicBool>,
    event_tx: WorkerEventSender,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = event_tx.send(WorkerEvent {
        worker: "ipc-worker",
        state: WorkerState::Running,
        message: Some(format!("Listening on {PIPE_PATH}.")),
        interval_seconds: 0,
        timestamp_unix: unix_timestamp(),
    });

    while !stop_flag.load(Ordering::SeqCst) {
        let pipe = pipe::create_pipe_instance(PIPE_PATH)?;
        pipe::connect_client(&pipe)?;
        if stop_flag.load(Ordering::SeqCst) { break; }
        let _ = handle_client(pipe, &paths);
    }

    Ok(())
}

fn handle_client(
    pipe: pipe::NamedPipeInstance,
    paths: &ServicePaths,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let request = pipe.read_request(Instant::now() + Duration::from_millis(500), 64 * 1024)?;
    let response = match serde_json::from_slice::<PipeRequest>(&request) {
        Ok(PipeRequest::ApplyBootLogo { .. }) => PipeResponse::Error {
            message: "EFI writes are disabled on the interactive control pipe.".into(),
        },
        Ok(request) => {
            let started = std::time::Instant::now();
            let metric = match &request {
                PipeRequest::ApplyFanProfile { .. } => "ipc-fan-profile",
                PipeRequest::ApplyCustomFanCurves { .. } => "ipc-fan-curves",
                PipeRequest::ApplyPowerProfile { .. } => "ipc-power-profile",
                PipeRequest::GetPollSnapshot => "ipc-poll",
                _ => "ipc-other",
            };
            let response = handlers::process_request(request, paths, PIPE_PATH);
            paths.record_timing(metric, started.elapsed());
            response
        },
        Err(error) => PipeResponse::Error {
            message: format!("Invalid pipe request: {error}"),
        },
    };

    let mut serialized = serde_json::to_vec(&response)?;
    serialized.push(b'\n');
    pipe.write_response(&serialized, Instant::now() + Duration::from_millis(500))?;
    Ok(())
}
