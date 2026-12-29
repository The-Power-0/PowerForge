// Read-only process-name detection. Never opens or modifies game processes.
use std::{fs, mem::size_of, sync::{atomic::{AtomicBool, Ordering}, Arc}, time::Duration};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    },
};
use crate::paths::ServicePaths;
use super::{sleep_until_next_tick, unix_timestamp, WorkerEvent, WorkerEventSender, WorkerRegistration, WorkerState};

#[derive(Default, Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode { #[default] Off, Auto, On }

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Config { mode: Mode, games: Vec<String> }
impl Default for Config {
    fn default() -> Self { Self { mode: Mode::Auto, games: vec!["cs2.exe".into()] } }
}

fn load(paths: &ServicePaths) -> Config {
    // Read once per service start. A future UI can expose an authenticated setting RPC.
    let Ok(raw) = fs::read(paths.state_dir.join("gaming-mode.json")) else { return Config::default(); };
    if raw.len() > 16 * 1024 { return Config::default(); }
    let Ok(mut config) = serde_json::from_slice::<Config>(&raw) else { return Config::default(); };
    if config.games.len() > 64 { return Config::default(); }
    config.games.retain(|name| name.len() <= 260 && !name.contains(['/', '\\']) && name.to_ascii_lowercase().ends_with(".exe"));
    for name in &mut config.games { *name = name.to_ascii_lowercase(); }
    config
}

fn game_running(games: &[String]) -> Option<bool> {
    if games.is_empty() { return Some(false); }
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == INVALID_HANDLE_VALUE { return None; }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut result = Process32FirstW(handle, &mut entry);
        if result == 0 { CloseHandle(handle); return None; }
        while result != 0 {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = &entry.szExeFile[..end];
            if games.iter().any(|g| {
                if g.is_ascii() {
                    g.len() == end && g.bytes().zip(name).all(|(c, &unit)| unit < 128 && c.eq_ignore_ascii_case(&(unit as u8)))
                } else {
                    g == &String::from_utf16_lossy(name).to_ascii_lowercase()
                }
            }) { found = true; break; }
            result = Process32NextW(handle, &mut entry);
        }
        CloseHandle(handle);
        Some(found)
    }
}

pub fn registration() -> WorkerRegistration { WorkerRegistration::new("gaming-worker", run) }

fn run(paths: ServicePaths, stop: Arc<AtomicBool>, events: WorkerEventSender)
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let config = load(&paths);
    let mut active = false;
    let mut last_detection = None;
    let mut published = false;
    while !stop.load(Ordering::SeqCst) {
        let detection = match config.mode {
            Mode::Off => Some(false),
            Mode::On => Some(true),
            // Game detection only affects visible dashboard work.
            Mode::Auto if !demand(&paths) => Some(false),
            Mode::Auto => game_running(&config.games),
        };
        let was_active = active;
        active = detection.unwrap_or(active);
        if !published || last_detection != detection {
            published = true;
            last_detection = detection;
            paths.publish("gaming", &serde_json::json!({
            "active": active, "mode": config.mode, "games": &config.games,
            "detectionAvailable": detection.is_some(),
        }))?;
        let _ = events.send(WorkerEvent {
            worker: "gaming-worker", state: WorkerState::Running, message: None,
            interval_seconds: 5, timestamp_unix: unix_timestamp(),
        });
        }
        if was_active != active { super::notify_workers(); }
        // Static settings change only on service restart.
        if config.mode != Mode::Auto {
            super::wait_for_work(&stop, || false);
            break;
        }
        if !demand(&paths) {
            if !super::wait_for_work(&stop, || demand(&paths)) { break; }
            continue;
        }
        sleep_until_next_tick(Duration::from_secs(5), &stop);
    }
    Ok(())
}

pub fn custom(paths: &ServicePaths) -> bool {
    paths.flag("control", "activeFanProfile", |v| v.as_str() == Some("custom"))
}

pub fn active(paths: &ServicePaths) -> bool {
    paths.flag("gaming", "active", |v| v.as_bool() == Some(true))
}

pub const DASHBOARD_LEASE: Duration = Duration::from_secs(6);

pub fn demand(paths: &ServicePaths) -> bool {
    paths.recent("telemetryDemand", DASHBOARD_LEASE)
}

pub fn sample_hardware(paths: &ServicePaths) -> bool {
    custom(paths) || demand(paths)
}

// Unknown firmware temperatures must trigger a permitted fallback. The
// previous sample is valid for only a short interval.
pub fn firmware_fallback(paths: &ServicePaths) -> (bool, bool) {
    if !paths.recent("firmwareTemps", Duration::from_secs(3)) { return (true, true); }
    (paths.flag("firmwareTemps", "cpuMissing", |v| v.as_bool() != Some(false)),
     paths.flag("firmwareTemps", "gpuMissing", |v| v.as_bool() != Some(false)))
}

pub fn reduced_polling(paths: &ServicePaths) -> bool {
    active(paths) && !custom(paths)
}

pub(crate) fn controller_conflict() -> Option<bool> {
    game_running(&["nitrosense.exe".into(), "nitrosenselauncher.exe".into(), "nitrosenseservice.exe".into()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dashboard_demand_and_custom_cooling_are_independent() {
        let paths = ServicePaths::test_store();
        paths.publish("gaming", &json!({"active": true})).unwrap();
        for profile in ["auto", "max"] {
            paths.publish("control", &json!({"activeFanProfile": profile})).unwrap();
            assert!(!sample_hardware(&paths));
            assert!(reduced_polling(&paths));
        }
        paths.publish("control", &json!({"activeFanProfile":"custom"})).unwrap();
        assert!(sample_hardware(&paths));
        assert!(!reduced_polling(&paths));
        paths.publish("control", &json!({"activeFanProfile":"auto"})).unwrap();
        paths.publish("telemetryDemand", &true).unwrap();
        assert!(sample_hardware(&paths));
        assert!(!paths.recent("telemetryDemand", Duration::ZERO));
    }

    #[test]
    fn firmware_sensor_fallback_is_per_sensor() {
        let paths = ServicePaths::test_store();
        assert_eq!(firmware_fallback(&paths), (true, true));
        paths.publish("firmwareTemps", &json!({"cpuMissing":false,"gpuMissing":true})).unwrap();
        assert_eq!(firmware_fallback(&paths), (false, true));
        paths.invalidate_thermal_samples();
        assert_eq!(firmware_fallback(&paths), (true, true));
    }

    #[test]
    fn continuous_polling_needs_only_one_wakeup() {
        let paths = ServicePaths::test_store();
        assert!(paths.renew_demand(DASHBOARD_LEASE));
        for _ in 0..1000 { assert!(!paths.renew_demand(DASHBOARD_LEASE)); }
        assert!(demand(&paths));
        assert!(paths.renew_demand(Duration::ZERO));
    }

    #[test]
    fn default_detects_cs2_and_preserves_explicit_off() {
        assert!(Config::default().mode == Mode::Auto);
        assert_eq!(Config::default().games, vec!["cs2.exe"]);
        let config: Config = serde_json::from_str(r#"{"mode":"off"}"#).unwrap();
        assert!(config.mode == Mode::Off);
    }
}
