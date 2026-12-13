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
    fn default() -> Self { Self { mode: Mode::Off, games: vec!["cs2.exe".into()] } }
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
            let name = String::from_utf16_lossy(&entry.szExeFile);
            let name = name.trim_end_matches('\0').to_ascii_lowercase();
            if games.iter().any(|g| g == &name) { found = true; break; }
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
            Mode::Auto => game_running(&config.games),
        };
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
        // Static modes need no periodic process scans or snapshot serialization.
        let interval = if config.mode == Mode::Auto { 5 } else { 60 };
        sleep_until_next_tick(Duration::from_secs(interval), &stop);
    }
    Ok(())
}

// Never slow safety-relevant custom fan monitoring; no mode writes are made here.
pub fn reduced_polling(paths: &ServicePaths) -> bool {
    let active = paths.live("gaming").ok().and_then(|s| s.get("active").and_then(|v| v.as_bool())).unwrap_or(false);
    active && paths.live("control").ok().and_then(|s| s.get("activeFanProfile").and_then(|v| v.as_str()).map(|s| matches!(s, "auto" | "max"))).unwrap_or(false)
}
