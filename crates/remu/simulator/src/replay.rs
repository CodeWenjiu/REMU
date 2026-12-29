use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub cycle: u64,
    pub order: usize,
    pub input: Input,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Read { addr: usize, data: u64 },
    Irq(u32),
}

#[derive(Clone, Debug)]
pub struct WaveWindow {
    pub path: PathBuf,
    pub first: u64,
    pub last: u64,
}

#[derive(Clone, Debug)]
pub struct WaveMetadata {
    pub top: String,
    pub trace: Option<PathBuf>,
    pub clock: &'static str,
    pub tick_unit: &'static str,
    pub first_pre_edge_tick: u64,
    pub first_rising_tick: u64,
    pub ticks_per_cycle: u64,
}

#[derive(Default, Clone)]
pub struct Capture {
    pub wave: Option<WaveMetadata>,
    pub events: Vec<Event>,
    pub error: Option<String>,
    pub truncated: bool,
}

#[derive(Default)]
pub struct EventLog {
    expected: Option<Vec<Event>>,
    pub captured: Capture,
}

impl EventLog {
    pub fn new(expected: Option<Vec<Event>>) -> Self {
        Self {
            expected,
            ..Default::default()
        }
    }

    pub fn observe(&mut self, cycle: u64, mut input: Input) -> u64 {
        let events = &mut self.captured.events;
        if events.len() >= 262_144 {
            self.captured.truncated = true;
            if self.expected.is_some() {
                self.captured
                    .error
                    .get_or_insert_with(|| format!("unexpected replay event at cycle {cycle}"));
            }
            return 0;
        }
        let order = events
            .last()
            .filter(|e| e.cycle == cycle)
            .map_or(0, |e| e.order + 1);
        if let Some(expected) = &self.expected {
            let next = expected.get(events.len());
            if let (
                Input::Read { addr, data },
                Some(Event {
                    input:
                        Input::Read {
                            addr: address,
                            data: value,
                        },
                    ..
                }),
            ) = (&mut input, next)
                && addr == address
            {
                *data = *value;
            }
            if !next.is_some_and(|e| e.cycle == cycle && e.order == order && e.input == input) {
                self.captured.error.get_or_insert_with(||format!("replay diverged at cycle {cycle} event {order}: expected {next:?}, observed {input:?}"));
            }
        }
        let value = match input {
            Input::Read { data, .. } => data,
            _ => 0,
        };
        events.push(Event {
            cycle,
            order,
            input,
        });
        value
    }

    pub fn replaying(&self) -> bool {
        self.expected.is_some()
    }

    pub fn check(&mut self, cycle: u64) {
        if let Some(event) = self
            .expected
            .as_ref()
            .and_then(|e| e.get(self.captured.events.len()))
            && event.cycle <= cycle
        {
            self.captured
                .error
                .get_or_insert_with(|| format!("replay missed event {event:?}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_cycle_order_and_address_but_drive_read_data() {
        let mut log = EventLog::default();
        log.observe(12, Input::Irq(8));
        log.observe(12, Input::Read { addr: 16, data: 55 });
        let mut replay = EventLog::new(Some(log.captured.events.clone()));
        replay.observe(12, Input::Irq(8));
        assert_eq!(replay.observe(12, Input::Read { addr: 16, data: 0 }), 55);
        assert!(replay.captured.error.is_none());
        let mut replay = EventLog::new(Some(log.captured.events.clone()));
        replay.observe(12, Input::Read { addr: 16, data: 0 });
        assert!(replay.captured.error.is_some());
        let mut replay = EventLog::new(Some(log.captured.events));
        replay.check(12);
        assert!(replay.captured.error.is_some());
    }
}
