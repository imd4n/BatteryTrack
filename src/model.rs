//! Shared battery data and CSV-compatible time and number formatting.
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
        format!(
            "{}s",
            total_minutes.max(0) * 60 + value.num_seconds().rem_euclid(60)
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn round_trip_timestamp_has_seven_fractional_digits() {
        let dt = Local.with_ymd_and_hms(2026, 11, 25, 14, 3, 42).unwrap()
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
