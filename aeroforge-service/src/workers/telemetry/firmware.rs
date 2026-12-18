use super::models::FirmwareSensorSnapshot;
use crate::workers::control::acer_wmi;
use std::{cell::Cell, time::{Duration, Instant}};

thread_local! {
    static ZONE: Cell<Option<(Instant, Option<u8>)>> = const { Cell::new(None) };
}

pub fn read_firmware_sensors() -> FirmwareSensorSnapshot {
    let mut snapshot = query_firmware_sensor_snapshot().unwrap_or_default();
    if snapshot.system_temp_c.is_none() {
        snapshot.thermal_zone_temp_c = ZONE.with(|cache| {
            if let Some((at, value)) = cache.get() {
                if at.elapsed() < Duration::from_secs(30) { return value; }
            }
            let value = acer_wmi::thermal_zone().ok().flatten();
            cache.set(Some((Instant::now(), value)));
            value
        });
        snapshot.has_thermal_zone = snapshot.thermal_zone_temp_c.is_some();
    }
    snapshot
}

fn query_firmware_sensor_snapshot(
) -> Result<FirmwareSensorSnapshot, Box<dyn std::error::Error + Send + Sync>> {
    if let Ok(acer) = acer_wmi::read_firmware_sensor_snapshot() {
        return Ok(FirmwareSensorSnapshot {
            thermal_zone_temp_c: None,
            cpu_temp_c: to_u8(acer.cpu_temp_c),
            gpu_temp_c: to_u8(acer.gpu_temp_c),
            system_temp_c: to_u8(acer.system_temp_c),
            cpu_fan_rpm: acer.cpu_fan_rpm,
            gpu_fan_rpm: acer.gpu_fan_rpm,
            supported_sensor_mask: acer.supported_sensors,
            acer_battery_status_raw: acer.battery_status,
            has_acer_firmware: true,
            has_thermal_zone: false,
        });
    }

    Ok(FirmwareSensorSnapshot {
        thermal_zone_temp_c: None,
        cpu_temp_c: None,
        gpu_temp_c: None,
        system_temp_c: None,
        cpu_fan_rpm: None,
        gpu_fan_rpm: None,
        supported_sensor_mask: None,
        acer_battery_status_raw: None,
        has_acer_firmware: false,
        has_thermal_zone: false,
    })
}

fn to_u8(value: Option<u16>) -> Option<u8> {
    value.and_then(|value| u8::try_from(value).ok())
}
