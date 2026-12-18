use crate::paths::ServicePaths;
use std::env;

const NVIDIA_POWER_READBACK_ENV: &str = "POWERFORGE_ENABLE_NVIDIA_TELEMETRY";
fn env_flag_enabled(name: &str) -> bool {
    env::var(name)
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub(crate) fn nvidia_access_enabled(paths: &ServicePaths) -> bool {
    env_flag_enabled(NVIDIA_POWER_READBACK_ENV)
        || paths.live("control").ok()
            .and_then(|snapshot| snapshot.get("nvidiaTelemetryEnabled").and_then(|value| value.as_bool()))
            .unwrap_or(false)
}

#[cfg(test)]
fn parse_nvidia_telemetry_enabled(raw: &str) -> Option<bool> {
    serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
        .ok()
        .and_then(|snapshot| {
            snapshot
                .get("nvidiaTelemetryEnabled")
                .and_then(|value| value.as_bool())
        })
}

#[cfg(test)]
mod tests {
    use super::parse_nvidia_telemetry_enabled;

    #[test]
    fn parses_enabled_setting_from_control_snapshot() {
        assert_eq!(
            parse_nvidia_telemetry_enabled(r#"{"nvidiaTelemetryEnabled":true}"#),
            Some(true)
        );
    }

    #[test]
    fn parses_disabled_setting_from_control_snapshot() {
        assert_eq!(
            parse_nvidia_telemetry_enabled(r#"{"nvidiaTelemetryEnabled":false}"#),
            Some(false)
        );
    }

    #[test]
    fn handles_bom_prefixed_control_snapshot() {
        assert_eq!(
            parse_nvidia_telemetry_enabled("\u{feff}{\"nvidiaTelemetryEnabled\":true}"),
            Some(true)
        );
    }
}
