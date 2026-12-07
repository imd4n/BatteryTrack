//! Shared data model, time/format helpers and the dark theme palette.
//!
//! The C# original used `DateTimeOffset` (100 ns "ticks") and GDI+ colours.
//! Here instants are `chrono::DateTime<Local>` and durations are measured in
//! nanoseconds, which is the same resolution for every value we care about.

use chrono::{DateTime, Datelike, Local, TimeDelta, Timelike};

#[derive(Clone, Debug, PartialEq)]
pub struct BatterySample {
    pub timestamp: DateTime<Local>,
    pub percent: i32,
    pub temperature_c: Option<f64>,
    pub ac_online: bool,
    pub charging: bool,
}

pub const MIN_WINDOW: TimeDelta = TimeDelta::nanoseconds(30_000_000_000); // 30 s
pub const MIN_VIEW_SPAN: TimeDelta = TimeDelta::nanoseconds(60_000_000_000); // 1 min
pub const MAX_GAP: TimeDelta = TimeDelta::nanoseconds(300_000_000_000); // 5 min

/// `Math.Round(value, 1)` in .NET is banker's rounding, not `f64::round`.
pub fn round1(value: f64) -> f64 {
    (value * 10.0).round_ties_even() / 10.0
}

/// .NET numeric format `+0.0;-0.0;0.0`.
pub fn format_rate(value: f64) -> String {
    let rounded = round1(value);
    if rounded == 0.0 {
        "0.0".to_string()
    } else if rounded > 0.0 {
        format!("+{:.1}", rounded)
    } else {
        format!("{:.1}", rounded)
    }
}

pub fn format_duration(value: TimeDelta) -> String {
    let total_minutes = value.num_minutes();
    if total_minutes < 1 {
        format!("{}s", total_minutes.max(0) * 60 + value.num_seconds().rem_euclid(60))
    } else if value.num_hours() < 1 {
        format!("{} min", total_minutes)
    } else if value.num_days() < 1 {
        format!("{} hrs {} min", value.num_hours(), value.num_minutes() % 60)
    } else {
        format!("{} days {} hrs", value.num_days(), value.num_hours() % 24)
    }
}

/// Round-trip (`"O"`) format used by `DateTimeOffset`: exactly seven
/// fractional digits and a `+HH:mm` / `-HH:mm` offset.
pub fn format_timestamp(dt: &DateTime<Local>) -> String {
    let ticks7 = dt.timestamp_subsec_nanos() / 100; // 100 ns ticks
    let offset = dt.offset().local_minus_utc();
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:07}{}{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        ticks7,
        sign,
        offset / 3600,
        (offset % 3600) / 60,
    )
}

pub fn parse_timestamp(text: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|dt| dt.with_timezone(&Local))
}

// ---------------------------------------------------------------------------
// Theme. COLORREF is 0x00BBGGRR; translucent fills are pre-blended over the
// panel/background colour because plain GDI has no per-shape alpha channel.
// ---------------------------------------------------------------------------

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((b as u32) << 16) | ((g as u32) << 8) | r as u32
}

const fn blend(alpha: u8, r: u8, g: u8, b: u8, background: u32) -> u32 {
    let br = (background & 0xff) as u32;
    let bg = ((background >> 8) & 0xff) as u32;
    let bb = ((background >> 16) & 0xff) as u32;
    let a = alpha as u32;
    rgb(
        ((br * (255 - a) + r as u32 * a) / 255) as u8,
        ((bg * (255 - a) + g as u32 * a) / 255) as u8,
        ((bb * (255 - a) + b as u32 * a) / 255) as u8,
    )
}

pub struct Theme;

impl Theme {
    pub const BACKGROUND: u32 = rgb(18, 18, 20);
    pub const PANEL: u32 = rgb(28, 28, 31);
    pub const GRID: u32 = rgb(55, 55, 60);
    pub const TEXT: u32 = rgb(220, 220, 224);
    pub const SUBTLE_TEXT: u32 = rgb(150, 150, 158);
    pub const BATTERY_LINE: u32 = rgb(78, 201, 223);
    pub const CHARGING_LINE: u32 = rgb(240, 140, 200);
    pub const TEMP_LINE: u32 = rgb(232, 212, 139);
    pub const MARKER: u32 = rgb(120, 230, 160);
    pub const BATTERY_FILL: u32 = blend(45, 78, 201, 223, Self::BACKGROUND);
    pub const CHARGING_FILL: u32 = blend(45, 240, 140, 200, Self::BACKGROUND);
    pub const MARKER_FILL: u32 = blend(45, 120, 230, 160, Self::PANEL);
    pub const SELECTION_FILL: u32 = blend(45, 150, 90, 190, Self::BACKGROUND);
    pub const BUTTON_ACTIVE: u32 = rgb(36, 54, 60);
    pub const BUTTON_ACTIVE_HOVER: u32 = rgb(44, 66, 74);
    pub const BUTTON_ACTIVE_PRESSED: u32 = rgb(52, 78, 88);
    pub const BUTTON_HOVER: u32 = rgb(42, 42, 48);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn round_trip_timestamp_has_seven_fractional_digits() {
        let dt = Local
            .with_ymd_and_hms(2026, 11, 25, 14, 3, 42)
            .unwrap()
            + TimeDelta::nanoseconds(123_456_700);
        let text = format_timestamp(&dt);
        assert!(text.contains("T14:03:42.1234567"), "{text}");
        assert_eq!(parse_timestamp(&text), Some(dt));
    }

    #[test]
    fn rate_format_matches_dotnet_pattern() {
        // .NET uses banker's rounding in numeric formatting as well.
        assert_eq!(format_rate(1.25), "+1.2");
        assert_eq!(format_rate(-1.25), "-1.2");
        assert_eq!(format_rate(0.04), "0.0");
    }

    #[test]
    fn duration_format_matches_dotnet_logic() {
        assert_eq!(format_duration(TimeDelta::seconds(45)), "45s");
        assert_eq!(format_duration(TimeDelta::minutes(12)), "12 min");
        assert_eq!(format_duration(TimeDelta::minutes(90)), "1 hrs 30 min");
        assert_eq!(format_duration(TimeDelta::hours(49)), "2 days 1 hrs");
    }
}
