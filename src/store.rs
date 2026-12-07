//! Thread-safe sample store: in-memory snapshot plus the CSV file.
//!
//! Wire format is unchanged from the C# app so existing user files keep working:
//! `Timestamp,Percent,TemperatureC,AcOnline,Charging` with a header row and a
//! rolling seven-day retention window, pruned on startup and once per day.

use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    sync::Mutex,
};

use chrono::{Duration, Local, NaiveDate};

use crate::model::{format_timestamp, parse_timestamp, BatterySample, round1};

const HEADER: &str = "Timestamp,Percent,TemperatureC,AcOnline,Charging";
const RETENTION: Duration = Duration::days(7);
const NEWLINE: &str = "\r\n";

struct Inner {
    samples: Vec<BatterySample>,
    last_prune_date: NaiveDate,
}

pub struct SampleStore {
    path: PathBuf,
    inner: Mutex<Inner>,
}

impl SampleStore {
    pub fn new() -> std::io::Result<Self> {
        let dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("BatteryTrack");
        fs::create_dir_all(&dir)?;
        let path = dir.join("samples.csv");

        let mut store = Self {
            path,
            inner: Mutex::new(Inner {
                samples: Vec::new(),
                last_prune_date: NaiveDate::MIN,
            }),
        };
        store.load_and_prune()?;
        Ok(store)
    }

    #[cfg(test)]
    fn at_path(path: PathBuf) -> std::io::Result<Self> {
        let mut store = Self {
            path,
            inner: Mutex::new(Inner {
                samples: Vec::new(),
                last_prune_date: NaiveDate::MIN,
            }),
        };
        store.load_and_prune()?;
        Ok(store)
    }

    pub fn file_path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn snapshot(&self) -> Vec<BatterySample> {
        self.inner.lock().unwrap().samples.clone()
    }

    pub fn latest(&self) -> Option<BatterySample> {
        self.inner.lock().unwrap().samples.last().cloned()
    }

    pub fn append(&self, sample: &BatterySample) -> std::io::Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let line = format_line(sample);
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.write_all(NEWLINE.as_bytes())?;
        drop(file);

        inner.samples.push(sample.clone());

        let today = Local::now().date_naive();
        if today != inner.last_prune_date {
            prune(&mut inner.samples);
            rewrite(&self.path, &inner.samples)?;
            inner.last_prune_date = today;
        }
        Ok(())
    }

    fn load_and_prune(&mut self) -> std::io::Result<()> {
        let mut inner = self.inner.lock().unwrap();
        inner.samples.clear();

        if self.path.exists() {
            let file = File::open(&self.path)?;
            for line in BufReader::new(file).lines() {
                if let Some(sample) = parse_line(&line?) {
                    inner.samples.push(sample);
                }
            }
        } else {
            fs::write(&self.path, format!("{HEADER}{NEWLINE}"))?;
        }

        prune(&mut inner.samples);
        rewrite(&self.path, &inner.samples)?;
        inner.last_prune_date = Local::now().date_naive();
        Ok(())
    }
}

fn prune(samples: &mut Vec<BatterySample>) {
    let cutoff = Local::now() - RETENTION;
    samples.retain(|sample| sample.timestamp >= cutoff);
}

fn format_line(sample: &BatterySample) -> String {
    format!(
        "{},{},{},{},{}",
        format_timestamp(&sample.timestamp),
        sample.percent,
        sample
            .temperature_c
            .map(|temp| format!("{:.1}", round1(temp)))
            .unwrap_or_default(),
        i32::from(sample.ac_online),
        i32::from(sample.charging),
    )
}

fn rewrite(path: &std::path::Path, samples: &[BatterySample]) -> std::io::Result<()> {
    let mut text = String::from(HEADER);
    text.push_str(NEWLINE);
    for sample in samples {
        text.push_str(&format_line(sample));
        text.push_str(NEWLINE);
    }
    fs::write(path, text)
}

/// Same tolerance as C# `TryParse`: a bad row is skipped, not fatal.
fn parse_line(line: &str) -> Option<BatterySample> {
    if line.trim().is_empty() || line.starts_with("Timestamp,") {
        return None;
    }
    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() < 5 {
        return None;
    }
    let timestamp = parse_timestamp(parts[0])?;
    let percent: i32 = parts[1].trim().parse().ok()?;
    let temperature_c = if parts[2].trim().is_empty() {
        None
    } else {
        parts[2].trim().parse::<f64>().ok()
    };
    Some(BatterySample {
        timestamp,
        percent,
        temperature_c,
        ac_online: parts[3] == "1",
        charging: parts[4] == "1",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample(text: &str) -> BatterySample {
        let timestamp = Local.with_ymd_and_hms(2026, 11, 25, 14, 3, 42).unwrap();
        BatterySample {
            timestamp,
            percent: text.parse().unwrap(),
            temperature_c: Some(42.1),
            ac_online: true,
            charging: false,
        }
    }

    #[test]
    fn csv_line_round_trips() {
        let original = sample("78");
        let line = format_line(&original);
        assert!(line.starts_with("2026-11-25T14:03:42.0000000"), "{line}");
        assert!(line.ends_with(",78,42.1,1,0"), "{line}");
        assert_eq!(parse_line(&line), Some(original));
    }

    #[test]
    fn bad_lines_are_skipped() {
        assert!(parse_line("").is_none());
        assert!(parse_line(HEADER).is_none());
        assert!(parse_line("not-a-date,78,42.1,1,0").is_none());
        assert!(parse_line("2026-11-25T14:03:42+03:00,nope,,1,0").is_none());
        assert!(parse_line("2026-11-25T14:03:42+03:00,78").is_none());
    }

    #[test]
    fn no_temperature_is_an_empty_column() {
        let mut original = sample("50");
        original.temperature_c = None;
        let line = format_line(&original);
        assert!(line.contains(",50,,1,0"), "{line}");
        assert_eq!(parse_line(&line), Some(original));
    }

    #[test]
    fn startup_prunes_old_and_keeps_recent() {
        let dir = std::env::temp_dir().join(format!("batterytrack-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("samples.csv");
        let old = Local::now() - Duration::days(9);
        let recent = Local::now() - Duration::hours(1);
        fs::write(
            &path,
            format!(
                "{HEADER}{NEWLINE}{},{NEWLINE}{},{NEWLINE}",
                format_line(&BatterySample {
                    timestamp: old,
                    percent: 10,
                    temperature_c: None,
                    ac_online: false,
                    charging: false
                }),
                format_line(&BatterySample {
                    timestamp: recent,
                    percent: 90,
                    temperature_c: None,
                    ac_online: true,
                    charging: true
                }),
            ),
        )
        .unwrap();

        let store = SampleStore::at_path(path.clone()).unwrap();
        let samples = store.snapshot();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].percent, 90);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);
        fs::remove_dir_all(&dir).ok();
    }
}
