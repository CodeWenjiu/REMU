//! Host implementations for devices shared across nodes.
//!
//! The frontend bundles these into one [`SystemResources`](crate::bus::SystemResources)
//! per system; this module only defines the host types it holds.

use std::collections::VecDeque;
use std::sync::Mutex;

/// FIFO behind the `mailbox` MMIO device.
#[derive(Debug, Default)]
pub struct MailboxHost {
    queue: Mutex<VecDeque<u32>>,
}

impl MailboxHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, value: u32) {
        self.queue
            .lock()
            .expect("mailbox host poisoned")
            .push_back(value);
    }

    pub fn pop(&self) -> Option<u32> {
        self.queue.lock().expect("mailbox host poisoned").pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.queue
            .lock()
            .expect("mailbox host poisoned")
            .is_empty()
    }
}
