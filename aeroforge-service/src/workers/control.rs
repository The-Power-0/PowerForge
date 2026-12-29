mod acer_hid;
pub(crate) mod acer_wmi;
mod boot_logo;
mod fan;
mod gpu_tuning;
mod models;
mod nvapi_whisper;
mod nvidia_power;
mod nvml;
mod power;
mod rapl_power;
mod smart_charge;
mod state;
mod thermal_dispatch;

use crate::{
    paths::{write_log_line, ServicePaths},
    workers::{run_periodic_worker, unix_timestamp, WorkerEventSender, WorkerRegistration},
};
use std::sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering}};

pub use models::{
    AppliedBootLogoSnapshot, AppliedFanControlSnapshot, AppliedGpuTuningSnapshot,
    AppliedPowerProfileSnapshot, AppliedSmartChargeSnapshot, AppliedTelemetrySettingsSnapshot,
    ApplyBootLogoRequest, ApplyCustomFanCurvesRequest, ApplyFanProfileRequest,
    ApplyGpuTuningRequest, ApplyPowerProfileRequest, ApplySmartChargeRequest,
    ApplyTelemetrySettingsRequest, FanProfileId,
};

const WORKER_NAME: &str = "control-worker";
const SAMPLE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);
const CUSTOM_FAN_REFRESH_INTERVAL_SECS: u64 = 1;
static FAN_APPLY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static POWER_APPLY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static RESUME_PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn signal_resume() {
    RESUME_PENDING.store(true, Ordering::Release);
    super::notify_workers();
}
pub(crate) fn work_needed(paths: &ServicePaths) -> bool {
    RESUME_PENDING.load(Ordering::Acquire) || super::gaming::custom(paths)
        || paths.flag("fanVerifyPending", "pending", |v| v.as_bool() == Some(true))
        || paths.flag("platformReassert", "pending", |v| v.as_bool() == Some(true))
}
pub(crate) fn release_custom_on_stop(paths: &ServicePaths) {
    if super::gaming::custom(paths) {
        let result = fan::apply_fan_profile(paths, ApplyFanProfileRequest { profile_id: FanProfileId::Auto });
        if let Err(error) = result {
            let detail = format!("Could not return custom fans to firmware Auto on stop: {error}. {}", emergency_cooling(paths));
            let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
        }
    }
}
pub(crate) fn firmware_diagnostics() -> serde_json::Value { acer_wmi::diagnostics() }

fn schedule_fan_verification(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    paths.publish("fanVerifyPending", &serde_json::json!({"pending": true}))?;
    super::notify_workers();
    Ok(())
}

fn schedule_platform_reassert(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    paths.publish("platformReassert", &serde_json::json!({"pending": true}))?;
    super::notify_workers();
    Ok(())
}

fn verify_pending_fans(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !paths.flag("fanVerifyPending", "pending", |v| v.as_bool() == Some(true))
        || paths.recent("fanVerifyPending", std::time::Duration::from_secs(2)) {
        return Ok(());
    }
    let sample = acer_wmi::read_sensors(true);
    let observation = match sample {
        Ok(s) => serde_json::json!({"cpuFanRpm":s.cpu_fan_rpm,"gpuFanRpm":s.gpu_fan_rpm,
            "cpuTempC":s.cpu_temp_c,"gpuTempC":s.gpu_temp_c,"available":true}),
        Err(e) => serde_json::json!({"available":false,"error":e.to_string()}),
    };
    paths.publish("fanVerification", &observation)?;
    paths.publish("fanVerifyPending", &serde_json::json!({"pending": false}))
}

// Preserve durable user intent when a partial custom write fails. Max is a
// conservative firmware fallback, not an assertion that the hardware accepted it.
fn emergency_cooling(paths: &ServicePaths) -> String {
    match fan::apply_fan_profile(paths, ApplyFanProfileRequest { profile_id: FanProfileId::Max }) {
        Ok(_) => "Firmware Max fallback accepted.".into(),
        Err(error) => format!("Firmware Max fallback failed: {error}"),
    }
}


pub fn registration() -> WorkerRegistration {
    WorkerRegistration::new(WORKER_NAME, run)
}

pub fn apply_power_profile(
    paths: &ServicePaths,
    request: ApplyPowerProfileRequest,
) -> Result<AppliedPowerProfileSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let _guard = POWER_APPLY_LOCK.get_or_init(|| Mutex::new(())).lock()
        .map_err(|_| "Power apply lock poisoned")?;
    let _fan_guard = FAN_APPLY_LOCK.get_or_init(|| Mutex::new(())).lock()
        .map_err(|_| "Fan apply lock poisoned")?;
    let result = apply_power_profile_unlocked(paths, request);
    // The platform profile can reset cooling even when a later power operation fails.
    // Reassert the most recent profile under the same lock.
    let restored = restore_latest_fans_unlocked(paths);
    schedule_platform_reassert(paths)?;
    if let Err(error) = restored {
        let detail = format!("Fan restoration after power profile change failed: {error}");
        let _ = state::persist_fan_apply_error(paths, &detail);
        let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
        return Err(detail.into());
    }
    result
}

fn apply_power_profile_unlocked(
    paths: &ServicePaths,
    request: ApplyPowerProfileRequest,
) -> Result<AppliedPowerProfileSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    match power::apply_power_profile(paths, request) {
        Ok(applied) => {
            state::persist_apply_success(paths, &applied)?;
            Ok(applied)
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = write_log_line(&paths.component_log("control-power"), "ERROR", &detail);
            let _ = state::persist_apply_error(paths, &detail);
            Err(error)
        }
    }
}

pub fn apply_gpu_tuning(
    paths: &ServicePaths,
    request: ApplyGpuTuningRequest,
) -> Result<AppliedGpuTuningSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    match gpu_tuning::apply_gpu_tuning(paths, request) {
        Ok(applied) => {
            state::persist_gpu_tuning_apply_success(paths, &applied)?;
            Ok(applied)
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = write_log_line(&paths.component_log("control-gpu-tuning"), "ERROR", &detail);
            let _ = state::persist_gpu_tuning_apply_error(paths, &detail);
            Err(error)
        }
    }
}

pub fn apply_fan_profile(
    paths: &ServicePaths,
    request: ApplyFanProfileRequest,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let _fan_apply_guard = FAN_APPLY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Fan apply lock was poisoned.")?;
    paths.publish("platformReassert", &serde_json::json!({"pending": false}))?;

    if matches!(request.profile_id, FanProfileId::Custom) {
        let curves = state::load_snapshot(paths)?
            .active_fan_curves
            .ok_or_else(|| {
                "Custom fan mode requires a saved curve before it can be applied.".to_string()
            })?;

        return apply_custom_fan_curves_unlocked(
            paths,
            ApplyCustomFanCurvesRequest {
                curves,
                quiet_success_log: false,
            },
        );
    }

    match fan::apply_fan_profile(paths, request) {
        Ok(applied) => {
            state::persist_fan_apply_success(paths, &applied)?;
            schedule_fan_verification(paths)?;
            Ok(applied)
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
            let _ = state::persist_fan_apply_error(paths, &detail);
            Err(error)
        }
    }
}

pub fn apply_boot_logo(
    paths: &ServicePaths,
    request: ApplyBootLogoRequest,
) -> Result<AppliedBootLogoSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    match boot_logo::apply_boot_logo(paths, request) {
        Ok(applied) => {
            state::persist_boot_logo_apply_success(paths, &applied)?;
            Ok(applied)
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = write_log_line(&paths.component_log("control-boot-logo"), "ERROR", &detail);
            let _ = state::persist_boot_logo_apply_error(paths, &detail);
            Err(error)
        }
    }
}

pub fn apply_smart_charging(
    paths: &ServicePaths,
    request: ApplySmartChargeRequest,
) -> Result<AppliedSmartChargeSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    // Only reuse a recent successful startup sync. Explicit user changes
    // always hit hardware, and a failed apply invalidates the previous result.
    if let Some(applied) = recent_charge_restore(paths, &request) { return Ok(applied); }
    paths.publish("smartChargeSync", &serde_json::Value::Null)?;
    match smart_charge::apply_smart_charging(paths, request) {
        Ok(applied) => {
            paths.publish("smartChargeSync", &applied)?;
            let _ = write_log_line(
                &paths.component_log("control-smart-charge"),
                "INFO",
                &applied.detail,
            );
            Ok(applied)
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = write_log_line(
                &paths.component_log("control-smart-charge"),
                "ERROR",
                &detail,
            );
            Err(error)
        }
    }
}

pub fn apply_telemetry_settings(
    paths: &ServicePaths,
    request: ApplyTelemetrySettingsRequest,
) -> Result<AppliedTelemetrySettingsSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    state::persist_telemetry_settings(paths, request.nvidia_telemetry_enabled)?;
    super::notify_workers();

    let detail = if request.nvidia_telemetry_enabled {
        "NVIDIA telemetry polling enabled. PowerForge samples the GPU as a temperature fallback for custom curves or for an active AC-powered dashboard outside Gaming Mode."
    } else {
        "NVIDIA telemetry polling disabled. PowerForge will skip NVML reads so the dGPU can idle."
    }
    .to_string();

    write_log_line(&paths.component_log("control-telemetry"), "INFO", &detail)?;

    Ok(AppliedTelemetrySettingsSnapshot {
        nvidia_telemetry_enabled: request.nvidia_telemetry_enabled,
        detail,
    })
}

pub fn apply_custom_fan_curves(
    paths: &ServicePaths,
    request: ApplyCustomFanCurvesRequest,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let _fan_apply_guard = FAN_APPLY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Fan apply lock was poisoned.")?;
    paths.publish("platformReassert", &serde_json::json!({"pending": false}))?;

    apply_custom_fan_curves_unlocked(paths, request)
}

fn apply_custom_fan_curves_unlocked(
    paths: &ServicePaths,
    request: ApplyCustomFanCurvesRequest,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    match fan::apply_custom_fan_curves(paths, request) {
        Ok(applied) => {
            state::persist_fan_apply_success(paths, &applied)?;
            paths.publish("customReinforce", &serde_json::json!({"pending": true}))?;
            schedule_fan_verification(paths)?;
            Ok(applied)
        }
        Err(error) => {
            let detail = format!("{error}. {}", emergency_cooling(paths));
            let _ = write_log_line(&paths.component_log("control-fan"),"ERROR",&detail);
            let _ = state::persist_fan_apply_error(paths, &detail);
            Err(detail.into())
        }
    }
}

fn run(
    paths: ServicePaths,
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    event_tx: WorkerEventSender,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    state::persist_default_snapshot(&paths)?;
    let startup = std::time::Instant::now();
    let restore = restore_fans_with_retry(&paths, &stop_flag);
    paths.record_timing("control-startup-restore", startup.elapsed());
    if let Err(ref error) = restore {
        let _ = write_log_line(
            &paths.component_log("control-worker"),
            "ERROR",
            &format!("Startup fan retries exhausted: {error}"),
        );
    }

    paths.publish("fanStartup", &serde_json::json!({"ready": restore.is_ok()}))?;
    run_periodic_worker(
        WORKER_NAME,
        SAMPLE_INTERVAL,
        paths,
        stop_flag,
        event_tx,
        tick,
    )
}

fn tick(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !work_needed(paths) { return Ok(()); }

    // Acquire lock
    let _fan_apply_guard = FAN_APPLY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Fan apply lock was poisoned.")?;

    if RESUME_PENDING.swap(false, Ordering::AcqRel) {
        paths.invalidate_thermal_samples();
        let restored = acer_wmi::invalidate_session().and_then(|()| restore_latest_fans_unlocked(paths));
        schedule_platform_reassert(paths)?;
        if let Err(error) = restored {
            let detail = format!("Resume fan restore failed: {error}. {}", emergency_cooling(paths));
            let _ = state::persist_fan_apply_error(paths, &detail);
            let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
        }
        return Ok(());
    }
    if paths.flag("platformReassert", "pending", |v| v.as_bool() == Some(true))
        && !paths.recent("platformReassert", std::time::Duration::from_secs(2)) {
        paths.publish("platformReassert", &serde_json::json!({"pending": false}))?;
        if let Err(error) = restore_latest_fans_unlocked(paths) {
            let detail = format!("Settled fan restore failed: {error}. {}", emergency_cooling(paths));
            let _ = state::persist_fan_apply_error(paths, &detail);
            let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
        }
        return Ok(());
    }
    verify_pending_fans(paths)?;
    if !super::gaming::custom(paths) { return Ok(()); }

    // *** CRITICAL FIX: Re-read after acquiring lock ***
    let snapshot = match state::load_snapshot(paths) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            let _ = write_log_line(
                &paths.component_log("control-worker"),
                "ERROR",
                &format!(
                    "Control snapshot unavailable after lock acquisition: {error}"
                ),
            );
            return Ok(());
        }
    };

    // Re-check - mode may have changed.
    if !matches!(snapshot.active_fan_profile, Some(FanProfileId::Custom)) {
        // Switched to Auto, exit
        return Ok(());
    }

    if !custom_fan_refresh_due(snapshot.last_fan_applied_at_unix) { return Ok(()); }
    let Some(curves) = snapshot.active_fan_curves else {
        return Ok(());
    };

    // Skip duplicate writes only for recent successful targets with both sensors valid.
    let reinforce = paths.flag("customReinforce", "pending", |v| v.as_bool() == Some(true));
    if !reinforce && snapshot.last_fan_error.is_none() && fan::targets_unchanged(
        paths, &curves, snapshot.current_cpu_fan_speed_percent,
        snapshot.current_gpu_fan_speed_percent, snapshot.last_fan_applied_at_unix,
    ) { return Ok(()); }
    match fan::apply_custom_fan_curves(
        paths,
        ApplyCustomFanCurvesRequest {
            curves,
            quiet_success_log: true,
        },
    ) {
        Ok(applied) => {
            state::persist_fan_apply_success(paths, &applied)?;
            if reinforce { paths.publish("customReinforce", &serde_json::json!({"pending": false}))?; }
        }
        Err(error) => {
            let detail = format!("Periodic custom fan curve refresh failed: {error}. {}", emergency_cooling(paths));
            let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
            state::persist_fan_apply_error(paths, &detail)?;
        }
    }

    Ok(())
}

fn custom_fan_refresh_due(last_applied_at_unix: Option<u64>) -> bool {
    let Some(last_applied_at_unix) = last_applied_at_unix else {
        return true;
    };

    unix_timestamp().checked_sub(last_applied_at_unix).map_or(true, |age| age >= CUSTOM_FAN_REFRESH_INTERVAL_SECS)
}

// Runs once on a separate host-owned thread. Never delay the custom fan loop for NVML.
pub(super) fn restore_optional_power(
    paths: ServicePaths,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    for _ in 0..60 {
        if stop.load(std::sync::atomic::Ordering::SeqCst) { return; }
        if let Ok(status) = paths.live("fanStartup") {
            if status["ready"] != true { return; }
            let started = std::time::Instant::now();
            let result = restore_startup_power(&paths);
            paths.record_timing("startup-power", started.elapsed());
            if let Err(err) = result {
                let _ = write_log_line(&paths.component_log("control-power"), "ERROR", &err.to_string());
            }
            return;
        }
        super::sleep_until_next_tick(std::time::Duration::from_millis(250), &stop);
    }
}

fn restore_startup_power(
    paths: &ServicePaths,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _power_guard = POWER_APPLY_LOCK.get_or_init(|| Mutex::new(())).lock()
        .map_err(|_| "Power apply lock poisoned")?;
    let _fan_guard = FAN_APPLY_LOCK.get_or_init(|| Mutex::new(())).lock()
        .map_err(|_| "Fan apply lock poisoned")?;
    let snapshot = state::load_snapshot(paths)?;
    let power_profile = snapshot
        .active_power_profile
        .clone()
        .unwrap_or(models::PowerProfileId::Turbo);
    let processor_state = snapshot
        .processor_state
        .clone()
        .unwrap_or_else(|| default_processor_state_for_profile(&power_profile));
    let processor_state_control_enabled = snapshot.processor_state_control_enabled;

    write_log_line(
        &paths.component_log("control-power"),
        "INFO",
        &format!(
            "Restoring startup power profile {:?} with processor state min {} / max {} (processor state writes {}).",
            power_profile,
            processor_state.min_percent,
            processor_state.max_percent,
            if processor_state_control_enabled {
                "enabled"
            } else {
                "disabled"
            }
        ),
    )?;

    match apply_power_profile_unlocked(
        paths,
        ApplyPowerProfileRequest {
            profile_id: power_profile,
            processor_state,
            custom_base_profile: snapshot.custom_base_profile.clone(),
            processor_state_control_enabled,
        },
    ) {
        Ok(applied) => {
            let _ = write_log_line(
                &paths.component_log("control-power"),
                "INFO",
                &format!("Startup power restore succeeded: {}", applied.detail),
            );
        }
        Err(error) => {
            let detail = format!("Startup power restore failed: {error}");
            let _ = write_log_line(&paths.component_log("control-power"), "ERROR", &detail);
        }
    }

    let result = restore_latest_fans_unlocked(paths);
    schedule_platform_reassert(paths)?;
    result
}

fn restore_fans_with_retry(
    paths: &ServicePaths,
    stop: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    for delay in [0, 250, 500, 1000, 2000, 4000] {
        super::sleep_until_next_tick(std::time::Duration::from_millis(delay), stop);
        if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err("Stopping".into()); }
        let started = std::time::Instant::now();
        let result = restore_latest_fans(paths);
        paths.record_timing("fan-startup-attempt", started.elapsed());
        if result.is_ok() || delay == 4000 { return result; }
    }
    unreachable!()
}

fn restore_latest_fans(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _fan_apply_guard = FAN_APPLY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Fan apply lock was poisoned.")?;
    restore_latest_fans_unlocked(paths)
}

fn restore_latest_fans_unlocked(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let snapshot = state::load_snapshot(paths)?;
    let fan_profile = snapshot
        .active_fan_profile
        .clone()
        .unwrap_or(FanProfileId::Auto);

    match fan_profile {
        FanProfileId::Custom => {
            if let Some(curves) = snapshot.active_fan_curves.clone() {
                match apply_custom_fan_curves_unlocked(
                    paths,
                    ApplyCustomFanCurvesRequest {
                        curves,
                        quiet_success_log: false,
                    },
                ) {
                    Ok(applied) => {
                        let _ = write_log_line(
                            &paths.component_log("control-fan"),
                            "INFO",
                            &format!("Startup custom fan restore succeeded: {}", applied.detail),
                        );
                    }
                    Err(error) => {
                        let detail = format!("Startup custom fan restore failed: {error}");
                        let _ =
                            write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
                        return Err(error);
                    }
                }
            } else {
                let _ = write_log_line(
                    &paths.component_log("control-fan"),
                    "WARN",
                    "Startup fan restore skipped: Custom was active but no saved curve was present.",
                );
                return Err("Missing saved custom curve".into());
            }
        }
        _ => match fan::apply_fan_profile(
            paths,
            ApplyFanProfileRequest {
                profile_id: fan_profile,
            },
        ) {
            Ok(applied) => {
                state::persist_fan_apply_success(paths, &applied)?;
                schedule_fan_verification(paths)?;
                let _ = write_log_line(
                    &paths.component_log("control-fan"),
                    "INFO",
                    &format!("Startup fan restore succeeded: {}", applied.detail),
                );
            }
            Err(error) => {
                let detail = format!("Startup fan restore failed: {error}");
                let _ = write_log_line(&paths.component_log("control-fan"), "ERROR", &detail);
                return Err(error);
            }
        },
    }

    Ok(())
}

fn default_processor_state_for_profile(
    profile_id: &models::PowerProfileId,
) -> models::ProcessorStateSettings {
    match profile_id {
        models::PowerProfileId::BatteryGuard => models::ProcessorStateSettings {
            min_percent: 5,
            max_percent: 45,
        },
        models::PowerProfileId::Balanced => models::ProcessorStateSettings {
            min_percent: 35,
            max_percent: 88,
        },
        models::PowerProfileId::Performance | models::PowerProfileId::Turbo => {
            models::ProcessorStateSettings {
                min_percent: 100,
                max_percent: 100,
            }
        }
        models::PowerProfileId::Custom => models::ProcessorStateSettings {
            min_percent: 35,
            max_percent: 88,
        },
    }
}

fn recent_charge_restore(paths: &ServicePaths, request: &ApplySmartChargeRequest)
    -> Option<AppliedSmartChargeSnapshot> {
    if !request.restore_only { return None; }
    let value = paths.live_fresh("smartChargeSync", std::time::Duration::from_secs(600)).ok()?;
    let previous: AppliedSmartChargeSnapshot = serde_json::from_value(value).ok()?;
    (previous.enabled == request.enabled).then_some(previous)
}

#[test]
fn charge_restore_only_reuses_matching_successes() {
    let paths = ServicePaths::test_store();
    let mut request = ApplySmartChargeRequest { enabled: true, restore_only: true };
    assert!(recent_charge_restore(&paths, &request).is_none());
    let result = AppliedSmartChargeSnapshot {
        enabled: true, health_status: 1, battery_healthy: 0, applied_at_unix: 5, detail: "ok".into(),
    };
    paths.publish("smartChargeSync", &result).unwrap();
    assert!(recent_charge_restore(&paths, &request).is_some());
    request.enabled = false;
    assert!(recent_charge_restore(&paths, &request).is_none());
    request.enabled = true;
    request.restore_only = false;
    assert!(recent_charge_restore(&paths, &request).is_none());
    paths.publish("smartChargeSync", &serde_json::Value::Null).unwrap();
    request.restore_only = true;
    assert!(recent_charge_restore(&paths, &request).is_none());
}
