use battery::units::{
    energy::watt_hour, ratio::percent, thermodynamic_temperature::degree_celsius,
};
use battery::{Manager, State};
use chrono::Local;

use crate::model::{round1, BatterySample};

#[derive(Default)]
struct PowerReading {
    percent: Option<i32>,
    temperature_c: Option<f64>,
    ac_online: bool,
    charging: bool,
}

pub struct BatteryReader {
    manager: Option<Manager>,
}

impl BatteryReader {
    pub fn new() -> Self {
        Self {
            manager: Manager::new().ok(),
        }
    }

    pub fn read(&mut self) -> Option<BatterySample> {
        if self.manager.is_none() {
            self.manager = Manager::new().ok();
        }

        let mut reading = PowerReading::default();
        let mut capacity = 0.0;
        let mut weighted_charge = 0.0;
        let mut total_charge = 0.0;
        let mut count = 0;

        if let Some(batteries) = self
            .manager
            .as_ref()
            .and_then(|manager| manager.batteries().ok())
        {
            for battery in batteries.filter_map(Result::ok) {
                let charge = f64::from(battery.state_of_charge().get::<percent>());
                if !charge.is_finite() {
                    continue;
                }
                let charge = charge.clamp(0.0, 100.0);
                let full = f64::from(battery.energy_full().get::<watt_hour>());
                if full.is_finite() && full > 0.0 {
                    capacity += full;
                    weighted_charge += charge * full;
                }
                total_charge += charge;
                count += 1;

                reading.charging |= battery.state() == State::Charging;
                reading.ac_online |= matches!(
                    battery.state(),
                    State::Charging | State::Full | State::Paused
                );
                if let Some(temp) = battery
                    .temperature()
                    .map(|value| f64::from(value.get::<degree_celsius>()))
                    .filter(|value| (-40.0..=100.0).contains(value))
                {
                    reading.temperature_c =
                        Some(reading.temperature_c.map_or(temp, |old| old.max(temp)));
                }
            }
        }

        if count > 0 {
            let charge = if capacity > 0.0 {
                weighted_charge / capacity
            } else {
                total_charge / f64::from(count)
            };
            reading.percent = Some(charge.round() as i32);
        }

        read_platform_power(&mut reading);
        Some(BatterySample {
            timestamp: Local::now(),
            percent: reading.percent?,
            temperature_c: reading.temperature_c.map(round1),
            ac_online: reading.ac_online,
            charging: reading.charging,
        })
    }
}

#[cfg(target_os = "linux")]
fn read_platform_power(reading: &mut PowerReading) {
    use std::fs;

    let Ok(supplies) = fs::read_dir("/sys/class/power_supply") else {
        return;
    };
    let mut online = None;
    for entry in supplies.flatten() {
        let path = entry.path();
        let read = |name| fs::read_to_string(path.join(name)).ok();
        if read("type").is_some_and(|kind| kind.trim() == "Battery")
            || read("scope").is_some_and(|scope| scope.trim() == "Device")
        {
            continue;
        }
        let value = read("online");
        match value.as_deref().map(str::trim) {
            Some("1") => online = Some(true),
            Some("0") => {
                online.get_or_insert(false);
            }
            _ => {}
        }
    }
    if let Some(online) = online {
        reading.ac_online = online || reading.charging;
    }
}

#[cfg(target_os = "macos")]
fn read_platform_power(reading: &mut PowerReading) {
    let output = std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            match text.lines().next().and_then(|line| line.split('\'').nth(1)) {
                Some("AC Power") => reading.ac_online = true,
                Some("Battery Power") => reading.ac_online = false,
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn read_platform_power(reading: &mut PowerReading) {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    // The API writes to the initialized status structure for this call only.
    if unsafe { GetSystemPowerStatus(&mut status) } != 0 {
        if status.BatteryLifePercent <= 100 && status.BatteryFlag & 128 == 0 {
            reading.percent = Some(i32::from(status.BatteryLifePercent));
        }
        if status.ACLineStatus <= 1 {
            reading.ac_online = status.ACLineStatus == 1;
        }
        if status.BatteryFlag != 255 {
            reading.charging = status.BatteryFlag & 8 != 0;
        }
    }
    if reading.percent.is_none() {
        reading.percent = wmi_value(
            r"root\CIMV2",
            "SELECT EstimatedChargeRemaining FROM Win32_Battery",
            "EstimatedChargeRemaining",
        )
        .filter(|value| (0.0..=100.0).contains(value))
        .map(|value| value.round() as i32);
    }
    if reading.percent.is_some() && reading.temperature_c.is_none() {
        reading.temperature_c = [
            (r"root\WMI", "SELECT * FROM BatteryTemperature"),
            (r"root\WMI", "SELECT * FROM BatteryStatus"),
            (r"root\CIMV2", "SELECT * FROM Win32_Battery"),
        ]
        .into_iter()
        .find_map(|(namespace, query)| {
            let raw = wmi_value(namespace, query, "Temperature")?;
            let temperature = match raw {
                raw if (0.0..=100.0).contains(&raw) => raw,
                raw if (100.0..=400.0).contains(&raw) => raw - 273.15,
                raw if (400.0..=1_000.0).contains(&raw) => raw / 10.0,
                raw if (1_000.0..=10_000.0).contains(&raw) => raw / 10.0 - 273.15,
                _ => return None,
            };
            (0.0..=100.0).contains(&temperature).then_some(temperature)
        });
    }
}

#[cfg(target_os = "windows")]
fn wmi_value(namespace: &str, query: &str, name: &str) -> Option<f64> {
    use std::collections::HashMap;
    use wmi::{Variant, WMIConnection};

    let connection = WMIConnection::with_namespace_path(namespace).ok()?;
    let rows: Vec<HashMap<String, Variant>> = connection.raw_query(query).ok()?;
    rows.iter().find_map(|row| match row.get(name)? {
        Variant::I1(value) => Some(f64::from(*value)),
        Variant::I2(value) => Some(f64::from(*value)),
        Variant::I4(value) => Some(f64::from(*value)),
        Variant::I8(value) => Some(*value as f64),
        Variant::UI1(value) => Some(f64::from(*value)),
        Variant::UI2(value) => Some(f64::from(*value)),
        Variant::UI4(value) => Some(f64::from(*value)),
        Variant::UI8(value) => Some(*value as f64),
        Variant::R4(value) => Some(f64::from(*value)),
        Variant::R8(value) => Some(*value),
        Variant::String(value) => value.trim().parse().ok(),
        _ => None,
    })
}
