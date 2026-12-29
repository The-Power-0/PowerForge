#[path = "migration.rs"]
pub mod migration;
use std::{
    env, fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    collections::BTreeMap,
    sync::{Arc, RwLock},
    time::Instant,
};

#[derive(Clone, Debug)]
pub struct ServicePaths {
    pub logs_dir: PathBuf,
    pub state_dir: PathBuf,
    live: Arc<RwLock<BTreeMap<String, (Instant, serde_json::Value)>>>,
    timings: Arc<std::sync::Mutex<BTreeMap<String, Timing>>>,
    started: Instant,

}

#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Timing {
    samples: u64,
    total_micros: u64,
    max_micros: u64,
    last_micros: u64,
}

impl ServicePaths {
    pub fn record_timing(&self, name: &str, duration: std::time::Duration) {
        if let Ok(mut timings) = self.timings.lock() {
            let record = timings.entry(name.to_owned()).or_default();
            let us = duration.as_micros().min(u64::MAX as u128) as u64;
            record.samples = record.samples.saturating_add(1);
            record.total_micros = record.total_micros.saturating_add(us);
            record.last_micros = us;
            record.max_micros = record.max_micros.max(us);
        }
    }

    pub fn diagnostics(&self) -> serde_json::Value {
        let ages = self.live.read().map(|state| state.iter()
            .map(|(key, (at, _))| (key.clone(), at.elapsed().as_millis()))
            .collect::<BTreeMap<_,_>>()).unwrap_or_default();
        let timings = self.timings.lock().map(|v| v.clone()).unwrap_or_default();
        serde_json::json!({
            "serviceUptimeMs": self.started.elapsed().as_millis(),
            "snapshotAgeMs": ages,
            "nvidia": self.live("nvidiaStatus").ok(),
            "fanStartup": self.live("fanStartup").ok(),
            "timings": timings
        })
    }

    pub fn discover() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let program_data = env::var_os("ProgramData")
            .map(PathBuf::from)
            .ok_or("ProgramData is not set")?;
        let root = program_data.join("PowerForge").join("Service");
        let logs_dir = root.join("logs");
        let state_dir = root.join("state");

        fs::create_dir_all(&logs_dir)?;
        fs::create_dir_all(&state_dir)?;

        let _ = root;

        Ok(Self {
            logs_dir,
            state_dir,
            live: Arc::default(),
            timings: Arc::default(),
            started: Instant::now(),
        })
    }

    pub fn publish<T: serde::Serialize>(&self, name: &str, snapshot: &T)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let value = serde_json::to_value(snapshot)?;
        self.live.write().map_err(|_| "Live snapshot lock poisoned")?
            .insert(name.to_owned(), (Instant::now(), value));
        Ok(())
    }

    // Read individual flags without cloning curves, readbacks or other JSON.
    pub fn flag(&self, name: &str, key: &str, test: impl FnOnce(&serde_json::Value) -> bool) -> bool {
        self.live.read().ok().and_then(|state| {
            let (_, value) = state.get(name)?;
            value.get(key).map(test)
        }).unwrap_or(false)
    }

    // Renew and check expiry atomically. An ordinary dashboard refresh should
    // neither allocate a new snapshot nor wake every service thread.
    pub fn renew_demand(&self, interval: std::time::Duration) -> bool {
        let Ok(mut state) = self.live.write() else { return false };
        let now = Instant::now();
        if let Some((at, _)) = state.get_mut("telemetryDemand") {
            let expired = now.duration_since(*at) >= interval;
            *at = now;
            expired
        } else {
            state.insert("telemetryDemand".into(), (now, serde_json::Value::Bool(true)));
            true
        }
    }

    pub fn recent(&self, name: &str, age: std::time::Duration) -> bool {
        self.live.read().is_ok_and(|state| state.get(name).is_some_and(|(at, _)| at.elapsed() < age))
    }

    pub fn live(&self, name: &str)
        -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
        self.live.read().map_err(|_| "Live snapshot lock poisoned")?
            .get(name).map(|(_, value)| value.clone())
            .ok_or_else(|| format!("Live snapshot {name} is not available").into())
    }

    pub fn live_fresh(&self, name: &str, max_age: std::time::Duration)
        -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
        self.live.read().map_err(|_| "Live snapshot lock poisoned")?
            .get(name).filter(|(at, _)| at.elapsed() <= max_age)
            .map(|(_, value)| value.clone())
            .ok_or_else(|| format!("Live snapshot {name} is unavailable or stale").into())
    }

    pub fn invalidate_thermal_samples(&self) {
        if let Ok(mut live) = self.live.write() {
            for key in ["curveTemps", "telemetry", "firmwareTemps", "gpuCache", "lowlevel"] {
                live.remove(key);
            }
        }
    }

    pub fn service_log(&self) -> PathBuf {
        self.logs_dir.join("service.log")
    }

    pub fn component_log(&self, component_name: &str) -> PathBuf {
        self.logs_dir.join(format!("{component_name}.log"))
    }

    pub fn worker_snapshot(&self, worker_name: &str) -> PathBuf {
        self.state_dir.join(format!("{worker_name}.json"))
    }
}

pub fn write_log_line(
    log_path: &Path,
    level: &str,
    message: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::sync::{Mutex, OnceLock};
    static LOG_LOCK: OnceLock<Mutex<BTreeMap<PathBuf, (String, Instant)>>> = OnceLock::new();
    static VERBOSE: OnceLock<bool> = OnceLock::new();
    let verbose = *VERBOSE.get_or_init(|| env::var("POWERFORGE_VERBOSE").as_deref() == Ok("1"));
    if !verbose && !matches!(level, "WARN" | "ERROR") {
        return Ok(());
    }
    let mut guard = LOG_LOCK.get_or_init(|| Mutex::new(BTreeMap::new())).lock()
        .map_err(|_| "Log lock poisoned")?;
    if !verbose {
        let key = log_path.to_path_buf();
        if guard.get(&key).is_some_and(|(previous, at)| previous == message && at.elapsed() < std::time::Duration::from_secs(30)) {
            return Ok(());
        }
        guard.insert(key, (message.to_owned(), Instant::now()));
    }
    if fs::metadata(log_path).map(|m| m.len()).unwrap_or(0) >= 1024 * 1024 {
        let old = log_path.with_extension("log.1");
        let _ = fs::remove_file(&old);
        fs::rename(log_path, old)?;
    }
    let line = format!("{} [{}] {}\n", timestamp_string(), level, message);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

fn timestamp_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    now.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_snapshot_is_shared_and_never_creates_state_file() {
        let temp = tempfile::tempdir().unwrap();
        let p = ServicePaths {
            logs_dir: temp.path().into(),
            state_dir: temp.path().into(),
            live: Arc::default(),
            timings: Arc::default(),
            started: Instant::now(),
        };
        let other = p.clone();
        assert!(p.live("telemetry").is_err());
        p.publish("telemetry", &serde_json::json!({"sample": 1})).unwrap();
        assert_eq!(other.live("telemetry").unwrap()["sample"], 1);
        other.publish("telemetry", &serde_json::json!({"sample": 2})).unwrap();
        assert_eq!(p.live("telemetry").unwrap()["sample"], 2);
        assert!(!p.worker_snapshot("telemetry").exists());
    }

    #[test]
    fn repeated_live_updates_stay_in_memory_and_timings_are_bounded() {
        let temp = tempfile::tempdir().unwrap();
        let paths = ServicePaths {
            logs_dir: temp.path().into(),
            state_dir: temp.path().into(),
            live: Arc::default(),
            timings: Arc::default(),
            started: Instant::now(),
        };
        for n in 0..1_000 {
            paths.publish("telemetry", &serde_json::json!({"sample": n})).unwrap();
            paths.record_timing("telemetry", std::time::Duration::from_micros(n));
        }
        assert_eq!(paths.live("telemetry").unwrap()["sample"], 999);
        assert_eq!(paths.diagnostics()["timings"]["telemetry"]["samples"], 1_000);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_new_service_store_does_not_reuse_old_live_data() {
        let temp = tempfile::tempdir().unwrap();
        let fresh = || ServicePaths {
            logs_dir: temp.path().into(),
            state_dir: temp.path().into(),
            live: Arc::default(),
            timings: Arc::default(),
            started: Instant::now(),
        };
        let first = fresh();
        first.publish("supervisor", &serde_json::json!({"running": true})).unwrap();
        assert!(fresh().live("supervisor").is_err());
    }
}

#[cfg(test)]
impl ServicePaths {
    pub(crate) fn test_store() -> Self {
        Self {
            state_dir: PathBuf::new(), logs_dir: PathBuf::new(),
            live: Arc::default(), timings: Arc::default(), started: Instant::now(),
        }
    }
}
