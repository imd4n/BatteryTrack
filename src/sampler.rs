use std::{
    fs, io,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    battery::BatteryReader,
    model::BatterySample,
    store::SampleStore,
    tray::{Action, Events},
};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(30);
const ACTIVATION_INTERVAL: Duration = Duration::from_millis(300);

pub struct Update {
    pub reading: Option<BatterySample>,
    pub history: Option<Vec<BatterySample>>,
    pub storage_error: Option<String>,
}

pub struct Sampler {
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
    pub updates: Receiver<Update>,
}

impl Sampler {
    pub fn start(mut store: SampleStore, activation: PathBuf, events: Events) -> io::Result<Self> {
        let (stop, stop_signal) = mpsc::channel();
        let (updates, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("battery-sampler".into())
            .spawn(move || {
                let mut battery = BatteryReader::new();
                let mut next_reading = Instant::now();
                let mut last_saved = store.latest().cloned();
                loop {
                    if take_activation(&activation) {
                        events.send(Action::Open);
                    }
                    if Instant::now() >= next_reading {
                        let reading = battery.read();
                        let mut changed = false;
                        let result = (|| -> io::Result<()> {
                            changed = store.prune_if_due()?;
                            if changed {
                                last_saved = store.latest().cloned();
                            }
                            if let Some(current) = reading
                                .as_ref()
                                .filter(|current| should_record(last_saved.as_ref(), current))
                            {
                                store.append(current)?;
                                last_saved = Some(current.clone());
                                changed = true;
                            }
                            Ok(())
                        })();
                        let update = Update {
                            reading,
                            history: changed.then(|| store.samples().to_vec()),
                            storage_error: result.err().map(|error| error.to_string()),
                        };
                        if updates.send(update).is_err() {
                            return;
                        }
                        events.ctx.request_repaint();
                        next_reading = Instant::now() + SAMPLE_INTERVAL;
                    }
                    if stop_signal.recv_timeout(ACTIVATION_INTERVAL)
                        != Err(RecvTimeoutError::Timeout)
                    {
                        return;
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
            updates: receiver,
        })
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn take_activation(path: &std::path::Path) -> bool {
    fs::remove_file(path).is_ok()
}

fn should_record(previous: Option<&BatterySample>, current: &BatterySample) -> bool {
    previous.is_none_or(|previous| {
        previous.percent != current.percent
            || previous.ac_online != current.ac_online
            || previous.charging != current.charging
    })
}

#[cfg(test)]
mod tests {
    use super::should_record;
    use crate::model::BatterySample;

    #[test]
    fn keeps_only_charge_and_power_changes() {
        let previous = BatterySample {
            timestamp: chrono::Local::now(),
            percent: 80,
            temperature_c: None,
            ac_online: true,
            charging: false,
        };
        let mut current = previous.clone();
        current.temperature_c = Some(36.0);
        assert!(should_record(None, &current));
        assert!(!should_record(Some(&previous), &current));

        current.charging = true;
        assert!(should_record(Some(&previous), &current));
        current.charging = false;
        current.ac_online = false;
        assert!(should_record(Some(&previous), &current));
    }
}
