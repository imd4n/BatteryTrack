//! In-memory history and CSV persistence, owned by the sampler thread.
//!
//! Wire format is unchanged from the C# app so existing user files keep working:
//! `Timestamp,Percent,TemperatureC,AcOnline,Charging` with a header row and a
//! rolling seven-day retention window, pruned on startup and once per day.

use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use chrono::{Duration, Local, NaiveDate};

use crate::model::{format_timestamp, parse_timestamp, round1, BatterySample};

const HEADER: &str = "Timestamp,Percent,TemperatureC,AcOnline,Charging";
const RETENTION: Duration = Duration::days(7);
const NEWLINE: &str = "\r\n";

pub struct SampleStore {
    path: PathBuf,
    samples: Vec<BatterySample>,
    last_prune_date: NaiveDate,
}

impl SampleStore {
    pub fn open(path: PathBuf) -> std::io::Result<Self> {
        let mut samples = Vec::new();
        match File::open(&path) {
            Ok(file) => {
                for line in BufReader::new(file).lines() {
                    samples.extend(parse_line(&line?));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        samples.sort_by_key(|sample| sample.timestamp);
        let mut store = Self {
            path,
            samples,
            last_prune_date: NaiveDate::MIN,
        };
        store.prune_if_due()?;
        Ok(store)
    }

    pub fn samples(&self) -> &[BatterySample] {
        &self.samples
    }

    pub fn latest(&self) -> Option<&BatterySample> {
        self.samples.last()
    }

    pub fn append(&mut self, sample: &BatterySample) -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).open(&self.path)?;
        let length = file.seek(SeekFrom::End(0))?;
        let line = format!("{}{NEWLINE}", format_line(sample));
        if let Err(error) = file.write_all(line.as_bytes()) {
            file.set_len(length)?;
            return Err(error);
        }
        let index = self
            .samples
            .partition_point(|entry| entry.timestamp <= sample.timestamp);
        self.samples.insert(index, sample.clone());
        Ok(())
    }

    pub fn prune_if_due(&mut self) -> std::io::Result<bool> {
        let now = Local::now();
        if self.last_prune_date == now.date_naive() && self.path.is_file() {
            return Ok(false);
        }
        let cutoff = now - RETENTION;
        let first = self
            .samples
            .partition_point(|sample| sample.timestamp < cutoff);
        rewrite(&self.path, &self.samples[first..])?;
        self.samples.drain(..first);
        self.last_prune_date = now.date_naive();
        Ok(first > 0)
    }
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

fn rewrite(path: &Path, samples: &[BatterySample]) -> std::io::Result<()> {
    // Keep the old CSV intact if writing or replacing the new file fails.
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(format!("{HEADER}{NEWLINE}").as_bytes())?;
    for sample in samples {
        file.write_all(format!("{}{NEWLINE}", format_line(sample)).as_bytes())?;
    }
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Same tolerance as C# `TryParse`: a bad row is skipped, not fatal.
fn parse_line(line: &str) -> Option<BatterySample> {
    if line.trim().is_empty() || line.starts_with("Timestamp,") {
        return None;
    }
    let mut parts = line.split(',');
    let timestamp = parse_timestamp(parts.next()?)?;
    let percent: i32 = parts.next()?.trim().parse().ok()?;
    if !(0..=100).contains(&percent) {
        return None;
    }
    let temperature_c = parts
        .next()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite());
    Some(BatterySample {
        timestamp,
        percent,
        temperature_c,
        ac_online: parts.next()?.trim() == "1",
        charging: parts.next()?.trim() == "1",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::fs;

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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("samples.csv");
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

        let store = SampleStore::open(path.clone()).unwrap();
        let samples = store.samples();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].percent, 90);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);
    }
}
