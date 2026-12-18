use std::{
    env,
    fs::OpenOptions,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::models::{
    CapabilitySnapshot, CustomPowerBaseId, FanCurveSet, FanProfileId, GpuTuningState,
    LiveControlSnapshot, PowerProfileId, ProcessorStateSettings, ServiceStatus,
    TelemetrySnapshot,
};

const PIPE_PATH: &str = r"\\.\pipe\PowerForgeService";
const SERVICE_NAME: &str = "PowerForgeService";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PipeRequest {
    GetServiceStatus,
    GetPollSnapshot,
    GetCapabilities,
    GetControlSnapshot,
    GetTelemetrySnapshot,
    ApplyPowerProfile {
        payload: ApplyPowerProfileRequest,
    },
    ApplyGpuTuning {
        payload: ApplyGpuTuningRequest,
    },
    ApplyFanProfile {
        payload: ApplyFanProfileRequest,
    },
    ApplyCustomFanCurves {
        payload: ApplyCustomFanCurvesRequest,
    },
    ApplyBootLogo {
        payload: ApplyBootLogoRequest,
    },
    ApplySmartCharging {
        payload: ApplySmartChargeRequest,
    },
    ApplyTelemetrySettings {
        payload: ApplyTelemetrySettingsRequest,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PipeResponse {
    Ok { payload: Value },
    Error { message: String },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyPowerProfileRequest {
    profile_id: PowerProfileId,
    processor_state: ProcessorStateSettings,
    custom_base_profile: Option<CustomPowerBaseId>,
    processor_state_control_enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyGpuTuningRequest {
    tuning: GpuTuningState,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyFanProfileRequest {
    profile_id: FanProfileId,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyCustomFanCurvesRequest {
    curves: FanCurveSet,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyBootLogoRequest {
    image_path: String,
    original_filename: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplySmartChargeRequest {
    enabled: bool,
    restore_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApplyTelemetrySettingsRequest {
    nvidia_telemetry_enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedPowerProfilePayload {
    pub profile_id: PowerProfileId,
    pub processor_state: ProcessorStateSettings,
    #[serde(default = "default_true")]
    pub processor_state_control_enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedGpuTuningPayload {
    pub tuning: GpuTuningState,
    pub applied_at_unix: u64,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedFanControlPayload {
    pub profile_id: FanProfileId,
    pub curves: Option<FanCurveSet>,
    pub applied_at_unix: u64,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedBootLogoPayload {
    pub applied_at_unix: u64,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedSmartChargePayload {
    pub enabled: bool,
    pub battery_healthy: u8,
    pub applied_at_unix: u64,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedTelemetrySettingsPayload {
    pub nvidia_telemetry_enabled: bool,
    pub detail: String,
}

pub fn fetch_cached_service_status(pipe_error: &str) -> ServiceStatus {
    ServiceStatus {
        connected: false,
        pipe_name: PIPE_PATH.into(),
        service_name: SERVICE_NAME.into(),
        version: None,
        state_dir: Some(service_state_dir().display().to_string()),
        supervisor_file: None,
        worker_count: 0,
        updated_at_unix: None,
        workers: Vec::new(),
        detail: format!("Service unavailable: {pipe_error}"),
    }
}

pub fn fetch_service_status() -> Result<ServiceStatus, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::GetServiceStatus)?;
    Ok(serde_json::from_value::<ServiceStatus>(payload)?)
}

pub fn fetch_capabilities() -> Result<CapabilitySnapshot, Box<dyn std::error::Error + Send + Sync>>
{
    let payload = request(PipeRequest::GetCapabilities)?;
    Ok(serde_json::from_value::<CapabilitySnapshot>(payload)?)
}

pub fn fetch_telemetry() -> Result<TelemetrySnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::GetTelemetrySnapshot)?;
    Ok(serde_json::from_value::<TelemetrySnapshot>(payload)?)
}

pub fn fetch_live_controls() -> Result<LiveControlSnapshot, Box<dyn std::error::Error + Send + Sync>>
{
    let payload = request(PipeRequest::GetControlSnapshot)?;
    Ok(serde_json::from_value::<LiveControlSnapshot>(payload)?)
}

pub fn apply_power_profile(
    profile_id: PowerProfileId,
    processor_state: ProcessorStateSettings,
    custom_base_profile: Option<CustomPowerBaseId>,
    processor_state_control_enabled: bool,
) -> Result<AppliedPowerProfilePayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyPowerProfile {
        payload: ApplyPowerProfileRequest {
            profile_id,
            processor_state,
            custom_base_profile,
            processor_state_control_enabled,
        },
    })?;
    Ok(serde_json::from_value::<AppliedPowerProfilePayload>(
        payload,
    )?)
}

pub fn apply_gpu_tuning(
    tuning: GpuTuningState,
) -> Result<AppliedGpuTuningPayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyGpuTuning {
        payload: ApplyGpuTuningRequest { tuning },
    })?;
    Ok(serde_json::from_value::<AppliedGpuTuningPayload>(payload)?)
}

pub fn apply_fan_profile(
    profile_id: FanProfileId,
) -> Result<AppliedFanControlPayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyFanProfile {
        payload: ApplyFanProfileRequest { profile_id },
    })?;
    Ok(serde_json::from_value::<AppliedFanControlPayload>(payload)?)
}

pub fn apply_custom_fan_curves(
    curves: FanCurveSet,
) -> Result<AppliedFanControlPayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyCustomFanCurves {
        payload: ApplyCustomFanCurvesRequest { curves },
    })?;
    Ok(serde_json::from_value::<AppliedFanControlPayload>(payload)?)
}

pub fn apply_boot_logo(
    image_path: String,
    original_filename: Option<String>,
) -> Result<AppliedBootLogoPayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyBootLogo {
        payload: ApplyBootLogoRequest {
            image_path,
            original_filename,
        },
    })?;
    Ok(serde_json::from_value::<AppliedBootLogoPayload>(payload)?)
}

pub fn apply_smart_charging(
    enabled: bool,
    restore_only: bool,
) -> Result<AppliedSmartChargePayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplySmartCharging {
        payload: ApplySmartChargeRequest { enabled, restore_only },
    })?;
    Ok(serde_json::from_value::<AppliedSmartChargePayload>(
        payload,
    )?)
}

pub fn apply_telemetry_settings(
    nvidia_telemetry_enabled: bool,
) -> Result<AppliedTelemetrySettingsPayload, Box<dyn std::error::Error + Send + Sync>> {
    let payload = request(PipeRequest::ApplyTelemetrySettings {
        payload: ApplyTelemetrySettingsRequest {
            nvidia_telemetry_enabled,
        },
    })?;
    Ok(serde_json::from_value::<AppliedTelemetrySettingsPayload>(
        payload,
    )?)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePollPayload {
    pub service: ServiceStatus,
    pub telemetry: Option<TelemetrySnapshot>,
    pub live_controls: Option<LiveControlSnapshot>,
}

pub fn fetch_poll_snapshot() -> Result<ServicePollPayload, Box<dyn std::error::Error + Send + Sync>> {
    // A read-only poll must never restart a service or wait seconds for SCM.
    let mut last = None;
    for _ in 0..3 {
        match OpenOptions::new().read(true).write(true).open(PIPE_PATH) {
            Ok(pipe) => return Ok(serde_json::from_value(exchange(pipe, PipeRequest::GetPollSnapshot)?)?),
            Err(error) if error.raw_os_error() == Some(231) => {
                last = Some(error);
                thread::sleep(Duration::from_millis(15));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("Pipe unavailable")).into())
}

fn request(command: PipeRequest) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
    exchange(open_pipe_with_retry()?, command)
}

fn exchange(mut pipe: std::fs::File, command: PipeRequest)
    -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
    let mut serialized = serde_json::to_vec(&command)?;
    serialized.push(b'\n');
    pipe.write_all(&serialized)?;

    let mut reader = BufReader::new(pipe);
    let mut line = String::new();
    reader.read_line(&mut line)?;

    if line.trim().is_empty() {
        return Err("Named pipe returned an empty response".into());
    }

    match serde_json::from_str::<PipeResponse>(&line)? {
        PipeResponse::Ok { payload } => Ok(payload),
        PipeResponse::Error { message } => Err(message.into()),
    }
}

fn open_pipe_with_retry() -> Result<std::fs::File, Box<dyn std::error::Error + Send + Sync>> {
    let mut last_error: Option<std::io::Error> = None;
    let mut recovery_attempted = false;

    for attempt in 0..20 {
        match OpenOptions::new().read(true).write(true).open(PIPE_PATH) {
            Ok(pipe) => return Ok(pipe),
            Err(error) => {
                if !recovery_attempted && attempt >= 2 && should_try_service_recovery(&error) {
                    recovery_attempted = true;
                    let _ = ensure_service_running();
                }
                // A dashboard read may have just taken the only pipe instance.
                // Wake as soon as Windows reports a listener instead of adding
                // 100 ms to a preset click. Missing instances use bounded backoff.
                if error.raw_os_error() == Some(231) {
                    let name = PIPE_PATH.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
                    unsafe { windows_sys::Win32::System::Pipes::WaitNamedPipeW(name.as_ptr(), 100); }
                } else {
                    let delay_ms = match attempt { 0 => 1, 1 => 5, _ => 100 };
                    thread::sleep(Duration::from_millis(delay_ms));
                }
                last_error = Some(error);
            }
        }
    }

    Err(last_error
        .unwrap_or_else(|| std::io::Error::other("Failed to open named pipe"))
        .into())
}

pub fn ensure_service_running() -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let service_state = query_service_state()?;
    match service_state.as_deref() {
        Some("RUNNING") => Ok(format!("{SERVICE_NAME} is already running.")),
        Some(_) => {
            start_service()?;
            wait_for_service_state("RUNNING", Duration::from_secs(12))?;
            Ok(format!("Started {SERVICE_NAME}."))
        }
        None => Err(format!("{SERVICE_NAME} is not installed.").into()),
    }
}

fn should_try_service_recovery(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    ) || matches!(error.raw_os_error(), Some(2))
}

fn query_service_state() -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
    let output = sc_output(["query", SERVICE_NAME])?;
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    if text.contains("does not exist") || text.contains("1060") {
        return Ok(None);
    }
    if text.contains("RUNNING") {
        return Ok(Some("RUNNING".into()));
    }
    if text.contains("STOPPED") {
        return Ok(Some("STOPPED".into()));
    }
    if text.contains("START_PENDING") {
        return Ok(Some("START_PENDING".into()));
    }
    if text.contains("STOP_PENDING") {
        return Ok(Some("STOP_PENDING".into()));
    }
    Ok(Some("UNKNOWN".into()))
}

fn start_service() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let output = sc_output(["start", SERVICE_NAME])?;
    if output.status.success() {
        return Ok(());
    }

    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    if text.contains("1056") || text.contains("already been started") {
        return Ok(());
    }

    Err(format!("sc.exe start {SERVICE_NAME} failed: {}", text.trim()).into())
}

fn stop_service_best_effort() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let output = sc_output(["stop", SERVICE_NAME])?;
    if output.status.success() {
        return Ok(());
    }

    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    if text.contains("1062") || text.contains("has not been started") {
        return Ok(());
    }

    Err(format!("sc.exe stop {SERVICE_NAME} failed: {}", text.trim()).into())
}

fn wait_for_service_state(
    target: &str,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let started = std::time::Instant::now();
    while started.elapsed() <= timeout {
        if query_service_state()?.as_deref() == Some(target) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err(format!("{SERVICE_NAME} did not reach {target} within {:?}", timeout).into())
}

fn sc_output<const N: usize>(
    args: [&str; N],
) -> Result<std::process::Output, Box<dyn std::error::Error + Send + Sync>> {
    Ok(Command::new("sc.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(args)
        .output()?)
}

fn service_state_dir() -> PathBuf {
    env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("PowerForge")
        .join("Service")
        .join("state")
}
