use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::FILETIME;
use super::models::{CpuThermalSnapshot, FirmwareSensorSnapshot, LowLevelSnapshot};

static CPU_USAGE_SAMPLER: OnceLock<Mutex<CpuUsageSampler>> = OnceLock::new();
extern "system" {
    fn GetSystemTimes(
        lp_idle_time: *mut FILETIME,
        lp_kernel_time: *mut FILETIME,
        lp_user_time: *mut FILETIME,
    ) -> i32;
}

#[derive(Clone, Copy)]
struct CpuTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

struct CpuUsageSampler {
    last: Option<CpuTimes>,
}

pub fn read_cpu_usage_percent() -> Result<u8, Box<dyn std::error::Error + Send + Sync>> {
    let sampler = CPU_USAGE_SAMPLER.get_or_init(|| Mutex::new(CpuUsageSampler { last: None }));
    let current = read_cpu_times()?;
    let mut guard = sampler.lock().unwrap();

    let usage = if let Some(previous) = guard.last {
        let idle_delta = current.idle.saturating_sub(previous.idle);
        let kernel_delta = current.kernel.saturating_sub(previous.kernel);
        let user_delta = current.user.saturating_sub(previous.user);
        let total_delta = kernel_delta.saturating_add(user_delta);

        if total_delta == 0 {
            0
        } else {
            let busy_delta = total_delta.saturating_sub(idle_delta);
            ((busy_delta as f64 / total_delta as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        }
    } else {
        0
    };

    guard.last = Some(current);
    Ok(usage)
}

pub fn build_cpu_thermal_snapshot(
    low_level: &LowLevelSnapshot,
    firmware: &FirmwareSensorSnapshot,
) -> CpuThermalSnapshot {
    CpuThermalSnapshot {
        average_temp_c: low_level
            .average_core_temp_c
            .or(low_level.package_temp_c)
            .or(firmware.cpu_temp_c)
            .or(firmware.thermal_zone_temp_c),
        lowest_core_temp_c: low_level.lowest_core_temp_c,
        highest_core_temp_c: low_level.highest_core_temp_c,
    }
}

fn read_cpu_times() -> Result<CpuTimes, Box<dyn std::error::Error + Send + Sync>> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();

    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }

    Ok(CpuTimes {
        idle: filetime_to_u64(idle),
        kernel: filetime_to_u64(kernel),
        user: filetime_to_u64(user),
    })
}

fn filetime_to_u64(value: FILETIME) -> u64 {
    ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ProcessorPower {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    limit: u32,
    max_idle: u32,
    current_idle: u32,
}

#[link(name = "powrprof")]
extern "system" {
    fn CallNtPowerInformation(level: u32, input: *mut std::ffi::c_void, input_len: u32,
        output: *mut std::ffi::c_void, output_len: u32) -> i32;
}

// OS-reported current MHz, averaged across logical processors. Zero means unavailable.
pub fn read_cpu_clock_mhz() -> u16 {
    let mut data = [ProcessorPower::default(); 256];
    let status = unsafe { CallNtPowerInformation(11, std::ptr::null_mut(), 0,
        data.as_mut_ptr().cast(), std::mem::size_of_val(&data) as u32) };
    if status != 0 { return 0; }
    let mut sum = 0u64;
    let mut n = 0;
    for core in data.iter().filter(|p| p.current_mhz != 0) {
        sum += u64::from(core.current_mhz);
        n += 1;
    }
    sum.checked_div(n).and_then(|mhz| u16::try_from(mhz).ok()).unwrap_or(0)
}
