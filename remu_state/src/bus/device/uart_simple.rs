use std::backtrace::Backtrace;
use std::sync::Arc;

use crate::bus::{
    BusError,
    device::{DeviceAccess, DeviceContext},
};
use crate::console::ConsoleSlot;

pub(super) struct SimpleUart {
    console: Option<Arc<ConsoleSlot>>,
}

impl SimpleUart {
    pub(super) fn new() -> Self {
        Self { console: None }
    }
}

impl DeviceAccess for SimpleUart {
    fn name(&self) -> &str {
        "uart_simple"
    }

    fn size(&self) -> usize {
        1
    }

    fn read_8(&mut self, offset: usize) -> Result<u8, BusError> {
        let _ = offset;
        Ok(0)
    }

    fn attach_context(&mut self, ctx: &DeviceContext) {
        self.console = Some(ctx.console().clone());
    }

    fn write_8(&mut self, offset: usize, value: u8) -> Result<(), BusError> {
        let _ = offset;

        self.console
            .as_ref()
            .expect("console attached")
            .write(&[value])
            .map_err(|_| BusError::IoError(Backtrace::capture()))
    }
}
