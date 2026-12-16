//! Broadcast stop signal.
//!
//! Each node owns a private stop flag (the simulator may consume it), so
//! the process Ctrl+C handler uses [`Interrupt::trip`] to signal
//! every armed flag instead of sharing one consumable flag.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
pub(crate) struct Interrupt {
    flags: Mutex<Vec<Weak<AtomicBool>>>,
}

impl Interrupt {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Create a stop flag bound to this interrupt and register it for broadcast.
    pub(crate) fn arm(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.flags
            .lock()
            .expect("interrupt registry poisoned")
            .push(Arc::downgrade(&flag));
        flag
    }

    /// Raise the stop flag of every live node.
    pub(crate) fn trip(&self) {
        if let Ok(mut flags) = self.flags.lock() {
            flags.retain(|weak| match weak.upgrade() {
                Some(flag) => {
                    flag.store(true, Ordering::SeqCst);
                    true
                }
                None => false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trip_reaches_every_armed_flag() {
        let interrupt = Interrupt::new();
        let first = interrupt.arm();
        let second = interrupt.arm();

        interrupt.trip();

        assert!(first.load(Ordering::SeqCst));
        assert!(second.load(Ordering::SeqCst));
    }

    #[test]
    fn dropped_flags_are_pruned() {
        let interrupt = Interrupt::new();
        let kept = interrupt.arm();
        drop(interrupt.arm());

        interrupt.trip();

        assert!(kept.load(Ordering::SeqCst));
        assert_eq!(interrupt.flags.lock().unwrap().len(), 1);
    }
}
