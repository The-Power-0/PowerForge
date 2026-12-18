use super::models::HardwareIdentitySnapshot;
use crate::workers::control::acer_wmi::hardware_names;
use std::sync::OnceLock;

static IDENTITY: OnceLock<HardwareIdentitySnapshot> = OnceLock::new();

pub fn read_hardware_identity() -> HardwareIdentitySnapshot {
    IDENTITY.get().cloned().unwrap_or_default()
}

pub fn initialize() {
    IDENTITY.get_or_init(|| {
        let cpu = hardware_names("Win32_Processor", &["Name", "Manufacturer"]).unwrap_or_default();
        let system = hardware_names("Win32_ComputerSystem", &["Manufacturer", "Model"]).unwrap_or_default();
        let gpus = hardware_names("Win32_VideoController", &["Name", "AdapterCompatibility", "PNPDeviceID"])
            .unwrap_or_default();
        let gpu = gpus.iter().filter(|row| !row[0].is_empty() && !row[2].starts_with("ROOT\\"))
            .min_by_key(|row| {
                let name = format!("{} {}", row[0], row[1]).to_lowercase();
                if name.contains("nvidia") { 0 } else if name.contains("radeon") { 1 }
                else if name.contains("intel") { 3 } else { 2 }
            });
        fn field(row: Option<&Vec<String>>, i: usize) -> Option<String> {
            row?.get(i).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
        }
        HardwareIdentitySnapshot {
            cpu_name: field(cpu.first(), 0), cpu_brand: field(cpu.first(), 1),
            gpu_name: field(gpu, 0), gpu_brand: field(gpu, 1),
            system_vendor: field(system.first(), 0), system_model: field(system.first(), 1),
        }
    });
}
