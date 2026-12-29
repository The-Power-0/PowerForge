mod acer_hid_status;
use super::gaming;
mod cpu;
mod firmware;
mod gpu;
pub(super) mod hardware_identity;
mod models;
mod power;
mod system;

use models::{LowLevelSnapshot, TelemetrySnapshot};

use crate::{
    paths::{write_log_line, ServicePaths},
    workers::{run_periodic_worker, WorkerEventSender, WorkerRegistration},
};
use std::sync::{Mutex, OnceLock};

static NVIDIA_TELEMETRY_STATE_LOG: OnceLock<Mutex<Option<bool>>> = OnceLock::new();

pub fn registration() -> WorkerRegistration {
    WorkerRegistration::new("telemetry-worker", run)
}

fn run(
    paths: ServicePaths,
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    event_tx: WorkerEventSender,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_periodic_worker(
        "telemetry-worker",
        std::time::Duration::from_secs(1),
        paths,
        stop_flag,
        event_tx,
        tick,
    )
}

fn tick(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !gaming::sample_hardware(paths) { return Ok(()); }
    let dashboard = gaming::demand(paths);
    let firmware = firmware::read_firmware_sensors(dashboard);
    let valid = |value: Option<u8>| value.filter(|t| (1..=125).contains(t));
    let firmware_cpu = valid(firmware.cpu_temp_c);
    let firmware_gpu = valid(firmware.gpu_temp_c);
    let old_fallback = gaming::firmware_fallback(paths);
    paths.publish("firmwareTemps", &serde_json::json!({
        "cpuMissing": firmware_cpu.is_none(), "gpuMissing": firmware_gpu.is_none()
    }))?;
    if old_fallback != gaming::firmware_fallback(paths) { super::notify_workers(); }

    let acer_hid_status = if firmware_cpu.is_none() || (dashboard && !gaming::active(paths)
        && (firmware.cpu_fan_rpm.is_none() || firmware.gpu_fan_rpm.is_none() || firmware.system_temp_c.is_none())) {
        acer_hid_status::read_status_snapshot(dashboard && !gaming::active(paths))
    } else { models::AcerHidStatusSnapshot::default() };
    let gpu = read_gpu_snapshot(paths);
    let low_level = read_low_level_snapshot(paths).unwrap_or_default();
    let cpu_thermal = cpu::build_cpu_thermal_snapshot(&low_level, &firmware);
    // Prefer valid firmware temperatures for custom control, use alternate sources
    // only when needed. A valid hotter low-level sample may increase cooling.
    let cpu_curve = firmware_cpu.or(valid(acer_hid_status.cpu_temp_c))
        .or(valid(cpu_thermal.average_temp_c))
        .map(|temp| temp.max(valid(cpu_thermal.highest_core_temp_c).unwrap_or(temp)));
    let gpu_curve = firmware_gpu.or(valid(gpu.temp_c));
    paths.publish("curveTemps", &serde_json::json!({
        "cpuTempC": cpu_curve, "gpuTempC": gpu_curve
    }))?;

    // The custom loop needs temperatures only. Optional monitor calls and
    // dashboard payloads remain parked when no UI is requesting them.
    if !dashboard { return Ok(()); }

    let hardware_identity = hardware_identity::read_hardware_identity();
    let heartbeat = system::next_heartbeat();
    let power = power::read_power_snapshot().unwrap_or_default();
    let cpu_usage = cpu::read_cpu_usage_percent().unwrap_or(0);
    let cpu_clock_mhz = cpu::read_cpu_clock_mhz();
    let snapshot = TelemetrySnapshot {
        cpu_temp_c: cpu_thermal
            .average_temp_c
            .or(acer_hid_status.cpu_temp_c)
            .unwrap_or(0),
        cpu_temp_average_c: cpu_thermal.average_temp_c.or(acer_hid_status.cpu_temp_c),
        cpu_temp_lowest_core_c: cpu_thermal.lowest_core_temp_c,
        cpu_temp_highest_core_c: cpu_thermal.highest_core_temp_c,
        gpu_temp_c: gpu_curve.unwrap_or(0),
        system_temp_c: system::select_system_temp_c(
            firmware
                .system_temp_c
                .or(firmware.thermal_zone_temp_c)
                .or(acer_hid_status.system_temp_c),
        )
        .unwrap_or(0),
        cpu_usage_percent: cpu_usage,
        gpu_usage_percent: gpu.usage_percent.unwrap_or(0),
        gpu_memory_usage_percent: gpu.memory_usage_percent,
        gpu_power_draw_w: gpu.power_draw_w,
        gpu_power_limit_w: gpu.power_limit_w,
        gpu_power_default_limit_w: gpu.power_default_limit_w,
        gpu_power_min_limit_w: gpu.power_min_limit_w,
        gpu_power_max_limit_w: gpu.power_max_limit_w,
        cpu_package_power_w: low_level.package_power_w,
        cpu_pl1_w: low_level.package_pl1_w,
        cpu_pl1_enabled: low_level.package_pl1_enabled,
        cpu_pl2_w: low_level.package_pl2_w,
        cpu_pl2_enabled: low_level.package_pl2_enabled,
        cpu_power_limit_locked: low_level.package_power_limit_locked,
        cpu_name: hardware_identity.cpu_name,
        cpu_brand: hardware_identity.cpu_brand,
        gpu_name: hardware_identity.gpu_name,
        gpu_brand: hardware_identity.gpu_brand,
        system_vendor: hardware_identity.system_vendor,
        system_model: hardware_identity.system_model,
        cpu_clock_mhz,
        gpu_clock_mhz: gpu.clock_mhz.unwrap_or(0),
        cpu_fan_rpm: acer_hid_status
            .cpu_fan_rpm
            .or(firmware.cpu_fan_rpm)
            .unwrap_or(0),
        gpu_fan_rpm: acer_hid_status
            .gpu_fan_rpm
            .or(firmware.gpu_fan_rpm)
            .unwrap_or(0),
        battery_percent: power.battery_percent,
        battery_life_remaining_sec: power.battery_life_remaining_sec,
        ac_plugged_in: power.ac_plugged_in,
        heartbeat,
    };

    paths.publish("telemetry", &snapshot)?;

    Ok(())
}

fn read_gpu_snapshot(paths: &ServicePaths) -> models::GpuSnapshot {
    if !gpu_needed(paths) {
        return models::GpuSnapshot::default();
    }

    paths.live_fresh("gpuCache", std::time::Duration::from_secs(2))
        .ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

pub fn gpu_registration() -> WorkerRegistration {
    WorkerRegistration::new("gpu-worker", |paths, stop, events| {
        run_periodic_worker("gpu-worker", std::time::Duration::from_secs(1),
            paths, stop, events, gpu_tick)
    })
}

pub(super) fn gpu_needed(paths: &ServicePaths) -> bool {
    paths.flag("control", "nvidiaTelemetryEnabled", |v| v.as_bool() == Some(true))
        && ((gaming::demand(paths) && !gaming::active(paths))
            || (gaming::custom(paths) && gaming::firmware_fallback(paths).1))
}

fn gpu_tick(paths: &ServicePaths) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !gpu_needed(paths) { return Ok(()); }
    let enabled = nvidia_telemetry_enabled(paths);
    // Never let an optional driver call stall firmware temperatures or fan refresh.
    let custom = gaming::custom(paths);
    let fallback = custom && gaming::firmware_fallback(paths).1;
    let allowed = enabled && (fallback || (gaming::demand(paths) && !gaming::active(paths)
        && power::read_power_snapshot().is_ok_and(|p| p.ac_plugged_in)));
    let snapshot = if enabled && allowed && !paths.recent("gpuFailed", std::time::Duration::from_secs(30)) {
        gpu::read_gpu_snapshot(!gaming::demand(paths) || gaming::active(paths)).unwrap_or_else(|_| {
            let _ = paths.publish("gpuFailed", &true);
            models::GpuSnapshot::default()
        })
    } else { models::GpuSnapshot::default() };
    let status = if !enabled { "disabled" } else if !allowed { "paused" } else if snapshot.temp_c.is_some() || snapshot.usage_percent.is_some() {
        "sampled"
    } else { "idle-or-unavailable" };
    paths.publish("gpuCache", &snapshot)?;
    paths.publish("nvidiaStatus", &status)
}

fn nvidia_telemetry_enabled(paths: &ServicePaths) -> bool {
    let enabled = paths.flag("control", "nvidiaTelemetryEnabled", |v| v.as_bool() == Some(true));

    log_nvidia_telemetry_state(paths, enabled);
    enabled
}

fn log_nvidia_telemetry_state(paths: &ServicePaths, enabled: bool) {
    let cache = NVIDIA_TELEMETRY_STATE_LOG.get_or_init(|| Mutex::new(None));
    let Ok(mut last_enabled) = cache.lock() else {
        return;
    };

    if last_enabled.as_ref() == Some(&enabled) {
        return;
    }

    *last_enabled = Some(enabled);
    let detail = if enabled {
        "NVIDIA telemetry polling is enabled."
    } else {
        "NVIDIA telemetry polling is disabled; skipping NVML reads."
    };
    let _ = write_log_line(&paths.component_log("telemetry-nvidia-gpu"), "INFO", detail);
}

fn read_low_level_snapshot(
    paths: &ServicePaths,
) -> Result<LowLevelSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    Ok(serde_json::from_value::<LowLevelSnapshot>(
        paths.live_fresh("lowlevel", std::time::Duration::from_secs(3))?
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_dashboard_does_not_sample_or_publish_auto_fan_telemetry() {
        let paths = ServicePaths::test_store();
        paths.publish("control", &serde_json::json!({
            "activeFanProfile":"auto", "nvidiaTelemetryEnabled":true
        })).unwrap();
        for _ in 0..1000 {
            tick(&paths).unwrap();
            gpu_tick(&paths).unwrap();
        }
        assert!(paths.live("telemetry").is_err());
        assert!(paths.live("gpuCache").is_err());
    }

    #[test]
    fn nvidia_polling_is_optional_except_for_enabled_missing_sensor_fallback() {
        let paths = ServicePaths::test_store();
        paths.publish("control", &serde_json::json!({
            "activeFanProfile":"custom", "nvidiaTelemetryEnabled":true
        })).unwrap();
        paths.publish("firmwareTemps", &serde_json::json!({"cpuMissing":false,"gpuMissing":false})).unwrap();
        assert!(!gpu_needed(&paths));
        paths.renew_demand(gaming::DASHBOARD_LEASE);
        assert!(gpu_needed(&paths));
        paths.publish("gaming", &serde_json::json!({"active":true})).unwrap();
        assert!(!gpu_needed(&paths));
        paths.publish("firmwareTemps", &serde_json::json!({"cpuMissing":false,"gpuMissing":true})).unwrap();
        assert!(gpu_needed(&paths));
        paths.publish("control", &serde_json::json!({
            "activeFanProfile":"custom", "nvidiaTelemetryEnabled":false
        })).unwrap();
        assert!(!gpu_needed(&paths));
    }

    #[test]
    fn polling_backends_cannot_start_external_commands() {
        for source in [
            include_str!("telemetry/cpu.rs"), include_str!("telemetry/firmware.rs"),
            include_str!("telemetry/gpu.rs"), include_str!("telemetry/hardware_identity.rs"),
            include_str!("control/acer_wmi.rs"), include_str!("control/fan.rs"),
            include_str!("control/power.rs"), include_str!("capability/probes.rs"),
        ] {
            assert!(!source.contains("Command::new"));
            assert!(!source.contains("TH32CS_SNAPMODULE"));
        }
    }
}
