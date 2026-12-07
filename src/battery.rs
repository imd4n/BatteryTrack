//! Battery state: Win32 `GetSystemPowerStatus`, WMI temperature and the
//! LibreHardwareMonitor-style ACPI fallback (direct `IOCTL_BATTERY_*` calls).

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    sync::atomic::{AtomicBool, Ordering},
    sync::Mutex,
};

use chrono::Local;
use wmi::{Variant, WMIConnection};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
    System::{
        IO::DeviceIoControl,
        Power::{
            BatteryTemperature, GetSystemPowerStatus, BATTERY_QUERY_INFORMATION,
            SYSTEM_POWER_STATUS, IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_TAG,
        },
    },
};
use windows::core::{HSTRING, PCWSTR};

use crate::model::{round1, BatterySample};

const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
const BATTERY_FLAG_CHARGING: u8 = 0x08;
const UNKNOWN_PERCENT: u8 = 255;

pub struct BatteryReader {
    lhm: LhmTemperatureReader,
}

impl Default for BatteryReader {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryReader {
    pub fn new() -> Self {
        Self {
            lhm: LhmTemperatureReader::new(),
        }
    }

    pub fn read(&self) -> BatterySample {
        let mut percent = i32::from(UNKNOWN_PERCENT);
        let mut ac_online = false;
        let mut charging = false;

        let mut status = SYSTEM_POWER_STATUS::default();
        // A failed call is harmless: WMI below is the percentage fallback.
        if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
            ac_online = status.ACLineStatus == 1;
            charging = (status.BatteryFlag & BATTERY_FLAG_CHARGING) != 0;
            if status.BatteryLifePercent != UNKNOWN_PERCENT {
                percent = i32::from(status.BatteryLifePercent);
            }
        }

        if !(0..=100).contains(&percent) {
            percent = read_percent_from_wmi().unwrap_or(0);
        }

        BatterySample {
            timestamp: Local::now(),
            percent,
            temperature_c: self.read_temperature(),
            ac_online,
            charging,
        }
    }

    fn read_temperature(&self) -> Option<f64> {
        let candidates = [
            (r"root\WMI", "SELECT * FROM BatteryTemperature", "Temperature"),
            (r"root\WMI", "SELECT * FROM BatteryStatus", "Temperature"),
            (r"root\CIMV2", "SELECT * FROM Win32_Battery", "Temperature"),
        ];

        for (namespace, query, property) in candidates {
            // WMI classes are optional and can be missing or restricted; a
            // failure just moves on to the next source, as in the C# app.
            if let Some(value) = query_wmi(namespace, query, property) {
                if let Some(celsius) = normalize_temperature(value) {
                    if (0.0..=100.0).contains(&celsius) {
                        return Some(round1(celsius));
                    }
                }
            }
        }

        self.lhm.read()
    }
}

fn query_wmi(namespace: &str, query: &str, property: &str) -> Option<f64> {
    let connection = WMIConnection::with_namespace_path(namespace).ok()?;
    let rows: Vec<HashMap<String, Variant>> = connection.raw_query(query).ok()?;
    rows.iter()
        .filter_map(|row| row.get(property).and_then(variant_to_f64))
        .next()
}

fn read_percent_from_wmi() -> Option<i32> {
    let connection = WMIConnection::new().ok()?;
    let rows: Vec<HashMap<String, Variant>> =
        connection.raw_query("SELECT EstimatedChargeRemaining FROM Win32_Battery").ok()?;
    rows.iter()
        .filter_map(|row| row.get("EstimatedChargeRemaining").and_then(variant_to_f64))
        .find(|value| value.is_finite() && *value >= 0.0 && *value <= 100.0)
        .map(|value| value as i32)
}

fn variant_to_f64(value: &Variant) -> Option<f64> {
    match value {
        Variant::I1(v) => Some(f64::from(*v)),
        Variant::I2(v) => Some(f64::from(*v)),
        Variant::I4(v) => Some(f64::from(*v)),
        Variant::I8(v) => Some(*v as f64),
        Variant::UI1(v) => Some(f64::from(*v)),
        Variant::UI2(v) => Some(f64::from(*v)),
        Variant::UI4(v) => Some(f64::from(*v)),
        Variant::UI8(v) => Some(*v as f64),
        Variant::R4(v) => Some(f64::from(*v)),
        Variant::R8(v) => Some(*v),
        Variant::String(v) => v.trim().parse().ok(),
        _ => None,
    }
}

/// WMI temperature encodings vary between drivers, exactly as in the C# app.
fn normalize_temperature(raw: f64) -> Option<f64> {
    if !raw.is_finite() {
        return None;
    }
    if (0.0..=100.0).contains(&raw) {
        Some(raw) // already °C
    } else if raw > 100.0 && raw <= 400.0 {
        Some(raw - 273.15) // Kelvin
    } else if raw > 400.0 && raw <= 1000.0 {
        Some(raw / 10.0) // deci-°C
    } else if raw > 1000.0 && raw <= 10_000.0 {
        Some(raw / 10.0 - 273.15) // deci-Kelvin
    } else {
        None
    }
}

/// ACPI battery temperature fallback. Mirrors LibreHardwareMonitorLib's
/// `IOCTL_BATTERY_QUERY_INFORMATION(BatteryTemperature)` path but talks to
/// Win32 directly, so no .NET runtime or MPL-licensed DLL is needed.
struct LhmTemperatureReader {
    handle: Mutex<Option<HANDLE>>,
    unavailable: AtomicBool,
}

impl LhmTemperatureReader {
    fn new() -> Self {
        Self {
            handle: Mutex::new(None),
            unavailable: AtomicBool::new(false),
        }
    }

    fn read(&self) -> Option<f64> {
        if self.unavailable.load(Ordering::Relaxed) {
            return None;
        }
        let mut guard = self.handle.lock().unwrap();
        if self.unavailable.load(Ordering::Relaxed) {
            return None;
        }

        match self.read_locked(&mut guard) {
            Some(value) => Some(value),
            None => {
                // Hardware access can be restricted. Disable this source
                // instead of retrying a failing IOCTL on every sample.
                self.unavailable.store(true, Ordering::Relaxed);
                self.close_locked(&mut guard);
                None
            }
        }
    }

    fn read_locked(&self, guard: &mut Option<HANDLE>) -> Option<f64> {
        if guard.is_none() {
            *guard = open_battery_handle();
        }
        let handle = (*guard)?;

        let mut tag = 0u32;
        let wait = 0u32;
        let mut returned = 0u32;
        unsafe {
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_TAG,
                Some(&wait as *const u32 as *const c_void),
                size_of::<u32>() as u32,
                Some(&mut tag as *mut u32 as *mut c_void),
                size_of::<u32>() as u32,
                Some(&mut returned),
                None,
            )
            .ok()?;

            let query = BATTERY_QUERY_INFORMATION {
                BatteryTag: tag,
                InformationLevel: BatteryTemperature,
                AtRate: 0,
            };
            let mut raw = 0u32;
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_INFORMATION,
                Some(&query as *const BATTERY_QUERY_INFORMATION as *const c_void),
                size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                Some(&mut raw as *mut u32 as *mut c_void),
                size_of::<u32>() as u32,
                Some(&mut returned),
                None,
            )
            .ok()?;

            let celsius = f64::from(raw) / 10.0 - 273.15;
            if celsius > 0.0 && celsius < 100.0 && !celsius.is_nan() {
                Some(round1(celsius))
            } else {
                None
            }
        }
    }

    fn close_locked(&self, guard: &mut Option<HANDLE>) {
        if let Some(handle) = guard.take() {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

impl Drop for LhmTemperatureReader {
    fn drop(&mut self) {
        let mut guard = self.handle.lock().unwrap();
        self.close_locked(&mut guard);
    }
}

fn open_battery_handle() -> Option<HANDLE> {
    for index in 0..10 {
        let path = HSTRING::from(format!("\\\\.\\BATTERY{index}"));
        unsafe {
            let handle = CreateFileW(
                PCWSTR::from_raw(path.as_ptr()),
                GENERIC_READ_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .ok()?;
            return Some(handle);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use wmi::Variant;

    #[test]
    fn normalizes_driver_temperature_units() {
        assert_eq!(normalize_temperature(42.1), Some(42.1));
        assert_eq!(normalize_temperature(315.15), Some(42.0));
        assert_eq!(normalize_temperature(421.0), Some(42.1));
        assert_eq!(normalize_temperature(3151.5), Some(42.0));
        assert_eq!(normalize_temperature(-1.0), None);
        assert_eq!(normalize_temperature(20_000.0), None);
    }

    #[test]
    fn reads_numeric_and_string_wmi_variants() {
        assert_eq!(variant_to_f64(&Variant::UI4(78)), Some(78.0));
        assert_eq!(variant_to_f64(&Variant::R8(42.15)), Some(42.15));
        assert_eq!(variant_to_f64(&Variant::String("42.1".into())), Some(42.1));
        assert_eq!(variant_to_f64(&Variant::Null), None);
    }

    #[test]
    fn unknown_percentage_sentinel_is_out_of_range() {
        assert!(!(0..=100).contains(&i32::from(UNKNOWN_PERCENT)));
    }
}
