use std::env;

use crate::{
    paths::{write_log_line, ServicePaths},
    workers::unix_timestamp,
};

use super::{
    acer_hid::{self, SystemUsageMode},
    acer_wmi::{
        apply_gaming_misc_setting, apply_gaming_profile, decode_gm_output_byte,
        read_gaming_misc_setting, GAMING_PROFILE_BALANCED, GAMING_PROFILE_PERFORMANCE,
        GAMING_PROFILE_QUIET, GAMING_PROFILE_TURBO, MISC_SETTING_PLATFORM_PROFILE,
        MISC_SETTING_SUPPORTED_PROFILES,
    },
    models::{
        AppliedPowerProfileSnapshot, ApplyPowerProfileRequest, CustomPowerBaseId, PowerProfileId,
        ProcessorStateReadback, ProcessorStateSettings,
    },
    nvapi_whisper::{set_whisper_mode, NvApiWhisperResult},
    nvidia_power, rapl_power,
};

pub fn apply_power_profile(
    paths: &ServicePaths,
    request: ApplyPowerProfileRequest,
) -> Result<AppliedPowerProfileSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    let profile_id = request.profile_id.clone();
    let custom_base_profile = request.custom_base_profile.clone();
    let processor_state_control_enabled = request.processor_state_control_enabled;
    let processor_state = sanitize_processor_state(request.processor_state)?;
    let operating_mode = apply_operating_mode(paths, &profile_id, custom_base_profile.as_ref())?;
    let profile_label = profile_label(&profile_id);

    write_log_line(
        &paths.component_log("control-power"),
        "INFO",
        &format!(
            "Applying power profile {} with processor state min {} / max {} (processor state writes {}).",
            profile_label,
            processor_state.min_percent,
            processor_state.max_percent,
            if processor_state_control_enabled {
                "enabled"
            } else {
                "disabled"
            }
        ),
    )?;

    let readback = processor_policy::configure(processor_state_control_enabled.then_some(&processor_state))?;
    let drift_detected = processor_state_control_enabled
        && (readback.ac.min_percent != processor_state.min_percent
            || readback.ac.max_percent != processor_state.max_percent
            || readback.dc.min_percent != processor_state.min_percent
            || readback.dc.max_percent != processor_state.max_percent);
    let cpu_power_limit_detail =
        rapl_power::apply_profile_package_limit(paths, &profile_id, custom_base_profile.as_ref());

    let processor_detail = if processor_state_control_enabled {
        format!(
            "Windows processor policy requested min {} / max {} on the active scheme. Read back AC {} / {} and DC {} / {}.{}",
            processor_state.min_percent,
            processor_state.max_percent,
            readback.ac.min_percent,
            readback.ac.max_percent,
            readback.dc.min_percent,
            readback.dc.max_percent,
            if drift_detected {
                " Windows reported a different processor policy than the requested values."
            } else {
                ""
            }
        )
    } else {
        format!(
            "Windows processor min/max policy changes were skipped by PowerForge settings. Current readback AC {} / {} and DC {} / {}.",
            readback.ac.min_percent,
            readback.ac.max_percent,
            readback.dc.min_percent,
            readback.dc.max_percent
        )
    };

    let detail = format!(
        "{} {} {}",
        operating_mode.detail, processor_detail, cpu_power_limit_detail
    );

    write_log_line(&paths.component_log("control-power"), "INFO", &detail)?;

    Ok(AppliedPowerProfileSnapshot {
        profile_id,
        processor_state,
        custom_base_profile,
        processor_state_control_enabled,
        readback,
        drift_detected,
        applied_at_unix: unix_timestamp(),
        detail,
    })
}

fn sanitize_processor_state(
    processor_state: ProcessorStateSettings,
) -> Result<ProcessorStateSettings, Box<dyn std::error::Error + Send + Sync>> {
    let min_percent = processor_state.min_percent.clamp(0, 100);
    let max_percent = processor_state.max_percent.clamp(5, 100);

    if min_percent > max_percent {
        return Err(format!(
            "Processor minimum {} cannot exceed maximum {}.",
            min_percent, max_percent
        )
        .into());
    }

    Ok(ProcessorStateSettings {
        min_percent,
        max_percent,
    })
}

fn apply_operating_mode(
    paths: &ServicePaths,
    profile_id: &PowerProfileId,
    custom_base_profile: Option<&CustomPowerBaseId>,
) -> Result<AppliedOperatingMode, Box<dyn std::error::Error + Send + Sync>> {
    match profile_id {
        PowerProfileId::BatteryGuard => {
            let firmware_detail = apply_acer_platform_profile_or_fallback(
                "quiet",
                u64::from(GAMING_PROFILE_QUIET),
                false,
                None,
            );
            let direct_hid_detail = apply_direct_hid_mode_detail(SystemUsageMode::Quiet);
            let whisper_detail = apply_whisper_mode_detail(
                paths,
                true,
                "Applied direct NVIDIA Whisper quiet state",
                "NVIDIA Whisper quiet state was unavailable",
            );
            Ok(AppliedOperatingMode {
                detail: format!("{firmware_detail} {direct_hid_detail} {whisper_detail}"),
            })
        }
        PowerProfileId::Balanced => apply_acer_profile_with_whisper_clear(
            paths,
            profile_id,
            GAMING_PROFILE_BALANCED,
            false,
            None,
        ),
        PowerProfileId::Performance => apply_acer_profile_with_whisper_clear(
            paths,
            profile_id,
            GAMING_PROFILE_PERFORMANCE,
            false,
            None,
        ),
        PowerProfileId::Turbo => apply_acer_profile_with_whisper_clear(
            paths,
            profile_id,
            GAMING_PROFILE_TURBO,
            false,
            None,
        ),
        PowerProfileId::Custom => {
            let custom_base = custom_base_profile
                .cloned()
                .unwrap_or(CustomPowerBaseId::Performance);
            let (input, label) = custom_base_profile_details(&custom_base);
            apply_acer_profile_with_whisper_clear(paths, profile_id, input, true, Some(label))
        }
    }
}

fn profile_label(profile_id: &PowerProfileId) -> &'static str {
    match profile_id {
        PowerProfileId::BatteryGuard => "quiet",
        PowerProfileId::Balanced => "balanced",
        PowerProfileId::Performance => "performance",
        PowerProfileId::Turbo => "turbo",
        PowerProfileId::Custom => "custom",
    }
}

struct AppliedOperatingMode {
    detail: String,
}

fn apply_acer_profile_with_whisper_clear(
    paths: &ServicePaths,
    profile_id: &PowerProfileId,
    input: u64,
    balanced_base_for_custom: bool,
    custom_base_label: Option<&'static str>,
) -> Result<AppliedOperatingMode, Box<dyn std::error::Error + Send + Sync>> {
    let firmware_detail = apply_acer_platform_profile_or_fallback(
        profile_label(profile_id),
        input,
        balanced_base_for_custom,
        custom_base_label,
    );
    let direct_hid_mode = direct_hid_mode_for_profile_input(input);
    let direct_hid_detail = direct_hid_mode
        .map(apply_direct_hid_mode_detail)
        .unwrap_or_else(|| {
            "Direct Acer HID system-usage mode write skipped: no mode mapping.".into()
        });

    let whisper_detail = apply_whisper_mode_detail(
        paths,
        false,
        "Cleared NVIDIA Whisper state",
        "NVIDIA Whisper clear was unavailable",
    );
    let turbo_oc_detail = if direct_hid_mode == Some(SystemUsageMode::Turbo) {
        apply_turbo_oc_profile_hint_detail()
    } else {
        "Direct Acer HID turbo OC-profile hint skipped for non-turbo mode.".into()
    };

    Ok(AppliedOperatingMode {
        detail: format!("{firmware_detail} {direct_hid_detail} {whisper_detail} {turbo_oc_detail}"),
    })
}

fn direct_hid_mode_for_profile_input(input: u64) -> Option<SystemUsageMode> {
    match input {
        GAMING_PROFILE_BALANCED => Some(SystemUsageMode::Normal),
        GAMING_PROFILE_PERFORMANCE => Some(SystemUsageMode::Performance),
        GAMING_PROFILE_TURBO => Some(SystemUsageMode::Turbo),
        _ => None,
    }
}

fn apply_direct_hid_mode_detail(mode: SystemUsageMode) -> String {
    match acer_hid::apply_system_usage_mode(mode) {
        Ok(result) => format!(
            "Direct Acer HID system-usage mode write applied {} with request {}{}.",
            result.label,
            result.request_prefix,
            result
                .response_prefix
                .as_ref()
                .map(|response| format!(" and response {response}"))
                .unwrap_or_default()
        ),
        Err(error) => format!(
            "Direct Acer HID system-usage mode write unavailable for {}: {error}.",
            mode.label()
        ),
    }
}

fn apply_turbo_oc_profile_hint_detail() -> String {
    match acer_hid::apply_turbo_oc_profile_hint() {
        Ok(results) => {
            let details = results
                .iter()
                .map(|result| {
                    format!(
                        "{} {} request {}",
                        result.action, result.label, result.request_prefix
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!("Direct Acer HID turbo OC-profile hint applied: {details}.")
        }
        Err(error) => format!("Direct Acer HID turbo OC-profile hint unavailable: {error}."),
    }
}

fn apply_acer_platform_profile_or_fallback(
    profile_label: &str,
    input: u64,
    balanced_base_for_custom: bool,
    custom_base_label: Option<&'static str>,
) -> String {
    let value = u8::try_from(input).unwrap_or_default();
    let mode_label = if balanced_base_for_custom {
        custom_base_label.unwrap_or("performance")
    } else {
        profile_label
    };

    match apply_gaming_misc_setting(MISC_SETTING_PLATFORM_PROFILE, value) {
        Ok(result) if misc_setting_output_accepted(result.output, value) => {
            if profile_readback_enabled() {
                let supported_profiles_raw = read_misc_value_byte(MISC_SETTING_SUPPORTED_PROFILES);
                let after_misc = read_misc_value_byte(MISC_SETTING_PLATFORM_PROFILE);
                let supported_detail = describe_supported_profiles(&supported_profiles_raw, value);
                if profile_readback_matches(&after_misc, value) {
                    return format!(
                        "Confirmed AcerGamingFunction {mode_label} platform profile with SetGamingMiscSetting(0x0B, 0x{value:02X}) gmOutput {:?}. {supported_detail} {}",
                        result.output,
                        describe_profile_readback(
                            "Current platform profile after misc-setting write",
                            &after_misc,
                        )
                    );
                }
                return format!(
                    "Applied AcerGamingFunction {mode_label} platform profile with SetGamingMiscSetting(0x0B, 0x{value:02X}) gmOutput {:?}; readback did not confirm the target. {supported_detail} {} Legacy fallback skipped because the primary write was accepted.",
                    result.output,
                    describe_profile_readback(
                        "Current platform profile after misc-setting write",
                        &after_misc,
                    )
                );
            }
            return format!(
                "Applied AcerGamingFunction {mode_label} platform profile with SetGamingMiscSetting(0x0B, 0x{value:02X}) gmOutput {:?}. Platform profile readback skipped for responsive profile switching; set POWERFORGE_PROFILE_READBACK=1 for diagnostics.",
                result.output
            );
        }
        Ok(result) => {
            let fallback = apply_legacy_gaming_profile(
                profile_label,
                input,
                value,
                balanced_base_for_custom,
                custom_base_label,
            );
            return format!(
                "AcerGamingFunction rejected platform profile SetGamingMiscSetting(0x0B, 0x{value:02X}) with gmOutput {:?}. Platform readback skipped before fallback for responsive profile switching. {fallback}",
                result.output
            );
        }
        Err(error) => {
            let fallback = apply_legacy_gaming_profile(
                profile_label,
                input,
                value,
                balanced_base_for_custom,
                custom_base_label,
            );
            return format!(
                "AcerGamingFunction platform profile misc-setting write unavailable: {error}. Platform readback skipped before fallback for responsive profile switching. {fallback}"
            );
        }
    }
}

fn apply_legacy_gaming_profile(
    profile_label: &str,
    input: u64,
    target_profile_value: u8,
    balanced_base_for_custom: bool,
    custom_base_label: Option<&'static str>,
) -> String {
    match apply_gaming_profile(input) {
        Ok(result) => {
            let after_legacy = profile_readback_enabled()
                .then(|| read_misc_value_byte(MISC_SETTING_PLATFORM_PROFILE));
            let gm_output = result.output;
            let readback_confirmed = after_legacy
                .as_ref()
                .map(|readback| profile_readback_matches(readback, target_profile_value))
                .unwrap_or(false);
            let readback_detail = after_legacy
                .as_ref()
                .map(|readback| {
                    describe_profile_readback(
                        "Current platform profile after legacy profile write",
                        readback,
                    )
                })
                .unwrap_or_else(|| {
                    "Current platform profile after legacy profile write readback skipped for responsive profile switching.".into()
                });
            if readback_confirmed || legacy_gaming_profile_output_accepted(gm_output) {
                if balanced_base_for_custom {
                    let verb = if readback_confirmed {
                        "Confirmed"
                    } else if profile_readback_enabled() {
                        "Accepted but did not confirm"
                    } else {
                        "Accepted"
                    };
                    format!(
                        "{verb} AcerGamingFunction {} base mode with SetGamingProfile({}) and gmOutput {:?} before layering the custom processor policy. {}",
                        custom_base_label.unwrap_or("performance"),
                        result.input,
                        gm_output,
                        readback_detail
                    )
                } else {
                    let verb = if readback_confirmed {
                        "Confirmed"
                    } else if profile_readback_enabled() {
                        "Accepted but did not confirm"
                    } else {
                        "Accepted"
                    };
                    format!(
                        "{verb} AcerGamingFunction {} mode with SetGamingProfile({}) and gmOutput {:?}. {}",
                        profile_label,
                        result.input,
                        gm_output,
                        readback_detail
                    )
                }
            } else if balanced_base_for_custom {
                format!(
                    "AcerGamingFunction rejected the {} base mode for Custom with SetGamingProfile({}) and gmOutput {:?}. {} Continuing with Windows processor policy only.",
                    custom_base_label.unwrap_or("performance"),
                    result.input,
                    gm_output,
                    readback_detail
                )
            } else {
                format!(
                    "AcerGamingFunction rejected {} mode with SetGamingProfile({}) and gmOutput {:?}. {} Continuing with Windows processor policy only.",
                    profile_label,
                    result.input,
                    gm_output,
                    readback_detail
                )
            }
        }
        Err(error) => format!(
            "AcerGamingFunction {} mode write was unavailable: {error}. Continuing with Windows processor policy only.",
            profile_label
        ),
    }
}

fn misc_setting_output_accepted(output: Option<u64>, expected: u8) -> bool {
    match output {
        None | Some(0) | Some(1) => true,
        Some(value) => decode_gm_output_byte(value) == expected,
    }
}

fn legacy_gaming_profile_output_accepted(output: Option<u64>) -> bool {
    matches!(output, None | Some(0) | Some(1))
}

fn profile_readback_enabled() -> bool {
    env::var("POWERFORGE_PROFILE_READBACK")
        .map(|value| matches!(value.as_str(), "1" | "true" | "TRUE" | "yes" | "YES"))
        .unwrap_or(false)
}

fn describe_supported_profiles(
    result: &Result<Option<u8>, Box<dyn std::error::Error + Send + Sync>>,
    target_profile_value: u8,
) -> String {
    match result {
        Ok(Some(mask)) => {
            let names = supported_profile_names(*mask);
            let target_state = if supported_profile_mask_contains(*mask, target_profile_value) {
                "advertised"
            } else {
                "not advertised"
            };
            format!(
                "SupportedProfiles raw bitmask 0x{mask:02X} advertises [{}]; target 0x{target_profile_value:02X} is {target_state}. PowerForge still records write/readback behavior because some Windows providers under-report this bitmask.",
                names.join(", ")
            )
        }
        Ok(None) => "SupportedProfiles probe returned no gmOutput byte.".into(),
        Err(error) => format!("SupportedProfiles probe unavailable: {error}."),
    }
}

fn supported_profile_mask_contains(mask: u8, profile: u8) -> bool {
    profile < 8 && (mask & (1u8 << profile)) != 0
}

fn supported_profile_names(mask: u8) -> Vec<&'static str> {
    let mut names = Vec::new();
    for (bit, name) in [
        (0, "quiet"),
        (1, "balanced"),
        (4, "performance"),
        (5, "turbo"),
        (6, "eco"),
    ] {
        if (mask & (1u8 << bit)) != 0 {
            names.push(name);
        }
    }
    if names.is_empty() {
        names.push("none");
    }
    names
}

fn read_misc_value_byte(
    setting: u8,
) -> Result<Option<u8>, Box<dyn std::error::Error + Send + Sync>> {
    Ok(read_gaming_misc_setting(setting)?
        .output
        .map(decode_gm_output_byte))
}

fn profile_readback_matches(
    result: &Result<Option<u8>, Box<dyn std::error::Error + Send + Sync>>,
    expected: u8,
) -> bool {
    matches!(result, Ok(Some(value)) if *value == expected)
}

fn describe_profile_readback(
    label: &str,
    result: &Result<Option<u8>, Box<dyn std::error::Error + Send + Sync>>,
) -> String {
    match result {
        Ok(Some(value)) => format!("{label} read as 0x{value:02X}."),
        Ok(None) => format!("{label} returned no gmOutput byte."),
        Err(error) => format!("{label} was unavailable: {error}."),
    }
}

fn custom_base_profile_details(custom_base: &CustomPowerBaseId) -> (u64, &'static str) {
    match custom_base {
        CustomPowerBaseId::Balanced => (GAMING_PROFILE_BALANCED, "balanced"),
        CustomPowerBaseId::Performance => (GAMING_PROFILE_PERFORMANCE, "performance"),
        CustomPowerBaseId::Turbo => (GAMING_PROFILE_TURBO, "turbo"),
    }
}

fn format_whisper_detail(prefix: &str, result: &NvApiWhisperResult) -> String {
    format!(
        "{prefix} with NVAPI init 0x{:08X} status {} and hidden setter 0x{:08X} status {} (enabled={}).",
        result.init_candidate_id,
        result.init_status,
        result.hidden_id,
        result.status,
        if result.enabled { "true" } else { "false" }
    )
}

fn apply_whisper_mode_detail(
    paths: &ServicePaths,
    enabled: bool,
    success_prefix: &str,
    error_prefix: &str,
) -> String {
    if !nvidia_power::nvidia_access_enabled(paths) {
        return "NVIDIA Whisper control skipped because NVIDIA telemetry/control access is disabled; this avoids waking the dGPU during power-mode changes.".into();
    }

    match set_whisper_mode(enabled) {
        Ok(whisper) => format_whisper_detail(success_prefix, &whisper),
        Err(error) => format!("{error_prefix}: {error}."),
    }
}

// Native reads and writes avoid up to nine powercfg child processes per profile.
mod processor_policy {
    use super::{ProcessorStateReadback, ProcessorStateSettings};
    use std::{ffi::c_void, io, ptr::{null, null_mut}};
    use windows_sys::{core::GUID, Win32::Foundation::LocalFree};

    const PROCESSOR: GUID = GUID::from_u128(0x54533251_82be_4824_96c1_47b60b740d00);
    const MIN: GUID = GUID::from_u128(0x893dee8e_2bef_41e0_89c6_b55d0929964c);
    const MAX: GUID = GUID::from_u128(0xbc5038f7_23e0_4960_96da_33abaf5935ec);

    #[link(name = "powrprof")]
    extern "system" {
        fn PowerGetActiveScheme(root: *const c_void, scheme: *mut *mut GUID) -> u32;
        fn PowerSetActiveScheme(root: *const c_void, scheme: *const GUID) -> u32;
        fn PowerReadACValueIndex(root: *const c_void, scheme: *const GUID, group: *const GUID, key: *const GUID, out: *mut u32) -> u32;
        fn PowerReadDCValueIndex(root: *const c_void, scheme: *const GUID, group: *const GUID, key: *const GUID, out: *mut u32) -> u32;
        fn PowerWriteACValueIndex(root: *const c_void, scheme: *const GUID, group: *const GUID, key: *const GUID, value: u32) -> u32;
        fn PowerWriteDCValueIndex(root: *const c_void, scheme: *const GUID, group: *const GUID, key: *const GUID, value: u32) -> u32;
    }

    fn check(code: u32) -> io::Result<()> {
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
    }

    fn active() -> io::Result<GUID> {
        let mut raw = null_mut();
        unsafe {
            check(PowerGetActiveScheme(null(), &mut raw))?;
            if raw.is_null() { return Err(io::Error::other("Missing active power scheme")); }
            let guid = *raw;
            LocalFree(raw.cast());
            Ok(guid)
        }
    }

    fn read(scheme: &GUID, ac: bool) -> io::Result<ProcessorStateSettings> {
        let get = |key: &GUID| -> io::Result<u8> {
            let mut value = 0;
            let query = if ac { PowerReadACValueIndex } else { PowerReadDCValueIndex };
            check(unsafe { query(null(), scheme, &PROCESSOR, key, &mut value) })?;
            if value > 100 { return Err(io::Error::other("Invalid processor state")); }
            Ok(value as u8)
        };
        Ok(ProcessorStateSettings { min_percent: get(&MIN)?, max_percent: get(&MAX)? })
    }

    fn set(scheme: &GUID, ac: bool, key: &GUID, value: u8) -> io::Result<()> {
        let write = if ac { PowerWriteACValueIndex } else { PowerWriteDCValueIndex };
        check(unsafe { write(null(), scheme, &PROCESSOR, key, value.into()) })
    }

    pub(super) fn configure(target: Option<&ProcessorStateSettings>) -> io::Result<ProcessorStateReadback> {
        let scheme = active()?;
        let current = ProcessorStateReadback { ac: read(&scheme, true)?, dc: read(&scheme, false)? };
        let Some(target) = target else { return Ok(current) };
        let mut changed = Vec::new();
        let result = (|| -> io::Result<()> {
            for (ac, old) in [(true, &current.ac), (false, &current.dc)] {
                for (key, previous, next) in [
                    (&MIN, old.min_percent, target.min_percent),
                    (&MAX, old.max_percent, target.max_percent),
                ] {
                    if previous != next {
                        set(&scheme, ac, key, next)?;
                        changed.push((ac, *key, previous));
                    }
                }
            }
            if !changed.is_empty() {
                let now = active()?;
                if (now.data1, now.data2, now.data3, now.data4)
                    != (scheme.data1, scheme.data2, scheme.data3, scheme.data4) {
                    return Err(io::Error::other("Active scheme changed during profile apply"));
                }
                check(unsafe { PowerSetActiveScheme(null(), &scheme) })?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            for (ac, key, old) in changed.into_iter().rev() {
                let _ = set(&scheme, ac, &key, old);
            }
            return Err(error);
        }
        if changed.is_empty() { return Ok(current); }
        Ok(ProcessorStateReadback { ac: read(&scheme, true)?, dc: read(&scheme, false)? })
    }

    #[test]
    fn read_only_active_scheme() {
        let state = configure(None).unwrap();
        assert!(state.ac.max_percent <= 100 && state.dc.max_percent <= 100);
    }
}
