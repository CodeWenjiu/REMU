use super::{BusDpiDevice, IbusDpiDevice, dpi_sources};
use nzea::{Circuit, Generator};
use nzea_device::{BenchTimer, Clint};

const SUBJECT_WIDTH: u32 = 32;
const SUBJECT_USER_WIDTH: u32 = 4;
const SUBJECT_ID_WIDTH: u32 = 1;

pub fn subject_designs(clock_hz: u32) -> Vec<(&'static str, Circuit)> {
    vec![
        (
            IbusDpiDevice::NAME,
            IbusDpiDevice::new(SUBJECT_WIDTH, SUBJECT_USER_WIDTH, SUBJECT_ID_WIDTH).elaborate(),
        ),
        (
            BusDpiDevice::NAME,
            BusDpiDevice::new(SUBJECT_WIDTH, SUBJECT_USER_WIDTH, SUBJECT_ID_WIDTH).elaborate(),
        ),
        (
            BenchTimer::NAME,
            BenchTimer::new(
                SUBJECT_WIDTH,
                SUBJECT_USER_WIDTH,
                SUBJECT_ID_WIDTH,
                nzea_platform::BENCH_TIMER_BASE,
                nzea_platform::BENCH_TIMER_SIZE,
            )
            .elaborate(),
        ),
        (
            Clint::NAME,
            Clint::new(
                SUBJECT_WIDTH,
                SUBJECT_USER_WIDTH,
                SUBJECT_ID_WIDTH,
                nzea_platform::CLINT_BASE,
                clock_hz,
                nzea_platform::TIME_HZ,
            )
            .elaborate(),
        ),
    ]
}

pub fn subject_dpi_sources() -> Vec<(&'static str, String)> {
    dpi_sources(SUBJECT_WIDTH)
        .into_iter()
        .filter(|(name, _)| {
            matches!(
                *name,
                "NzeaDpiIbusRead.sv" | "NzeaDpiBusRead.sv" | "NzeaDpiBusWrite.sv"
            )
        })
        .collect()
}
