//! Measurement markers: clamping, hit-testing and rate/ETA calculation.

use chrono::{DateTime, Local, TimeDelta};

use crate::model::{BatterySample, MIN_WINDOW};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragTarget {
    None,
    Left,
    Right,
    Region,
}

#[derive(Clone, Debug)]
pub struct Measurement {
    pub start: DateTime<Local>,
    pub end: DateTime<Local>,
    pub start_sample: BatterySample,
    pub end_sample: BatterySample,
    pub rate_percent_per_hour: f64,
    pub time_to_target: Option<TimeDelta>,
}

pub struct MeasureOverlay {
    pub left_time: DateTime<Local>,
    pub right_time: DateTime<Local>,
    samples: Vec<BatterySample>,
}

impl Default for MeasureOverlay {
    fn default() -> Self {
        let now = Local::now();
        Self {
            left_time: now,
            right_time: now,
            samples: Vec::new(),
        }
    }
}

impl MeasureOverlay {
    pub fn set_samples(&mut self, samples: &[BatterySample]) {
        self.samples = samples.to_vec();
        if samples.is_empty() {
            return;
        }

        let min = samples[0].timestamp;
        let max = samples[samples.len() - 1].timestamp;

        if self.left_time < min
            || self.left_time > max
            || self.right_time < min
            || self.right_time > max
            || self.left_time >= self.right_time
        {
            let available = max - min;
            let mut window = TimeDelta::minutes(30);
            if window > available {
                window = available;
            }
            if window <= TimeDelta::zero() {
                window = TimeDelta::seconds(30);
            }
            self.right_time = max;
            self.left_time = max - window;
        }
    }

    pub fn clamp(&mut self, view_start: DateTime<Local>, view_end: DateTime<Local>) {
        let minimum = MIN_WINDOW.min(view_end - view_start);
        self.left_time = self.left_time.clamp(view_start, view_end - minimum);
        self.right_time = self.right_time.clamp(self.left_time + minimum, view_end);
    }

    pub fn hit_test(&self, x: i32, left_x: i32, right_x: i32, tolerance: i32) -> DragTarget {
        let left = (x - left_x).abs();
        let right = (x - right_x).abs();
        if left <= tolerance && (left < right || (left == right && x <= left_x)) {
            return DragTarget::Left;
        }
        if right <= tolerance {
            return DragTarget::Right;
        }
        if x > left_x && x < right_x {
            return DragTarget::Region;
        }
        DragTarget::None
    }

    pub fn compute(&self) -> Option<Measurement> {
        if self.samples.len() < 2 {
            return None;
        }

        let start = nearest(&self.samples, self.left_time)?;
        let end = nearest(&self.samples, self.right_time)?;

        let hours =
            (end.timestamp - start.timestamp).num_nanoseconds()? as f64 / 3_600_000_000_000.0;
        if hours <= 0.0 {
            return None;
        }

        let rate = f64::from(end.percent - start.percent) / hours;
        let time_to_target = if rate < -0.05 && f64::from(end.percent) > 0.5 {
            hours_to_delta(f64::from(end.percent) / -rate)
        } else if rate > 0.05 && f64::from(end.percent) < 99.5 {
            hours_to_delta((100.0 - f64::from(end.percent)) / rate)
        } else {
            None
        };

        Some(Measurement {
            start: self.left_time,
            end: self.right_time,
            start_sample: start.clone(),
            end_sample: end.clone(),
            rate_percent_per_hour: rate,
            time_to_target,
        })
    }
}

fn hours_to_delta(hours: f64) -> Option<TimeDelta> {
    if !hours.is_finite() || hours <= 0.0 {
        return None;
    }
    let nanos = hours * 3_600_000_000_000.0;
    if nanos > i64::MAX as f64 {
        return None;
    }
    Some(TimeDelta::nanoseconds(nanos as i64))
}

fn nearest(samples: &[BatterySample], target: DateTime<Local>) -> Option<&BatterySample> {
    let index = samples.partition_point(|sample| sample.timestamp < target);
    let before = index.checked_sub(1).and_then(|index| samples.get(index));
    let after = samples.get(index);
    match (before, after) {
        (Some(before), Some(after)) if target - before.timestamp <= after.timestamp - target => {
            Some(before)
        }
        (before, after) => after.or(before),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample(minute: u32, percent: i32) -> BatterySample {
        BatterySample {
            timestamp: Local.with_ymd_and_hms(2026, 11, 25, 14, minute, 0).unwrap(),
            percent,
            temperature_c: None,
            ac_online: false,
            charging: false,
        }
    }

    #[test]
    fn computes_discharge_rate_and_eta() {
        let mut overlay = MeasureOverlay::default();
        overlay.set_samples(&[sample(0, 100), sample(30, 80)]);
        overlay.left_time = overlay.samples[0].timestamp;
        overlay.right_time = overlay.samples[1].timestamp;
        let measurement = overlay.compute().unwrap();
        assert_eq!(measurement.rate_percent_per_hour, -40.0);
        let eta = measurement.time_to_target.unwrap();
        assert_eq!(eta.num_minutes(), 120);
    }

    #[test]
    fn computes_charge_rate_and_eta() {
        let mut overlay = MeasureOverlay::default();
        overlay.set_samples(&[sample(0, 20), sample(30, 50)]);
        overlay.left_time = overlay.samples[0].timestamp;
        overlay.right_time = overlay.samples[1].timestamp;
        let measurement = overlay.compute().unwrap();
        assert_eq!(measurement.rate_percent_per_hour, 60.0);
        assert_eq!(measurement.time_to_target.unwrap().num_minutes(), 50);
    }

    #[test]
    fn initial_window_covers_last_30_minutes() {
        let mut overlay = MeasureOverlay::default();
        let samples = [sample(0, 100), sample(15, 90), sample(45, 70)];
        overlay.set_samples(&samples);
        assert_eq!(overlay.right_time, samples[2].timestamp);
        assert_eq!(
            overlay.left_time,
            samples[2].timestamp - TimeDelta::minutes(30)
        );
    }

    #[test]
    fn clamp_enforces_minimum_window() {
        let mut overlay = MeasureOverlay::default();
        let start = Local.with_ymd_and_hms(2026, 11, 25, 14, 0, 0).unwrap();
        let end = start + TimeDelta::minutes(10);
        overlay.left_time = end;
        overlay.right_time = end;
        overlay.clamp(start, end);
        assert!(overlay.right_time - overlay.left_time >= MIN_WINDOW);
        assert!(overlay.left_time >= start && overlay.right_time <= end);
    }

    #[test]
    fn hit_test_prefers_lines_over_region() {
        let overlay = MeasureOverlay::default();
        assert_eq!(overlay.hit_test(100, 100, 200, 8), DragTarget::Left);
        assert_eq!(overlay.hit_test(200, 100, 200, 8), DragTarget::Right);
        assert_eq!(overlay.hit_test(103, 100, 103, 8), DragTarget::Right);
        assert_eq!(overlay.hit_test(101, 100, 100, 8), DragTarget::Right);
        assert_eq!(overlay.hit_test(150, 100, 200, 8), DragTarget::Region);
        assert_eq!(overlay.hit_test(50, 100, 200, 8), DragTarget::None);
    }

    #[test]
    fn needs_two_samples() {
        let mut overlay = MeasureOverlay::default();
        overlay.set_samples(&[sample(0, 100)]);
        assert!(overlay.compute().is_none());
    }
}
