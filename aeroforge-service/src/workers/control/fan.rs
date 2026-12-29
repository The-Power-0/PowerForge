use serde_json::{json, Value};
use std::{env, io, time::Duration};

use crate::{
    paths::{write_log_line, ServicePaths},
    workers::unix_timestamp,
};

use super::{
    acer_wmi::{
        apply_fan_commands, clamp_manual_fan_percent, decode_gm_output_byte,
        FAN_BEHAVIOR_AUTO, FAN_BEHAVIOR_CUSTOM_MIXED, FAN_BEHAVIOR_MAX, MIN_MANUAL_FAN_PERCENT,
    },
    models::{
        AppliedFanControlSnapshot, ApplyCustomFanCurvesRequest, ApplyFanProfileRequest,
        FanCurvePoint, FanCurveSet, FanProfileId,
    },
};

pub fn apply_fan_profile(
    paths: &ServicePaths,
    request: ApplyFanProfileRequest,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    match request.profile_id {
        FanProfileId::Auto => apply_firmware_wmi_fan_control(
            paths,
            FanProfileId::Auto,
            None,
            None,
            None,
            "Auto fan profile requested through ROOT\\WMI AcerGamingFunction.",
        ),
        FanProfileId::Max => apply_firmware_wmi_fan_control(
            paths,
            FanProfileId::Max,
            None,
            Some(100),
            Some(100),
            "Max fan profile requested through ROOT\\WMI AcerGamingFunction. PowerForge pairs the max behavior write with explicit 100% CPU and GPU fan targets because some Acer firmware only reaches full RPM when both paths are driven together.",
        ),
        FanProfileId::Custom => Err(
            "Custom fan mode requires explicit saved curves instead of a fallback fixed speed."
                .into(),
        ),
    }
}

pub fn apply_custom_fan_curves(
    paths: &ServicePaths,
    request: ApplyCustomFanCurvesRequest,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let curves = sanitize_fan_curves(request.curves);
    let temperatures = read_current_temperatures(paths);
    let previous = if request.quiet_success_log {
        super::state::load_snapshot(paths).ok()
    } else { None };
    let cpu_speed = target(&curves.cpu, temperatures.cpu_temp_c, 95,
        previous.as_ref().and_then(|s| s.current_cpu_fan_speed_percent));
    let gpu_speed = target(&curves.gpu, temperatures.gpu_temp_c, 85,
        previous.as_ref().and_then(|s| s.current_gpu_fan_speed_percent));
    let context = format!(
        "Custom curve targets: CPU {:?}C -> {cpu_speed}%, GPU {:?}C -> {gpu_speed}%. Missing or critical temperature requests maximum cooling.",
        temperatures.cpu_temp_c, temperatures.gpu_temp_c
    );

    apply_custom_wmi_fan_control(
        paths,
        curves,
        Some(cpu_speed),
        Some(gpu_speed),
        &context,
        !request.quiet_success_log,
    )
}

pub(super) fn targets_unchanged(
    paths: &ServicePaths, curves: &FanCurveSet, cpu: Option<u8>, gpu: Option<u8>, applied: Option<u64>,
) -> bool {
    let age = applied.and_then(|last| unix_timestamp().checked_sub(last));
    if !matches!(age, Some(0..=4)) { return false; }
    let Ok(sample) = paths.live_fresh("curveTemps", Duration::from_secs(2)) else { return false };
    let temps = (get_u8(&sample, &["cpuTempAverageC", "cpuTempC"]), get_u8(&sample, &["gpuTempC"]));
    let (Some(c), Some(g)) = temps else { return false };
    if valid_temp(Some(c)).is_none() || valid_temp(Some(g)).is_none() || curves.cpu.is_empty() || curves.gpu.is_empty() { return false; }
    let curves = sanitize_fan_curves(curves.clone());
    cpu == Some(target(&curves.cpu, Some(c), 95, cpu))
        && gpu == Some(target(&curves.gpu, Some(g), 85, gpu))
}

fn valid_temp(temp: Option<u8>) -> Option<u8> {
    temp.filter(|t| (1..=125).contains(t))
}

// Never delay cooling increases. Only reduce speed after a meaningful drop,
// and limit each reduction to eight percentage points in a periodic pass.
fn target(points: &[FanCurvePoint], temp: Option<u8>, critical: u8, previous: Option<u8>) -> u8 {
    let Some(temp) = valid_temp(temp) else { return 100; };
    if temp >= critical { return 100; }
    let desired = clamp_custom_curve_fan_percent(interpolate_curve_speed(points, temp), temp);
    match previous {
        Some(old) if desired < old => {
            if old - desired < 3 { old } else { desired.max(old.saturating_sub(8)) }
        }
        _ => desired,
    }
}

fn clamp_custom_curve_fan_percent(percent: u8, temp_c: u8) -> u8 {
    if percent == 0 && temp_c <= 50 {
        0
    } else if percent == 0 {
        MIN_MANUAL_FAN_PERCENT
    } else {
        clamp_manual_fan_percent(percent)
    }
}

fn apply_firmware_wmi_fan_control(
    paths: &ServicePaths,
    profile_id: FanProfileId,
    curves: Option<FanCurveSet>,
    cpu_speed_percent: Option<u8>,
    gpu_speed_percent: Option<u8>,
    context: &str,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    write_log_line(
        &paths.component_log("control-fan"),
        "INFO",
        &format!("Applying fan profile {}. {}", profile_id.as_str(), context),
    )?;

    let behavior_input = behavior_input_for_profile(&profile_id);
    let (mut behavior_results, speed_results) =
        apply_fan_commands(Some(behavior_input), cpu_speed_percent, gpu_speed_percent)?;
    let behavior_result = behavior_results.pop().ok_or("Missing fan behavior result")?;

    if !wmi_output_accepted(&behavior_result) || speed_results.iter().any(|r| !wmi_output_accepted(r)) {
        return Err(io::Error::other("Firmware rejected a fan behavior or speed request").into());
    }
    // RPM is a sampled observation, not proof that a requested RPM has been reached.
    let verification = sampled_fan_verification(paths);
    let readback = Some(json!({
        "backend": "acer-gaming-wmi",
        "namespace": "ROOT\\WMI",
        "class": "AcerGamingFunction",
        "instance": "firmware-selected",
        "behavior": {
            "method": behavior_result.method,
            "input": behavior_result.input,
            "hresult": format!("0x{:08X}", behavior_result.hresult as u32),
            "gmOutput": behavior_result.output,
            "accepted": wmi_output_accepted(&behavior_result),
        },
        "speeds": speed_results.iter().map(|result| {
            json!({
                "method": result.method,
                "input": result.input,
                "hresult": format!("0x{:08X}", result.hresult as u32),
                "gmOutput": result.output,
                "accepted": wmi_output_accepted(result),
            })
        }).collect::<Vec<_>>(),
        "verification": &verification,
    }));

    let verification_detail = build_fan_verification_detail(&verification);
    let detail = build_apply_detail(
        profile_id.as_str(), context, behavior_input,
        cpu_speed_percent, gpu_speed_percent, &verification_detail,
    );
    write_log_line(&paths.component_log("control-fan"), "INFO", &detail)?;

    Ok(AppliedFanControlSnapshot {
        profile_id,
        curves,
        cpu_speed_percent,
        gpu_speed_percent,
        readback,
        applied_at_unix: unix_timestamp(),
        detail,
    })
}

fn apply_custom_wmi_fan_control(
    paths: &ServicePaths,
    curves: FanCurveSet,
    cpu_speed_percent: Option<u8>,
    gpu_speed_percent: Option<u8>,
    context: &str,
    log_success: bool,
) -> Result<AppliedFanControlSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    if log_success {
        write_log_line(
            &paths.component_log("control-fan"),
            "INFO",
            &format!(
                "Applying custom fan curve by direct speed target. {}",
                context
            ),
        )?;
    }

    let strategy = select_custom_fan_strategy(paths);
    let (behavior_results, speed_results) =
        apply_fan_commands(strategy.behavior_input, cpu_speed_percent, gpu_speed_percent)?;
    if behavior_results.iter().any(|result| !wmi_output_accepted(result)) {
        write_log_line(&paths.component_log("control-fan"), "WARN",
            "Custom fan behavior latch was rejected; direct speed writes were attempted.")?;
    }

    if let Some(rejected) = speed_results
        .iter()
        .find(|result| !wmi_output_accepted(result))
    {
        let detail = format!(
            "Custom fan speed target was rejected by AcerGamingFunction {} input {} gmOutput {:?}.",
            rejected.method, rejected.input, rejected.output
        );
        write_log_line(&paths.component_log("control-fan"), "WARN", &detail)?;
        return Err(io::Error::other(detail).into());
    }

    // The control worker reasserts the latest targets after the firmware has
    // settled. Never sleep while holding the fan lock or serving an IPC command.
    let verification = sampled_fan_verification(paths);
    let readback = Some(json!({
        "backend": "acer-gaming-wmi",
        "namespace": "ROOT\\WMI",
        "class": "AcerGamingFunction",
        "instance": "firmware-selected",
        "strategy": strategy.id,
        "strategyReason": strategy.reason,
        "behavior": behavior_results.iter().map(wmi_result_json).collect::<Vec<_>>(),
        "speeds": speed_results.iter().map(wmi_result_json).collect::<Vec<_>>(),
        "verification": &verification,
    }));

    let verification = build_fan_verification_detail(&verification);
    let detail = build_custom_apply_detail(
        context,
        &strategy,
        &behavior_results,
        cpu_speed_percent,
        gpu_speed_percent,
        &verification,
    );
    if log_success {
        write_log_line(&paths.component_log("control-fan"), "INFO", &detail)?;
    }

    Ok(AppliedFanControlSnapshot {
        profile_id: FanProfileId::Custom,
        curves: Some(curves),
        cpu_speed_percent,
        gpu_speed_percent,
        readback,
        applied_at_unix: unix_timestamp(),
        detail,
    })
}

fn behavior_input_for_profile(profile_id: &FanProfileId) -> u64 {
    match profile_id {
        FanProfileId::Auto => FAN_BEHAVIOR_AUTO,
        FanProfileId::Max => FAN_BEHAVIOR_MAX,
        FanProfileId::Custom => FAN_BEHAVIOR_CUSTOM_MIXED,
    }
}

fn wmi_output_accepted(result: &super::acer_wmi::AcerWmiMethodResult) -> bool {
    let Some(output) = result.output else {
        return true;
    };
    if matches!(output, 0 | 1) || output == result.input {
        return true;
    }

    let expected = decode_gm_output_byte(result.input);
    expected != 0 && decode_gm_output_byte(output) == expected
}

fn wmi_result_json(result: &super::acer_wmi::AcerWmiMethodResult) -> Value {
    json!({
        "method": result.method,
        "input": result.input,
        "hresult": format!("0x{:08X}", result.hresult as u32),
        "gmOutput": result.output,
        "accepted": wmi_output_accepted(result),
    })
}

fn build_apply_detail(
    profile_id: &str,
    context: &str,
    behavior_input: u64,
    cpu_speed_percent: Option<u8>,
    gpu_speed_percent: Option<u8>,
    verification: &str,
) -> String {
    let speed_detail = match (cpu_speed_percent, gpu_speed_percent) {
        (Some(cpu), Some(gpu)) => {
            format!("CPU speed {cpu}%, GPU speed {gpu}%.")
        }
        _ => "No explicit per-fan speed write was required for this profile.".into(),
    };

    format!(
        "Fan profile {profile_id} was applied through direct AcerGamingFunction WMI/ACPI calls. {context} Behavior input 0x{behavior_input:08X}. {speed_detail} {verification}"
    )
}

fn build_custom_apply_detail(
    context: &str,
    strategy: &CustomFanStrategy,
    behavior_results: &[super::acer_wmi::AcerWmiMethodResult],
    cpu_speed_percent: Option<u8>,
    gpu_speed_percent: Option<u8>,
    verification: &str,
) -> String {
    let speed_detail = match (cpu_speed_percent, gpu_speed_percent) {
        (Some(cpu), Some(gpu)) => {
            format!("CPU speed {cpu}%, GPU speed {gpu}%.")
        }
        _ => "No explicit per-fan speed write was requested.".into(),
    };

    let behavior_detail = if behavior_results.is_empty() {
        format!(
            "No SetGamingFanBehavior write was sent by strategy {}. {}",
            strategy.id, strategy.reason
        )
    } else {
        let outputs = behavior_results
            .iter()
            .map(|result| format!("0x{:08X}->{:?}", result.input, result.output))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "SetGamingFanBehavior was sent before direct speeds by strategy {} with outputs [{}]. {}",
            strategy.id, outputs, strategy.reason
        )
    };

    format!(
        "Custom fan curve target was applied through direct AcerGamingFunction SetGamingFanSpeed calls. {behavior_detail} {context} {speed_detail} {verification}"
    )
}

struct CustomFanStrategy {
    id: &'static str,
    reason: String,
    behavior_input: Option<u64>,
}

fn select_custom_fan_strategy(paths: &ServicePaths) -> CustomFanStrategy {
    if let Ok(value) = env::var("POWERFORGE_CUSTOM_FAN_STRATEGY") {
        let normalized = value.trim().to_ascii_lowercase();
        if matches!(
            normalized.as_str(),
            "behavior" | "custom" | "custom-behavior"
        ) {
            return CustomFanStrategy {
                id: "custom-behavior-then-direct-speed",
                reason: "POWERFORGE_CUSTOM_FAN_STRATEGY requested the Acer Custom fan behavior latch before direct speed writes.".into(),
                behavior_input: Some(FAN_BEHAVIOR_CUSTOM_MIXED),
            };
        }
        if matches!(normalized.as_str(), "direct" | "direct-only" | "speed-only") {
            return CustomFanStrategy {
                id: "custom-direct-speed-only",
                reason: "POWERFORGE_CUSTOM_FAN_STRATEGY requested direct speed writes without a firmware behavior latch.".into(),
                behavior_input: None,
            };
        }
    }

    let identity = read_hardware_identity(paths);
    let system_model = identity.system_model.to_ascii_lowercase();
    let cpu_identity = format!("{} {}", identity.cpu_brand, identity.cpu_name).to_ascii_lowercase();

    if system_model.contains("anv15-41") {
        return CustomFanStrategy {
            id: "custom-behavior-then-direct-speed",
            reason: format!(
                "Acer Custom fan behavior latch selected for ANV15-41 so firmware does not keep pulling direct speed targets back to the BIOS fan table. Model '{}', CPU '{}'.",
                identity.system_model, cpu_identity
            ),
            behavior_input: Some(FAN_BEHAVIOR_CUSTOM_MIXED),
        };
    }

    if system_model.contains("anv16-41") {
        return CustomFanStrategy {
            id: "custom-behavior-then-direct-speed",
            reason: format!(
                "Acer Custom fan behavior latch selected for AMD/ANV16-family hardware because direct-only targets can be pulled back by firmware Auto behavior. Model '{}', CPU '{}'.",
                identity.system_model, cpu_identity
            ),
            behavior_input: Some(FAN_BEHAVIOR_CUSTOM_MIXED),
        };
    }

    if system_model.contains("anv15-52")
        || cpu_identity.contains("genuineintel")
        || cpu_identity.contains("intel")
    {
        return CustomFanStrategy {
            id: "custom-behavior-then-direct-speed",
            reason: format!(
                "Acer Custom fan behavior latch selected for Intel/ANV15-family hardware so firmware stops treating direct speed targets like Auto. Model '{}', CPU '{}'.",
                identity.system_model, cpu_identity
            ),
            behavior_input: Some(FAN_BEHAVIOR_CUSTOM_MIXED),
        };
    }

    if cpu_identity.contains("amd") || cpu_identity.contains("ryzen") {
        return CustomFanStrategy {
            id: "custom-behavior-then-direct-speed",
            reason: format!(
                "Acer Custom fan behavior latch selected for unclassified AMD/Ryzen hardware because Linux Acer WMI implementations use the firmware custom behavior before per-fan speed writes. Model '{}', CPU '{}'.",
                identity.system_model, cpu_identity
            ),
            behavior_input: Some(FAN_BEHAVIOR_CUSTOM_MIXED),
        };
    }

    CustomFanStrategy {
        id: "custom-direct-speed-only",
        reason: format!(
            "Direct-only selected for unknown hardware. Model '{}', CPU '{}'.",
            identity.system_model, cpu_identity
        ),
        behavior_input: None,
    }
}

#[derive(Default)]
struct HardwareIdentity {
    cpu_name: String,
    cpu_brand: String,
    system_model: String,
}

fn read_hardware_identity(paths: &ServicePaths) -> HardwareIdentity {
    let value = match paths.live("telemetry") {
        Ok(value) if value["cpuName"].is_string() => value,
        _ => {
            let identity = crate::workers::telemetry::hardware_identity::read_hardware_identity();
            return HardwareIdentity {
                cpu_name: identity.cpu_name.unwrap_or_default(),
                cpu_brand: identity.cpu_brand.unwrap_or_default(),
                system_model: identity.system_model.unwrap_or_default(),
            };
        }
    };

    HardwareIdentity {
        cpu_name: get_string(&value, "cpuName"),
        cpu_brand: get_string(&value, "cpuBrand"),
        system_model: get_string(&value, "systemModel"),
    }
}

fn build_fan_verification_detail(verification: &FanVerification) -> String {
    if verification.telemetry_available {
        format!(
            "Latest sampled fan telemetry (not post-write verification) {}.",
            verification.describe()
        )
    } else {
        format!(
            "Recent fan telemetry is unavailable on this machine. {}",
            verification.describe()
        )
    }
}

fn sampled_fan_verification(paths: &ServicePaths) -> FanVerification {
    let Ok(sample) = paths.live_fresh("telemetry", Duration::from_secs(3)) else {
        return FanVerification::default();
    };
    let read = |key: &str| sample[key].as_u64().and_then(|v| u16::try_from(v).ok()).filter(|v| *v > 0);
    let cpu_fan_rpm = read("cpuFanRpm");
    let gpu_fan_rpm = read("gpuFanRpm");
    FanVerification {
        telemetry_available: cpu_fan_rpm.is_some() || gpu_fan_rpm.is_some(),
        cpu_fan_rpm, gpu_fan_rpm, cpu_temp_c: read("cpuTempC"),
        gpu_temp_c: read("gpuTempC"), system_temp_c: read("systemTempC"),
    }
}

#[derive(Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FanVerification {
    telemetry_available: bool,
    cpu_fan_rpm: Option<u16>,
    gpu_fan_rpm: Option<u16>,
    cpu_temp_c: Option<u16>,
    gpu_temp_c: Option<u16>,
    system_temp_c: Option<u16>,
}

impl FanVerification {
    fn describe(&self) -> String {
        if !self.telemetry_available {
            return "Acer GetGamingSysInfo did not return CPU/GPU fan or temperature values."
                .into();
        }

        format!(
            "Acer GetGamingSysInfo reported CPU fan {} RPM, GPU fan {} RPM, CPU temp {}, GPU temp {}, system temp {}.",
            display_optional_u16(self.cpu_fan_rpm),
            display_optional_u16(self.gpu_fan_rpm),
            display_optional_u16(self.cpu_temp_c),
            display_optional_u16(self.gpu_temp_c),
            display_optional_u16(self.system_temp_c),
        )
    }
}

fn display_optional_u16(value: Option<u16>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "unavailable".into())
}

#[derive(Default)]
struct CurrentTemperatures {
    cpu_temp_c: Option<u8>,
    gpu_temp_c: Option<u8>,
}

fn read_current_temperatures(paths: &ServicePaths) -> CurrentTemperatures {
    let value = match paths.live_fresh("curveTemps", std::time::Duration::from_secs(3)) {
        Ok(value) => value,
        Err(_) => {
            let sampled = super::acer_wmi::read_sensors(false).ok();
            return CurrentTemperatures {
                cpu_temp_c: sampled.as_ref().and_then(|s| s.cpu_temp_c).and_then(|t| u8::try_from(t).ok()).filter(|t| *t > 0),
                gpu_temp_c: sampled.as_ref().and_then(|s| s.gpu_temp_c).and_then(|t| u8::try_from(t).ok()).filter(|t| *t > 0),
            };
        },
    };

    CurrentTemperatures {
        cpu_temp_c: get_u8(&value, &["cpuTempAverageC", "cpuTempC"]),
        gpu_temp_c: get_u8(&value, &["gpuTempC"]),
    }
}

fn get_u8(value: &Value, keys: &[&str]) -> Option<u8> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(value_to_u8))
}

fn get_string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

fn value_to_u8(value: &Value) -> Option<u8> {
    match value {
        Value::Number(number) => number.as_u64().and_then(|value| u8::try_from(value).ok()),
        Value::String(string) => string.trim().parse::<u8>().ok(),
        _ => None,
    }
}

fn sanitize_fan_curves(curves: FanCurveSet) -> FanCurveSet {
    FanCurveSet {
        cpu: sanitize_curve_points(curves.cpu),
        gpu: sanitize_curve_points(curves.gpu),
    }
}

fn sanitize_curve_points(points: Vec<FanCurvePoint>) -> Vec<FanCurvePoint> {
    let mut sanitized: Vec<FanCurvePoint> = points
        .into_iter()
        .map(|point| FanCurvePoint {
            temp_c: point.temp_c.clamp(30, 95),
            speed_percent: point.speed_percent.clamp(0, 100),
        })
        .collect();

    if sanitized.is_empty() {
        sanitized = vec![
            FanCurvePoint {
                temp_c: 30,
                speed_percent: 0,
            },
            FanCurvePoint {
                temp_c: 49,
                speed_percent: 0,
            },
            FanCurvePoint {
                temp_c: 65,
                speed_percent: 22,
            },
            FanCurvePoint {
                temp_c: 74,
                speed_percent: 64,
            },
            FanCurvePoint {
                temp_c: 80,
                speed_percent: 100,
            },
        ];
    }

    sanitized.sort_by_key(|point| point.temp_c);
    sanitized.dedup_by_key(|point| point.temp_c);
    let mut speed_floor = 0;
    for point in &mut sanitized {
        point.speed_percent = point.speed_percent.max(speed_floor);
        speed_floor = point.speed_percent;
    }
    sanitized
}

fn interpolate_curve_speed(points: &[FanCurvePoint], temp_c: u8) -> u8 {
    if points.is_empty() {
        return 60;
    }

    if temp_c <= points[0].temp_c {
        return points[0].speed_percent;
    }

    for window in points.windows(2) {
        let lower = &window[0];
        let upper = &window[1];
        if temp_c > upper.temp_c {
            continue;
        }

        let temp_span = u16::from(upper.temp_c.saturating_sub(lower.temp_c)).max(1);
        let temp_offset = u16::from(temp_c.saturating_sub(lower.temp_c));
        let speed_span = i16::from(upper.speed_percent) - i16::from(lower.speed_percent);
        let interpolated = i16::from(lower.speed_percent)
            + (speed_span * i16::try_from(temp_offset).unwrap_or(0))
                / i16::try_from(temp_span).unwrap_or(1);
        return u8::try_from(interpolated.clamp(0, 100)).unwrap_or(60);
    }

    points.last().map(|point| point.speed_percent).unwrap_or(60)
}

#[cfg(test)]
mod performance_tests {
    use super::*;

    #[test]
    fn curve_policy_increases_immediately_and_decreases_slowly() {
        let curve = vec![FanCurvePoint { temp_c: 30, speed_percent: 20 },
                         FanCurvePoint { temp_c: 90, speed_percent: 80 }];
        assert_eq!(target(&curve, Some(60), 95, Some(20)), 50);
        assert_eq!(target(&curve, Some(59), 95, Some(50)), 50);
        assert_eq!(target(&curve, Some(30), 95, Some(50)), 42);
        assert_eq!(target(&curve, Some(95), 95, Some(20)), 100);
        assert_eq!(target(&curve, Some(85), 85, None), 100);
        for temp in [None, Some(0), Some(255)] {
            assert_eq!(target(&curve, temp, 95, Some(20)), 100);
        }
    }

    #[test]
    fn only_skip_recent_equal_targets_with_both_sensors() {
        let paths = ServicePaths::test_store();
        let curve = vec![FanCurvePoint { temp_c: 30, speed_percent: 40 },
                         FanCurvePoint { temp_c: 90, speed_percent: 100 }];
        let curves = FanCurveSet { cpu: curve.clone(), gpu: curve };
        let now = unix_timestamp();
        let same = |timestamp| targets_unchanged(&paths, &curves, Some(70), Some(70), Some(timestamp));
        assert!(!same(now));
        paths.publish("curveTemps", &json!({"cpuTempC":60,"gpuTempC":60})).unwrap();
        assert!(same(now));
        assert!(!same(now - 5));
        assert!(!same(now + 60));
        for (cpu, gpu) in [(62, 60), (60, 62), (0, 60), (60, 0)] {
            paths.publish("curveTemps", &json!({"cpuTempC":cpu,"gpuTempC":gpu})).unwrap();
            assert!(!same(now));
        }
    }
}
