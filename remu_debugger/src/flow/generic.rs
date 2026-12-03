use std::sync::Arc;

use anyhow::Result;

use remu_harness::{Interrupt, PlatformConfig};

pub trait DebuggerRunner {
    fn run_with_config<C: PlatformConfig>(
        self,
        option: crate::DebuggerOption,
        interrupt: Arc<Interrupt>,
    ) -> Result<()>;
}
