//! Keeps every log line of the test process, from any crate, so that a test can
//! look for what must never be there.

use std::sync::{Mutex, Once};

struct Memory(Mutex<String>);

impl log::Log for Memory {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}\n", record.target(), record.args());
        self.0.lock().unwrap().push_str(&line);
    }

    fn flush(&self) {}
}

static LOGS: Memory = Memory(Mutex::new(String::new()));

/// Starts to keep the lines, at every level.
pub(crate) fn capture() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_logger(&LOGS).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
}

pub(crate) fn captured() -> String {
    LOGS.0.lock().unwrap().clone()
}
