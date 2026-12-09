use std::sync::Arc;

use anyhow::Result;

use remu_harness::{Interrupt, NodeSpawner};

pub trait DebuggerRunner {
    fn run(
        self,
        option: crate::DebuggerOption,
        interrupt: Arc<Interrupt>,
        spawner: Arc<NodeSpawner>,
    ) -> Result<()>;
}
