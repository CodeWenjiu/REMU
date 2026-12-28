mod bench_timer;
mod clint;
mod i2c_master;
mod local_ram;
mod peripheral_bridge;
mod peripheral_bus;
mod ram_fabric;
mod sifive_test_finisher;
mod uart;

pub use bench_timer::{BenchTimer, BenchTimerIo, BenchTimerParameter};
pub use clint::{Clint, ClintIo, ClintParameter, ClintPins};
pub use i2c_master::{I2cMaster, I2cMasterIo, I2cMasterParameter, I2cPins};
pub use local_ram::{LocalRam, LocalRamIo, LocalRamParameter};
pub use peripheral_bridge::{PeripheralBridge, PeripheralBridgeIo, PeripheralBridgeParameter};
pub use peripheral_bus::{PeripheralBus, PeripheralBusIo, PeripheralBusParameter};
pub use ram_fabric::{RamFabricSlave, RamFabricSlaveIo, RamPins};
pub use sifive_test_finisher::{
    FinisherPins, SifiveTestFinisher, SifiveTestFinisherIo, SifiveTestFinisherParameter,
};
pub use uart::{Uart, UartIo, UartParameter, UartPins, UartRx, UartRxIo, UartRxParameter};

use nzea::Value;

#[track_caller]
fn pad_uint<'a>(value: Value<'a>, width: u32) -> Value<'a> {
    assert!(
        value.width() <= width,
        "cannot narrow {} bits to {width}",
        value.width()
    );
    if value.width() == width {
        value
    } else {
        value.pad(width)
    }
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a
}
