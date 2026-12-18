use std::path::Path;

use crate::workers::control::acer_wmi;



pub fn nvml_present() -> bool {
    Path::new(r"C:\Windows\System32\nvml.dll").exists()
}

pub fn acer_gaming_wmi_present() -> bool {
    acer_wmi::read_gaming_sys_info(0).is_ok()
        || acer_wmi::read_gaming_misc_setting(acer_wmi::MISC_SETTING_SUPPORTED_PROFILES).is_ok()
        || acer_wmi::read_firmware_sensor_snapshot().is_ok()
}

pub fn acer_fan_telemetry_present() -> bool {
    acer_wmi::read_firmware_sensor_snapshot()
        .map(|snapshot| snapshot.cpu_fan_rpm.is_some() || snapshot.gpu_fan_rpm.is_some())
        .unwrap_or(false)
}

#[derive(Default, Clone, Copy)]
pub struct BatteryControlProbe {
    pub class_present: bool,
    pub instance_present: bool,
    pub health_status_readable: bool,
}

pub fn battery_control_probe() -> BatteryControlProbe {
    let (class_present, instance_present) = acer_wmi::battery_support().unwrap_or_default();
    BatteryControlProbe {
        class_present,
        instance_present,
        // Actual readback is checked when smart charging is requested.
        health_status_readable: false,
    }
}
