//! Device console sink: where UART bytes go.
//!
//! The bus owns a [`ConsoleSlot`] and devices hold clones, so the frontend can
//! replace the destination at runtime (per-node output routing) without
//! rebuilding the device set.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

/// Byte sink for device console output (UART).
pub trait Console: Send + Sync {
    fn write(&self, bytes: &[u8]) -> io::Result<()>;
}

/// The default sink: stdout, flushed per write.
pub struct StdoutConsole;

impl Console for StdoutConsole {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        handle.write_all(bytes)?;
        handle.flush()
    }
}

/// Replaceable console handle shared by the bus and its devices.
pub struct ConsoleSlot {
    inner: Mutex<Arc<dyn Console>>,
}

impl ConsoleSlot {
    pub fn new(console: Arc<dyn Console>) -> Self {
        Self {
            inner: Mutex::new(console),
        }
    }

    pub fn set(&self, console: Arc<dyn Console>) {
        *self.inner.lock().expect("console slot poisoned") = console;
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.inner.lock().expect("console slot poisoned").write(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Collect(Mutex<Vec<u8>>);

    impl Console for Collect {
        fn write(&self, bytes: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }
    }

    #[test]
    fn slot_routes_to_the_current_sink() {
        let first = Arc::new(Collect(Mutex::new(Vec::new())));
        let slot = ConsoleSlot::new(first.clone());
        slot.write(b"a").unwrap();

        let second = Arc::new(Collect(Mutex::new(Vec::new())));
        slot.set(second.clone());
        slot.write(b"b").unwrap();

        assert_eq!(&*first.0.lock().unwrap(), b"a");
        assert_eq!(&*second.0.lock().unwrap(), b"b");
    }
}
